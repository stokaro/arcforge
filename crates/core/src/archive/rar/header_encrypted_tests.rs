//! Saving edits to RAR 5 archives whose headers are encrypted and that
//! carry a quick-open record (#402). RAR 7.23 for macOS made the archives in
//! `tests/fixtures/rar-header-encrypted-quick-open.hex` with `-hp -qo+` (see
//! THIRD_PARTY_NOTICES.md): `services.rar` with a recovery record and a
//! comment, `bare.rar` with neither, and `solid.rar`, solid. In `bare.rar`
//! and `solid.rar` RAR wrote the password check value of the quick-open
//! record from bytes that do not match the password.
//!
//! Set `ARCFORGE_UNRAR` to official UnRAR to have every saved archive
//! tested, listed and read through its quick-open record by UnRAR too.

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Output;
use std::sync::Arc;

use super::super::{
    ArchiveCapability, ArchiveEdits, ArchiveError, ArchiveLimits, ArchivePassword, ArchiveSnapshot,
    CancellationToken, FilenamePolicy, IntegrityMode, NO_STAGED_FILES, Renames, SaveTarget,
    SavedArchive, StreamLimits, Utf8Conversions, archive_properties, open_archive_with_password,
    save_archive, test_archive,
};
use super::rewrite;
use super::tests::{Scratch, extract_all, hex_files, open};

const PASSWORD: &str = "quick-open";
const COMMENT: &str = "A header-encrypted sample for ArcForge.\n";
const BETA: &str = "Quick Open/beta.txt";
const GAMMA: &str = "Quick Open/notes/gamma.txt";

static NO_CONVERSIONS: Utf8Conversions = Utf8Conversions::new();

fn edits<'a>(
    removed: &'a BTreeSet<u64>,
    renamed: &'a Renames,
    comment: Option<&'a str>,
) -> ArchiveEdits<'a> {
    ArchiveEdits {
        removed,
        renamed,
        utf8: &NO_CONVERSIONS,
        archive_comment: comment,
        new_folders: &super::super::editing::NO_NEW_FOLDERS,
        files: &NO_STAGED_FILES,
    }
}

/// The three archives, written into `scratch`: services, bare and solid.
fn fixtures(scratch: &Scratch) -> Vec<PathBuf> {
    let files = hex_files(
        scratch,
        include_str!("../../../../../tests/fixtures/rar-header-encrypted-quick-open.hex"),
    );
    assert_eq!(files.len(), 3);
    files
}

fn open_with(path: &Path) -> ArchiveSnapshot {
    open_archive_with_password(
        path,
        &FilenamePolicy::default(),
        &ArchiveLimits::default(),
        &CancellationToken::new(),
        Some(&ArchivePassword::new(PASSWORD.to_owned()).unwrap()),
    )
    .unwrap_or_else(|error| panic!("{}: {error}", path.display()))
}

fn save(
    snapshot: &ArchiveSnapshot,
    edits: ArchiveEdits<'_>,
    target: SaveTarget<'_>,
) -> Result<SavedArchive, ArchiveError> {
    save_archive(
        snapshot,
        edits,
        target,
        &StreamLimits::default(),
        &CancellationToken::new(),
    )
}

fn id(snapshot: &ArchiveSnapshot, name: &str) -> u64 {
    snapshot
        .entries
        .iter()
        .find(|entry| entry.name.display == name)
        .unwrap_or_else(|| panic!("{name}"))
        .id
}

fn detail(snapshot: &ArchiveSnapshot, label: &str) -> Option<String> {
    archive_properties(
        snapshot,
        &BTreeSet::new(),
        &BTreeSet::new(),
        &CancellationToken::new(),
    )
    .unwrap()
    .format_details
    .into_iter()
    .find(|detail| detail.label == label)
    .map(|detail| detail.value)
}

fn comment(snapshot: &ArchiveSnapshot) -> Option<String> {
    archive_properties(
        snapshot,
        &BTreeSet::new(),
        &BTreeSet::new(),
        &CancellationToken::new(),
    )
    .unwrap()
    .comment
    .text
}

fn file_names(directory: &Path) -> BTreeSet<String> {
    fs::read_dir(directory)
        .unwrap()
        .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
        .collect()
}

