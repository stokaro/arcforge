use std::fs;
use std::os::unix::fs::{PermissionsExt as _, symlink};

use arcforge_core::archive::{
    CreateCompression, CreateOptions, InputLimits, StreamLimits, create_archive,
    plan_new_archive_inputs,
};
use fuser::{Errno, FileType, INodeNo};
use tempfile::{Builder, TempDir};

use super::activity::Activity;
use super::volume::Volume;
use super::*;
use std::sync::mpsc;

mod cache_measure;
mod nested;
mod protected;
mod rename;
mod streams;

pub(super) fn private() -> TempDir {
    Builder::new()
        .permissions(fs::Permissions::from_mode(0o700))
        .tempdir()
        .unwrap()
}

pub(super) fn fixture(root: &Path, compression: CreateCompression) -> PathBuf {
    let source = root.join("docs");
    fs::create_dir(&source).unwrap();
    let mut payload = vec![b'x'; 200_000];
    payload[199_999] = b'y';
    fs::write(source.join("a.txt"), payload).unwrap();
    fs::write(source.join("z.txt"), b"last").unwrap();
    let archive = root.join("example.zip");
    let cancel = CancellationToken::new();
    let plan = plan_new_archive_inputs(&[source], &InputLimits::default(), &cancel).unwrap();
    create_archive(
        &plan,
        &archive,
        &CreateOptions {
            compression,
            ..Default::default()
        },
        &StreamLimits::default(),
        &cancel,
        &mut |_| {},
    )
    .unwrap();
    archive
}

#[test]
fn copies_go_to_a_private_folder_on_the_disk_unless_the_user_chose_one() {
    let disk = private();
    let user = rustix::process::geteuid().as_raw();
    let root = disk.path().join(format!("arcforge-{user}"));
    assert_eq!(copies_on_disk(Some(OsStr::new("/mine")), disk.path()), None);
    assert!(!root.exists());
    for unset in [None, Some(OsStr::new(""))] {
        assert_eq!(copies_on_disk(unset, disk.path()), Some(root.clone()));
    }
    let mode = fs::metadata(&root).unwrap().permissions().mode();
    assert_eq!(mode & 0o777, 0o700);
    // The check leaves nothing inside.
    assert_eq!(fs::read_dir(&root).unwrap().count(), 0);

    fs::remove_dir(&root).unwrap();
    symlink("/", &root).unwrap();
    assert_eq!(copies_on_disk(None, disk.path()), None);
    assert_eq!(copies_on_disk(None, &disk.path().join("missing")), None);
}

#[test]
fn the_mountpoint_is_unique_private_and_cleanup_never_recurses() {
    let tmp = private();
    let private_dir = tmp.path().join("arcforge");
    let a = MountPoint::new(tmp.path()).unwrap();
    let b = MountPoint::new(tmp.path()).unwrap();
    assert_ne!(a.path, b.path);
    assert_eq!(a.path.parent(), Some(private_dir.as_path()));
    for path in [&a.path, &b.path, &private_dir] {
        assert_eq!(
            fs::metadata(path).unwrap().permissions().mode() & 0o777,
            0o700
        );
    }
    let empty = a.path.clone();
    drop(a);
    assert!(!empty.exists());
    let unexpected = b.path.join("user file");
    fs::write(&unexpected, b"keep").unwrap();
    drop(b);
    assert_eq!(fs::read(unexpected).unwrap(), b"keep");
}

#[test]
fn mount_labels_are_private_and_only_our_own_file_is_removed() {
    let tmp = private();
    let mut point = MountPoint::new(tmp.path()).unwrap();
    let label = label_path(&point.path);
    point.label(Path::new("/private/Guide café.zip")).unwrap();
    assert!(
        label
            .file_name()
            .unwrap()
            .as_encoded_bytes()
            .starts_with(b".")
    );
    assert_eq!(fs::read_to_string(&label).unwrap(), "Guide café.zip");
    assert_eq!(fs::metadata(&label).unwrap().mode() & 0o777, 0o600);
    drop(point);
    assert!(!label.exists());

    let mut point = MountPoint::new(tmp.path()).unwrap();
    let label = label_path(&point.path);
    let writer = point.label(Path::new("one.zip")).unwrap();
    let moved = tmp.path().join("moved");
    fs::rename(&label, &moved).unwrap();
    symlink(&moved, &label).unwrap();
    assert!(point.label(Path::new("two.zip")).is_err());
    writer.update(Path::new("two.zip")).unwrap();
    drop(point);
    assert!(label.is_symlink());
    assert_eq!(fs::read_to_string(label).unwrap(), "one.zip");
}

