//! Creating images and saving edits to them, read back by the reader. The
//! images of other programs and other readers are checked outside the test
//! run; `docs/decisions/wim-provider.md` records how.

use std::collections::{BTreeSet, HashMap};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, SystemTime};

use super::super::super::provider::pause_after_next_publication_stamp;
use super::super::super::write_budget::WriteBudget;
use super::super::super::{
    ArchiveCapability, ArchiveEdits, ArchiveError, ArchiveSnapshot, CancellationToken,
    CreateFormat, CreateOptions, CreatedArchive, EntryId, EntryLink, ExtractionSelection,
    FREE_SPACE_RESERVE, InputLimits, InputRequest, IntegrityMode, NewFolders, Renames, SaveTarget,
    SavedArchive, StagedFiles, StreamLimits, TestOutcome, UpdateMode, Utf8Conversions,
    WorkProgressSink, create_archive, free_space, plan_inputs, plan_new_archive_inputs,
    plan_new_folder, save_archive_with_progress,
};
use super::super::blobs::{Record, parse as parse_records};
use super::super::metadata;
use super::super::options::{WimCompression, WimWriteOptions};
use super::super::tree::{Base, Tree};
use super::super::{MAX_XML_BYTES, rewrite, xml::ImageXml};
use super::build::{dentry, sha1, wim};
use super::fixtures::{Folder, detail, entry, fixture, found, open, test};

static NO_UTF8: Utf8Conversions = Utf8Conversions::new();

/// Bytes no codec makes smaller.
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

fn text(lines: usize) -> Vec<u8> {
    (0..lines)
        .flat_map(|line| {
            format!("Line {line} of the report, as it was first written.\r\n").into_bytes()
        })
        .collect()
}

/// A folder with files of each kind a writer treats in its own way.
fn inputs(folder: &Folder) -> PathBuf {
    let root = folder.0.join("in");
    for path in ["Empty", "Reports/Old", "Заметки"] {
        fs::create_dir_all(root.join(path)).unwrap();
    }
    for (path, bytes) in [
        ("empty.txt", Vec::new()),
        ("one byte.bin", vec![7]),
        ("noise.bin", noise(100_000)),
        ("Reports/long.txt", text(6000)),
        ("Reports/Old/same.txt", text(6000)),
        ("Reports/chunk.bin", vec![0; 32768]),
        ("Заметки/Привет.txt", "Привет, мир".as_bytes().to_vec()),
    ] {
        fs::write(root.join(path), bytes).unwrap();
    }
    let time = SystemTime::UNIX_EPOCH + Duration::new(1_700_000_000, 123_456_700);
    fs::File::options()
        .write(true)
        .open(root.join("Reports/long.txt"))
        .unwrap()
        .set_modified(time)
        .unwrap();
    root
}

fn create(
    sources: &[PathBuf],
    destination: &Path,
    compression: WimCompression,
    cancel: &CancellationToken,
) -> Result<CreatedArchive, ArchiveError> {
    let plan = plan_new_archive_inputs(sources, &InputLimits::default(), cancel)?;
    create_archive(
        &plan,
        destination,
        &CreateOptions {
            format: CreateFormat::Wim(WimWriteOptions { compression }),
            ..CreateOptions::default()
        },
        &StreamLimits::user_started(),
        cancel,
        &mut |_| {},
    )
}

/// The files under `folder`, with their content.
fn on_disk(folder: &Path, prefix: &str, files: &mut super::fixtures::Files) {
    use sha2::{Digest, Sha256};
    for item in fs::read_dir(folder).unwrap() {
        let item = item.unwrap();
        let path = format!("{prefix}{}", item.file_name().into_string().unwrap());
        if item.file_type().unwrap().is_dir() {
            on_disk(&item.path(), &format!("{path}/"), files);
        } else {
            let bytes = fs::read(item.path()).unwrap();
            let digest = super::super::set::hex(&Sha256::digest(&bytes));
            files.insert(path, (bytes.len() as u64, digest));
        }
    }
}

fn listed(folder: &Path) -> Vec<String> {
    let mut found: Vec<_> = fs::read_dir(folder)
        .unwrap()
        .map(|item| item.unwrap().file_name().into_string().unwrap())
        .collect();
    found.sort();
    found
}

fn changes_to(snapshot: &ArchiveSnapshot) -> Change<'_> {
    Change {
        snapshot,
        removed: BTreeSet::new(),
        renamed: Renames::new(),
        files: StagedFiles::new(),
        new_folders: NewFolders::new(),
    }
}

/// What one save changes.
struct Change<'s> {
    snapshot: &'s ArchiveSnapshot,
    removed: BTreeSet<EntryId>,
    renamed: Renames,
    files: StagedFiles,
    new_folders: NewFolders,
}

impl Change<'_> {
    /// Delete `path`, and what it holds when it is a folder.
    fn remove(mut self, path: &str) -> Self {
        let id = entry(self.snapshot, path).id;
        self.removed.insert(id);
        if path.ends_with('/') {
            self.removed.extend(
                self.snapshot
                    .entries
                    .iter()
                    .filter(|entry| entry.name.display.starts_with(path))
                    .map(|entry| entry.id),
            );
        }
        self
    }

    /// Give `path` another path, and with a folder all it holds.
    fn rename(mut self, path: &str, name: &str) -> Self {
        for entry in &self.snapshot.entries {
            let display = &entry.name.display;
            if display == path {
                self.renamed.insert(entry.id, Arc::from(name));
            } else if path.ends_with('/')
                && let Some(rest) = display.strip_prefix(path)
            {
                self.renamed
                    .insert(entry.id, Arc::from(format!("{name}{rest}")));
            }
        }
        self
    }

    fn folder(mut self, path: &str) -> Self {
        self.new_folders.insert(Arc::from(path));
        self
    }

    /// Put `sources` from disk into the folder `destination`.
    fn add(mut self, sources: &[PathBuf], destination: &str) -> Self {
        let plan = plan_inputs(
            self.snapshot,
            self.edits(),
            &InputRequest {
                sources,
                destination,
                mode: UpdateMode::AddReplace,
                filter: None,
            },
            &InputLimits::default(),
            &CancellationToken::new(),
        )
        .unwrap();
        plan.stage(&mut self.removed, &mut self.files, &mut self.new_folders);
        self
    }

    fn edits(&self) -> ArchiveEdits<'_> {
        ArchiveEdits {
            removed: &self.removed,
            renamed: &self.renamed,
            utf8: &NO_UTF8,
            archive_comment: None,
            new_folders: &self.new_folders,
            files: &self.files,
        }
    }

    fn save_with(
        &self,
        target: SaveTarget<'_>,
        cancel: &CancellationToken,
    ) -> Result<SavedArchive, ArchiveError> {
        save_archive_with_progress(
            self.snapshot,
            self.edits(),
            target,
            &StreamLimits::user_started(),
            cancel,
            &WorkProgressSink::default(),
        )
    }

    fn save(&self, destination: &Path) -> SavedArchive {
        self.save_with(SaveTarget::NewFile(destination), &CancellationToken::new())
            .unwrap()
    }
}