fn parsed(bytes: &[u8]) -> rars::rar50::Archive {
    rars::rar50::Archive::parse_with_password(bytes, Some(PASSWORD.as_bytes())).unwrap()
}

fn vint(bytes: &[u8], at: &mut usize) -> usize {
    let mut value = 0;
    for shift in (0..70).step_by(7) {
        let byte = bytes[*at];
        *at += 1;
        value |= usize::from(byte & 0x7f) << shift;
        if byte & 0x80 == 0 {
            break;
        }
    }
    value
}

/// The headers the quick-open record of the archive at `path` repeats, each
/// with the offset its record names, and every file header as it stands in
/// the archive. The record must be where the main header points, encrypted
/// under the password with a check value that matches it.
#[allow(clippy::type_complexity)]
fn quick_open(path: &Path) -> (Vec<(usize, Vec<u8>)>, Vec<(usize, Vec<u8>)>) {
    use rars::crypto::rar50::{Rar50Cipher, Rar50Keys};

    let bytes = fs::read(path).unwrap();
    let archive = parsed(&bytes);
    let at = archive.main.block.offset
        + usize::try_from(archive.main.locator().unwrap().quick_open_offset.unwrap()).unwrap();
    let service = archive
        .services()
        .find(|service| service.name == b"QO")
        .expect("a quick-open record");
    assert_eq!(service.block.offset, at, "where the main header points");
    assert!(service.encrypted, "the quick-open data is encrypted");
    let encryption = service.encryption.as_ref().unwrap();
    let keys =
        Rar50Keys::derive(PASSWORD.as_bytes(), encryption.salt, encryption.kdf_count).unwrap();
    let mut data = bytes[service.block.data_range.clone()].to_vec();
    Rar50Cipher::new(keys.key, encryption.iv)
        .decrypt_in_place(&mut data)
        .unwrap();
    let mut records = Vec::new();
    let mut next = 0;
    while data[next..].iter().any(|&byte| byte != 0) {
        let mut at = next + 4;
        let size = vint(&data, &mut at);
        let end = at + size;
        let crc = u32::from_le_bytes(data[next..next + 4].try_into().unwrap());
        assert_eq!(crc32fast::hash(&data[next + 4..end]), crc, "record CRC32");
        assert_eq!(vint(&data, &mut at), 0, "record flags");
        let distance = vint(&data, &mut at);
        let len = vint(&data, &mut at);
        records.push((service.block.offset - distance, data[at..at + len].to_vec()));
        next = end;
    }
    let headers = archive
        .files()
        .map(|file| {
            (
                file.block.offset,
                bytes[file.block.offset..file.block.data_range.start].to_vec(),
            )
        })
        .collect();
    (records, headers)
}

/// Whether the archive comment's data is encrypted, or `None` without one.
fn comment_encrypted(path: &Path) -> Option<bool> {
    let archive = parsed(&fs::read(path).unwrap());
    archive
        .blocks
        .iter()
        .take_while(|block| !matches!(block, rars::rar50::Block::File(_)))
        .find_map(|block| match block {
            rars::rar50::Block::Service(service) if service.name == b"CMT" => {
                Some(service.encrypted)
            }
            _ => None,
        })
}

/// Official UnRAR's output for `command` on `path`, when `ARCFORGE_UNRAR`
/// names it, with the password given on its standard input, never on its
/// command line except on Windows, where UnRAR reads a pipe in the console
/// code page.
fn unrar(command: &str, path: &Path) -> Option<Output> {
    use std::io::Write;
    use std::process::{Command, Stdio};

    let unrar = std::env::var_os("ARCFORGE_UNRAR")?;
    let mut run = Command::new(unrar);
    run.arg(command);
    if command == "t" {
        run.arg("-idq");
    }
    if cfg!(windows) {
        run.arg(format!("-p{PASSWORD}"));
    } else {
        run.arg("-p");
    }
    let mut child = run
        .arg(path)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("run UnRAR");
    let mut stdin = child.stdin.take().unwrap();
    if !cfg!(windows) {
        stdin.write_all(format!("{PASSWORD}\n").as_bytes()).unwrap();
    }
    drop(stdin);
    Some(child.wait_with_output().unwrap())
}