#[test]
fn no_shared_runtime_directory_or_link_is_used_for_a_mount() {
    let tmp = private();
    let target = private();
    assert!(MountPoint::new(Path::new(".")).is_err());
    let holder = tmp.path().join("arcforge");
    symlink(target.path(), &holder).unwrap();
    assert!(MountPoint::new(tmp.path()).is_err());
    assert!(MountPoint::new(&holder).is_err());
    assert_eq!(fs::read_dir(target.path()).unwrap().count(), 0);
    fs::remove_file(&holder).unwrap();
    fs::set_permissions(tmp.path(), fs::Permissions::from_mode(0o755)).unwrap();
    assert!(MountPoint::new(tmp.path()).is_err());
    assert!(!holder.exists());
    fs::set_permissions(tmp.path(), fs::Permissions::from_mode(0o700)).unwrap();
    fs::create_dir(&holder).unwrap();
    fs::set_permissions(&holder, fs::Permissions::from_mode(0o777)).unwrap();
    assert!(MountPoint::new(tmp.path()).is_err());
    assert_eq!(fs::read_dir(holder).unwrap().count(), 0);
}

#[test]
fn the_read_only_mount_keeps_restrictions_and_does_not_allow_other_users() {
    let config = options();
    for option in [
        MountOption::RO,
        MountOption::NoSuid,
        MountOption::NoDev,
        MountOption::NoExec,
        MountOption::DefaultPermissions,
    ] {
        assert!(config.mount_options.contains(&option));
    }
    assert_eq!(config.acl, fuser::SessionACL::Owner);
}

#[test]
fn requests_and_open_handles_suspend_idle_unmount_and_interrupts_are_scoped() {
    let activity = Arc::new(Activity::default());
    let later = Instant::now() + Duration::from_secs(60);
    let expired = || activity.expire_if_idle(later, Duration::from_secs(5));
    assert!(!activity.expire_if_idle(Instant::now(), Duration::from_secs(5)));
    let first = activity.begin(12).unwrap();
    let second = activity.begin(21).unwrap();
    assert!(!expired());
    activity.interrupt(12).unwrap();
    assert!(first.cancel.is_cancelled());
    assert!(!second.cancel.is_cancelled());
    drop(first);
    activity.opened().unwrap();
    drop(second);
    assert!(!expired());
    activity.released();
    assert!(expired());
    assert!(activity.begin(13).is_err());
    let activity = Arc::new(Activity::default());
    let third = activity.begin(13).unwrap();
    activity.stop();
    assert!(third.cancel.is_cancelled());
    assert!(activity.begin(14).is_err());
}

#[test]
fn directory_cookies_start_after_the_last_entry_the_kernel_accepted() {
    let tmp = private();
    let archive = fixture(tmp.path(), CreateCompression::Stored);
    let source = Volume::open(&archive, &CancellationToken::new()).unwrap();
    let root = INodeNo(1);
    let docs = source.lookup(root, "docs".as_ref()).unwrap();
    assert_eq!(source.attr(docs).unwrap().kind, FileType::Directory);
    let mut seen = Vec::new();
    for offset in 0..=4 {
        source
            .list(docs, offset, |id, next, name| {
                assert_eq!(next, offset + 1);
                seen.push((id.ino, name.to_owned()));
                true
            })
            .unwrap();
    }
    assert_eq!(
        seen.iter().map(|(_, n)| n.as_str()).collect::<Vec<_>>(),
        [".", "..", "a.txt", "z.txt"]
    );
    assert_eq!(seen[0].0, docs);
    assert_eq!(seen[1].0, root);
    assert_eq!(source.lookup(docs, "a.txt".as_ref()), Ok(seen[2].0));
    assert_eq!(source.lookup(root, "../docs".as_ref()), Err(Errno::ENOENT));
    assert_eq!(source.lookup(seen[2].0, "a".as_ref()), Err(Errno::ENOTDIR));
    assert_eq!(source.attr(INodeNo(0)).unwrap_err(), Errno::ENOENT);
    assert_eq!(source.attr(INodeNo(u64::MAX)).unwrap_err(), Errno::ENOENT);
    source
        .list(docs, u64::MAX, |_, _, _| panic!("past the end"))
        .unwrap();
}