/// The tables of a WIM as they are stored.
struct Tables {
    bytes: Vec<u8>,
    records: Vec<Record>,
    xml: ImageXml,
    xml_text: String,
}

fn tables(path: &Path) -> Tables {
    let bytes = fs::read(path).unwrap();
    let header =
        super::super::header::Header::parse(bytes[..208].try_into().unwrap(), "test").unwrap();
    let part = |resource: super::super::header::Resource| {
        assert!(resource.original <= MAX_XML_BYTES);
        &bytes[resource.offset as usize..][..resource.stored as usize]
    };
    let xml = part(header.xml);
    Tables {
        records: parse_records(part(header.blobs), "test", &|| Ok(())).unwrap(),
        xml: ImageXml::parse(xml).unwrap(),
        xml_text: String::from_utf16(
            &xml.as_chunks::<2>()
                .0
                .iter()
                .map(|unit| u16::from_le_bytes(*unit))
                .collect::<Vec<_>>(),
        )
        .unwrap(),
        bytes,
    }
}

impl Tables {
    fn stored(&self, record: &Record) -> &[u8] {
        &self.bytes[record.resource.offset as usize..][..record.resource.stored as usize]
    }

    /// The stored bytes of the metadata of image `index`.
    fn image(&self, index: usize) -> &[u8] {
        let record = self
            .records
            .iter()
            .filter(|record| record.resource.is_metadata())
            .nth(index)
            .unwrap();
        self.stored(record)
    }

    fn data(&self) -> HashMap<[u8; 20], (u32, &[u8])> {
        self.records
            .iter()
            .filter(|record| !record.resource.is_metadata())
            .map(|record| (record.hash, (record.references, self.stored(record))))
            .collect()
    }
}

#[test]
fn a_new_image_holds_what_the_folder_holds() {
    let folder = Folder::new();
    let root = inputs(&folder);
    let mut wanted = super::fixtures::Files::new();
    on_disk(&root, "in/", &mut wanted);
    let mut sizes = Vec::new();
    for (compression, label) in [
        (WimCompression::Stored, "None"),
        (WimCompression::Xpress, "XPRESS"),
        (WimCompression::Lzx, "LZX"),
    ] {
        let destination = folder.0.join(format!("{label}.wim"));
        let created = create(
            std::slice::from_ref(&root),
            &destination,
            compression,
            &CancellationToken::new(),
        )
        .unwrap();
        assert_eq!(created.report.post_commit_warnings, Vec::<String>::new());
        assert_eq!(created.report.files, 7);
        assert_eq!(
            created.report.bytes_written,
            fs::metadata(&destination).unwrap().len()
        );
        // The document the creation returns, and the file opened anew.
        for snapshot in [created.snapshot, open(&destination).unwrap()] {
            assert_eq!(found(&snapshot), wanted, "{label}");
            assert_eq!(
                test(&snapshot, IntegrityMode::Test).outcome,
                TestOutcome::Verified
            );
            assert!(detail(&snapshot, None, "Compression").starts_with(label));
            assert_eq!(detail(&snapshot, None, "Integrity table"), "Present");
            assert_eq!(detail(&snapshot, None, "Images"), format!("1: {label}"));
            let long = entry(&snapshot, "in/Reports/long.txt");
            assert_eq!(long.modified.as_deref(), Some("2023-11-14 22:13:20"),);
            assert!(entry(&snapshot, "in/Empty/").is_directory);
            assert!(snapshot.warnings.is_empty());
        }
        let tables = tables(&destination);
        // long.txt and same.txt share their data.
        let mut counts: Vec<u32> = tables.data().values().map(|(count, _)| *count).collect();
        counts.sort_unstable();
        assert_eq!(counts, [1, 1, 1, 1, 2], "{label}");
        sizes.push(tables.bytes.len());
    }
    assert!(sizes[0] > sizes[1] && sizes[1] > sizes[2], "{sizes:?}");
}

#[test]
fn an_empty_selection_makes_an_empty_image() {
    let folder = Folder::new();
    let destination = folder.0.join("empty.wim");
    let created = create(
        &[],
        &destination,
        WimCompression::Lzx,
        &CancellationToken::new(),
    )
    .unwrap();
    assert!(created.snapshot.entries.is_empty());
    assert!(open(&destination).unwrap().entries.is_empty());
}

#[cfg(unix)]
#[test]
fn a_name_windows_does_not_allow_is_refused_before_anything_is_written() {
    let folder = Folder::new();
    let root = folder.0.join("in");
    fs::create_dir(&root).unwrap();
    fs::write(root.join("what?.txt"), "x").unwrap();
    let destination = folder.0.join("new.wim");
    let error = create(
        &[root],
        &destination,
        WimCompression::Lzx,
        &CancellationToken::new(),
    )
    .unwrap_err();
    assert!(error.to_string().contains("what?.txt"), "{error}");
    assert_eq!(listed(&folder.0), ["in"]);
}

