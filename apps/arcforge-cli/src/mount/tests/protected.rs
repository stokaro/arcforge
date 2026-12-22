//! Consent and the lifetime of a mounted archive never follow a password
//! remembered by a different document.
use super::*;
use arcforge_core::archive::{
    ArchivePassword, CreateFormat, NewArchiveEncryption, create_archive_encrypted,
};

fn secret() -> ArchivePassword {
    ArchivePassword::new("temporary folder fixture".into()).unwrap()
}

fn locked(root: &Path, format: CreateFormat, encrypt_names: bool) -> PathBuf {
    let source = root.join("Private.txt");
    fs::write(&source, b"private first line\nmore private text\n").unwrap();
    locked_input(root, &source, format, encrypt_names)
}

fn locked_input(root: &Path, source: &Path, format: CreateFormat, encrypt_names: bool) -> PathBuf {
    let archive = root.join(if format == CreateFormat::Zip {
        "view.zip"
    } else {
        "view.7z"
    });
    let cancel = CancellationToken::new();
    let plan =
        plan_new_archive_inputs(&[source.to_owned()], &InputLimits::default(), &cancel).unwrap();
    create_archive_encrypted(
        &plan,
        &archive,
        &CreateOptions {
            format,
            ..CreateOptions::default()
        },
        Some(&NewArchiveEncryption {
            password: secret(),
            encrypt_names,
        }),
        &StreamLimits::default(),
        &cancel,
        &mut |_| {},
    )
    .unwrap();
    archive
}

#[test]
fn encrypted_bytes_require_consent_for_each_folder() {
    for (format, hidden) in [
        (CreateFormat::Zip, false),
        (seven(false), false),
        (seven(true), true),
    ] {
        let tmp = private();
        let archive = locked(tmp.path(), format, hidden);
        let token = CancellationToken::new();
        let original = fs::read(&archive).unwrap();
        let denied = || {
            let public = Volume::open(&archive, &token);
            if hidden {
                assert!(matches!(public, Err(ArchiveError::PasswordRequired { .. })));
            } else {
                let public = public.unwrap();
                let node = public.lookup(INodeNo(1), "Private.txt".as_ref()).unwrap();
                assert!(matches!(public.open_file(node, &token), Err(Errno::EACCES)));
                assert_eq!(public.cached_files(), 0);
            }
        };
        denied();
        let wrong = ArchivePassword::new("not it".into()).unwrap();
        assert!(matches!(
            Volume::open_protected(&archive, &token, &wrong),
            Err(ArchiveError::WrongPassword { .. })
        ));
        let unlocked = Volume::open_protected(&archive, &token, &secret()).unwrap();
        let node = unlocked.lookup(INodeNo(1), "Private.txt".as_ref()).unwrap();
        let file = unlocked.open_file(node, &token).unwrap();
        let stop = CancellationToken::new();
        stop.cancel();
        assert_eq!(unlocked.read(&file, 0, 9, &stop), Err(Errno::EINTR));
        assert_eq!(unlocked.read(&file, 19, 4, &token).unwrap(), b"more");
        assert_eq!(unlocked.read(&file, 0, 7, &token).unwrap(), b"private");
        assert_eq!(
            unlocked.cached_files(),
            0,
            "protected data entered the disk cache"
        );
        drop(unlocked);
        denied();
        assert_eq!(fs::read(&archive).unwrap(), original);
    }
}

#[test]
fn an_unlocked_view_does_not_move_its_consent_or_read_stale_bytes() {
    let tmp = private();
    let archive = locked(tmp.path(), CreateFormat::Zip, false);
    let cancel = CancellationToken::new();
    let folder = Volume::open_protected(&archive, &cancel, &secret()).unwrap();
    let node = folder.lookup(INodeNo(1), "Private.txt".as_ref()).unwrap();
    let file = folder.open_file(node, &cancel).unwrap();
    assert_eq!(folder.read(&file, 0, 7, &cancel).unwrap(), b"private");
    fs::rename(&archive, tmp.path().join("moved.zip")).unwrap();
    assert_eq!(folder.read(&file, 0, 7, &cancel), Err(Errno::ESTALE));
    assert_eq!(folder.check_source(), Err(Errno::ESTALE));
}

#[test]
fn the_desktop_choice_only_applies_to_the_saved_listing_and_format() {
    let tmp = private();
    let source = locked(tmp.path(), CreateFormat::Zip, false);
    let cancel = CancellationToken::new();
    let volume = Volume::open_protected(&source, &cancel, &secret()).unwrap();
    let view = serde_json::to_vec(&(volume.revision(), volume.interpretation())).unwrap();
    check_requested_view(&volume, view.as_slice()).unwrap();
    let wrong = serde_json::to_vec(&(volume.revision(), Some("zip@9"))).unwrap();
    for invalid in [
        wrong.as_slice(),
        br#"["other","zip@0"]"#,
        b"",
        br#"["",null]"#,
        &[b' '; 2049],
    ] {
        assert!(matches!(
            check_requested_view(&volume, invalid),
            Err(ArchiveError::SourceChanged)
        ));
    }
}

#[test]
fn consent_for_a_protected_folder_does_not_open_the_archives_inside_it() {
    let cancel = CancellationToken::new();
    for (format, hidden) in [
        (CreateFormat::Zip, false),
        (seven(false), false),
        (seven(true), true),
    ] {
        let tmp = private();
        let inner = fixture(tmp.path(), CreateCompression::Stored);
        let outer = locked_input(tmp.path(), &inner, format, hidden);
        let folder = Volume::open_protected(&outer, &cancel, &secret()).unwrap();
        let name = inner.file_name().unwrap();
        let node = folder.lookup(INodeNo(1), name).unwrap();
        let file = folder.open_file(node, &cancel).unwrap();
        let original = fs::read(&inner).unwrap();
        assert_eq!(folder.read(&file, 0, 64, &cancel).unwrap(), original[..64]);
        let mut address = name.to_owned();
        address.push("!");
        assert_eq!(folder.lookup(INodeNo(1), &address), Err(Errno::EACCES));
        assert_eq!(folder.read(&file, 0, 64, &cancel).unwrap(), original[..64]);
    }
}
