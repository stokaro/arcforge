//! Saving edits to a 7z (#78): copied and recoded blocks, files from disk,
//! encryption, refusals before writing, and a source that stays as it was
//! when the save fails or is canceled.

use std::collections::BTreeMap;
use std::sync::Arc;

use super::add_files::write_file;
use super::sevenz_codecs::{FIXTURE_PASSWORD, contents, password, sevenz_fixture, sha256};
use super::sevenz_coders;
use super::*;

const TEXT_02: &str = "47ef817633a9029e6eacfd99a7ea289f1e0179ee533ef4b699a03107239b06c7";
const TREE_GUIDE: &str = "318477710948919817deead903b09eae1a7c20bcb99f2b8d9cd920dbb67c02e7";
const TREE_README: &str = "79a0c76ba078e5e48f36975acc512a07f4eca9160b0291829e06f4cf9237bc0e";
const EMPTY: &str = "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855";

static NO_UTF8: Utf8Conversions = Utf8Conversions::new();

/// What one save changes.
#[derive(Default)]
struct Change {
    removed: BTreeSet<EntryId>,
    renamed: Renames,
    files: StagedFiles,
    new_folders: NewFolders,
}

impl Change {
    fn remove(mut self, id: EntryId) -> Self {
        self.removed.insert(id);
        self
    }

    fn rename(mut self, id: EntryId, name: &str) -> Self {
        self.renamed.insert(id, Arc::from(name));
        self
    }

    fn folder(mut self, name: &str) -> Self {
        self.new_folders.insert(Arc::from(name));
        self
    }