/// UnRAR's output, with LF line ends: UnRAR for Windows ends lines with
/// CR LF.
fn unrar_text(output: &Output) -> String {
    String::from_utf8_lossy(&output.stdout).replace("\r\n", "\n")
}

/// The names UnRAR lists, with `/` between folders: UnRAR for Windows
/// writes a backslash.
fn unrar_names(output: &Output) -> Vec<String> {
    unrar_text(output)
        .lines()
        .map(|name| {
            if cfg!(windows) {
                name.replace('\\', "/")
            } else {
                name.to_owned()
            }
        })
        .collect()
}

/// The names UnRAR lists, and the "Details:" line and comment of its
/// technical listing; `None` without `ARCFORGE_UNRAR`. Testing must pass.
fn unrar_view(path: &Path) -> Option<(Vec<String>, String, String)> {
    let tested = unrar("t", path)?;
    assert!(
        tested.status.success(),
        "unrar t {}: {}{}",
        path.display(),
        String::from_utf8_lossy(&tested.stdout),
        String::from_utf8_lossy(&tested.stderr)
    );
    let listed = unrar("lb", path)?;
    assert!(listed.status.success(), "unrar lb {}", path.display());
    let names = unrar_names(&listed);
    let technical = unrar("vt", path)?;
    assert!(technical.status.success(), "unrar vt {}", path.display());
    let technical = unrar_text(&technical);
    let details = technical
        .lines()
        .find(|line| line.starts_with("Details: "))
        .unwrap()
        .to_owned();
    let comment = technical
        .split_once("Archive comment:\n")
        .map(|(_, rest)| rest.split_once("\nArchive: ").unwrap().0.trim().to_owned())
        .unwrap_or_default();
    Some((names, details, comment))
}

/// Whether UnRAR still tests the archive at `path` and lists `names` after
/// the stored header of its first file is damaged. The quick-open record
/// repeats that header, and UnRAR reads it from there when it uses the
/// record; otherwise it finds a corrupt header. Behind encrypted headers
/// UnRAR uses the record only when a file comes right after the main header,
/// so RAR 7.23's own archive with a comment is not read that way, and a
/// saved archive is held to what UnRAR does with its source.
fn unrar_reads_damaged(path: &Path, names: &[String]) -> bool {
    let mut bytes = fs::read(path).unwrap();
    let first = parsed(&bytes).files().next().unwrap().block.clone();
    // Past the header's IV, inside its encrypted bytes.
    bytes[first.offset + 20] ^= 0xff;
    let damaged = path.with_extension("damaged.rar");
    fs::write(&damaged, &bytes).unwrap();
    let tested = unrar("t", &damaged).unwrap();
    let listed = unrar("lb", &damaged).unwrap();
    fs::remove_file(&damaged).unwrap();
    tested.status.success() && unrar_names(&listed) == names
}

/// UnRAR's view of a source archive, and whether UnRAR reads it through its
/// quick-open record after the damage `unrar_reads_damaged` does; `None`
/// without `ARCFORGE_UNRAR`.
fn source_view(path: &Path) -> Option<SourceView> {
    let view = unrar_view(path)?;
    let reads_damaged = unrar_reads_damaged(path, &view.0);
    Some((view, reads_damaged))
}

type SourceView = ((Vec<String>, String, String), bool);

/// Each encrypted file of the archive at `path`, by name: whether its
/// checksums are MACs keyed by the password, and its CRC32 and hash as
/// written.
type ChecksumForm = (bool, Option<u32>, Option<Vec<u8>>);

fn checksum_forms(path: &Path) -> BTreeMap<String, ChecksumForm> {
    let bytes = fs::read(path).unwrap();
    parsed(&bytes)
        .files()
        .filter(|file| !file.is_directory())
        .filter_map(|file| {
            let keyed = file.encryption.as_ref()?.flags & 0x0002 != 0;
            Some((
                String::from_utf8_lossy(&file.name).into_owned(),
                (
                    keyed,
                    file.data_crc32,
                    file.hash.as_ref().map(|hash| hash.data.clone()),
                ),
            ))
        })
        .collect()
}