#[test]
fn a_creation_that_stops_leaves_no_file() {
    let folder = Folder::new();
    let root = inputs(&folder);
    let destination = folder.0.join("new.wim");
    // Canceled while the files are read.
    let cancel = CancellationToken::new();
    let plan = plan_new_archive_inputs(
        std::slice::from_ref(&root),
        &InputLimits::default(),
        &cancel,
    )
    .unwrap();
    let options = CreateOptions {
        format: CreateFormat::Wim(WimWriteOptions::default()),
        ..CreateOptions::default()
    };
    let error = create_archive(
        &plan,
        &destination,
        &options,
        &StreamLimits::user_started(),
        &cancel,
        &mut |at| {
            if at.bytes_done > 0 {
                cancel.cancel();
            }
        },
    )
    .unwrap_err();
    assert_eq!(error, ArchiveError::Cancelled);
    assert_eq!(listed(&folder.0), ["in"]);

    // The volume is full.
    {
        let _space = free_space::test_space::set(FREE_SPACE_RESERVE);
        let error = create(
            std::slice::from_ref(&root),
            &destination,
            WimCompression::Lzx,
            &CancellationToken::new(),
        )
        .unwrap_err();
        assert!(
            matches!(error, ArchiveError::InsufficientSpace { .. }),
            "{error:?}"
        );
        assert_eq!(listed(&folder.0), ["in"]);
    }

    // A file changed after it was chosen.
    fs::write(root.join("noise.bin"), "other").unwrap();
    let error = create_archive(
        &plan,
        &destination,
        &options,
        &StreamLimits::user_started(),
        &CancellationToken::new(),
        &mut |_| {},
    )
    .unwrap_err();
    assert!(error.to_string().contains("noise.bin"), "{error}");
    assert_eq!(listed(&folder.0), ["in"]);

    // A file that is there already stays.
    fs::write(&destination, "mine").unwrap();
    let error = create(
        &[root],
        &destination,
        WimCompression::Lzx,
        &CancellationToken::new(),
    )
    .unwrap_err();
    assert!(
        matches!(error, ArchiveError::DestinationExists(_)),
        "{error:?}"
    );
    assert_eq!(fs::read(&destination).unwrap(), b"mine");
    assert_eq!(listed(&folder.0), ["in", "new.wim"]);
}

/// The rule the writer counts the users of data by gives the counts wimlib
/// and DISM store, and an unchanged tree is written as they wrote it.
#[test]
fn trees_and_counts_follow_the_ones_of_wimlib_and_dism() {
    let folder = Folder::new();
    for name in [
        "none.wim",
        "ntfs.wim",
        "two-images.wim",
        "dism-lzx.wim",
        "dism-xpress.wim",
        "empty.wim",
        "solid-lzms.esd",
    ] {
        let path = folder.fixture(name);
        let (_, _, session) = super::super::open_written(
            &path,
            fs::File::open(&path).unwrap(),
            &WriteBudget::new("test", &StreamLimits::user_started()),
            &CancellationToken::new(),
        )
        .unwrap();
        let stored = tables(&path);
        let mut uses = HashMap::new();
        let mut decoding = super::super::Decoding::new(Box::new(|_| Ok(())));
        for (index, image) in session.listing.images.iter().enumerate() {
            let read = image.metadata.as_ref().unwrap();
            let tree = Tree::of(read);
            tree.count(Some(read), &mut uses);
            let bytes = session
                .set
                .image_metadata(&mut decoding, index, u64::MAX)
                .unwrap();
            let written = tree
                .metadata(Some(&Base {
                    metadata: read,
                    bytes: &bytes,
                }))
                .unwrap();
            let again = metadata::parse(&written, &|| Ok(()), &mut |_| Ok(())).unwrap();
            assert_eq!(
                tree.check(Some(read), &again).unwrap().len(),
                read.entries.len()
            );
            assert_eq!(again.entries.len(), read.entries.len(), "{name}");
            assert_eq!(written.len(), bytes.len(), "{name}, image {index}");
            let totals = tree.totals(Some(read), &|hash| {
                session
                    .set
                    .find(hash)
                    .map_or(0, |blob| session.set.blobs[blob].size)
            });
            let number = index as u32 + 1;
            // wimlib also counts the root among the folders, and the named
            // streams and link targets among the bytes. DISM does not.
            let root = u64::from(!name.starts_with("dism"));
            let streams = if name == "ntfs.wim" { 294 } else { 0 };
            for (element, count) in [
                ("DIRCOUNT", totals.folders + root),
                ("FILECOUNT", totals.files),
                ("TOTALBYTES", totals.bytes + streams),
                ("HARDLINKBYTES", totals.linked),
            ] {
                let wanted = format!("<{element}>{count}</{element}>");
                let at = stored
                    .xml_text
                    .find(&format!("INDEX=\"{number}\""))
                    .unwrap();
                assert!(
                    stored.xml_text[at..].starts_with_element(&wanted, element),
                    "{name}, image {number}: {wanted} in {}",
                    &stored.xml_text[at..]
                );
            }
        }
        for record in stored
            .records
            .iter()
            .filter(|record| !record.resource.is_metadata() && !record.is_solid_resource())
        {
            let hash = super::super::set::hex(&record.hash);
            let counted = uses.get(&record.hash).copied().unwrap_or(0);
            let stored = u64::from(record.references);
            if name.starts_with("dism") {
                // DISM counts too few: not the text of `First copy.txt`, the
                // same as that of `First.txt`, nor a named stream of both
                // names of a hard link. A save must not trust the count.
                assert!(0 < stored && stored <= counted, "{name}: {hash}");
            } else {
                assert_eq!(counted, stored, "{name}: {hash}");
            }
        }
    }
}

trait FirstElement {
    fn starts_with_element(&self, wanted: &str, element: &str) -> bool;
}

impl FirstElement for str {
    /// Whether the first `element` here reads `wanted`.
    fn starts_with_element(&self, wanted: &str, element: &str) -> bool {
        self.find(&format!("<{element}>"))
            .is_some_and(|at| self[at..].starts_with(wanted))
    }
}

