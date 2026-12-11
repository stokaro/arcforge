use super::*;
use std::os::unix::fs::{
    DirBuilderExt as _, MetadataExt as _, OpenOptionsExt as _, PermissionsExt as _, symlink,
};

fn host_temporary(fixture: &Fixture) -> (PathBuf, PathBuf) {
    host_temporary_named(fixture, "private MC profile")
}

fn host_temporary_named(fixture: &Fixture, profile: &str) -> (PathBuf, PathBuf) {
    let root = fixture.0.join(profile);
    fs::DirBuilder::new().mode(0o700).create(&root).unwrap();
    let path = root.join("extfsX43Q7Bmember.txt");
    fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(&path)
        .unwrap();
    (root, path)
}

fn host_export(
    snapshot: &ArchiveSnapshot,
    target: McTemporaryOutput,
) -> Result<StreamedEntry, ArchiveError> {
    let mut warnings = Vec::new();
    let result = export_entry_to_mc_temporary(
        snapshot,
        0,
        &inventory_view_revision(snapshot),
        target,
        &StreamLimits::default(),
        &CancellationToken::new(),
        &mut warnings,
    );
    assert!(warnings.is_empty(), "{warnings:?}");
    result
}

#[test]
fn mc_copyout_publishes_only_to_the_open_placeholder() {
    let fixture = Fixture::new(&[Entry::file("nested/member.txt", b"verified")]);
    let (root, path) = host_temporary(&fixture);
    let inode = fs::metadata(&path).unwrap().ino();
    let target = McTemporaryOutput::open(&root, &path).unwrap();
    let copied = host_export(&fixture.snapshot(), target).unwrap();
    assert_eq!(copied.bytes_written, 8);
    assert!(copied.crc32_verified);
    assert_eq!(fs::read(&path).unwrap(), b"verified");
    assert_eq!(fs::metadata(&path).unwrap().ino(), inode);
    assert_eq!(fs::read_dir(root).unwrap().count(), 1);
}

#[test]
fn mc_copyout_needs_room_for_both_of_its_copies() {
    use crate::archive::FREE_SPACE_RESERVE;
    use crate::archive::free_space::test_space;

    // The stage and MC's file are both in MC's folder: room for one copy of
    // the 8 bytes is not enough, and nothing is written.
    let fixture = Fixture::new(&[Entry::file("nested/member.txt", b"verified")]);
    let (root, path) = host_temporary(&fixture);
    let _space = test_space::set(FREE_SPACE_RESERVE + 15);
    let target = McTemporaryOutput::open(&root, &path).unwrap();
    assert_eq!(
        host_export(&fixture.snapshot(), target).unwrap_err(),
        ArchiveError::InsufficientSpace {
            available: FREE_SPACE_RESERVE + 15,
            needed: Some(16),
            reserve: FREE_SPACE_RESERVE,
        }
    );
    assert!(fs::read(&path).unwrap().is_empty());
    assert_eq!(fs::read_dir(&root).unwrap().count(), 1);

    test_space::replace(FREE_SPACE_RESERVE + 16);
    let target = McTemporaryOutput::open(&root, &path).unwrap();
    assert_eq!(
        host_export(&fixture.snapshot(), target)
            .unwrap()
            .bytes_written,
        8
    );
    assert_eq!(fs::read(&path).unwrap(), b"verified");
}

#[test]
fn mc_copyout_waits_briefly_for_a_lock_that_another_copy_holds() {
    use rustix::fs::{FlockOperation, flock};

    let fixture = Fixture::new(&[Entry::file("member.txt", b"verified")]);
    let (root, path) = host_temporary(&fixture);
    // A child that is being started holds the lock until it runs its program.
    let held = fs::File::open(&path).unwrap();
    flock(&held, FlockOperation::NonBlockingLockExclusive).unwrap();
    let release = std::thread::spawn(move || {
        std::thread::sleep(std::time::Duration::from_millis(100));
        drop(held);
    });
    let target = McTemporaryOutput::open(&root, &path).unwrap();
    release.join().unwrap();
    assert_eq!(
        host_export(&fixture.snapshot(), target)
            .unwrap()
            .bytes_written,
        8
    );

    // A writer that keeps it is another export, and this one does not start.
    let (root, path) = host_temporary_named(&fixture, "kept");
    let held = fs::File::open(&path).unwrap();
    flock(&held, FlockOperation::NonBlockingLockExclusive).unwrap();
    let started = std::time::Instant::now();
    assert!(matches!(
        McTemporaryOutput::open(&root, &path),
        Err(ArchiveError::Io(_))
    ));
    assert!(started.elapsed() >= std::time::Duration::from_secs(1));
    assert!(fs::read(&path).unwrap().is_empty());
}

