//! ArcForge can edit every ZIP that it writes. What the writers put into the
//! headers for themselves, such as room for ZIP64, must not stop a save, and
//! nothing of it stays in the saved archive.

use super::add_files::{independent_contents, no_edits, save_plan, write_file};
use super::no_hard_links::{plan, tests_clean};
use super::*;
use crate::archive::{
    CreateCompression, MIN_VOLUME_SIZE, NewArchiveEncryption, NewArchiveInputs, NewZipEntry,
    VolumeKind, VolumeOptions, ZipEntries, ZipSizeMode, create_archive_encrypted,
};

const METHODS: [CreateCompression; 4] = [
    CreateCompression::Stored,
    CreateCompression::Deflate { level: 1 },
    CreateCompression::Bzip2 { level: 1 },
    CreateCompression::Lzma { level: 1 },
];

/// Bytes that no method makes much smaller.
fn noise(length: usize) -> Vec<u8> {
    let mut state = 0x9e37_79b9_7f4a_7c15_u64;
    (0..length)
        .map(|_| {
            state ^= state << 13;
            state ^= state >> 7;
            state ^= state << 17;
            (state >> 32) as u8
        })
        .collect()
}

/// The files of each archive: one whose header waits for its sizes, a small
/// one, one with a name that is not ASCII, and an empty one.
fn files() -> [(&'static str, Vec<u8>); 4] {
    [
        ("input/a long one.bin", noise(200_000)),
        ("input/note.txt", b"a note".to_vec()),
        ("input/Ünï.txt", b"another note".repeat(9_000)),
        ("input/zero", Vec::new()),
    ]
}

fn password() -> ArchivePassword {
    ArchivePassword::new("a password".into()).unwrap()
}

/// Every way in which `create` writes a ZIP that is one file.
fn created(folder: &TempArchive) -> Vec<(String, PathBuf)> {
    let root = folder.directory.join("input");
    for (name, data) in files() {
        write_file(&folder.directory.join(name), &data, Some(1_700_000_001));
    }
    let tree = plan(&[root]);
    let text = folder.directory.join("text.txt");
    write_file(&text, &b"a line of text\n".repeat(15_000), None);
    let text = plan(&[text]);
    // Large enough that the archive needs only one volume.
    let volumes = |kind| {
        Some(VolumeOptions {
            size: 16 * MIN_VOLUME_SIZE,
            kind,
        })
    };
    let mut archives = Vec::new();
    let mut create = |case: String, inputs: &NewArchiveInputs, options: &CreateOptions, encrypt| {
        let place = folder.directory.join(format!("created-{}", archives.len()));
        fs::create_dir(&place).unwrap();
        let encryption = NewArchiveEncryption {
            password: password(),
            encrypt_names: false,
        };
        let created = create_archive_encrypted(
            inputs,
            &place.join("new.zip"),
            options,
            if encrypt { Some(&encryption) } else { None },
            &StreamLimits::user_started(),
            &CancellationToken::new(),
            &mut |_| {},
        )
        .unwrap_or_else(|error| panic!("{case}: {error}"));
        assert!(created.report.volumes.len() < 2, "{case}");
        archives.push((case, created.snapshot.path().to_owned()));
    };
    for compression in METHODS {
        for size_mode in [ZipSizeMode::AllowZip64, ZipSizeMode::Classic] {
            for kind in [None, Some(VolumeKind::Native), Some(VolumeKind::Numbered)] {
                let options = CreateOptions {
                    compression,
                    size_mode,
                    volumes: kind.and_then(volumes),
                    ..CreateOptions::default()
                };
                for (what, inputs) in [("tree", &tree), ("text", &text)] {
                    for encrypt in [false, true] {
                        let case =
                            format!("{what} {compression:?} {size_mode:?} {kind:?} {encrypt}");
                        create(case, inputs, &options, encrypt);
                    }
                }
            }
        }
    }
    archives
}

/// Every way in which the writer for readers does.
fn written(folder: &TempArchive) -> Vec<(String, PathBuf)> {
    let mut archives = Vec::new();
    for compression in METHODS {
        for stream in [false, true] {
            for encrypt in [false, true] {
                let case = format!("written {compression:?} stream {stream} {encrypt}");
                let path = folder
                    .directory
                    .join(format!("written-{}.zip", archives.len()));
                let file = File::create(&path).unwrap();
                let limits = StreamLimits::user_started();
                let cancel = CancellationToken::new();
                let password = encrypt.then(password);
                let mut zip = if stream {
                    ZipEntries::in_stream(file, password, limits, cancel).unwrap()
                } else {
                    ZipEntries::in_file(file, password, limits, cancel).unwrap()
                };
                let time = std::time::SystemTime::UNIX_EPOCH + Duration::from_secs(1 << 30);
                let entry = |name| NewZipEntry {
                    name,
                    compression,
                    modified: Some(time),
                    unix_mode: Some(0o640),
                    comment: "a comment",
                };
                zip.add_folder(&entry("input")).unwrap();
                for (name, data) in files() {
                    zip.add(&entry(name), &mut &data[..], &mut |_| {}).unwrap();
                }
                zip.finish().unwrap();
                archives.push((case, path));
            }
        }
    }
    archives
}

fn open(path: &Path) -> ArchiveSnapshot {
    crate::archive::open_archive_with_password(
        path,
        &FilenamePolicy::default(),
        &ArchiveLimits::default(),
        &CancellationToken::new(),
        Some(&password()),
    )
    .unwrap()
}

/// The names of the entries with their data, which the `zip` crate reads as
/// well where it can. Encrypted data is only tested.
fn contents(path: &Path, encrypted: bool) -> Vec<(String, Vec<u8>)> {
    let snapshot = open(path);
    let mut foreign = !encrypted;
    let contents: Vec<_> = snapshot
        .entries
        .iter()
        .map(|entry| {
            foreign &= matches!(entry.compression_method, 0 | 8);
            let data = if encrypted || entry.is_directory {
                Vec::new()
            } else {
                super::methods::read(&snapshot, entry.id).unwrap()
            };
            (entry.name.display.clone(), data)
        })
        .collect();
    if foreign {
        assert!(independent_contents(path) == contents, "{}", path.display());
    }
    contents
}

/// The IDs of the extra fields in the hex text of a header's.
fn fields(extra: &str) -> Vec<String> {
    let mut ids = Vec::new();
    let mut rest = extra;
    while rest.len() >= 8 {
        ids.push(format!("{}{}", &rest[2..4], &rest[..2]));
        let length = u16::from_str_radix(&format!("{}{}", &rest[6..8], &rest[4..6]), 16).unwrap();
        rest = &rest[8 + 2 * usize::from(length)..];
    }
    ids
}

#[test]
fn every_zip_that_arcforge_writes_can_be_edited() {
    let folder = TempArchive::new(b"");
    let added = folder.directory.join("added.txt");
    write_file(&added, b"added", None);
    let padding = "a11e".to_owned();
    let mut padded = 0;
    for (case, path) in created(&folder).into_iter().chain(written(&folder)) {
        let source = open(&path);
        let encrypted = source.entries.iter().any(|entry| entry.encrypted);
        let before = contents(&path, encrypted);
        padded += usize::from(
            source
                .entries
                .iter()
                .any(|entry| fields(&entry.raw_local_extra_hex).contains(&padding)),
        );
        let cancel = CancellationToken::new();
        let output = folder.directory.join("saved.zip");
        let none = BTreeSet::new();
        let files = StagedFiles::new();
        let last = source.entries.len() as u64 - 1;
        let first_removed = BTreeSet::from([0]);
        let last_removed = BTreeSet::from([last]);
        let renamed = plan_rename(
            &source,
            &none,
            RenameTarget::Entry(last),
            "New name",
            &cancel,
        )
        .unwrap_or_else(|error| panic!("{case}: {error}"));
        let folders = NewFolders::from([Arc::from("A folder/")]);
        let everything: BTreeSet<EntryId> = source.entries.iter().map(|entry| entry.id).collect();
        let converted = plan_utf8_conversion(
            &source,
            no_edits(&none, &files),
            &everything,
            CommentChoice::default(),
            &cancel,
        )
        .unwrap_or_else(|error| panic!("{case}: {error}"))
        .conversions;
        let plain = || no_edits(&none, &files);
        let mut edits = vec![
            (
                "comment",
                ArchiveEdits {
                    archive_comment: Some("About it"),
                    ..plain()
                },
            ),
            (
                "folder",
                ArchiveEdits {
                    new_folders: &folders,
                    ..plain()
                },
            ),
            (
                "rename",
                ArchiveEdits {
                    renamed: &renamed,
                    ..plain()
                },
            ),
        ];
        if source.entries.len() > 1 {
            edits.push(("delete the first", no_edits(&first_removed, &files)));
            edits.push(("delete the last", no_edits(&last_removed, &files)));
        }
        if !converted.is_empty() {
            edits.push((
                "convert the names",
                ArchiveEdits {
                    utf8: &converted,
                    ..plain()
                },
            ));
        }
        let check = |what: &str, saved: Result<SavedArchive, ArchiveError>| {
            let saved = saved.unwrap_or_else(|error| panic!("{case}, {what}: {error}"));
            tests_clean(&saved.snapshot, &case);
            for entry in &saved.snapshot.entries {
                for extra in [&entry.raw_local_extra_hex, &entry.raw_extra_hex] {
                    assert!(!fields(extra).contains(&padding), "{case}, {what}");
                }
            }
            drop(saved);
            let after = contents(&output, encrypted);
            fs::remove_file(&output).unwrap();
            after
        };
        for (what, edits) in edits {
            let saved = save_archive(
                &source,
                edits,
                SaveTarget::NewFile(&output),
                &StreamLimits::default(),
                &cancel,
            );
            let mut after = check(what, saved);
            let mut expected = before.clone();
            match what {
                "folder" => expected.push(("A folder/".into(), Vec::new())),
                "rename" => {
                    // The new name is in the folder of the old one.
                    let name = &mut after[last as usize].0;
                    assert!(name.ends_with("New name"), "{case}: {name}");
                    name.clone_from(&expected[last as usize].0);
                }
                "delete the first" => drop(expected.remove(0)),
                "delete the last" => drop(expected.pop()),
                _ => {}
            }
            let names = |entries: &[(String, Vec<u8>)]| -> Vec<String> {
                entries.iter().map(|(name, _)| name.clone()).collect()
            };
            assert_eq!(names(&after), names(&expected), "{case}, {what}");
            assert!(after == expected, "{case}, {what}: the data differs");
        }
        let inputs = plan_inputs(
            &source,
            plain(),
            &InputRequest {
                sources: std::slice::from_ref(&added),
                destination: "",
                mode: UpdateMode::AddReplace,
                filter: None,
            },
            &InputLimits::default(),
            &cancel,
        )
        .unwrap();
        let after = check("add", save_plan(&source, &inputs, &output));
        assert_eq!(after.len(), before.len() + 1, "{case}");
    }
    assert!(padded > 4, "{padded} archives have the field this is about");
}