#[test]
fn mount_reads_have_no_gaps_across_ranges_and_never_switch_to_a_replacement() {
    for compression in [
        CreateCompression::Stored,
        CreateCompression::Deflate { level: 6 },
    ] {
        let tmp = private();
        let archive = fixture(tmp.path(), compression);
        let token = CancellationToken::new();
        let source = Volume::open(&archive, &token).unwrap();
        let dir = source.lookup(INodeNo(1), "docs".as_ref()).unwrap();
        let node = source.lookup(dir, "a.txt".as_ref()).unwrap();
        let attr = source.attr(node).unwrap();
        assert_eq!(attr.size, 200_000);
        assert_eq!(attr.perm, 0o600);
        let file = source.open_file(node, &token).unwrap();
        assert_eq!(source.cached_files(), 0);
        let all = source.read(&file, 0, 200_100, &token).unwrap();
        assert_eq!(all, fs::read(tmp.path().join("docs/a.txt")).unwrap());
        assert_eq!(
            source.cached_files(),
            usize::from(compression != CreateCompression::Stored)
        );
        assert_eq!(source.read(&file, 199_998, 16, &token).unwrap(), b"xy");
        assert!(source.read(&file, u64::MAX, 16, &token).unwrap().is_empty());
        let cancel = CancellationToken::new();
        cancel.cancel();
        assert_eq!(source.read(&file, 1, 16, &cancel), Err(Errno::EINTR));
        let old = tmp.path().join("previous.zip");
        fs::rename(&archive, &old).unwrap();
        fs::copy(&old, &archive).unwrap();
        assert_eq!(source.read(&file, 1, 16, &token), Err(Errno::ESTALE));
        assert_eq!(source.check_source(), Err(Errno::ESTALE));
        assert_eq!(source.lookup(dir, "a.txt".as_ref()), Err(Errno::ESTALE));
        assert_eq!(source.link(node), Err(Errno::ESTALE));
        assert_eq!(source.attr(node).unwrap_err(), Errno::ESTALE);
        assert_eq!(
            source.list(dir, 0, |_, _, _| panic!("stale listing")),
            Err(Errno::ESTALE)
        );
    }
}

#[test]
fn the_mount_reply_identifies_the_opened_revision_and_interpretation() {
    let dir = private();
    let path = fixture(dir.path(), CreateCompression::Stored);
    let cancel = CancellationToken::new();
    let volume = Volume::open(&path, &cancel).unwrap();
    let ready = ready_line(
        Path::new("/mount"),
        volume.omitted(),
        volume.revision(),
        volume.interpretation(),
        true,
    )
    .unwrap();
    let reply: serde_json::Value = serde_json::from_slice(&ready).unwrap();
    let snapshot = arcforge_core::archive::open_archive(
        &path,
        &arcforge_core::archive::FilenamePolicy::default(),
        &arcforge_core::archive::ArchiveLimits::user_started(),
        &cancel,
    )
    .unwrap();
    assert_eq!(
        reply["data"]["metadata_revision"],
        snapshot.metadata_revision
    );
    assert_eq!(reply["data"]["interpretation"], "zip@0");
}

#[test]
fn ready_line_preserves_the_path_and_is_a_single_document() {
    let path = Path::new("/run/user/example space/é");
    let line = ready_line(path, 3, "r1", Some("zip@0"), true).unwrap();
    assert_eq!(line.iter().filter(|byte| **byte == b'\n').count(), 1);
    let parsed: serde_json::Value = serde_json::from_slice(&line).unwrap();
    assert_eq!(parsed["kind"], "mount");
    assert_eq!(parsed["schema_version"], 2);
    assert_eq!(parsed["data"]["read_only"], true);
    assert_eq!(parsed["data"]["omitted"], 3);
    assert_eq!(parsed["data"]["path"], path.to_str().unwrap());
    assert_eq!(
        ready_line(path, 0, "r1", None, false).unwrap(),
        "/run/user/example space/é\n".as_bytes()
    );
}