/// What a saved archive must keep of its source: encrypted headers, the
/// quick-open record repeating every header, the recovery record, solid
/// mode, the comment as planned and encrypted, each kept file's data, and
/// the form of its checksums.
fn assert_keeps_everything(
    source: &ArchiveSnapshot,
    source_view: Option<&SourceView>,
    path: &Path,
    names: &BTreeMap<String, String>,
    planned_comment: Option<&str>,
) {
    assert_eq!(
        open(path).unwrap_err(),
        ArchiveError::PasswordRequired { entry_id: None },
        "the headers stay encrypted"
    );
    let saved = open_with(path);
    assert_eq!(
        detail(&saved, "Header encryption").as_deref(),
        Some("Yes; names and the list of entries are encrypted")
    );
    for label in ["Version", "Solid", "Recovery record"] {
        assert_eq!(detail(&saved, label), detail(source, label), "{label}");
    }
    assert!(
        detail(&saved, "Content encryption")
            .unwrap()
            .ends_with("AES-256")
    );
    assert_eq!(comment(&saved).as_deref(), planned_comment);
    assert_eq!(
        comment_encrypted(path),
        planned_comment.map(|_| true),
        "a comment under encrypted headers is encrypted"
    );
    let (records, headers) = quick_open(path);
    assert_eq!(
        records, headers,
        "the quick-open record repeats each header"
    );
    assert_eq!(headers.len(), saved.entries.len());

    let before: BTreeMap<String, String> = extract_all(source).into_iter().collect();
    let after: BTreeMap<String, String> = extract_all(&saved).into_iter().collect();
    let expected: BTreeMap<String, String> = names
        .iter()
        .filter_map(|(old, new)| before.get(old).map(|data| (new.clone(), data.clone())))
        .collect();
    assert_eq!(after, expected);
    // RAR writes the checksums of encrypted files plain behind encrypted
    // headers, and a save keeps them so, for the files of a solid archive it
    // packs again too (#505).
    let source_forms = checksum_forms(source.path());
    let saved_forms = checksum_forms(path);
    assert!(!source_forms.is_empty());
    for (old, new) in names {
        if let Some(form) = source_forms.get(old) {
            assert!(
                !form.0,
                "{old}: RAR keys no checksum behind encrypted headers"
            );
            assert_eq!(
                saved_forms.get(new),
                Some(form),
                "{new} in {}",
                path.display()
            );
        }
    }
    let report = test_archive(
        &saved,
        &BTreeSet::new(),
        IntegrityMode::Test,
        &StreamLimits::user_started(),
        &CancellationToken::new(),
        &mut |_| {},
    )
    .unwrap();
    assert_eq!(report.damaged, 0, "{:?}", report.entries);

    if let Some(((_, source_details, _), source_reads_damaged)) = source_view {
        let (listed, details, unrar_comment) = unrar_view(path).unwrap();
        let mut expected: Vec<String> = saved
            .entries
            .iter()
            .map(|entry| entry.name.display.trim_end_matches('/').to_owned())
            .collect();
        expected.sort();
        let mut sorted = listed.clone();
        sorted.sort();
        assert_eq!(sorted, expected, "unrar lb {}", path.display());
        assert_eq!(&details, source_details, "unrar vt {}", path.display());
        assert_eq!(unrar_comment, planned_comment.unwrap_or_default().trim());
        // A comment goes before the files, where RAR 7.23 writes it, and
        // UnRAR then reads no header from the record, of RAR's own archive
        // either.
        if *source_reads_damaged && planned_comment.is_none() {
            assert!(
                unrar_reads_damaged(path, &listed),
                "UnRAR reads the source of {} through its quick-open record, and not it",
                path.display()
            );
        }
    }
}

/// Each source name and the name it has after the edit; a deleted entry is
/// left out.
fn renamed_names(
    snapshot: &ArchiveSnapshot,
    rename: Option<(&str, &str)>,
    deleted: Option<&str>,
) -> BTreeMap<String, String> {
    snapshot
        .entries
        .iter()
        .map(|entry| entry.name.display.clone())
        .filter(|name| Some(name.as_str()) != deleted)
        .map(|name| match rename {
            Some((old, new)) if name == old => (name, new.to_owned()),
            _ => (name.clone(), name),
        })
        .collect()
}