/// An edit of one image leaves the other image and the data both use as they
/// are stored, and drops only the data the edit took the last user of.
#[test]
fn an_edit_of_one_image_leaves_the_other_as_it_is() {
    let folder = Folder::new();
    let source = folder.fixture("two-images.wim");
    let before = fs::read(&source).unwrap();
    let snapshot = open(&source).unwrap();
    let mut wanted = found(&snapshot);
    fs::write(folder.0.join("Added.txt"), text(50)).unwrap();
    let images: BTreeSet<&str> = wanted
        .keys()
        .map(|path| path.split('/').next().unwrap())
        .collect();
    let images: Vec<String> = images.into_iter().map(str::to_owned).collect();
    let [first, second] = &images[..] else {
        panic!("{images:?}")
    };
    let change = changes_to(&snapshot)
        .remove(&format!("{first}/noise.bin"))
        .remove(&format!("{first}/Notes/First copy.txt"))
        .rename(
            &format!("{first}/Notes/"),
            &format!("{first}/Renamed notes/"),
        )
        .folder(&format!("{first}/New folder/"))
        .add(
            &[folder.0.join("Added.txt")],
            &format!("{first}/New folder"),
        );
    let destination = folder.0.join("edited.wim");
    let saved = change.save(&destination);

    wanted.remove(&format!("{first}/noise.bin"));
    wanted.remove(&format!("{first}/Notes/First copy.txt"));
    wanted = wanted
        .into_iter()
        .map(|(path, file)| {
            (
                path.replace(
                    &format!("{first}/Notes/"),
                    &format!("{first}/Renamed notes/"),
                ),
                file,
            )
        })
        .collect();
    let mut added = super::fixtures::Files::new();
    let single = folder.0.join("single");
    fs::create_dir(&single).unwrap();
    fs::copy(folder.0.join("Added.txt"), single.join("Added.txt")).unwrap();
    on_disk(&single, &format!("{first}/New folder/"), &mut added);
    wanted.extend(added);
    for snapshot in [&saved.snapshot, &open(&destination).unwrap()] {
        assert_eq!(found(snapshot), wanted);
        assert_eq!(
            test(snapshot, IntegrityMode::Test).outcome,
            TestOutcome::Verified
        );
    }
    assert_eq!(saved.report.entries_removed, 2);
    assert_eq!(saved.report.files_added, 1);
    assert_eq!(saved.report.folders_created, 1);
    assert_eq!(saved.report.post_commit_warnings, Vec::<String>::new());
    assert_eq!(fs::read(&source).unwrap(), before);

    let (old, new) = (tables(&source), tables(&destination));
    assert_ne!(old.image(0), new.image(0));
    assert_eq!(old.image(1), new.image(1), "{second}");
    let (old_data, new_data) = (old.data(), new.data());
    for (hash, (count, bytes)) in &new_data {
        match old_data.get(hash) {
            Some((before, stored)) => {
                assert_eq!(stored, bytes);
                assert!(count <= before);
            }
            None => assert_eq!(*count, 1),
        }
    }
    // noise.bin had one user. The text of First.txt had three, in both
    // images, and lost one.
    assert_eq!(new_data.len(), old_data.len());
    let lost: Vec<_> = old_data
        .keys()
        .filter(|hash| !new_data.contains_key(*hash))
        .collect();
    assert_eq!(lost.len(), 1);
    let shared = old_data.iter().find(|(_, (count, _))| *count == 3).unwrap();
    assert_eq!(new_data[shared.0].0, 2);
    // The element of the second image and the first one's name stay.
    let tail = |tables: &Tables| {
        let at = tables.xml_text.find("<IMAGE INDEX=\"2\">").unwrap();
        let end = tables.xml_text[at..].find("</IMAGE>").unwrap();
        tables.xml_text[at..][..end].to_owned()
    };
    assert_eq!(tail(&old), tail(&new));
    assert_eq!(
        old.xml.image(1).unwrap().name,
        new.xml.image(1).unwrap().name
    );
    assert!(new.xml.image(1).unwrap().modified > old.xml.image(1).unwrap().modified);
}

/// What an image of Windows records and ArcForge does not set survives an
/// edit next to it and of the file itself.
#[test]
fn an_edit_keeps_the_metadata_windows_records() {
    let folder = Folder::new();
    for name in ["ntfs.wim", "dism-xpress.wim"] {
        let source = folder.fixture(name);
        let snapshot = open(&source).unwrap();
        let details = |snapshot: &ArchiveSnapshot, path: &str| {
            snapshot
                .session
                .metadata_properties(Some(entry(snapshot, path).id))
                .format_details
        };
        // Rename every file and folder of the root, so that all of them and
        // what they hold are written anew.
        let roots: Vec<String> = snapshot
            .entries
            .iter()
            .filter(|entry| {
                matches!(
                    entry.kind,
                    super::super::super::EntryKind::File
                        | super::super::super::EntryKind::Directory
                ) && !entry.name.display.trim_end_matches('/').contains('/')
            })
            .map(|entry| entry.name.display.clone())
            .collect();
        let change = roots.iter().fold(changes_to(&snapshot), |change, path| {
            change.rename(path, &format!("x{path}"))
        });
        let destination = folder.0.join(format!("renamed-{name}"));
        let saved = change.save(&destination);
        assert_eq!(saved.report.entries_renamed, roots.len(), "{name}");
        let after = open(&destination).unwrap();
        assert_eq!(after.entries.len(), snapshot.entries.len());
        for old in &snapshot.entries {
            let path = &old.name.display;
            let root = path.split_inclusive('/').next().unwrap();
            let new_path = if roots.iter().any(|known| known == root) {
                format!("x{path}")
            } else {
                path.clone()
            };
            let renamed = roots.contains(path);
            let new = entry(&after, &new_path);
            assert_eq!((new.kind, new.size), (old.kind, old.size), "{name}: {path}");
            assert_eq!(new.modified, old.modified, "{name}: {path}");
            let (before, now) = (details(&snapshot, path), details(&after, &new_path));
            for detail in before {
                // Files that share the data of a renamed one count anew.
                if detail.label == "Stored" {
                    continue;
                }
                if renamed && detail.label == "Short name" {
                    assert!(!now.iter().any(|new| new.label == "Short name"));
                    continue;
                }
                let found = now.iter().find(|new| new.label == detail.label);
                // Some details name other entries by their path.
                let value = found.map(|new| new.value.replace('x', ""));
                assert_eq!(
                    value,
                    Some(detail.value.replace('x', "")),
                    "{name}: {path}: {}",
                    detail.label
                );
            }
        }
        assert_eq!(
            test(&after, IntegrityMode::Test).outcome,
            test(&snapshot, IntegrityMode::Test).outcome
        );
    }
}

