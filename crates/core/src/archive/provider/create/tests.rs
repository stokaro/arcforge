use super::*;
use crate::archive::temporary::{PrivateFolder, Sensitivity, process_session};
use crate::archive::{
    DecoderMemory, InputLimits, ZIP_DEFLATE_LEVELS, create_archive, plan_new_archive_inputs,
};
use std::cell::Cell;
use std::fs;
use std::io::Write as _;

thread_local! {
    pub(super) static REQUEST: Cell<Option<usize>> = const { Cell::new(None) };
    pub(super) static PENDING: Cell<usize> = const { Cell::new(0) };
    pub(super) static BUFFERED: Cell<usize> = const { Cell::new(0) };
}

fn fixture(count: usize, size: usize) -> (PrivateFolder, NewArchiveInputs) {
    let dir = process_session()
        .unwrap()
        .private_folder("zip-creation", Sensitivity::Ordinary)
        .unwrap();
    let src = dir.path().join("tree");
    fs::create_dir_all(src.join("items")).unwrap();
    fs::create_dir_all(src.join("empty")).unwrap();
    let mut random = 17_u32;
    let input: Vec<u8> = (0..size)
        .map(|_| {
            random ^= random << 13;
            random ^= random >> 17;
            random ^= random << 5;
            random as u8
        })
        .collect();
    for index in 0..count {
        let path = src.join(format!("items/á-{index:03}.txt"));
        match index % 4 {
            0 => fs::write(path, &input),
            1 => fs::write(path, vec![b'X'; size]),
            2 => fs::write(path, []),
            _ => fs::write(path, &input[..size / 2]),
        }
        .unwrap();
    }
    #[cfg(unix)]
    if count > 1 {
        std::os::unix::fs::symlink("á-000.txt", src.join("items/link")).unwrap();
    }
    let inputs =
        plan_new_archive_inputs(&[src], &InputLimits::default(), &CancellationToken::new())
            .unwrap();
    (dir, inputs)
}

fn write(
    dir: &PrivateFolder,
    inputs: &NewArchiveInputs,
    workers: usize,
    options: &CreateOptions,
    limits: &StreamLimits,
) -> Vec<u8> {
    let dest = dir.path().join("new.zip");
    let mut last = (0, 0);
    REQUEST.set(Some(workers));
    PENDING.set(0);
    BUFFERED.set(0);
    let cancel = CancellationToken::new();
    create_archive(inputs, &dest, options, limits, &cancel, &mut |p| {
        if p.phase == CreatePhase::Writing {
            assert!(last.0 <= p.entries_done && last.1 <= p.bytes_done);
            assert!(p.entries_done <= p.entries_total && p.bytes_done <= p.bytes_total);
            last = (p.entries_done, p.bytes_done);
        }
    })
    .unwrap();
    REQUEST.set(None);
    assert_eq!(
        last,
        (
            inputs.staged().count() as u64,
            inputs.preview().summary().bytes
        )
    );
    let bytes = fs::read(&dest).unwrap();
    fs::remove_file(dest).unwrap();
    bytes
}

#[test]
fn parallel_deflate_preserves_serial_bytes_for_every_level_and_size_mode() {
    let (dir, inputs) = fixture(36, 12_077);
    let limits = StreamLimits::default();
    for level in ZIP_DEFLATE_LEVELS {
        let options = CreateOptions {
            compression: CreateCompression::Deflate { level },
            size_mode: if level % 2 == 0 {
                ZipSizeMode::Classic
            } else {
                ZipSizeMode::AllowZip64
            },
            ..CreateOptions::default()
        };
        let serial = write(&dir, &inputs, 1, &options, &limits);
        assert_eq!(PENDING.get(), 0);
        for workers in [2, 4, 8] {
            let actual = write(&dir, &inputs, workers, &options, &limits);
            assert!(
                serial == actual,
                "bytes changed with {workers} workers and level {level}"
            );
            assert!(
                PENDING.get() >= 2,
                "no overlap with {workers} workers and level {level}"
            );
            assert!(PENDING.get() <= 3 * workers);
            assert!(BUFFERED.get() > 0 && BUFFERED.get() <= 16 * 1024 * 1024);
        }
    }
}

