//! install4j installers.

use std::io::Write as _;
use std::path::PathBuf;

use super::*;
use crate::archive::members::CHUNK;
use crate::archive::members::test_support::{
    Folder, cancel_inside, change_bytes, copy, detail, entry, extract_refusal, opened, refused,
    test,
};
use crate::archive::{
    ArchiveError, CancellationToken, FilenamePolicy, StreamLimits, builtin_registry,
};

/// The list of the data files, and the files.
fn data_files(files: &[(&str, Vec<u8>)]) -> Vec<u8> {
    let mut bytes = 0xe8e4_13d5_u32.to_be_bytes().to_vec();
    bytes.extend((files.len() as u32).to_be_bytes());
    for (name, data) in files {
        bytes.extend((name.len() as u16).to_be_bytes());
        bytes.extend(name.as_bytes());
        bytes.extend((data.len() as u64).to_be_bytes());
    }
    bytes.extend(files.iter().flat_map(|(_, data)| data.clone()));
    bytes
}

/// A Windows installer with these files for the launcher.
fn windows(own: &[(&str, &[u8])], files: &[(&str, Vec<u8>)]) -> Vec<u8> {
    let names: Vec<_> = own.iter().map(|(name, _)| *name).collect();
    let mut body = 2_u32.to_le_bytes().to_vec();
    for (key, text) in [
        (2000_u32, b"LICENSE-KEY".as_slice()),
        (2003, names.join(";").as_bytes()),
    ] {
        body.extend(key.to_le_bytes());
        body.extend((text.len() as u32).to_le_bytes());
        body.extend(text);
    }
    body.extend([0; 8]);
    for (_, data) in own {
        body.extend((data.len() as u64).to_le_bytes());
        body.extend(data.iter().map(|byte| byte ^ 0x88));
    }
    body.extend(data_files(files));
    sealed(&body)
}

/// A Windows installer with this data and its CRC-32.
fn sealed(body: &[u8]) -> Vec<u8> {
    let mut bytes = program(b"");
    bytes.extend(0xe8e4_13d5_u32.to_le_bytes());
    bytes.extend(1_u32.to_le_bytes());
    bytes.extend(crc32fast::hash(body).to_le_bytes());
    bytes.extend((body.len() as u64).to_le_bytes());
    bytes.extend(body);
    bytes.extend([0; 20]);
    bytes
}

fn unix(files: &[(&str, Vec<u8>)]) -> Vec<u8> {
    let (data, runtime) = (data_files(files), b"\x1f\x8bruntime");
    let mut bytes = format!(
        "#!/bin/sh\ntail -c {} \"$0\"\n: -Dexe4j.totalDataLength={}\nexit 1\n",
        runtime.len(),
        data.len() + runtime.len()
    )
    .into_bytes();
    bytes.extend(data);
    bytes.extend(runtime);
    bytes
}

fn lzma(data: &[u8]) -> Vec<u8> {
    let options = lzma_rust2::LzmaOptions {
        dict_size: 1 << 16,
        ..Default::default()
    };
    let mut writer =
        lzma_rust2::LzmaWriter::new_use_header(Vec::new(), &options, Some(data.len() as u64))
            .unwrap();
    writer.write_all(data).unwrap();
    writer.finish().unwrap()
}

#[test]
fn installers_for_windows_and_unix_have_the_recorded_files() {
    for name in ["install4j.exe", "install4j.sh"] {
        let snapshot = direct(name);
        assert_eq!(snapshot.capabilities.format.id, "install4j");
        assert_eq!(snapshot.capabilities.provider, "installers-rs");
        holds_what_is_recorded(&snapshot, name);
        assert!(snapshot.warnings.is_empty(), "{:?}", snapshot.warnings);
        // Nothing checks the runtime archive after a script.
        let report = test(&snapshot);
        assert_eq!(report.damaged, 0, "{name}: {report:?}");
        assert_eq!(report.unverified, usize::from(name.ends_with("sh")));
    }
}

#[test]
fn info_names_the_data_file_and_what_is_checked() {
    let snapshot = direct("install4j.exe");
    assert_eq!(
        detail(&snapshot, None, "Data files").unwrap(),
        "0.dat (ZIP), 1.dat (LZMA)"
    );
    let noise = entry(&snapshot, "noise.bin");
    assert_eq!(
        detail(&snapshot, Some(noise.id), "Data file").unwrap(),
        "1.dat"
    );
    assert_eq!(noise.container.codec.as_deref(), Some("deflate"));
    let checks = detail(&snapshot, None, "Checks").unwrap();
    assert!(checks.contains("matched its CRC-32 when the installer was opened"));
    let own = entry(&snapshot, "Installer data/i4jparams.conf");
    assert!(own.container.checksums.is_empty());
    let checks = detail(&direct("install4j.sh"), None, "Checks").unwrap();
    assert!(checks.starts_with("The script has no checksum"), "{checks}");
}