/// DISM stores one user for data two files have. Data stays while a file
/// needs it, whatever the stored count says.
#[test]
fn data_stays_while_a_file_uses_it_when_the_stored_count_is_too_low() {
    let folder = Folder::new();
    let snapshot = open(&folder.fixture("dism-xpress.wim")).unwrap();
    let mut wanted = found(&snapshot);
    let count = |path: &Path| {
        tables(path)
            .data()
            .iter()
            .find(|(hash, _)| {
                super::super::set::hex(*hash) == "7d9d55a3a92b9a50accbcf53bb5c7dde3e4861d4"
            })
            .map(|(_, (count, _))| *count)
    };
    let one = folder.0.join("one.wim");
    let saved = changes_to(&snapshot)
        .remove("Notes/First copy.txt")
        .save(&one);
    wanted.remove("Notes/First copy.txt");
    assert_eq!(found(&saved.snapshot), wanted);
    assert_eq!(count(&one), Some(1));
    let none = folder.0.join("none.wim");
    changes_to(&saved.snapshot)
        .remove("Notes/First.txt")
        .save(&none);
    assert_eq!(count(&none), None);
}

/// A replaced file takes the new data and time, and the other names of the
/// file keep what they had.
#[test]
fn a_replaced_hard_link_leaves_the_other_names_alone() {
    let folder = Folder::new();
    let source = folder.fixture("dism-xpress.wim");
    let snapshot = open(&source).unwrap();
    let wanted = found(&snapshot);
    let link = entry(&snapshot, "Notes/Second.txt");
    assert!(
        matches!(link.link, Some(EntryLink::HardLink { .. })),
        "{link:?}"
    );
    fs::write(folder.0.join("Second.txt"), "Another text").unwrap();
    let destination = folder.0.join("replaced.wim");
    let saved = changes_to(&snapshot)
        .add(&[folder.0.join("Second.txt")], "Notes")
        .save(&destination);
    assert_eq!(saved.report.files_replaced, 1);
    let after = open(&destination).unwrap();
    let now = found(&after);
    assert_eq!(now["Notes/Second.txt"].0, 12);
    assert_eq!(
        now["Notes/Second link.txt"],
        wanted["Notes/Second link.txt"]
    );
    assert!(entry(&after, "Notes/Second link.txt").link.is_none());
    assert_eq!(
        detail(&after, Some("Notes/Second.txt"), "Attributes"),
        detail(&snapshot, Some("Notes/Second.txt"), "Attributes")
    );
}

#[test]
fn a_save_moves_files_and_replaces_the_source() {
    let folder = Folder::new();
    let source = folder.fixture("xpress-4k.wim");
    let snapshot = open(&source).unwrap();
    let mut wanted = found(&snapshot);
    let change = changes_to(&snapshot)
        .rename("long.txt", "Notes/First.txt.old")
        .rename("Заметки/", "Notes/Заметки/")
        .remove("Empty folder/");
    let saved = change
        .save_with(SaveTarget::ReplaceSource, &CancellationToken::new())
        .unwrap();
    let file = wanted.remove("long.txt").unwrap();
    wanted.insert("Notes/First.txt.old".into(), file);
    let file = wanted.remove("Заметки/Привет.txt").unwrap();
    wanted.insert("Notes/Заметки/Привет.txt".into(), file);
    for snapshot in [&saved.snapshot, &open(&source).unwrap()] {
        assert_eq!(found(snapshot), wanted);
        assert!(
            snapshot
                .entries
                .iter()
                .all(|entry| entry.name.display != "Empty folder/")
        );
    }
    // The document the save returns can be edited again.
    let again = changes_to(&saved.snapshot)
        .remove("calls.bin")
        .save_with(SaveTarget::ReplaceSource, &CancellationToken::new())
        .unwrap();
    wanted.remove("calls.bin");
    assert_eq!(found(&again.snapshot), wanted);
    assert_eq!(listed(&folder.0), ["xpress-4k.wim"]);
}

/// A saved or created WIM is stamped once no handle opened through the
/// stage's name is open and that name is gone. Windows removes the name,
/// which moves the file's change time, only when the last such handle
/// closes, so a save that stamped the file before failed the next read with
/// `SourceChanged` whenever the system clock ticked in between; the pause
/// after the stamp makes it tick.
#[test]
fn a_published_wim_is_stamped_after_the_stage_name_is_gone() {
    let folder = Folder::new();
    let snapshot = open(&folder.fixture("none.wim")).unwrap();
    let mut wanted = found(&snapshot);
    pause_after_next_publication_stamp(Duration::from_millis(50));
    let saved = changes_to(&snapshot)
        .remove("Notes/First.txt")
        .save(&folder.0.join("saved.wim"));
    wanted.remove("Notes/First.txt");
    assert_eq!(found(&saved.snapshot), wanted);

    let root = inputs(&folder);
    pause_after_next_publication_stamp(Duration::from_millis(50));
    let created = create(
        std::slice::from_ref(&root),
        &folder.0.join("created.wim"),
        WimCompression::Xpress,
        &CancellationToken::new(),
    )
    .unwrap();
    let mut files = super::fixtures::Files::new();
    on_disk(&root, "in/", &mut files);
    assert_eq!(found(&created.snapshot), files);
}