/// Deflate without compression is only for the entries of a writer from
/// readers. A new archive of files has Stored for that, so the two do not get
/// mixed up.
#[test]
fn a_new_archive_of_files_has_no_deflate_at_level_0() {
    let (dir, inputs) = fixture(2, 100);
    for compression in [
        CreateCompression::Deflate { level: 0 },
        CreateCompression::Deflate { level: 10 },
    ] {
        let refused = create_archive(
            &inputs,
            &dir.path().join("new.zip"),
            &CreateOptions {
                compression,
                ..CreateOptions::default()
            },
            &StreamLimits::default(),
            &CancellationToken::new(),
            &mut |_| {},
        );
        assert!(
            matches!(refused, Err(ArchiveError::Unsupported(_))),
            "{compression:?}"
        );
        assert!(!dir.path().join("new.zip").exists());
    }
}

#[test]
fn stored_small_single_and_low_memory_creations_keep_streaming() {
    let (dir, inputs) = fixture(32, 8000);
    let limits = StreamLimits::default();
    let options = CreateOptions::default();
    let expected = write(&dir, &inputs, 1, &options, &limits);
    let low = StreamLimits {
        decoder_memory: DecoderMemory::Allowed(1024 * 1024),
        ..StreamLimits::default()
    };
    assert!(expected == write(&dir, &inputs, 8, &options, &low));
    assert_eq!(PENDING.get(), 0);
    write(
        &dir,
        &inputs,
        8,
        &CreateOptions {
            compression: CreateCompression::Stored,
            ..options
        },
        &limits,
    );
    assert_eq!(PENDING.get(), 0);
    for (count, len) in [(1, 512 * 1024), (5, 30)] {
        let (dir, inputs) = fixture(count, len);
        write(&dir, &inputs, 8, &CreateOptions::default(), &limits);
        assert_eq!(PENDING.get(), 0);
    }
}

fn contents(dir: &PrivateFolder) -> std::collections::BTreeSet<std::ffi::OsString> {
    fs::read_dir(dir.path())
        .unwrap()
        .map(|item| item.unwrap().file_name())
        .collect()
}

#[test]
fn cancel_during_drain_does_not_open_the_next_streamed_file() {
    let dir = process_session()
        .unwrap()
        .private_folder("zip-drain", Sensitivity::Ordinary)
        .unwrap();
    let paths = ["a", "b", "c"].map(|n| dir.path().join(n));
    for path in &paths[..2] {
        fs::write(path, vec![b'x'; 65_536]).unwrap();
    }
    fs::File::create(&paths[2])
        .unwrap()
        .set_len(3 * 1024 * 1024)
        .unwrap();
    let cancel = CancellationToken::new();
    let inputs = plan_new_archive_inputs(&paths, &InputLimits::default(), &cancel).unwrap();
    fs::remove_file(&paths[2]).unwrap();
    let before = contents(&dir);
    let dest = dir.path().join("new.zip");
    REQUEST.set(Some(2));
    PENDING.set(0);
    let result = create_archive(
        &inputs,
        &dest,
        &CreateOptions::default(),
        &StreamLimits::default(),
        &cancel,
        &mut |p| {
            if p.phase == CreatePhase::Writing && p.entries_done == 2 {
                cancel.cancel();
            }
        },
    );
    REQUEST.set(None);
    assert_eq!(PENDING.get(), 2);
    assert!(
        matches!(result, Err(ArchiveError::Cancelled)),
        "{:?}",
        result.err()
    );
    assert!(!dest.exists());
    assert_eq!(contents(&dir), before);
}