// Hold the decode of one file deliberately. A canceled queued read must get
// its response meanwhile, and so must a read of another file.
#[test]
fn a_reader_can_be_interrupted_before_dispatch_or_during_a_slow_decode() {
    use super::decoder::Decoder;
    let activity = Arc::new(Activity::default());
    let decoder = Decoder::new(2).unwrap();
    assert_eq!(activity.interrupt(1), Err(Errno::EAGAIN));
    let tmp = private();
    let source = Volume::open(
        &fixture(tmp.path(), CreateCompression::Deflate { level: 6 }),
        &CancellationToken::new(),
    )
    .unwrap();
    let (begin, started) = mpsc::channel();
    let (finish, release) = mpsc::channel();
    let mut release = Some(release);
    let (sent, received) = mpsc::channel();
    let timeout = Duration::from_secs(5);
    for id in 1..=4 {
        let start = begin.clone();
        let reply = sent.clone();
        let wait = release.take();
        decoder.submit(activity.begin(id).unwrap(), Some((0, 7)), move |outcome| {
            if let Some(wait) = wait {
                start.send(()).unwrap();
                wait.recv_timeout(timeout).unwrap();
            }
            reply.send((id, outcome)).unwrap();
        });
    }
    started.recv_timeout(timeout).unwrap();
    let dir = source.lookup(INodeNo(1), "docs".as_ref()).unwrap();
    assert_eq!(source.attr(dir).unwrap().kind, FileType::Directory);
    activity.interrupt(3).unwrap();
    decoder.interrupt(3);
    assert_eq!(
        received.recv_timeout(timeout).unwrap(),
        (3, Err(Errno::EINTR))
    );
    for (id, lane) in [(5, None), (6, Some((0, 8))), (7, Some((1, 7)))] {
        let reply = sent.clone();
        decoder.submit(activity.begin(id).unwrap(), lane, move |outcome| {
            reply.send((id, outcome)).unwrap();
        });
        assert_eq!(received.recv_timeout(timeout).unwrap(), (id, Ok(())));
    }
    finish.send(()).unwrap();
    for id in [1, 2, 4] {
        assert_eq!(received.recv_timeout(timeout).unwrap(), (id, Ok(())));
    }
}

#[test]
fn a_busy_unmount_does_not_replace_the_reason_for_an_interrupted_mount() {
    for original in [ArchiveError::Cancelled, ArchiveError::SourceChanged] {
        let mut warnings = Vec::new();
        let result = finish(
            Err(original.clone()),
            Err(io::Error::from(io::ErrorKind::ResourceBusy)),
            &mut warnings,
        );
        assert_eq!(result, Err(original));
        assert_eq!(warnings.len(), 1);
    }
    let mut warnings = Vec::new();
    assert!(matches!(
        finish(
            Ok(()),
            Err(io::Error::from(io::ErrorKind::ResourceBusy)),
            &mut warnings
        ),
        Err(ArchiveError::Io(_))
    ));
    assert!(warnings.is_empty());
}

fn neighbors(root: &Path, format: arcforge_core::archive::CreateFormat, sizes: &[usize]) -> Volume {
    let source = root.join("Pictures");
    fs::create_dir(&source).unwrap();
    for (i, &size) in sizes.iter().enumerate() {
        fs::write(source.join(format!("{i:02}.png")), vec![i as u8; size]).unwrap();
    }
    let note = root.join("Readme.txt");
    fs::write(&note, b"outside Pictures").unwrap();
    let cancel = CancellationToken::new();
    let plan = plan_new_archive_inputs(&[source, note], &InputLimits::default(), &cancel).unwrap();
    let destination = root.join("items");
    create_archive(
        &plan,
        &destination,
        &CreateOptions {
            format,
            ..Default::default()
        },
        &StreamLimits::default(),
        &cancel,
        &mut |_| {},
    )
    .unwrap();
    Volume::open(&destination, &cancel).unwrap()
}

fn seven(solid: bool) -> arcforge_core::archive::CreateFormat {
    use arcforge_core::archive::sevenz::SevenZipWriteOptions;
    arcforge_core::archive::CreateFormat::SevenZip(SevenZipWriteOptions {
        level: 1,
        solid,
        ..SevenZipWriteOptions::default()
    })
}