#[test]
fn official_rar_archives_with_encrypted_headers_and_quick_open_can_be_edited() {
    let scratch = Scratch::new();
    for path in fixtures(&scratch) {
        let snapshot = open_with(&path);
        let capabilities = snapshot.capabilities();
        for capability in [
            ArchiveCapability::Delete,
            ArchiveCapability::Rename,
            ArchiveCapability::EditComment,
            ArchiveCapability::SaveCopy,
            ArchiveCapability::ReplaceArchive,
        ] {
            assert!(
                capabilities.supports(capability),
                "{}: {capability:?} {:?}",
                path.display(),
                snapshot.warnings
            );
        }
        assert!(
            !snapshot
                .warnings
                .iter()
                .any(|warning| warning.starts_with("Editing is turned off")),
            "{}: {:?}",
            path.display(),
            snapshot.warnings
        );
    }
}

#[test]
fn a_rename_and_a_delete_keep_header_encryption_and_the_quick_open_record() {
    let scratch = Scratch::new();
    let mut read_through_quick_open = Vec::new();
    for path in fixtures(&scratch) {
        let source = open_with(&path);
        let source_view = source_view(&path);
        if let Some((_, true)) = &source_view {
            read_through_quick_open.push(path.clone());
        }
        let source_comment = comment(&source);
        let name = path.file_name().unwrap().to_string_lossy().into_owned();
        assert_eq!(
            source_comment.as_deref(),
            (name == "services.rar").then_some(COMMENT)
        );

        // A rename into a new file.
        let output = scratch.0.join(format!("renamed-{name}"));
        let renamed = Renames::from([(id(&source, BETA), Arc::from("Quick Open/renamed.txt"))]);
        let saved = save(
            &source,
            edits(&BTreeSet::new(), &renamed, None),
            SaveTarget::NewFile(&output),
        )
        .unwrap_or_else(|error| panic!("{name}: {error}"));
        assert_eq!(saved.report.entries_renamed, 1);
        assert_keeps_everything(
            &source,
            source_view.as_ref(),
            &output,
            &renamed_names(&source, Some((BETA, "Quick Open/renamed.txt")), None),
            source_comment.as_deref(),
        );

        // A delete in place.
        let copy = scratch.0.join(format!("in-place-{name}"));
        fs::copy(&path, &copy).unwrap();
        let in_place = open_with(&copy);
        let removed = BTreeSet::from([id(&in_place, GAMMA)]);
        let saved = save(
            &in_place,
            edits(&removed, &Renames::new(), None),
            SaveTarget::ReplaceSource,
        )
        .unwrap_or_else(|error| panic!("{name}: {error}"));
        assert_eq!(saved.report.entries_removed, 1);
        // The saved document reads on with the password it was opened with.
        assert_eq!(saved.snapshot.entries.len(), source.entries.len() - 1);
        assert!(!extract_all(&saved.snapshot).is_empty());
        assert_keeps_everything(
            &source,
            source_view.as_ref(),
            &copy,
            &renamed_names(&source, None, Some(GAMMA)),
            source_comment.as_deref(),
        );
    }
    // UnRAR reads bare.rar and solid.rar through their quick-open records,
    // so the check above is not empty.
    if std::env::var_os("ARCFORGE_UNRAR").is_some() {
        assert_eq!(
            read_through_quick_open.len(),
            2,
            "{read_through_quick_open:?}"
        );
    }
}