#[test]
fn two_files_trade_their_folders() {
    let folder = Folder::new();
    let source = folder.fixture("none.wim");
    let snapshot = open(&source).unwrap();
    let wanted = found(&snapshot);
    let change = changes_to(&snapshot)
        .rename("Notes/", "Заметки/")
        .rename("Заметки/", "Notes/");
    let saved = change.save(&folder.0.join("traded.wim"));
    let now = found(&saved.snapshot);
    assert_eq!(now["Notes/Привет.txt"], wanted["Заметки/Привет.txt"]);
    assert_eq!(now["Заметки/First.txt"], wanted["Notes/First.txt"]);
    assert_eq!(now.len(), wanted.len());
}

/// Identical data from disk is stored once, beside data the image has.
#[test]
fn added_data_the_image_has_is_shared() {
    let folder = Folder::new();
    let source = folder.fixture("lzx-32k.wim");
    let snapshot = open(&source).unwrap();
    let copy = folder.0.join("Copy");
    super::super::super::extract_archive_with(
        &snapshot,
        &ExtractionSelection::All,
        &copy,
        &super::super::super::ExtractionOptions::default(),
        &super::super::super::ExtractionLimits::default(),
        &CancellationToken::new(),
        &mut |_| {},
    )
    .unwrap();
    let destination = folder.0.join("twice.wim");
    changes_to(&snapshot).add(&[copy], "").save(&destination);
    let (old, new) = (tables(&source), tables(&destination));
    let (old, new) = (old.data(), new.data());
    assert_eq!(old.len(), new.len());
    for (hash, (count, _)) in &old {
        assert_eq!(new[hash].0, 2 * count);
    }
}

#[test]
fn a_stopped_or_failed_save_leaves_the_source_and_no_stage() {
    let folder = Folder::new();
    let source = folder.fixture("two-images.wim");
    let before = fs::read(&source).unwrap();
    let snapshot = open(&source).unwrap();
    let path = snapshot
        .entries
        .iter()
        .find(|entry| entry.name.display.ends_with("/long.txt"))
        .unwrap()
        .name
        .display
        .clone();
    let change = changes_to(&snapshot).remove(&path);
    let destination = folder.0.join("edited.wim");
    for replace in [false, true] {
        let target = || {
            if replace {
                SaveTarget::ReplaceSource
            } else {
                SaveTarget::NewFile(&destination)
            }
        };
        let check = |what: &str| {
            assert_eq!(listed(&folder.0), ["two-images.wim"], "{what}, {replace}");
            assert_eq!(fs::read(&source).unwrap(), before, "{what}, {replace}");
        };
        let cancel = CancellationToken::new();
        cancel.cancel();
        assert_eq!(
            change.save_with(target(), &cancel).unwrap_err(),
            ArchiveError::Cancelled
        );
        check("canceled before");

        // Canceled when the stage is ready.
        let cancel = CancellationToken::new();
        let stop = cancel.clone();
        rewrite::before_next_publish(move || stop.cancel());
        assert_eq!(
            change.save_with(target(), &cancel).unwrap_err(),
            ArchiveError::Cancelled
        );
        check("canceled before publication");

        let space = free_space::test_space::set(FREE_SPACE_RESERVE);
        let error = change
            .save_with(target(), &CancellationToken::new())
            .unwrap_err();
        drop(space);
        assert!(
            matches!(error, ArchiveError::InsufficientSpace { .. }),
            "{error:?}"
        );
        check("a full volume");
    }

    // The source changes after the stage was checked: it keeps the change.
    let changed = source.clone();
    rewrite::before_next_publish(move || {
        let mut bytes = fs::read(&changed).unwrap();
        bytes.push(0);
        fs::write(&changed, bytes).unwrap();
    });
    let error = change
        .save_with(SaveTarget::ReplaceSource, &CancellationToken::new())
        .unwrap_err();
    assert!(
        matches!(
            error,
            ArchiveError::SourceChanged | ArchiveError::DestinationChanged
        ),
        "{error:?}"
    );
    assert_eq!(fs::read(&source).unwrap().len(), before.len() + 1);
    assert_eq!(listed(&folder.0), ["two-images.wim"]);
}

#[test]
fn a_save_that_cannot_replace_the_source_reports_its_verified_copy() {
    let folder = Folder::new();
    let source = folder.fixture("two-images.wim");
    let before = fs::read(&source).unwrap();
    let snapshot = open(&source).unwrap();
    let path = "Image 1 - Notes/long.txt";
    let change = changes_to(&snapshot).remove(path);
    crate::archive::provider::fail_next_replace(std::io::ErrorKind::StorageFull);
    let error = change
        .save_with(SaveTarget::ReplaceSource, &CancellationToken::new())
        .unwrap_err();
    let ArchiveError::SaveNotPublished { recovery_path, .. } = error else {
        panic!("expected the path of the copy, got {error:?}");
    };
    assert_eq!(fs::read(&source).unwrap(), before);
    let recovered = open(std::path::Path::new(&recovery_path)).unwrap();
    assert_eq!(recovered.entries.len(), snapshot.entries.len() - 1);
    assert!(
        recovered
            .entries
            .iter()
            .all(|entry| entry.name.display != path)
    );
}

#[test]
fn files_arcforge_only_reads_say_why_they_cannot_be_edited() {
    let folder = Folder::new();
    for (name, reason) in [
        ("solid-lzms.esd", "solid"),
        ("solid-lzx.wim", "solid"),
        ("lzms-128k.wim", "LZMS"),
        ("split.swm", "split"),
    ] {
        if name == "split.swm" {
            folder.fixture("split2.swm");
            folder.fixture("split3.swm");
        }
        let snapshot = open(&folder.fixture(name)).unwrap();
        for capability in rewrite::EDITING {
            assert!(
                !snapshot.capabilities().supports(capability),
                "{name}: {capability:?}"
            );
            let told = snapshot.session.disabled_reason(capability).unwrap();
            assert!(told.contains(reason), "{name}: {told}");
        }
        assert!(snapshot.capabilities().supports(ArchiveCapability::Extract));
    }
    // Marked read-only in its header.
    let mut bytes = fixture("none.wim");
    bytes[16] |= 4;
    let snapshot = open(&folder.write("locked.wim", &bytes)).unwrap();
    assert!(
        snapshot
            .session
            .disabled_reason(ArchiveCapability::Delete)
            .unwrap()
            .contains("read-only")
    );
    // A WIM from which every image was deleted.
    let empty = open(&folder.write("empty.wim", &wim(&[], &[], "<WIM></WIM>"))).unwrap();
    for capability in rewrite::EDITING {
        assert!(!empty.capabilities().supports(capability), "{capability:?}");
        let told = empty.session.disabled_reason(capability).unwrap();
        assert!(told.contains("no image"), "{told}");
    }
}