#[test]
fn cancellation_with_pending_compressions_leaves_no_stage_and_a_changed_file_is_named() {
    for cancel_at_progress in [true, false] {
        let (dir, inputs) = fixture(36, 12_077);
        let before = contents(&dir);
        let dest = dir.path().join("new.zip");
        let cancel = CancellationToken::new();
        let mut injected = false;
        REQUEST.set(Some(4));
        PENDING.set(0);
        let result = create_archive(
            &inputs,
            &dest,
            &CreateOptions::default(),
            &StreamLimits::default(),
            &cancel,
            &mut |p| {
                if !injected && p.phase == CreatePhase::Writing && PENDING.get() > 2 {
                    if cancel_at_progress {
                        cancel.cancel();
                    } else {
                        fs::write(dir.path().join("tree/items/á-034.txt"), b"new").unwrap();
                    }
                    injected = true;
                }
            },
        );
        REQUEST.set(None);
        assert!(injected);
        if cancel_at_progress {
            assert!(matches!(result, Err(ArchiveError::Cancelled)));
            assert!(!dest.exists());
        } else {
            let report = result.unwrap().report;
            let changed: Vec<_> = report.changed().collect();
            assert_eq!(changed, ["tree/items/á-034.txt"]);
            assert_eq!(report.files, 36);
            fs::remove_file(&dest).unwrap();
        }
        assert_eq!(contents(&dir), before);
    }
}

#[test]
fn the_byte_limit_drains_in_order_before_a_large_file_and_resumes_after_it() {
    let dir = process_session()
        .unwrap()
        .private_folder("zip-size-boundary", Sensitivity::Ordinary)
        .unwrap();
    let mut paths = Vec::new();
    let limit = 2 * 1024 * 1024;
    for index in 0..8 {
        let path = dir.path().join(format!("{index}.dat"));
        let size = if index == 5 { limit + 1 } else { limit };
        let mut file = fs::File::create(&path).unwrap();
        file.write_all(&[index]).unwrap();
        file.set_len(size).unwrap();
        paths.push(path);
    }
    let inputs =
        plan_new_archive_inputs(&paths, &InputLimits::default(), &CancellationToken::new())
            .unwrap();
    let options = CreateOptions {
        compression: CreateCompression::Deflate { level: 1 },
        ..CreateOptions::default()
    };
    let limits = StreamLimits::default();
    let serial = write(&dir, &inputs, 1, &options, &limits);
    let concurrent = write(&dir, &inputs, 8, &options, &limits);
    assert!(serial == concurrent);
    // Three 2 MiB inputs and their worst-case output fit. Four do not.
    assert_eq!(PENDING.get(), 3);
    assert!((12 * 1024 * 1024..=16 * 1024 * 1024).contains(&BUFFERED.get()));
}

#[test]
fn a_short_write_during_compression_discards_all_results_and_the_stage() {
    use crate::archive::free_space::test_space::WRITE_LEFT;

    let (dir, inputs) = fixture(12, 65_536);
    let before = contents(&dir);
    let dest = dir.path().join("new.zip");
    let mut injected = false;
    REQUEST.set(Some(4));
    PENDING.set(0);
    let result = create_archive(
        &inputs,
        &dest,
        &CreateOptions::default(),
        &StreamLimits::default(),
        &CancellationToken::new(),
        &mut |p| {
            if !injected && p.phase == CreatePhase::Writing && PENDING.get() >= 2 {
                WRITE_LEFT.set(Some(23));
                injected = true;
            }
        },
    );
    REQUEST.set(None);
    assert!(injected && WRITE_LEFT.take().is_none());
    assert!(result.is_err());
    assert!(!dest.exists());
    assert_eq!(contents(&dir), before);
}

#[cfg(not(arcforge_variant = "unpacker-free"))]
#[test]
fn password_protected_entries_do_not_reach_compression_workers() {
    use crate::archive::create_archive_encrypted;

    let (dir, inputs) = fixture(4, 65_536);
    let dest = dir.path().join("new.zip");
    REQUEST.set(Some(4));
    PENDING.set(0);
    let archive = create_archive_encrypted(
        &inputs,
        &dest,
        &CreateOptions::default(),
        Some(&NewArchiveEncryption {
            password: ArchivePassword::new("temporary test".to_owned()).unwrap(),
            encrypt_names: false,
        }),
        &StreamLimits::default(),
        &CancellationToken::new(),
        &mut |_| {},
    );
    REQUEST.set(None);
    archive.unwrap();
    assert!(dest.is_file());
    assert_eq!(PENDING.get(), 0);
}