#[test]
fn a_thumbnail_read_shares_one_pass_only_with_small_siblings_in_the_same_stream() {
    use arcforge_core::archive::{CreateFormat, tar::TarWriteOptions};
    let tar = TarWriteOptions::default();
    for (format, expected) in [
        (seven(true), 8),
        (CreateFormat::Tar(tar), 8),
        (seven(false), 1),
        (CreateFormat::Zip, 1),
        (
            CreateFormat::Tar(TarWriteOptions {
                compression: None,
                ..tar
            }),
            0,
        ),
    ] {
        let tmp = private();
        let token = CancellationToken::new();
        let volume = neighbors(tmp.path(), format, &[2048; 8]);
        let dir = volume.lookup(INodeNo(1), "Pictures".as_ref()).unwrap();
        for (i, n) in [5, 6, 3, 0, 7, 2, 1, 4].into_iter().enumerate() {
            let inode = volume.lookup(dir, format!("{n:02}.png").as_ref()).unwrap();
            let file = volume.open_file(inode, &token).unwrap();
            if i == 0 {
                assert_eq!(volume.cached_files(), 0, "opening is not a read");
            }
            assert_eq!(volume.read(&file, 1536, 500, &token).unwrap(), [n; 500]);
            assert_eq!(
                volume.cached_files(),
                if expected == 1 { i + 1 } else { expected },
                "{format:?}"
            );
        }
    }
}

#[test]
fn a_thumbnail_batch_caps_files_and_bytes_and_stops_before_a_large_neighbor() {
    for (sizes, count) in [
        (vec![256; 22], 16),
        (vec![512 * 1024; 11], 8),
        (vec![12, 24, 512 * 1024 + 1, 8], 2),
        (vec![512 * 1024 + 1, 8], 1),
    ] {
        let tmp = private();
        let volume = neighbors(tmp.path(), seven(true), &sizes);
        let token = CancellationToken::new();
        let dir = volume.lookup(INodeNo(1), "Pictures".as_ref()).unwrap();
        let inode = volume.lookup(dir, "00.png".as_ref()).unwrap();
        let file = volume.open_file(inode, &token).unwrap();
        assert_eq!(volume.read(&file, 0, 7, &token).unwrap(), [0; 7]);
        assert_eq!(volume.cached_files(), count, "{sizes:?}");
    }
}

#[test]
fn a_late_read_can_keep_a_nonadjacent_member_of_the_same_stream() {
    use arcforge_core::archive::{CreateFormat, tar::TarWriteOptions};
    const MIB: usize = 1 << 20;
    for (format, expected) in [
        (seven(true), 2),
        (CreateFormat::Tar(TarWriteOptions::default()), 2),
        (seven(false), 1),
        (CreateFormat::Zip, 1),
    ] {
        let tmp = private();
        let volume = neighbors(tmp.path(), format, &[MIB, 5 * MIB, MIB]);
        let token = CancellationToken::new();
        let dir = volume.lookup(INodeNo(1), "Pictures".as_ref()).unwrap();
        let open = |name: &str| {
            let inode = volume.lookup(dir, name.as_ref()).unwrap();
            volume.open_file(inode, &token).unwrap()
        };
        let first = open("00.png");
        let later = open("02.png");
        assert_eq!(volume.cached_files(), 0);
        assert_eq!(volume.read(&later, 3584, 1024, &token).unwrap(), [2; 1024]);
        assert_eq!(volume.cached_files(), expected, "{format:?}");
        // Read a different range on a second handle. Only the two requested
        // files may stay in the cache. The gap is larger than the batch.
        let other = open("00.png");
        std::thread::scope(|scope| {
            let read = scope.spawn(|| volume.read(&first, 0, 4096, &token));
            assert_eq!(
                volume.read(&other, MIB as u64 - 17, 100, &token).unwrap(),
                [0; 17]
            );
            assert_eq!(read.join().unwrap().unwrap(), [0; 4096]);
        });
        assert_eq!(volume.cached_files(), 2);
    }
}

#[test]
fn the_prefix_walk_counts_skipped_files_against_the_lookup_limit() {
    // Exactly seven bytes left in the 4 MiB batch. The first file fits,
    // but every intervening sibling is too large for the remaining space.
    for (distance, expected) in [(64, 2), (65, 1)] {
        let tmp = private();
        let mut sizes = vec![8; distance];
        sizes[0] = 7;
        sizes.push(4 * 1024 * 1024 - 7);
        let volume = neighbors(tmp.path(), seven(true), &sizes);
        let token = CancellationToken::new();
        let dir = volume.lookup(INodeNo(1), "Pictures".as_ref()).unwrap();
        let node = volume
            .lookup(dir, format!("{distance}.png").as_ref())
            .unwrap();
        let file = volume.open_file(node, &token).unwrap();
        assert_eq!(
            volume.read(&file, 0, 7, &token).unwrap(),
            [distance as u8; 7]
        );
        assert_eq!(volume.cached_files(), expected, "distance {distance}");
    }
}