#[test]
fn the_folder_of_an_image_is_not_edited() {
    let folder = Folder::new();
    let snapshot = open(&folder.fixture("two-images.wim")).unwrap();
    let image = snapshot
        .entries
        .iter()
        .find(|entry| entry.is_directory && entry.name.display.starts_with("Image 1"))
        .unwrap();
    let error = snapshot
        .session
        .check_rename(image.id, "Other/")
        .unwrap_err();
    assert!(error.to_string().contains("stands for an image"), "{error}");
    let mut change = changes_to(&snapshot);
    change.removed = snapshot
        .entries
        .iter()
        .filter(|entry| entry.name.display.starts_with(&image.name.display))
        .map(|entry| entry.id)
        .collect();
    let error = change
        .save_with(
            SaveTarget::NewFile(&folder.0.join("new.wim")),
            &CancellationToken::new(),
        )
        .unwrap_err();
    assert!(error.to_string().contains("stands for an image"), "{error}");
    // Both are refused as soon as they are asked for.
    let cancel = CancellationToken::new();
    let error = snapshot.check_deletion(&change.removed).unwrap_err();
    assert!(error.to_string().contains("stands for an image"), "{error}");
    let empty = changes_to(&snapshot);
    let new_folder =
        |parent: &str| plan_new_folder(&snapshot, empty.edits(), parent, "New", &cancel);
    let error = new_folder("").unwrap_err();
    assert!(error.to_string().contains("is an image"), "{error}");
    new_folder(&image.name.display).unwrap();
    let source = folder.0.join("two-images.wim");
    let error = plan_inputs(
        &snapshot,
        empty.edits(),
        &InputRequest {
            sources: std::slice::from_ref(&source),
            destination: "",
            mode: UpdateMode::AddReplace,
            filter: None,
        },
        &InputLimits::default(),
        &cancel,
    )
    .unwrap_err();
    assert!(error.to_string().contains("is an image"), "{error}");
    let change = changes_to(&snapshot).folder("Beside the images/");
    let error = change
        .save_with(
            SaveTarget::NewFile(&folder.0.join("new.wim")),
            &CancellationToken::new(),
        )
        .unwrap_err();
    assert!(error.to_string().contains("none of the images"), "{error}");
    let path = snapshot
        .entries
        .iter()
        .find(|entry| !entry.is_directory && entry.name.display.starts_with(&image.name.display))
        .unwrap();
    let other = snapshot
        .entries
        .iter()
        .find(|entry| entry.is_directory && entry.name.display.starts_with("Image 2"))
        .unwrap();
    let error = snapshot
        .session
        .check_rename(path.id, &format!("{}moved.txt", other.name.display))
        .unwrap_err();
    assert!(error.to_string().contains("another image"), "{error}");
}

/// Check the integrity table of the file at `path` against its bytes.
fn check_integrity(path: &Path) {
    use sha1::{Digest, Sha1};
    let bytes = fs::read(path).unwrap();
    let number = |at: usize| u32::from_le_bytes(bytes[at..at + 4].try_into().unwrap()) as usize;
    let long = |at: usize| u64::from_le_bytes(bytes[at..at + 8].try_into().unwrap()) as usize;
    let (stored, table) = (long(0x7c) & 0x00ff_ffff_ffff_ffff, long(0x84));
    assert_eq!(table + stored, bytes.len(), "the table ends the file");
    let chunk = number(table + 8);
    // The table covers what follows the header, to the end of the blob table.
    let end = long(0x38) + (long(0x30) & 0x00ff_ffff_ffff_ffff);
    let sums: Vec<[u8; 20]> = bytes[208..end]
        .chunks(chunk)
        .map(|chunk| Sha1::digest(chunk).into())
        .collect();
    assert_eq!(number(table), stored);
    assert_eq!(number(table + 4), sums.len());
    assert_eq!(bytes[table + 12..], sums.concat());
}

#[test]
fn the_integrity_table_covers_the_new_file_when_there_was_one() {
    let folder = Folder::new();
    let source = folder.fixture("ntfs.wim");
    check_integrity(&source);
    let snapshot = open(&source).unwrap();
    let destination = folder.0.join("saved.wim");
    changes_to(&snapshot).folder("New/").save(&destination);
    check_integrity(&destination);

    let source = folder.fixture("none.wim");
    assert_eq!(fs::read(&source).unwrap()[0x7c..0x94], [0; 24]);
    let snapshot = open(&source).unwrap();
    changes_to(&snapshot)
        .folder("New/")
        .save(&folder.0.join("without.wim"));
    assert_eq!(
        fs::read(folder.0.join("without.wim")).unwrap()[0x7c..0x94],
        [0; 24]
    );

    let root = inputs(&folder);
    let created = folder.0.join("created.wim");
    create(
        &[root],
        &created,
        WimCompression::Xpress,
        &CancellationToken::new(),
    )
    .unwrap();
    check_integrity(&created);
}