#[test]
fn mc_copyout_refuses_a_replacement_after_the_lease_is_open() {
    let fixture = Fixture::new(&[Entry::file("member.txt", b"verified")]);
    let (root, path) = host_temporary(&fixture);
    let target = McTemporaryOutput::open(&root, &path).unwrap();
    let moved = root.join("previous-placeholder");
    fs::rename(&path, &moved).unwrap();
    fs::write(&path, b"unrelated").unwrap();

    assert!(matches!(
        host_export(&fixture.snapshot(), target),
        Err(ArchiveError::DestinationChanged)
    ));
    assert_eq!(fs::read(&path).unwrap(), b"unrelated");
    assert!(fs::read(&moved).unwrap().is_empty());
    assert_eq!(fs::read_dir(root).unwrap().count(), 2);
}

#[test]
fn mc_copyout_rejects_existing_link_aliases_and_preserves_their_targets() {
    let fixture = Fixture::new(&[Entry::file("member.txt", b"verified")]);
    let (root, path) = host_temporary(&fixture);
    let external = fixture.0.join("other-owned-file");
    fs::rename(&path, &external).unwrap();
    symlink(&external, &path).unwrap();
    assert!(McTemporaryOutput::open(&root, &path).is_err());
    assert_eq!(fs::read_link(&path).unwrap(), external);
    fs::remove_file(&path).unwrap();
    fs::hard_link(&external, &path).unwrap();
    assert!(McTemporaryOutput::open(&root, &path).is_err());
    assert!(fs::read(&external).unwrap().is_empty());
    assert_eq!(fs::metadata(&external).unwrap().nlink(), 2);
}

#[test]
fn mc_copyout_requires_the_host_root_and_an_empty_private_placeholder() {
    let fixture = Fixture::new(&[Entry::file("member.txt", b"verified")]);
    let (root, path) = host_temporary(&fixture);
    assert!(McTemporaryOutput::open(&fixture.0, &path).is_err());
    let unrelated = root.join("unrelated.txt");
    fs::rename(&path, &unrelated).unwrap();
    assert!(McTemporaryOutput::open(&root, &unrelated).is_err());
    fs::rename(&unrelated, &path).unwrap();
    fs::set_permissions(&path, fs::Permissions::from_mode(0o644)).unwrap();
    assert!(McTemporaryOutput::open(&root, &path).is_err());
    fs::set_permissions(&path, fs::Permissions::from_mode(0o600)).unwrap();
    fs::set_permissions(&root, fs::Permissions::from_mode(0o750)).unwrap();
    assert!(McTemporaryOutput::open(&root, &path).is_err());
    fs::set_permissions(&root, fs::Permissions::from_mode(0o700)).unwrap();
    fs::write(&path, b"unrelated").unwrap();
    assert!(McTemporaryOutput::open(&root, &path).is_err());
    assert_eq!(fs::read(&path).unwrap(), b"unrelated");
}

#[test]
fn mc_copyout_leaves_the_placeholder_empty_after_crc_failure() {
    let mut entry = Entry::file("member.txt", b"unverified");
    entry.bad_crc = true;
    let fixture = Fixture::new(&[entry]);
    let (root, path) = host_temporary(&fixture);
    let target = McTemporaryOutput::open(&root, &path).unwrap();
    assert!(matches!(
        host_export(&fixture.snapshot(), target),
        Err(ArchiveError::InvalidArchive(_))
    ));
    assert!(fs::read(path).unwrap().is_empty());
    assert_eq!(fs::read_dir(root).unwrap().count(), 1);
}