    /// Stage the files and folders under `disk` at the archive's root.
    fn with_disk_inputs(mut self, snapshot: &ArchiveSnapshot, sources: &[PathBuf]) -> Self {
        let plan = plan_inputs(
            snapshot,
            self.edits(),
            &InputRequest {
                sources,
                destination: "",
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

    fn save(
        &self,
        snapshot: &ArchiveSnapshot,
        target: SaveTarget<'_>,
        cancel: &CancellationToken,
        progress: &WorkProgressSink,
    ) -> Result<SavedArchive, ArchiveError> {
        save_archive_with_progress(
            snapshot,
            self.edits(),
            target,
            &StreamLimits::user_started(),
            cancel,
            progress,
        )
    }

    fn save_to(
        &self,
        snapshot: &ArchiveSnapshot,
        destination: &Path,
    ) -> Result<SavedArchive, ArchiveError> {
        self.save(
            snapshot,
            SaveTarget::NewFile(destination),
            &CancellationToken::new(),
            &WorkProgressSink::default(),
        )
    }
}

fn pairs(expected: &[(&str, &str)]) -> Vec<(String, String)> {
    expected
        .iter()
        .map(|(name, digest)| ((*name).to_owned(), (*digest).to_owned()))
        .collect()
}

fn names(snapshot: &ArchiveSnapshot) -> Vec<String> {
    snapshot
        .entries
        .iter()
        .map(|entry| entry.name.display.clone())
        .collect()
}

/// The file names in `folder`, sorted.
fn files_in(folder: &Path) -> Vec<String> {
    let mut found: Vec<_> = fs::read_dir(folder)
        .unwrap()
        .map(|item| item.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    found.sort();
    found
}

fn reopen(path: &Path, secret: Option<&str>) -> Result<ArchiveSnapshot, ArchiveError> {
    let secret = secret.map(password);
    open_archive_with_password(
        path,
        &FilenamePolicy::default(),
        &ArchiveLimits::default(),
        &CancellationToken::new(),
        secret.as_ref(),
    )
}

fn id(snapshot: &ArchiveSnapshot, name: &str) -> EntryId {
    snapshot
        .entries
        .iter()
        .find(|entry| entry.name.display == name)
        .unwrap_or_else(|| panic!("{name} in {:?}", names(snapshot)))
        .id
}

fn bytes_of(source: &str) -> Vec<u8> {
    let hex: String = source.split_whitespace().collect();
    (0..hex.len())
        .step_by(2)
        .map(|index| u8::from_str_radix(&hex[index..index + 2], 16).unwrap())
        .collect()
}

#[test]
fn a_saved_7z_accepts_only_the_new_password() {
    use crate::archive::PasswordChange;

    let archive = sevenz_fixture(include_str!(
        "../../../../../tests/fixtures/7zip-26.04-aes-headers.hex"
    ));
    let before = fs::read(&archive.path).unwrap();
    let source = reopen(&archive.path, Some(FIXTURE_PASSWORD)).unwrap();
    let wanted = contents(&source);
    let destination = archive.directory.join("changed.7z");
    let mut change = Change::default();
    let new_password = "a new archive password";
    change.files.password = Some(PasswordChange::Set(password(new_password)));

    let saved = change.save_to(&source, &destination).unwrap();

    assert_eq!(contents(&saved.snapshot), wanted);
    assert_eq!(
        contents(&reopen(&destination, Some(new_password)).unwrap()),
        wanted
    );
    assert!(matches!(
        reopen(&destination, Some(FIXTURE_PASSWORD)),
        Err(ArchiveError::WrongPassword { .. })
    ));
    assert!(matches!(
        reopen(&destination, None),
        Err(ArchiveError::PasswordRequired { .. })
    ));
    assert_eq!(fs::read(&archive.path).unwrap(), before);
}

#[test]
fn a_password_can_hide_7z_names_and_then_be_removed() {
    use crate::archive::{PasswordChange, RewritePassword};

    let archive = sevenz_fixture(include_str!(
        "../../../../../tests/fixtures/7zip-26.06-stored.hex"
    ));
    let source = archive.open();
    let wanted = contents(&source);
    let sealed_path = archive.directory.join("sealed.7z");
    let mut add = Change::default();
    add.files.password = Some(PasswordChange::SetWithNames {
        password: password(FIXTURE_PASSWORD),
        encrypt_names: true,
    });
    let sealed = add.save_to(&source, &sealed_path).unwrap();
    assert_eq!(
        sealed.report.encryption.unwrap().names_encrypted,
        Some(true)
    );
    assert!(matches!(
        reopen(&sealed_path, None),
        Err(ArchiveError::PasswordRequired { .. })
    ));

    let before = fs::read(&sealed_path).unwrap();
    let plain_path = archive.directory.join("readable.7z");
    let mut remove = Change::default();
    remove.files.password = Some(PasswordChange::Remove);
    let plain = remove.save_to(&sealed.snapshot, &plain_path).unwrap();
    let report = plain.report.encryption.unwrap();
    assert_eq!(report.password, RewritePassword::Removed);
    assert_eq!(report.names_encrypted, Some(false));
    let plain = reopen(&plain_path, None).unwrap();
    assert!(plain.entries.iter().all(|entry| !entry.encrypted));
    assert_eq!(contents(&plain), wanted);
    assert_eq!(fs::read(&sealed_path).unwrap(), before);
}

#[test]
fn a_password_change_cannot_carry_an_undecodable_block_into_a_7z() {
    use crate::archive::PasswordChange;

    let archive = TempArchive::new(&sevenz_coders::file("lz4.7z"));
    let source = archive.open();
    let before = fs::read(&archive.path).unwrap();
    let destination = archive.directory.join("sealed.7z");
    let mut change = Change::default();
    change.files.password = Some(PasswordChange::Set(password(FIXTURE_PASSWORD)));

    let error = change.save_to(&source, &destination).unwrap_err();
    assert!(matches!(error, ArchiveError::Unsupported(_)), "{error:?}");
    assert!(error.to_string().contains("change the password"), "{error}");
    assert!(!destination.exists());
    assert_eq!(fs::read(&archive.path).unwrap(), before);
}

#[test]
fn replacing_a_plain_member_of_a_mixed_7z_never_writes_new_plaintext() {
    // Official 7-Zip wrote one Copy member, then appended one AES member.
    let archive = sevenz_fixture(include_str!(
        "../../../../../tests/fixtures/7zip-26.06-mixed-encryption.hex"
    ));
    let before = fs::read(&archive.path).unwrap();
    let source = reopen(&archive.path, Some("arcforge-78")).unwrap();
    let disk = archive.directory.join("plain.txt");
    write_file(&disk, b"Replacement contents.", None);
    let change = Change::default().with_disk_inputs(&source, &[disk]);
    assert!(
        change
            .files
            .replaced
            .contains_key(&id(&source, "plain.txt"))
    );

    let destination = archive.directory.join("changed.7z");
    let error = change.save_to(&source, &destination).unwrap_err();

    assert!(matches!(error, ArchiveError::Unsupported(_)), "{error:?}");
    assert!(error.to_string().contains("unencrypted member"), "{error}");
    assert!(!destination.exists());
    assert_eq!(fs::read(&archive.path).unwrap(), before);
}

#[test]
fn a_solid_block_that_loses_a_file_is_coded_again_with_the_rest() {
    let archive = sevenz_fixture(include_str!(
        "../../../../../tests/fixtures/7zip-26.04-lzma-solid.hex"
    ));
    let before = fs::read(&archive.path).unwrap();
    let source = archive.open();
    let destination = archive.directory.join("saved.7z");
    let saved = Change::default()
        .remove(0)
        .rename(1, "kept/renamed.dat")
        .save_to(&source, &destination)
        .unwrap();
    assert_eq!(
        contents(&saved.snapshot),
        pairs(&[("kept/renamed.dat", TEXT_02)])
    );
    assert_eq!(saved.report.entries_removed, 1);
    assert_eq!(saved.report.entries_renamed, 1);
    assert_eq!(saved.report.retained_copied, 0);
    assert!(saved.report.retained_crc32_verified);
    assert_eq!(fs::read(&archive.path).unwrap(), before);
    assert_eq!(
        contents(&reopen(&destination, None).unwrap()),
        pairs(&[("kept/renamed.dat", TEXT_02)])
    );
}

/// A save writes none of these coders itself. What stays of a block is unpacked,
/// checked, and packed in the way that a save writes.
#[test]
fn what_stays_of_a_block_with_other_coders_is_coded_again() {
    for (name, _, filters) in sevenz_coders::CASES {
        let secret = Some(sevenz_coders::PASSWORD);
        let archive = TempArchive::new(&sevenz_coders::file(name));
        let before = fs::read(&archive.path).unwrap();
        let source = reopen(&archive.path, secret).unwrap();
        let destination = archive.directory.join("saved.7z");
        let saved = Change::default()
            .remove(1)
            .save_to(&source, &destination)
            .unwrap_or_else(|error| panic!("{name}: {error}"));
        let program = sha256(&sevenz_coders::file("program.bin"));
        let left = pairs(&[("program.bin", &program)]);
        assert_eq!(contents(&saved.snapshot), left, "{name}");
        let reopened = reopen(&destination, secret).unwrap();
        assert_eq!(contents(&reopened), left, "{name}");
        let encrypted = name.contains("aes") || name.contains("names");
        assert_eq!(reopened.entries[0].encrypted, encrypted, "{name}");
        // Its filter stays where a save can write it.
        let details = entry_properties(&reopened, &reopened.entries[0]).format_details;
        let kept = details.iter().find(|detail| detail.label == "Filter");
        let expected = match filters {
            Some(("Filter", "BCJ2" | "BCJ x86")) => Some("BCJ x86"),
            _ => None,
        };
        // A block with one file is copied as it is.
        if !name.contains("files") && !name.contains("small") && !name.contains("swap4") {
            assert_eq!(kept.map(|detail| detail.value.as_str()), expected, "{name}");
        }
        assert_eq!(fs::read(&archive.path).unwrap(), before);
    }
}

/// A link stores its target as its data, which a save keeps under the new name,
/// also in a block that is coded again.
#[test]
fn a_renamed_link_keeps_its_target() {
    let archive = TempArchive::new(&super::everyday::corpus("7z-links.7z"));
    let source = archive.open();
    let destination = archive.directory.join("saved.7z");
    Change::default()
        .rename(id(&source, "link"), "other link")
        .remove(id(&source, "root"))
        .save_to(&source, &destination)
        .unwrap();
    let saved = reopen(&destination, None).unwrap();
    let links: Vec<_> = saved
        .entries
        .iter()
        .filter_map(|entry| match &entry.link {
            Some(EntryLink::Symbolic { target, .. }) => {
                Some((entry.name.display.as_str(), target.as_deref()?))
            }
            _ => None,
        })
        .collect();
    assert_eq!(
        BTreeSet::from_iter(links),
        BTreeSet::from([
            ("d/up", "../a.txt"),
            ("folder", "d"),
            ("other link", "a.txt")
        ])
    );
}

#[test]
fn a_block_that_keeps_its_files_is_copied_as_it_is_coded() {
    // ArcForge does not decode BCJ2, so a rename can only copy its block.
    let archive = TempArchive::new(&sevenz_coders::file("lz4.7z"));
    let before = fs::read(&archive.path).unwrap();
    let source = archive.open();
    let files: Vec<_> = source
        .entries
        .iter()
        .filter(|entry| !entry.is_directory && entry.size > 0)
        .map(|entry| entry.id)
        .collect();
    assert!(files.len() >= 2, "{:?}", names(&source));
    let destination = archive.directory.join("renamed.7z");
    let saved = Change::default()
        .rename(files[0], "renamed.bin")
        .save_to(&source, &destination)
        .unwrap();
    assert_eq!(saved.report.retained_copied, files.len());
    assert_eq!(saved.report.retained_unverified, files.len());
    assert!(!saved.report.retained_crc32_verified);
    assert!(names(&saved.snapshot).contains(&"renamed.bin".to_owned()));
    // The packed streams, after the 32-byte start header, are the same.
    let next_header = 32 + u64::from_le_bytes(before[12..20].try_into().unwrap()) as usize;
    let written = fs::read(&destination).unwrap();
    assert_eq!(written[32..next_header], before[32..next_header]);

    // Taking one file out of the block would need it decoded: refused
    // before anything is written.
    let refused = archive.directory.join("refused.7z");
    let error = Change::default()
        .remove(files[0])
        .save_to(&source, &refused)
        .unwrap_err();
    assert!(
        matches!(&error, ArchiveError::Unsupported(reason) if reason.contains("LZ4")),
        "{error:?}"
    );
    assert_eq!(files_in(&archive.directory), ["fixture.zip", "renamed.7z"]);
    assert_eq!(fs::read(&archive.path).unwrap(), before);
}

#[test]
fn files_from_disk_are_added_and_replace_files_of_a_solid_block() {
    let archive = sevenz_fixture(include_str!(
        "../../../../../tests/fixtures/7zip-26.06-solid.hex"
    ));
    let source = archive.open();
    let disk = archive.directory.join("disk");
    write_file(
        &disk.join("README.txt"),
        b"replaced from disk\n",
        Some(1_700_000_000),
    );
    write_file(
        &disk.join("new/added.txt"),
        &b"added text\n".repeat(500),
        None,
    );
    write_file(&disk.join("new/blank.txt"), b"", None);
    let change = Change::default()
        .with_disk_inputs(&source, &[disk.join("README.txt"), disk.join("new")])
        .folder("Made/");
    assert_eq!(change.files.replaced.len(), 1);
    let destination = archive.directory.join("updated.7z");
    let saved = change.save_to(&source, &destination).unwrap();
    assert_eq!(saved.report.files_replaced, 1);
    assert_eq!(saved.report.files_added, 2);
    assert_eq!(saved.report.folders_added, 1);
    assert_eq!(saved.report.folders_created, 1);
    let reopened = reopen(&destination, None).unwrap();
    let mut found = contents(&reopened);
    found.sort();
    assert_eq!(
        found,
        pairs(&[
            ("Blank.txt", EMPTY),
            ("Docs/Guide.txt", TREE_GUIDE),
            ("README.txt", &sha256(b"replaced from disk\n")),
            ("new/added.txt", &sha256(&b"added text\n".repeat(500))),
            ("new/blank.txt", EMPTY),
        ])
    );
    let listed = names(&reopened);
    for folder in ["Docs/", "Empty/", "Made/", "new/"] {
        assert!(listed.contains(&folder.to_owned()), "{folder}: {listed:?}");
    }
    let readme = &reopened.entries[id(&reopened, "README.txt") as usize];
    assert_eq!(readme.modified_time.utc_seconds, Some(1_700_000_000));
}

#[test]
fn an_encrypted_7z_keeps_its_encryption_and_new_files_take_its_password() {
    let fixture = include_str!("../../../../../tests/fixtures/7zip-26.04-aes-content.hex");
    let archive = sevenz_fixture(fixture);
    let before = fs::read(&archive.path).unwrap();
    let disk = archive.directory.join("disk");
    write_file(&disk.join("Notes.txt"), b"notes from disk\n", None);

    // Deleting needs no password: the other block is copied as it is.
    let source = archive.open();
    let destination = archive.directory.join("deleted.7z");
    let saved = Change::default()
        .remove(id(&source, "README.txt"))
        .save_to(&source, &destination)
        .unwrap();
    assert_eq!(saved.report.retained_copied, 1);
    let reopened = reopen(&destination, Some(FIXTURE_PASSWORD)).unwrap();
    assert_eq!(
        contents(&reopened),
        pairs(&[("Blank.txt", EMPTY), ("Docs/Guide.txt", TREE_GUIDE)])
    );

    // A new file is encrypted with the archive's password, which it needs.
    let refused = archive.directory.join("refused.7z");
    let add = Change::default().with_disk_inputs(&source, &[disk.join("Notes.txt")]);
    assert!(matches!(
        add.save_to(&source, &refused),
        Err(ArchiveError::PasswordRequired { entry_id: None })
    ));
    let cancel = CancellationToken::new();
    source
        .unlock(&password("not the password"), None, &cancel)
        .unwrap();
    let error = add.save_to(&source, &refused).unwrap_err();
    assert!(
        matches!(error, ArchiveError::WrongPassword { .. }),
        "{error:?}"
    );
    assert_eq!(
        files_in(&archive.directory),
        ["deleted.7z", "disk", "fixture.zip"]
    );
    source.forget_password();

    source
        .unlock(&password(FIXTURE_PASSWORD), None, &cancel)
        .unwrap();
    let destination = archive.directory.join("added.7z");
    let saved = Change::default()
        .with_disk_inputs(&source, &[disk.join("Notes.txt")])
        .rename(id(&source, "Docs/Guide.txt"), "Docs/Manual.txt")
        .save_to(&source, &destination)
        .unwrap();
    assert_eq!(saved.report.files_added, 1);
    let reopened = reopen(&destination, None).unwrap();
    let encrypted: BTreeMap<_, _> = reopened
        .entries
        .iter()
        .map(|entry| (entry.name.display.as_str(), entry.encrypted))
        .collect();
    assert!(encrypted["Notes.txt"]);
    assert!(encrypted["Docs/Manual.txt"]);
    assert!(encrypted["README.txt"]);
    reopened
        .unlock(&password(FIXTURE_PASSWORD), None, &cancel)
        .unwrap();
    let mut found = contents(&reopened);
    found.sort();
    assert_eq!(
        found,
        pairs(&[
            ("Blank.txt", EMPTY),
            ("Docs/Manual.txt", TREE_GUIDE),
            ("Notes.txt", &sha256(b"notes from disk\n")),
            ("README.txt", TREE_README),
        ])
    );
    assert_eq!(fs::read(&archive.path).unwrap(), before);
}

#[test]
fn an_encrypted_header_stays_encrypted_after_a_save() {
    let archive = sevenz_fixture(include_str!(
        "../../../../../tests/fixtures/7zip-26.04-aes-headers.hex"
    ));
    let source = reopen(&archive.path, Some(FIXTURE_PASSWORD)).unwrap();
    let destination = archive.directory.join("saved.7z");
    let saved = Change::default()
        .remove(id(&source, "README.txt"))
        .remove(id(&source, "Blank.txt"))
        .save_to(&source, &destination)
        .unwrap();
    assert_eq!(
        contents(&saved.snapshot),
        pairs(&[("Docs/Guide.txt", TREE_GUIDE)])
    );
    assert!(matches!(
        reopen(&destination, None),
        Err(ArchiveError::PasswordRequired { entry_id: None })
    ));
    assert!(matches!(
        reopen(&destination, Some("not the password")),
        Err(ArchiveError::WrongPassword { entry_id: None, .. })
    ));
    let reopened = reopen(&destination, Some(FIXTURE_PASSWORD)).unwrap();
    assert_eq!(
        contents(&reopened),
        pairs(&[("Docs/Guide.txt", TREE_GUIDE)])
    );
    assert!(
        reopened
            .entries
            .iter()
            .all(|entry| entry.is_directory || entry.encrypted)
    );
}

/// `bytes`, a 7z with an unpacked header, with archive properties added to
/// that header: a record the reader skips.
fn with_archive_properties(mut bytes: Vec<u8>) -> Vec<u8> {
    let offset = 32 + u64::from_le_bytes(bytes[12..20].try_into().unwrap()) as usize;
    assert_eq!(bytes[offset], 0x01, "an unpacked header");
    bytes.splice(offset + 1..offset + 1, [0x02, 0x7f, 0x01, 0xaa, 0x00]);
    let header = &bytes[offset..];
    let size = header.len() as u64;
    let crc = crc32fast::hash(header);
    bytes[20..28].copy_from_slice(&size.to_le_bytes());
    bytes[28..32].copy_from_slice(&crc.to_le_bytes());
    let start = crc32fast::hash(&bytes[12..32]);
    bytes[8..12].copy_from_slice(&start.to_le_bytes());
    bytes
}

#[test]
fn a_header_record_arcforge_does_not_keep_turns_editing_off() {
    let bytes = with_archive_properties(bytes_of(include_str!(
        "../../../../../tests/fixtures/7zip-26.04-lzma-solid.hex"
    )));
    let archive = TempArchive::new(&bytes);
    let source = archive.open();
    // It still reads.
    assert_eq!(contents(&source).len(), 2);
    assert!(
        source
            .warnings
            .iter()
            .any(|warning| warning.contains("archive properties")),
        "{:?}",
        source.warnings
    );
    let error = Change::default()
        .rename(0, "other.dat")
        .save_to(&source, &archive.directory.join("saved.7z"))
        .unwrap_err();
    assert!(
        matches!(&error, ArchiveError::Unsupported(reason) if reason.contains("archive properties")),
        "{error:?}"
    );
    assert_eq!(files_in(&archive.directory), ["fixture.zip"]);
}

/// `bytes`, a 7z with an unpacked header, with `property` added to the
/// properties of its files.
fn with_file_property(mut bytes: Vec<u8>, property: &[u8]) -> Vec<u8> {
    assert_eq!(bytes[bytes.len() - 2..], [0, 0], "the ends of the header");
    let at = bytes.len() - 2;
    bytes.splice(at..at, property.iter().copied());
    let size = u64::from_le_bytes(bytes[20..28].try_into().unwrap()) + property.len() as u64;
    bytes[20..28].copy_from_slice(&size.to_le_bytes());
    super::sevenz::with_start_header_crcs(bytes)
}

/// `bytes`, a 7z with an unpacked header, with that header moved into a
/// stored block that a new header describes. Its CRC-32, plus `damage`, is
/// where 7-Zip puts it, or in a substreams record.
fn with_packed_header(bytes: &[u8], sub_streams: bool, damage: u32) -> Vec<u8> {
    let start = super::sevenz::next_header(bytes);
    let header = &bytes[start..];
    assert_eq!(header[0], 0x01, "an unpacked header");
    let number = |value: usize| [&[0xc0][..], &(value as u16).to_le_bytes()].concat();
    let crc = [
        &[0x0a, 1][..],
        &(crc32fast::hash(header).wrapping_add(damage)).to_le_bytes(),
    ]
    .concat();
    let (block, sub) = if sub_streams {
        (vec![], [&[0x08][..], &crc, &[0]].concat())
    } else {
        (crc, vec![])
    };
    let descriptor = [
        &[0x17, 0x06][..],
        &number(start - 32),
        &[1, 0x09],
        &number(header.len()),
        &[0, 0x07, 0x0b, 1, 0, 1, 0x01, 0x00, 0x0c],
        &number(header.len()),
        &block,
        &[0],
        &sub,
        &[0],
    ]
    .concat();
    let mut packed = [bytes, &descriptor[..]].concat();
    packed[12..20].copy_from_slice(&(bytes.len() as u64 - 32).to_le_bytes());
    packed[20..28].copy_from_slice(&(descriptor.len() as u64).to_le_bytes());
    super::sevenz::with_start_header_crcs(packed)
}

#[test]
fn records_the_parser_skips_are_found_in_a_plain_and_in_a_packed_header() {
    let plain = bytes_of(include_str!(
        "../../../../../tests/fixtures/7zip-26.04-lzma-solid.hex"
    ));
    let comment = with_file_property(plain.clone(), &[0x16, 3, 1, 2, 3]);
    let unknown = with_file_property(plain.clone(), &[0x2a, 0]);
    let filler = with_file_property(plain.clone(), &[0x19, 2, 0, 0]);
    for (bytes, expected) in [
        (&plain, None),
        (&filler, None),
        (&comment, Some("entry comments")),
        (&unknown, Some("file property 0x2a")),
        (
            &with_archive_properties(comment.clone()),
            Some("archive properties, entry comments"),
        ),
    ] {
        for bytes in [
            bytes.clone(),
            with_packed_header(bytes, false, 0),
            with_packed_header(bytes, true, 0),
        ] {
            let source = TempArchive::new(&bytes).open();
            assert_eq!(source.entries.len(), 2);
            let warnings: Vec<_> = (source.warnings.iter())
                .filter(|warning| warning.contains("Editing is turned off"))
                .collect();
            match expected {
                None => assert!(warnings.is_empty(), "{warnings:?}"),
                Some(expected) => {
                    assert_eq!(warnings.len(), 1);
                    let holds = format!("holds {expected} that");
                    assert!(warnings[0].contains(&holds), "{warnings:?}");
                }
            }
        }
    }
}

#[test]
fn a_packed_header_that_does_not_match_its_checksum_is_refused() {
    let plain = bytes_of(include_str!(
        "../../../../../tests/fixtures/7zip-26.04-lzma-solid.hex"
    ));
    for sub_streams in [false, true] {
        let archive = TempArchive::new(&with_packed_header(&plain, sub_streams, 1));
        let error = open_with_limits(&archive.path, &ArchiveLimits::default()).unwrap_err();
        assert!(
            matches!(&error, ArchiveError::InvalidArchive(reason) if reason.contains("checksum")),
            "{error:?}"
        );
    }
}

/// Two files of 7-Zip 26.06 with `-psecret -mhe=on -mhc=off`: the header is
/// encrypted and not packed, so AES is the only coder of its block. py7zr
/// writes every encrypted header this way.
const UNPACKED_ENCRYPTED_HEADER: &str = "\
    377abcaf271c0004887b4781b0000000000000003000000000000000966cc0964641be9fc1444c88b6fa494e7707600743f50dc48caebdccdfda3aa2cb42d18a\
    6138c66e543b3a22bed13753eb5acfba74a1768e9383b1b634d045ccad6f1f8a209034deedfe16ddf38439409a0510517b0484480493142f0e5beb7312b97cfa\
    0e69547448ed118fd229767325bd6baa31da9b1b904f7431667e09b8189e88f2f586d9eb6a3de24d6fe2f2d14c06b435a3ce6c83a02097629b73b4a7acd7c8df\
    3d92d895e87cf91007a0016865689c9c170610010980a000070b0100012406f1070112530fa72db621248c697dc1628918768895690c80960a0190f3a6580000\
";

#[test]
fn a_header_that_is_only_encrypted_opens_with_its_password() {
    let archive = TempArchive::new(&bytes_of(UNPACKED_ENCRYPTED_HEADER));
    let source = reopen(&archive.path, Some("secret")).unwrap();
    assert_eq!(contents(&source).len(), 2);
    assert_eq!(names(&source), ["One.txt", "Two.txt"]);
    assert!(matches!(
        reopen(&archive.path, None),
        Err(ArchiveError::PasswordRequired { .. })
    ));
    assert!(matches!(
        reopen(&archive.path, Some("Secret")),
        Err(ArchiveError::WrongPassword { .. })
    ));
    let saved = archive.directory.join("saved.7z");
    Change::default()
        .rename(0, "Other.txt")
        .save_to(&source, &saved)
        .unwrap();
    let saved = reopen(&saved, Some("secret")).unwrap();
    assert_eq!(names(&saved), ["Other.txt", "Two.txt"]);
}

/// The parser skips a property by what it holds, not by its size. A size
/// that also covers the next record would hide that record from the check
/// before a save.
#[test]
fn a_property_with_a_wrong_size_turns_editing_off() {
    let plain = bytes_of(include_str!(
        "../../../../../tests/fixtures/7zip-26.04-lzma-solid.hex"
    ));
    // No file has a creation time. Then follow entry comments of 3 bytes.
    let none = [0x12, 3, 0, 0, 0];
    let hiding = [0x12, 8, 0, 0, 0, 0x16, 3, 1, 2, 3];
    for (property, editable) in [(&none[..], true), (&hiding, false)] {
        let source = TempArchive::new(&with_file_property(plain.clone(), property)).open();
        assert_eq!(source.entries.len(), 2);
        let mut warnings = source.warnings.iter();
        let off = warnings.any(|warning| warning.contains("Editing is turned off"));
        assert_eq!(off, !editable, "{:?}", source.warnings);
    }
}

#[test]
fn a_packed_header_holds_a_header() {
    let plain = bytes_of(include_str!(
        "../../../../../tests/fixtures/7zip-26.04-lzma-solid.hex"
    ));
    let start = super::sevenz::next_header(&plain);
    let packed = with_packed_header(&plain, false, 0);
    // 7-Zip opens one with something after its description.
    let mut longer = [&packed[..], &[0, 7]].concat();
    let size = (longer.len() - super::sevenz::next_header(&longer)) as u64;
    longer[20..28].copy_from_slice(&size.to_le_bytes());
    let longer = super::sevenz::with_start_header_crcs(longer);
    assert_eq!(TempArchive::new(&longer).open().entries.len(), 2);
    // Data that is no header must not pass for an archive without entries.
    for byte in [0x00, 0x17] {
        let mut other = packed.clone();
        other[start] = byte;
        let old = crc32fast::hash(&packed[start..plain.len()]).to_le_bytes();
        let new = crc32fast::hash(&other[start..plain.len()]).to_le_bytes();
        let at = (other.windows(4).rposition(|bytes| bytes == old)).unwrap();
        other[at..at + 4].copy_from_slice(&new);
        let archive = TempArchive::new(&super::sevenz::with_start_header_crcs(other));
        let error = open_with_limits(&archive.path, &ArchiveLimits::default()).unwrap_err();
        assert!(
            matches!(&error, ArchiveError::InvalidArchive(reason) if reason.contains("header")),
            "{error:?}"
        );
    }
}

/// ArcForge follows the records of every header that 7-Zip wrote, so none
/// of these archives loses its editing.
#[test]
fn every_7zip_fixture_can_be_followed_to_its_end() {
    let fixtures = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/fixtures");
    let mut seen = 0;
    for file in fs::read_dir(fixtures).unwrap() {
        let path = file.unwrap().path();
        if path.extension().is_none_or(|extension| extension != "hex") {
            continue;
        }
        let text = fs::read_to_string(&path).unwrap();
        if !text.starts_with("377abcaf271c") {
            continue;
        }
        let archive = TempArchive::new(&bytes_of(&text));
        // The names of some are encrypted.
        let Ok(source) = open_with_limits(&archive.path, &ArchiveLimits::default()) else {
            continue;
        };
        seen += 1;
        assert!(
            !(source.warnings.iter()).any(|warning| warning.contains("Editing is turned off")),
            "{}: {:?}",
            path.display(),
            source.warnings
        );
    }
    assert!(seen >= 10, "only {seen} archives");
}

#[test]
fn a_canceled_or_failed_save_leaves_the_source_and_no_stage() {
    let fixture = include_str!("../../../../../tests/fixtures/7zip-26.06-solid.hex");
    for case in ["writing", "checking", "publishing", "input changed"] {
        let archive = sevenz_fixture(fixture);
        let before = fs::read(&archive.path).unwrap();
        let source = archive.open();
        let disk = archive.directory.join("disk");
        write_file(
            &disk.join("README.txt"),
            &b"replacement\n".repeat(4000),
            None,
        );
        let change = Change::default()
            .with_disk_inputs(&source, &[disk.join("README.txt")])
            .rename(id(&source, "Docs/Guide.txt"), "Docs/Other.txt");
        let cancel = CancellationToken::new();
        let phase = match case {
            "writing" => Some(WorkPhase::Writing),
            "checking" => Some(WorkPhase::CheckingWritten),
            _ => None,
        };
        let progress = {
            let cancel = cancel.clone();
            WorkProgressSink::new(move |at| {
                if Some(at.phase) == phase {
                    cancel.cancel();
                }
            })
        };
        if case == "publishing" {
            let cancel = cancel.clone();
            crate::archive::sevenz::before_next_publish(move || cancel.cancel());
        }
        if case == "input changed" {
            fs::write(disk.join("README.txt"), b"changed after it was added").unwrap();
        }
        let error = change
            .save(&source, SaveTarget::ReplaceSource, &cancel, &progress)
            .unwrap_err();
        match case {
            "input changed" => assert!(
                matches!(error, ArchiveError::InputUnavailable { .. }),
                "{case}: {error:?}"
            ),
            _ => assert!(
                matches!(error, ArchiveError::Cancelled),
                "{case}: {error:?}"
            ),
        }
        assert_eq!(fs::read(&archive.path).unwrap(), before, "{case}");
        assert_eq!(
            files_in(&archive.directory),
            ["disk", "fixture.zip"],
            "{case}"
        );
    }
}

#[test]
fn a_saved_7z_replaces_its_source() {
    let archive = sevenz_fixture(include_str!(
        "../../../../../tests/fixtures/7zip-26.06-independent.hex"
    ));
    let source = archive.open();
    let saved = Change::default()
        .remove(id(&source, "Blank.txt"))
        .folder("Docs/More/")
        .save(
            &source,
            SaveTarget::ReplaceSource,
            &CancellationToken::new(),
            &WorkProgressSink::default(),
        )
        .unwrap();
    assert_eq!(saved.report.publication, Publication::ReplaceSource);
    let reopened = reopen(&archive.path, None).unwrap();
    assert!(names(&reopened).contains(&"Docs/More/".to_owned()));
    assert!(!names(&reopened).contains(&"Blank.txt".to_owned()));
    let mut found = contents(&reopened);
    found.sort();
    assert_eq!(
        found,
        pairs(&[("Docs/Guide.txt", TREE_GUIDE), ("README.txt", TREE_README)])
    );
    assert_eq!(files_in(&archive.directory), ["fixture.zip"]);
}