/// The header names the metadata of the image the file boots from, wherever
/// a save puts it.
#[test]
fn the_boot_image_stays_the_boot_image() {
    let folder = Folder::new();
    let mut bytes = fixture("two-images.wim");
    for boot in [1_u32, 2] {
        let offset = u64::from_le_bytes(bytes[0x38..0x40].try_into().unwrap()) as usize;
        let record = offset + 50 * (boot as usize - 1);
        let resource = bytes[record..record + 24].to_vec();
        assert_eq!(resource[7] & 2, 2, "metadata");
        bytes[0x60..0x78].copy_from_slice(&resource);
        bytes[0x78..0x7c].copy_from_slice(&boot.to_le_bytes());
        let snapshot = open(&folder.write("boot.wim", &bytes)).unwrap();
        let destination = folder.0.join(format!("saved-{boot}.wim"));
        let path = snapshot
            .entries
            .iter()
            .find(|entry| {
                entry.name.display.starts_with("Image 1") && entry.name.display.ends_with(".txt")
            })
            .unwrap()
            .name
            .display
            .clone();
        changes_to(&snapshot).remove(&path).save(&destination);
        let saved = fs::read(&destination).unwrap();
        let offset = u64::from_le_bytes(saved[0x38..0x40].try_into().unwrap()) as usize;
        let record = offset + 50 * (boot as usize - 1);
        assert_eq!(saved[0x60..0x78], saved[record..record + 24]);
        assert_eq!(saved[0x78..0x7c], boot.to_le_bytes());
    }
}

/// Records after the names of an entry, such as the object ID of NTFS, and
/// named streams stay when the entry is renamed and when its data changes.
#[test]
fn unknown_records_and_named_streams_stay_with_their_file() {
    const OBJECT_ID: [u8; 24] = *b"\x01\0\0\0\x10\0\0\0an object's ID..";
    let folder = Folder::new();
    // A file whose data is in an unnamed stream next to a named one, as
    // Windows writes it, with its main data empty at first.
    let stream = |name: &str, hash: [u8; 20]| {
        let name: Vec<u8> = name.encode_utf16().flat_map(u16::to_le_bytes).collect();
        let mut entry = vec![0; 0x26];
        entry[0x10..0x24].copy_from_slice(&hash);
        entry[0x24..0x26].copy_from_slice(&(name.len() as u16).to_le_bytes());
        if !name.is_empty() {
            entry.extend(name);
            entry.extend([0, 0]);
        }
        let length = entry.len() as u64;
        entry[..8].copy_from_slice(&length.to_le_bytes());
        entry.resize(entry.len().next_multiple_of(8), 0);
        entry
    };
    let mark = b"a mark";
    let mut metadata = vec![0; 8];
    metadata[0] = 8;
    metadata.extend(dentry(&[], 0x10, [0; 20], 120));
    metadata.extend([0; 8]);
    let mut file = dentry(
        &"file.txt".encode_utf16().collect::<Vec<_>>(),
        0x20,
        [0; 20],
        0,
    );
    file.extend(OBJECT_ID);
    let length = file.len() as u64;
    file[..8].copy_from_slice(&length.to_le_bytes());
    file[0x60..0x62].copy_from_slice(&2_u16.to_le_bytes());
    metadata.extend(file);
    metadata.extend(stream("", [0; 20]));
    metadata.extend(stream("mark", sha1(mark)));
    metadata.extend([0; 8]);
    let bytes = wim(
        &[metadata],
        &[mark],
        "<WIM><IMAGE INDEX=\"1\"></IMAGE></WIM>",
    );
    let snapshot = open(&folder.write("streams.wim", &bytes)).unwrap();
    assert_eq!(
        detail(&snapshot, Some("file.txt"), "Alternate data streams"),
        "mark, 6 bytes"
    );

    let renamed = folder.0.join("renamed.wim");
    let saved = changes_to(&snapshot)
        .rename("file.txt", "a longer name.txt")
        .save(&renamed);
    fs::write(folder.0.join("a longer name.txt"), "new data").unwrap();
    let replaced = folder.0.join("replaced.wim");
    let saved = changes_to(&saved.snapshot)
        .add(&[folder.0.join("a longer name.txt")], "")
        .save(&replaced);
    assert_eq!(saved.report.files_replaced, 1);
    for path in [&renamed, &replaced] {
        let after = open(path).unwrap();
        assert_eq!(
            detail(&after, Some("a longer name.txt"), "Alternate data streams"),
            "mark, 6 bytes"
        );
        let tables = tables(path);
        let metadata = tables.image(0);
        assert_eq!(
            metadata
                .windows(OBJECT_ID.len())
                .filter(|window| **window == OBJECT_ID)
                .count(),
            1
        );
        // The data is named in the unnamed stream, not in the entry.
        let image = metadata::parse(metadata, &|| Ok(()), &mut |_| Ok(())).unwrap();
        assert_eq!(image.entries[1].hash, [0; 20]);
        assert_eq!(image.entries[1].streams.len(), 2);
    }
    assert_eq!(found(&saved.snapshot)["a longer name.txt"].0, 8);
}

#[test]
fn limits_a_script_sets_stop_a_creation_and_a_save() {
    let folder = Folder::new();
    let root = inputs(&folder);
    let source = folder.fixture("none.wim");
    let limits = StreamLimits {
        max_total_bytes: 100_000,
        ..StreamLimits::user_started()
    };
    let snapshot = open(&source).unwrap();
    let change = changes_to(&snapshot).folder("New/");
    let destination = folder.0.join("new.wim");
    let error = save_archive_with_progress(
        &snapshot,
        change.edits(),
        SaveTarget::NewFile(&destination),
        &limits,
        &CancellationToken::new(),
        &WorkProgressSink::default(),
    )
    .unwrap_err();
    assert!(matches!(error, ArchiveError::LimitExceeded(_)), "{error:?}");
    let plan = plan_new_archive_inputs(&[root], &InputLimits::default(), &CancellationToken::new())
        .unwrap();
    let error = create_archive(
        &plan,
        &destination,
        &CreateOptions {
            format: CreateFormat::Wim(WimWriteOptions::default()),
            ..CreateOptions::default()
        },
        &limits,
        &CancellationToken::new(),
        &mut |_| {},
    )
    .unwrap_err();
    assert!(matches!(error, ArchiveError::LimitExceeded(_)), "{error:?}");
    assert_eq!(listed(&folder.0), ["in", "none.wim"]);
}
