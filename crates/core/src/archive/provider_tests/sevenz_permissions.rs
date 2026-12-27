//! The attributes and permissions of a 7z: every entry that ArcForge writes
//! has them (#1149), and an extraction restores them (#1151).

use sevenz_rust2::{Archive, ArchiveEntry as Record, ArchiveWriter, Password};

use super::add_files::{no_edits, write_file};
use super::no_hard_links::plan;
use super::sevenz_codecs::password;
use super::*;
use crate::archive::sevenz::SevenZipWriteOptions;
use crate::archive::{
    CreateFormat, NewArchiveEncryption, VolumeKind, VolumeOptions, create_archive_encrypted,
};

const DIRECTORY: u32 = 0x8010;
const FILE: u32 = 0x8020;
const READ_ONLY: u32 = 1;

fn mode_of(attributes: u32) -> u32 {
    attributes >> 16
}

/// The names and attributes in the archive at `path`, as another parser
/// reads them.
fn attributes(path: &Path, secret: Option<&str>) -> Vec<(String, Option<u32>)> {
    let secret = secret.map_or_else(Password::empty, Password::from);
    let archive = Archive::read(&mut File::open(path).unwrap(), &secret).unwrap();
    let mut found: Vec<_> = archive
        .files
        .iter()
        .map(|record| {
            let attributes = record.has_windows_attributes;
            let attributes = attributes.then_some(record.windows_attributes);
            (record.name.clone(), attributes)
        })
        .collect();
    found.sort();
    found
}

/// A folder with a script, a file that is read-only, an empty file and a
/// folder.
fn tree(root: &Path) -> PathBuf {
    let tree = root.join("tree");
    write_file(&tree.join("bin/run.sh"), b"#!/bin/sh\necho hi\n", None);
    write_file(&tree.join("locked.txt"), b"read only\n", None);
    write_file(&tree.join("blank"), b"", None);
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        for (name, mode) in [
            ("bin/run.sh", 0o4755),
            ("locked.txt", 0o444),
            ("blank", 0o664),
            ("bin", 0o2750),
            ("", 0o755),
        ] {
            fs::set_permissions(tree.join(name), fs::Permissions::from_mode(mode)).unwrap();
        }
    }
    #[cfg(not(unix))]
    {
        let locked = tree.join("locked.txt");
        let mut permissions = fs::metadata(&locked).unwrap().permissions();
        permissions.set_readonly(true);
        fs::set_permissions(locked, permissions).unwrap();
    }
    tree
}

/// The attributes that an archive of [`tree`] has. The set-user-ID and
/// set-group-ID bits are not stored, as in a ZIP.
fn expected() -> Vec<(String, Option<u32>)> {
    let (folder, script, blank) = if cfg!(unix) {
        (0o750, 0o755, 0o664)
    } else {
        (0o755, 0o644, 0o644)
    };
    [
        ("tree", DIRECTORY, 0o040_755),
        ("tree/bin", DIRECTORY, 0o040_000 | folder),
        ("tree/bin/run.sh", FILE, 0o100_000 | script),
        ("tree/blank", FILE, 0o100_000 | blank),
        ("tree/locked.txt", FILE | READ_ONLY, 0o100_444),
    ]
    .map(|(name, attributes, mode)| (name.to_owned(), Some(mode << 16 | attributes)))
    .to_vec()
}

fn unlock(tree: &Path) {
    // Windows does not delete a read-only file.
    #[cfg(windows)]
    {
        let locked = tree.join("locked.txt");
        let mut permissions = fs::metadata(&locked).unwrap().permissions();
        #[allow(clippy::permissions_set_readonly_false)] // Only the attribute of Windows.
        permissions.set_readonly(false);
        fs::set_permissions(locked, permissions).unwrap();
    }
    #[cfg(not(windows))]
    let _ = tree;
}