/// The folders are recorded as `bin\/`, and each data file has the ones that
/// it needs.
#[test]
fn folders_lose_their_backslash_and_are_listed_once() {
    let files = [
        Zipped::new("bin\\/", b""),
        Zipped::new("bin\\deep\\/", b""),
        Zipped::new("bin/one.txt", b"1"),
    ];
    let more = [Zipped::new("bin\\/", b""), Zipped::new("bin/two.txt", b"2")];
    let (_folder, snapshot) = opened(&unix(&[
        ("0.dat", zip(&files)),
        ("1.dat", lzma(&zip(&more))),
    ]));
    assert_eq!(
        names(&snapshot),
        [
            "bin/",
            "bin/deep/",
            "bin/one.txt",
            "bin/two.txt",
            "Installer data/sfx_archive.tar.gz"
        ]
    );
    let clean = |entry: &crate::archive::ArchiveEntry| entry.warnings.is_empty();
    assert!(snapshot.entries.iter().all(clean));
}

/// The table of texts has a license key.
#[test]
fn the_license_key_of_the_launcher_is_not_shown() {
    let (_folder, snapshot) = opened(&windows(
        &[("a.conf", b"x")],
        &[("0.dat", zip(&[Zipped::new("a.txt", b"a")]))],
    ));
    let all = format!(
        "{:?} {:?}",
        snapshot,
        snapshot.session.metadata_properties(None).format_details
    );
    assert!(!all.contains("LICENSE-KEY"));
}

/// Each file after the first one is reached through the ones before it, in
/// any order.
#[test]
fn files_of_one_lzma_stream_are_read_in_any_order() {
    let contents: Vec<Vec<u8>> = (0..5_u8)
        .map(|n| vec![n; 70_000 + usize::from(n)])
        .collect();
    let names: Vec<String> = (0..5).map(|n| format!("{n}.bin")).collect();
    let files: Vec<_> = names
        .iter()
        .zip(&contents)
        .enumerate()
        .map(|(n, (name, data))| {
            let file = Zipped::new(name, data);
            if n % 2 == 0 { file.deflated() } else { file }
        })
        .collect();
    let (_folder, snapshot) = opened(&unix(&[("0.dat", lzma(&zip(&files)))]));
    let policy = FilenamePolicy::default();
    let mut stream = snapshot
        .session
        .begin_stream(
            &policy,
            &StreamLimits::user_started(),
            &CancellationToken::new(),
        )
        .unwrap();
    for id in [0, 1, 3, 2, 4, 4, 0] {
        let mut output = Vec::new();
        let copied = stream.copy_entry(id, &mut output, &mut |_| {}).unwrap();
        assert!(copied.crc32_verified);
        assert_eq!(output, contents[id as usize], "{id}");
    }
    assert!(stream.finish().is_ok());
}

#[test]
fn a_password_and_pack200_are_named() {
    let coded: Vec<u8> = (0..200_u8).map(|n| n.wrapping_mul(37) ^ 0xa5).collect();
    let archive = zip(&[Zipped::new("lib/app.jar.pack", b"\xca\xfe\xd0\x0d")]);
    let locked = zip(&[Zipped {
        flags: 1,
        ..Zipped::new("locked.txt", b"locked")
    }]);
    let (_folder, snapshot) = opened(&windows(
        &[("a.conf", b"x")],
        &[("0.dat", archive), ("1.dat", coded), ("2.dat", locked)],
    ));
    for (name, reason) in [
        ("lib/app.jar.pack", "pack200"),
        ("Installer data/1.dat", "password"),
        ("locked.txt", "encrypted"),
    ] {
        let error = read(&snapshot, entry(&snapshot, name).id).unwrap_err();
        assert!(
            matches!(&error, ArchiveError::Unsupported(text) if text.contains(reason)),
            "{name}: {error:?}"
        );
    }
    assert_eq!(
        read(&snapshot, entry(&snapshot, "Installer data/a.conf").id).unwrap(),
        b"x"
    );
}