#[test]
fn mc_copyout_never_resets_a_file_that_replaces_the_path_during_publication() {
    let fixture = Fixture::new(&[Entry::file("member.txt", b"verified")]);
    let (root, path) = host_temporary(&fixture);
    let target = McTemporaryOutput::open(&root, &path).unwrap();
    let moved = root.join("previous-placeholder");
    let mut warnings = Vec::new();
    let result = target.copy_verified(
        &b"verified"[..],
        8,
        None,
        || Ok(()),
        || {
            assert_eq!(fs::read(&path).unwrap(), b"verified");
            fs::rename(&path, &moved).unwrap();
            fs::write(&path, b"unrelated").unwrap();
            Ok(())
        },
        &mut warnings,
    );
    assert!(matches!(result, Err(ArchiveError::DestinationChanged)));
    assert!(warnings.is_empty());
    assert_eq!(fs::read(&path).unwrap(), b"unrelated");
    assert!(fs::read(&moved).unwrap().is_empty());
}

#[test]
fn mc_copyout_resets_its_bytes_when_the_source_revalidation_fails() {
    let fixture = Fixture::new(&[Entry::file("member.txt", b"verified")]);
    let (root, path) = host_temporary(&fixture);
    let target = McTemporaryOutput::open(&root, &path).unwrap();
    let mut warnings = Vec::new();
    let result = target.copy_verified(
        &b"verified"[..],
        8,
        None,
        || Ok(()),
        || Err(ArchiveError::SourceChanged),
        &mut warnings,
    );
    assert!(matches!(result, Err(ArchiveError::SourceChanged)));
    assert!(warnings.is_empty());
    assert!(fs::read(&path).unwrap().is_empty());
}

#[test]
fn mc_copyout_preserves_a_detected_write_to_the_original_inode() {
    let fixture = Fixture::new(&[Entry::file("member.txt", b"verified")]);
    let (root, path) = host_temporary(&fixture);
    let target = McTemporaryOutput::open(&root, &path).unwrap();
    let competing_bytes = b"an independent writer updated the placeholder";
    let mut warnings = Vec::new();
    let result = target.copy_verified(
        &b"verified"[..],
        8,
        None,
        || Ok(()),
        || {
            fs::write(&path, competing_bytes).unwrap();
            Ok(())
        },
        &mut warnings,
    );
    assert!(matches!(result, Err(ArchiveError::DestinationChanged)));
    assert_eq!(warnings.len(), 1);
    assert_eq!(fs::read(path).unwrap(), competing_bytes);
}

#[test]
fn mc_copyout_rolls_back_after_cancellation_with_bytes_written() {
    let fixture = Fixture::new(&[Entry::file("member.txt", b"verified")]);
    let (root, path) = host_temporary(&fixture);
    let target = McTemporaryOutput::open(&root, &path).unwrap();
    let cancel = CancellationToken::new();
    let mut warnings = Vec::new();
    let result = target.copy_verified(
        &b"verified"[..],
        8,
        None,
        || cancel.check(),
        || {
            assert_eq!(fs::read(&path).unwrap(), b"verified");
            cancel.cancel();
            Ok(())
        },
        &mut warnings,
    );
    assert!(matches!(result, Err(ArchiveError::Cancelled)));
    assert!(warnings.is_empty());
    assert!(fs::read(path).unwrap().is_empty());
}

#[cfg(target_os = "macos")]
#[test]
fn mc_copyout_preserves_a_conflicting_placeholder_quarantine_mark() {
    let fixture = Fixture::new(&[Entry::file("member.txt", b"verified")]);
    assert!(marks::set(&fixture.archive()));
    let (root, path) = host_temporary(&fixture);
    let prior = b"0081;00000000;Other verifier;";
    rustix::fs::setxattr(
        &path,
        "com.apple.quarantine",
        prior,
        rustix::fs::XattrFlags::CREATE,
    )
    .unwrap();
    let target = McTemporaryOutput::open(&root, &path).unwrap();
    assert!(matches!(
        host_export(&fixture.snapshot(), target),
        Err(ArchiveError::Io(_))
    ));
    assert!(fs::read(&path).unwrap().is_empty());
    assert_eq!(marks::get(&path).as_deref(), Some(prior.as_slice()));

    rustix::fs::removexattr(&path, "com.apple.quarantine").unwrap();
    let target = McTemporaryOutput::open(&root, &path).unwrap();
    host_export(&fixture.snapshot(), target).unwrap();
    assert_eq!(fs::read(&path).unwrap(), b"verified");
    assert_eq!(marks::get(&path).as_deref(), Some(marks::VALUE));
}