#[test]
fn every_entry_of_a_new_7z_has_its_attributes() {
    let place = TempArchive::new(b"");
    let tree = tree(&place.directory);
    let inputs = plan(std::slice::from_ref(&tree));
    let solid = SevenZipWriteOptions {
        solid: true,
        ..SevenZipWriteOptions::level(1)
    };
    let part = VolumeOptions {
        size: crate::archive::MIN_VOLUME_SIZE,
        kind: VolumeKind::Numbered,
    };
    let cases = [
        ("plain.7z", SevenZipWriteOptions::level(1), None, None),
        ("solid.7z", solid, None, None),
        ("secret.7z", solid, None, Some("a secret")),
        ("parts.7z", solid, Some(part), None),
    ];
    for (name, format, volumes, secret) in cases {
        let options = CreateOptions {
            format: CreateFormat::SevenZip(format),
            volumes,
            ..CreateOptions::default()
        };
        let encryption = secret.map(|text| NewArchiveEncryption {
            password: password(text),
            encrypt_names: true,
        });
        let created = create_archive_encrypted(
            &inputs,
            &place.directory.join(name),
            &options,
            encryption.as_ref(),
            &StreamLimits::user_started(),
            &CancellationToken::new(),
            &mut |_| {},
        )
        .unwrap();
        // One part is the whole archive.
        let written = created.report.volumes.first().map_or_else(
            || PathBuf::from(&created.report.destination),
            PathBuf::clone,
        );
        assert_eq!(attributes(&written, secret), expected(), "{name}");
    }
    unlock(&tree);
}

/// The name of an entry, its data unless it is a folder, and its attributes.
type Written<'a> = (&'a str, Option<&'a [u8]>, Option<u32>);