/// The data is compared once, and what each of these files has is known from
/// then on, also for one with nothing in it and one longer than what is read
/// at a time.
#[test]
fn every_file_of_the_launcher_is_checked_with_the_whole_data() {
    let long: Vec<u8> = (0..CHUNK * 2 + 5).map(|n| (n % 251) as u8).collect();
    let own: [(&str, &[u8]); 5] = [
        ("empty.txt", b""),
        ("a.conf", b"x"),
        ("long.bin", &long),
        ("nothing.txt", b""),
        ("z.conf", b"last"),
    ];
    let data = [("0.dat", zip(&[Zipped::new("a.txt", b"a")]))];
    let (_folder, snapshot) = opened(&windows(&own, &data));
    all_verified(&snapshot);
    for (name, data) in own {
        let file = entry(&snapshot, &format!("Installer data/{name}"));
        assert_eq!(whole(&snapshot, file.id), data, "{name}");
    }
}

/// The files of the launcher have no CRC-32 of their own, so they are not
/// given out when the one of the whole data does not match.
#[test]
fn damaged_data_is_named_and_the_files_with_a_crc_32_can_still_be_read() {
    let mut bytes = std::fs::read(fixture("install4j.exe")).unwrap();
    let own = b"size=1\n".map(|byte| byte ^ 0x88);
    let at = bytes.windows(7).position(|part| part == own).unwrap();
    bytes[at] ^= 1;
    let (_folder, snapshot) = opened(&bytes);
    assert!(
        snapshot.warnings[0].contains("CRC-32"),
        "{:?}",
        snapshot.warnings
    );
    assert_eq!(
        read(&snapshot, entry(&snapshot, "bin/lines.txt").id).unwrap(),
        text()
    );
    let error = read(
        &snapshot,
        entry(&snapshot, "Installer data/stats.properties").id,
    );
    assert!(
        matches!(error, Err(ArchiveError::InvalidArchive(_))),
        "{error:?}"
    );
    let report = test(&snapshot);
    assert_eq!(report.damaged, 2);
    assert!(report.archive_damage.is_some(), "{report:?}");
}

#[test]
fn a_dangerous_name_does_not_leave_the_folder() {
    for name in ["../evil.txt", "/evil.txt", "a/../../evil.txt"] {
        let (_folder, snapshot) = opened(&unix(&[("0.dat", zip(&[Zipped::new(name, b"evil")]))]));
        let error = extract_refusal(&snapshot);
        assert!(
            matches!(error, ArchiveError::UnsafeEntryPath { .. }),
            "{name}: {error:?}"
        );
    }
    let (_folder, snapshot) = opened(&windows(
        &[("..\\..\\evil.conf", b"evil")],
        &[("0.dat", zip(&[Zipped::new("a.txt", b"a")]))],
    ));
    let error = extract_refusal(&snapshot);
    assert!(
        matches!(error, ArchiveError::UnsafeEntryPath { .. }),
        "{error:?}"
    );
}

/// A length past the end, in each place that has one.
#[test]
fn lengths_past_the_end_are_refused() {
    let whole = windows(
        &[("a.conf", b"x")],
        &[("0.dat", zip(&[Zipped::new("a.txt", b"a")]))],
    );
    let table = 0x400;
    // The data, the count and a length of the texts, the file of the
    // launcher, and the data file.
    let list = whole
        .windows(4)
        .position(|part| part == 0xe8e4_13d5_u32.to_be_bytes())
        .unwrap();
    for (at, width) in [
        (table + 12, 8),
        (table + 20, 4),
        (table + 28, 4),
        (list - 9, 8),
        (list + 4, 4),
        (list + 15, 8),
    ] {
        for value in [0x7f, 0xff] {
            let mut bytes = whole.clone();
            bytes[at..at + width].fill(value);
            let error = refused(&bytes);
            assert!(
                matches!(error, ArchiveError::InvalidArchive(_)),
                "{at} {value:#x}: {error:?}"
            );
        }
    }
    let script = unix(&[("0.dat", zip(&[Zipped::new("a.txt", b"a")]))]);
    let text = String::from_utf8_lossy(&script[..90]).into_owned();
    let total = text.split("Length=").nth(1).unwrap();
    let total: String = total.chars().take_while(char::is_ascii_digit).collect();
    for length in ["999", "001", "18446744073709551616"] {
        let from = format!("Length={total}\n");
        let to = format!("Length={length}\n");
        let at = script
            .windows(from.len())
            .position(|part| part == from.as_bytes());
        let mut bytes = script.clone();
        bytes.splice(at.unwrap()..at.unwrap() + from.len(), to.bytes());
        let error = refused(&bytes);
        assert!(
            matches!(error, ArchiveError::InvalidArchive(_)),
            "{length}: {error:?}"
        );
    }
}