#[test]
fn a_comment_set_changed_or_cleared_under_encrypted_headers_stays_encrypted() {
    let scratch = Scratch::new();
    let files = fixtures(&scratch);
    for (path, text) in [
        // A new comment where there was none.
        (&files[1], Some("Set by ArcForge under encrypted headers.")),
        // Another comment in place of RAR's.
        (&files[0], Some("Changed by ArcForge.")),
        (&files[0], None),
    ] {
        let source = open_with(path);
        let source_view = source_view(path);
        let output = scratch.0.join(format!(
            "comment-{}-{}",
            text.map_or(0, str::len),
            path.file_name().unwrap().to_string_lossy()
        ));
        save(
            &source,
            edits(&BTreeSet::new(), &Renames::new(), Some(text.unwrap_or(""))),
            SaveTarget::NewFile(&output),
        )
        .unwrap();
        if let Some(text) = text {
            // No byte of the comment shows in the file.
            let bytes = fs::read(&output).unwrap();
            assert!(
                !bytes
                    .windows(text.len())
                    .any(|window| window == text.as_bytes()),
                "the comment is written in the clear"
            );
        }
        assert_keeps_everything(
            &source,
            source_view.as_ref(),
            &output,
            &renamed_names(&source, None, None),
            text,
        );
    }
}

#[test]
fn a_canceled_or_failed_save_keeps_the_source() {
    let scratch = Scratch::new();
    let services = fixtures(&scratch).remove(0);
    let folder = scratch.0.join("only");
    fs::create_dir(&folder).unwrap();
    let path = folder.join("source.rar");
    fs::rename(&services, &path).unwrap();
    let original = fs::read(&path).unwrap();
    let before = file_names(&folder);

    // Canceled just before publication, in place and into a new file.
    for into_new in [false, true] {
        let source = open_with(&path);
        let removed = BTreeSet::from([id(&source, GAMMA)]);
        let cancel = CancellationToken::new();
        let hook = cancel.clone();
        rewrite::before_next_publish(move || hook.cancel());
        let output = folder.join("edited.rar");
        let target = if into_new {
            SaveTarget::NewFile(&output)
        } else {
            SaveTarget::ReplaceSource
        };
        let error = save_archive(
            &source,
            edits(&removed, &Renames::new(), None),
            target,
            &StreamLimits::default(),
            &cancel,
        )
        .unwrap_err();
        assert_eq!(error, ArchiveError::Cancelled);
        assert_eq!(fs::read(&path).unwrap(), original);
        assert_eq!(file_names(&folder), before);
    }

    // The written stage loses a byte of its quick-open record, so its
    // read-back fails.
    let source = open_with(&path);
    let removed = BTreeSet::from([id(&source, GAMMA)]);
    rewrite::after_next_write(|stage| {
        use std::io::{Read, Seek, SeekFrom, Write};
        let mut bytes = Vec::new();
        stage.rewind().unwrap();
        stage.read_to_end(&mut bytes).unwrap();
        let archive = parsed(&bytes);
        let service = archive
            .services()
            .find(|service| service.name == b"QO")
            .unwrap();
        let at = service.block.data_range.start as u64;
        stage.seek(SeekFrom::Start(at)).unwrap();
        stage.write_all(&[bytes[at as usize] ^ 0xff]).unwrap();
    });
    let error = save(
        &source,
        edits(&removed, &Renames::new(), None),
        SaveTarget::ReplaceSource,
    )
    .unwrap_err();
    assert!(
        matches!(&error, ArchiveError::InvalidArchive(message) if message.contains("quick-open")),
        "{error:?}"
    );
    assert_eq!(fs::read(&path).unwrap(), original);
    assert_eq!(file_names(&folder), before);
}

#[test]
fn file_encryption_without_encrypted_headers_and_rar4_header_encryption_keep_editing_off() {
    let scratch = Scratch::new();
    for (fixture, password) in [
        ("rar50/password_aes.rar", "password"),
        ("rar15_40/encrypted/rar4_header_encrypted.rar", "password"),
    ] {
        let path = scratch.0.join(Path::new(fixture).file_name().unwrap());
        fs::copy(super::tests::fixture(fixture), &path).unwrap();
        let snapshot = open_archive_with_password(
            &path,
            &FilenamePolicy::default(),
            &ArchiveLimits::default(),
            &CancellationToken::new(),
            Some(&ArchivePassword::new(password.to_owned()).unwrap()),
        )
        .unwrap();
        assert!(
            !snapshot.capabilities().supports(ArchiveCapability::Delete),
            "{fixture}"
        );
        assert!(
            snapshot
                .warnings
                .iter()
                .any(|warning| warning.starts_with("Editing is turned off")
                    && warning.contains("(#49)")),
            "{fixture}: {:?}",
            snapshot.warnings
        );
    }
}