/// An archive as 7-Zip writes one on Windows, or on Unix with modes.
fn written_by_others(path: &Path, entries: &[Written<'_>]) {
    let mut writer = ArchiveWriter::new(File::create(path).unwrap()).unwrap();
    for (name, data, attributes) in entries {
        let mut record = if data.is_some() {
            Record::new_file(name)
        } else {
            Record::new_directory(name)
        };
        record.has_windows_attributes = attributes.is_some();
        record.windows_attributes = attributes.unwrap_or(0);
        writer.push_archive_entry(record, *data).unwrap();
    }
    writer.finish().unwrap();
}

#[test]
fn a_save_of_a_7z_gives_attributes_to_what_it_adds_and_keeps_the_others() {
    let place = TempArchive::new(b"");
    let tree = tree(&place.directory);
    let source = place.directory.join("source.7z");
    let script = 0o100_755 << 16 | FILE;
    written_by_others(
        &source,
        &[
            ("kept.sh", Some(b"#!/bin/sh\n"), Some(script)),
            ("hidden.txt", Some(b"hidden"), Some(0x22)),
            ("bare", Some(b"none"), None),
            ("tree/blank", Some(b"not blank yet"), Some(script)),
        ],
    );
    let snapshot = open_archive(
        &source,
        &FilenamePolicy::default(),
        &ArchiveLimits::default(),
        &CancellationToken::new(),
    )
    .unwrap();
    let (mut removed, mut files) = (BTreeSet::new(), StagedFiles::default());
    let mut new_folders = NewFolders::from([Arc::from("made/")]);
    let nothing = (BTreeSet::new(), StagedFiles::default());
    let edits = no_edits(&nothing.0, &nothing.1);
    let plan = plan_inputs(
        &snapshot,
        edits,
        &InputRequest {
            sources: std::slice::from_ref(&tree),
            destination: "",
            mode: UpdateMode::AddReplace,
            filter: None,
        },
        &InputLimits::default(),
        &CancellationToken::new(),
    )
    .unwrap();
    plan.stage(&mut removed, &mut files, &mut new_folders);
    assert_eq!(files.replaced.len(), 1);
    let output = place.directory.join("saved.7z");
    save_archive_copy(
        &snapshot,
        ArchiveEdits {
            new_folders: &new_folders,
            files: &files,
            ..edits
        },
        &output,
        &StreamLimits::user_started(),
        &CancellationToken::new(),
    )
    .unwrap();
    // The archive has files in the folder, and no entry for the folder itself.
    let mut want = expected();
    want.retain(|(name, _)| name != "tree");
    want.extend([
        ("kept.sh".to_owned(), Some(script)),
        ("hidden.txt".to_owned(), Some(0x22)),
        ("bare".to_owned(), None),
        ("made".to_owned(), Some(0o040_755 << 16 | DIRECTORY)),
    ]);
    want.sort();
    assert_eq!(attributes(&output, None), want);
    unlock(&tree);
}

#[test]
fn a_conversion_to_7z_keeps_the_permissions() {
    let place = TempArchive::new(b"");
    let source = place.directory.join("source.7z");
    let script = 0o104_755 << 16 | FILE;
    written_by_others(
        &source,
        &[
            ("bin", None, Some(0o040_700 << 16 | DIRECTORY)),
            ("bin/run.sh", Some(b"#!/bin/sh\n"), Some(script)),
            ("plain.txt", Some(b"no mode"), Some(0x20)),
        ],
    );
    let snapshot = open_archive(
        &source,
        &FilenamePolicy::default(),
        &ArchiveLimits::default(),
        &CancellationToken::new(),
    )
    .unwrap();
    let output = place.directory.join("converted.7z");
    convert_archive(
        &snapshot,
        &output,
        ConversionOptions {
            format: ConversionFormat::SevenZip,
            consent: ConversionConsent::default(),
        },
        &ExtractionLimits::default(),
        &CancellationToken::new(),
        &mut |_| {},
    )
    .unwrap();
    let modes: Vec<(String, u32)> = (attributes(&output, None).into_iter())
        .map(|(name, attributes)| (name, mode_of(attributes.unwrap())))
        .collect();
    assert_eq!(
        modes,
        [
            ("bin".to_owned(), 0o040_700),
            ("bin/run.sh".to_owned(), 0o100_755),
            ("plain.txt".to_owned(), 0o100_644),
        ]
    );
}

/// The same rules as for a ZIP: the permissions of the archive without the
/// privileged bits, and less the umask if they are not to be exact.
#[cfg(unix)]
#[test]
fn an_extraction_restores_the_permissions_of_a_7z() {
    use std::os::unix::fs::PermissionsExt;
    let place = TempArchive::new(b"");
    let source = place.directory.join("source.7z");
    let unix = |mode: u32, attributes: u32| Some(mode << 16 | attributes);
    written_by_others(
        &source,
        &[
            ("bin", None, unix(0o040_555, DIRECTORY)),
            ("bin/run.sh", Some(b"#!/bin/sh\n"), unix(0o104_775, FILE)),
            ("bin/link", Some(b"run.sh"), unix(0o120_777, FILE)),
            ("locked", Some(b"x"), unix(0o100_400, FILE | READ_ONLY)),
            // From Windows, without a mode.
            ("windows.txt", Some(b"x"), Some(0x20)),
            ("read-only.txt", Some(b"x"), Some(0x21)),
            ("folder", None, Some(0x11)),
            ("bare", Some(b"x"), None),
        ],
    );
    let snapshot = open_archive(
        &source,
        &FilenamePolicy::default(),
        &ArchiveLimits::default(),
        &CancellationToken::new(),
    )
    .unwrap();
    let extract = |name: &str, preserve_metadata| {
        let output = place.directory.join(name);
        let report = extract_archive_with(
            &snapshot,
            &ExtractionSelection::All,
            &output,
            &ExtractionOptions {
                preserve_metadata,
                ..ExtractionOptions::default()
            },
            &ExtractionLimits::default(),
            &CancellationToken::new(),
            &mut |_| {},
        )
        .unwrap();
        assert_eq!(report.status, ExtractionStatus::Completed);
        let modes = [
            "bin",
            "bin/run.sh",
            "locked",
            "windows.txt",
            "read-only.txt",
            "folder",
            "bare",
        ]
        .map(|path| {
            fs::metadata(output.join(path))
                .unwrap()
                .permissions()
                .mode()
                & 0o7777
        });
        assert_eq!(
            fs::read_link(output.join("bin/link")).unwrap(),
            Path::new("run.sh")
        );
        (modes, report)
    };
    let usual = super::usual_permissions::usual;
    let (file, folder) = (usual(0o666), usual(0o777));
    let (modes, report) = extract("restored", true);
    assert_eq!(modes, [0o555, 0o775, 0o400, file, 0o444, folder, file]);
    assert_eq!(report.metadata.unwrap().permissions_restored, 4);
    let (modes, report) = extract("default", false);
    assert_eq!(
        modes,
        [
            usual(0o555),
            usual(0o775),
            0o400,
            file,
            usual(0o444),
            folder,
            file
        ]
    );
    assert!(report.metadata.is_none());
    for output in ["restored", "default"] {
        let folder = place.directory.join(output).join("bin");
        fs::set_permissions(folder, fs::Permissions::from_mode(0o755)).unwrap();
    }
}