/// The magic number elsewhere in a program is no table.
#[test]
fn a_program_with_the_magic_number_in_it_stays_a_program() {
    let mut section = 0xe8e4_13d5_u32.to_le_bytes().to_vec();
    section.extend(1_u32.to_le_bytes());
    let (_folder, snapshot) = opened(&program(&section));
    assert_eq!(snapshot.capabilities.format.id, "pe");
    let mut moved = windows(
        &[("a.conf", b"x")],
        &[("0.dat", zip(&[Zipped::new("a.txt", b"a")]))],
    );
    moved.insert(0x400, 0);
    let (_folder, snapshot) = opened(&moved);
    assert_eq!(snapshot.capabilities.format.id, "pe");
}

#[test]
fn a_shell_script_without_the_lengths_is_no_installer() {
    let folder = Folder::new();
    let path: PathBuf = folder.write(
        "test.sh",
        &[b"#!/bin/sh\n".as_slice(), &[b'#'; 200]].concat(),
    );
    let error = open_with(&path, &ArchiveLimits::default()).unwrap_err();
    assert!(
        !matches!(error, ArchiveError::InvalidArchive(_)),
        "{error:?}"
    );
}

#[test]
fn output_is_limited_and_cancel_works_inside_a_large_file() {
    let large = vec![7; 3 << 20];
    for data in [
        zip(&[Zipped::new("large.bin", &large).deflated()]),
        lzma(&zip(&[Zipped::new("large.bin", &large)])),
    ] {
        let (_folder, snapshot) = opened(&unix(&[("0.dat", data)]));
        let id = entry(&snapshot, "large.bin").id;
        let limits = StreamLimits {
            max_entry_bytes: large.len() as u64 - 1,
            ..StreamLimits::user_started()
        };
        let mut output = Vec::new();
        let error = copy(
            &snapshot,
            id,
            &limits,
            &CancellationToken::new(),
            &mut output,
        );
        assert!(
            matches!(error, Err(ArchiveError::LimitExceeded(_))),
            "{error:?}"
        );
        assert!(output.is_empty());
        cancel_inside(&snapshot, id, 100_000);
    }
}

/// Opening decodes a compressed data file, so it stops there, too.
#[test]
fn opening_a_compressed_data_file_can_be_canceled() {
    let folder = Folder::new();
    let large = vec![7; 8 << 20];
    let bytes = unix(&[("0.dat", lzma(&zip(&[Zipped::new("large.bin", &large)])))]);
    let path = folder.write("test", &bytes);
    let token = CancellationToken::new();
    let seen = std::sync::Arc::new(std::sync::atomic::AtomicU64::new(0));
    let (cancel, last) = (token.clone(), std::sync::Arc::clone(&seen));
    let progress = crate::archive::OpenProgressSink::every_report(move |state| {
        if state.decoded_bytes > 1 << 20 {
            last.store(state.decoded_bytes, std::sync::atomic::Ordering::Relaxed);
            cancel.cancel();
        }
    });
    let error = builtin_registry()
        .open_with_progress(
            &path,
            &FilenamePolicy::default(),
            &ArchiveLimits::default(),
            &token,
            None,
            &progress,
        )
        .unwrap_err();
    assert!(matches!(error, ArchiveError::Cancelled), "{error:?}");
    assert!(seen.load(std::sync::atomic::Ordering::Relaxed) < 4 << 20);
}

/// A dictionary that a stream cannot need takes no memory.
#[test]
fn a_large_dictionary_is_limited_by_the_size_of_the_data() {
    let mut data = lzma(&zip(&[Zipped::new("a.txt", b"a")]));
    data[1..5].copy_from_slice(&0xffff_ff00_u32.to_le_bytes());
    let (_folder, snapshot) = opened(&unix(&[("0.dat", data.clone())]));
    assert_eq!(read(&snapshot, 0).unwrap(), b"a");
    // Without a size it could need all of it.
    data[5..13].fill(0xff);
    let error = refused(&unix(&[("0.dat", data)]));
    assert!(
        matches!(
            error,
            ArchiveError::LimitExceeded(_) | ArchiveError::MemoryNeeded { .. }
        ),
        "{error:?}"
    );
}

#[test]
fn changed_and_cut_installers_are_refused_or_read() {
    for name in ["install4j.exe", "install4j.sh"] {
        let bytes = std::fs::read(fixture(name)).unwrap();
        let head = if name.ends_with("exe") { 0x3f0 } else { 0 };
        // The headers, then some of the packed data.
        let positions = (head..head + 420).chain((head + 420..bytes.len()).step_by(41));
        assert!(change_bytes(&bytes, positions) > 100, "{name}");
        let folder = Folder::new();
        for length in (0..bytes.len()).step_by(61) {
            let path = folder.write("cut", &bytes[..length]);
            if let Ok(snapshot) = open_with(&path, &ArchiveLimits::default()) {
                assert_ne!(snapshot.capabilities.format.id, "install4j", "{length}");
            }
        }
    }
}
