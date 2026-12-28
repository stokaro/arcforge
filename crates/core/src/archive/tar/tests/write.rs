//! Creating TAR archives and saving edits to them.

use std::collections::BTreeSet;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, SystemTime};

use super::super::super::free_space::{FREE_SPACE_RESERVE, test_space};
use super::super::super::stream::{StreamFormat, StreamWriteOptions};
use super::super::super::{
    ArchiveCapability, ArchiveEdits, ArchiveError, ArchiveLimits, ArchiveSnapshot,
    CancellationToken, CreateFormat, CreateOptions, ExtractionLimits, ExtractionSelection,
    ExtractionStatus, InputLimits, NO_STAGED_FILES, NewArchiveInputs, Renames, SaveTarget,
    SavedArchive, StreamLimits, Utf8Conversions, check_creation_options, create_archive,
    entry_properties, extract_archive, plan_new_archive_inputs, preview_entry, save_archive,
};
use super::super::pax::PaxRecord;
use super::super::{TarVariant, TarWriteOptions, rewrite};
use super::fixtures::{Folder, Header, Magic, Raw, open, tree};

pub(super) fn plan(sources: &[PathBuf]) -> NewArchiveInputs {
    plan_new_archive_inputs(
        sources,
        &InputLimits::from(&StreamLimits::default()),
        &CancellationToken::new(),
    )
    .expect("plan the inputs")
}

pub(super) fn tar_options(variant: TarVariant, compression: Option<StreamFormat>) -> CreateOptions {
    CreateOptions {
        format: CreateFormat::Tar(TarWriteOptions {
            variant,
            compression: compression.map(|format| StreamWriteOptions {
                format,
                level: format.default_level().unwrap(),
            }),
        }),
        ..CreateOptions::default()
    }
}

/// A folder with nested folders, an empty file, a name outside ASCII and,
/// when asked, a path longer than USTAR holds.
pub(super) fn sample(folder: &Folder, long: bool) -> PathBuf {
    let root = folder.path("Field Notes");
    fs::create_dir_all(root.join("days/late")).unwrap();
    fs::write(root.join("readings.csv"), b"time,depth\n".repeat(700)).unwrap();
    fs::write(root.join("days/late/empty.txt"), b"").unwrap();
    fs::write(root.join("Привет, мир.txt"), "日本語\n").unwrap();
    let noise: Vec<u8> = (0..70_000_u32)
        .map(|value| (value.wrapping_mul(2_654_435_761) >> 13) as u8)
        .collect();
    fs::write(root.join("days/noise.bin"), noise).unwrap();
    if long {
        let deep = root.join("x".repeat(120)).join("y".repeat(150));
        fs::create_dir_all(deep.parent().unwrap()).unwrap();
        fs::write(&deep, b"deep").unwrap();
    }
    // A time with a fraction of a second, which only a PAX extended header
    // keeps.
    let time = SystemTime::UNIX_EPOCH + Duration::new(1_700_000_000, 123_456_789);
    fs::File::options()
        .write(true)
        .open(root.join("readings.csv"))
        .unwrap()
        .set_modified(time)
        .unwrap();
    root
}

fn create(
    folder: &Folder,
    source: &Path,
    name: &str,
    options: &CreateOptions,
) -> Result<super::super::super::CreatedArchive, ArchiveError> {
    create_archive(
        &plan(&[source.to_path_buf()]),
        &folder.path(name),
        options,
        &StreamLimits::default(),
        &CancellationToken::new(),
        &mut |_| {},
    )
}

fn extract_all(snapshot: &ArchiveSnapshot, output: &Path) {
    let report = extract_archive(
        snapshot,
        &ExtractionSelection::All,
        output,
        &ExtractionLimits::default(),
        &CancellationToken::new(),
        &mut |_| {},
    )
    .unwrap();
    assert_eq!(report.status, ExtractionStatus::Completed);
}

fn detail(snapshot: &ArchiveSnapshot, name: &str, label: &str) -> Option<String> {
    let entry = snapshot
        .entries
        .iter()
        .find(|entry| entry.name.display == name)
        .unwrap_or_else(|| panic!("no entry {name}"));
    entry_properties(snapshot, entry)
        .format_details
        .into_iter()
        .find(|detail| detail.label == label)
        .map(|detail| detail.value)
}

#[test]
fn new_archives_in_every_variant_and_compression_read_back() {
    let folder = Folder::new();
    let short = sample(&folder, false);
    let long_folder = Folder::new();
    let long = sample(&long_folder, true);
    let mut cases = vec![
        (TarVariant::Ustar, None, &short, "ustar.tar"),
        (TarVariant::Gnu, None, &long, "gnu.tar"),
        (TarVariant::Pax, None, &long, "pax.tar"),
    ];
    for format in StreamFormat::ALL
        .into_iter()
        .filter(|format| format.writes())
    {
        cases.push((TarVariant::Pax, Some(format), &long, ""));
    }
    for (variant, compression, source, name) in cases {
        let options = tar_options(variant, compression);
        let name = if name.is_empty() {
            format!("pax.{}", options.format.extension())
        } else {
            name.to_owned()
        };
        let created = create(&folder, source, &name, &options)
            .unwrap_or_else(|_| panic!("{name}: archive creation failed"));
        assert_eq!(created.report.format, variant.id(), "{name}");
        let report_path = folder.path(&format!("report-{name}"));
        let CreateFormat::Tar(tar) = &options.format else {
            unreachable!()
        };
        let (report, warnings) = crate::archive::inputs::tape::with_small_pages(|| {
            super::super::create_tar_report(
                std::slice::from_ref(source),
                &report_path,
                tar,
                false,
                &StreamLimits::default(),
                &CancellationToken::new(),
                &mut |_| {},
            )
        })
        .unwrap_or_else(|error| panic!("{name} with a paged plan: {error:?}"));
        assert_eq!(report.files, created.report.files);
        assert!(warnings.is_empty());
        if compression.is_none() {
            assert_eq!(
                fs::read(&report_path).unwrap(),
                fs::read(folder.path(&name)).unwrap()
            );
        }
        let restored = folder.path(&format!("report-{name}-out"));
        extract_all(&open(&report_path).unwrap(), &restored);
        assert_eq!(tree(&restored.join("Field Notes")), tree(source), "{name}");
        let snapshot = open(&folder.path(&name)).unwrap();
        assert_eq!(snapshot.capabilities().format.id, variant.id(), "{name}");
        // Brotli records no check of its data, so a save could not tell a
        // damaged source; editing is off for it.
        assert_eq!(
            snapshot
                .capabilities()
                .supports(ArchiveCapability::SaveCopy),
            compression != Some(StreamFormat::Brotli),
            "{name}"
        );
        let output = folder.path(&format!("{name}-out"));
        extract_all(&snapshot, &output);
        assert_eq!(tree(&output.join("Field Notes")), tree(source), "{name}");
        // Every variant keeps whole seconds of a member USTAR holds; PAX
        // keeps the fraction only in an extended header the member has
        // anyway (pax_writes_an_extended_header_only_where_ustar_falls_short).
        let exact = detail(&snapshot, "Field Notes/readings.csv", "Modified (exact)");
        assert_eq!(exact, None, "{name}");
    }
}

/// The members of a raw TAR in order: each name with the records of the
/// extended header before it, if any, and the time of its own header.
fn members_with_records(bytes: &[u8]) -> Vec<(String, Option<String>, u64)> {
    let field = |block: &[u8], at: usize, length: usize| {
        let text = std::str::from_utf8(&block[at..at + length]).unwrap();
        u64::from_str_radix(text.trim_matches(['\0', ' ']), 8).unwrap()
    };
    let mut members = Vec::new();
    let mut records = None;
    let mut at = 0;
    while bytes[at..at + 512].iter().any(|&byte| byte != 0) {
        let block = &bytes[at..at + 512];
        let size = field(block, 124, 12) as usize;
        let data = &bytes[at + 512..at + 512 + size];
        let text = |bytes: &[u8]| {
            let end = bytes
                .iter()
                .position(|&byte| byte == 0)
                .unwrap_or(bytes.len());
            String::from_utf8_lossy(&bytes[..end]).into_owned()
        };
        if block[156] == b'x' {
            assert!(records.is_none(), "two extended headers in a row");
            records = Some(String::from_utf8(data.to_vec()).unwrap());
        } else {
            let prefix = text(&block[345..500]);
            let name = text(&block[..100]);
            let name = if prefix.is_empty() {
                name
            } else {
                format!("{prefix}/{name}")
            };
            members.push((name, records.take(), field(block, 136, 12)));
        }
        at += 512 + size.div_ceil(512) * 512;
    }
    members
}

#[test]
fn pax_writes_an_extended_header_only_where_ustar_falls_short() {
    let folder = Folder::new();
    let root = folder.path("Short");
    fs::create_dir_all(root.join("days")).unwrap();
    let deep = root.join("x".repeat(90)).join("y".repeat(150));
    fs::create_dir_all(deep.parent().unwrap()).unwrap();
    let fraction = SystemTime::UNIX_EPOCH + Duration::new(1_700_000_000, 123_456_789);
    let before_1970 = SystemTime::UNIX_EPOCH - Duration::from_secs(86_400);
    let files = [
        (root.join("a.txt"), fraction),
        (root.join("days/b.txt"), fraction),
        (root.join("Привет.txt"), fraction),
        (deep.clone(), fraction),
        (root.join("old.txt"), before_1970),
    ];
    for (path, time) in &files {
        fs::write(path, b"data").unwrap();
        fs::File::options()
            .write(true)
            .open(path)
            .unwrap()
            .set_modified(*time)
            .unwrap();
    }
    // What the file system kept of the fraction: NTFS keeps 100 ns.
    let kept = fs::metadata(root.join("a.txt"))
        .unwrap()
        .modified()
        .unwrap()
        .duration_since(SystemTime::UNIX_EPOCH)
        .unwrap()
        .subsec_nanos();
    let exact = format!("1700000000.{kept:09}");
    let exact = exact.trim_end_matches('0');
    let created = create(
        &folder,
        &root,
        "short.tar",
        &tar_options(TarVariant::Pax, None),
    )
    .unwrap();
    assert_eq!(created.report.format, TarVariant::Pax.id());
    let members = members_with_records(&fs::read(folder.path("short.tar")).unwrap());
    let deep_name = format!("Short/{}/{}", "x".repeat(90), "y".repeat(150));
    for (name, records, seconds) in &members {
        let records = records.as_deref();
        match name.as_str() {
            // The first member has one, so the archive reads back as PAX.
            "Short/" => {
                assert!(
                    records.is_some_and(|text| text.contains(" mtime=")),
                    "{name}"
                );
            }
            // USTAR holds these: whole seconds, no extended header.
            "Short/a.txt" | "Short/days/b.txt" => {
                assert_eq!(records, None, "{name}");
                assert_eq!(*seconds, 1_700_000_000, "{name}");
            }
            "Short/days/" => assert_eq!(records, None, "{name}"),
            // A name USTAR cannot hold, and with it the exact time.
            "Short/Привет.txt" => {
                let records = records.unwrap();
                assert!(records.contains(" path=Short/Привет.txt\n"), "{records}");
                assert!(records.contains(&format!(" mtime={exact}\n")), "{records}");
            }
            "Short/old.txt" => {
                let records = records.unwrap();
                assert!(records.contains(" mtime=-86400\n"), "{records}");
                assert!(!records.contains(" path="), "{records}");
            }
            _ if name.ends_with('/') && name.starts_with("Short/xxx") => {
                assert_eq!(records, None, "{name}");
            }
            _ => {
                let records = records.unwrap_or_else(|| panic!("{name}: no extended header"));
                assert!(
                    records.contains(&format!(" path={deep_name}\n")),
                    "{records}"
                );
                assert!(records.contains(&format!(" mtime={exact}\n")), "{records}");
            }
        }
    }
    assert_eq!(members.len(), 8, "{members:?}");
    // It reads back as PAX, with the exact time where it was kept.
    let snapshot = open(&folder.path("short.tar")).unwrap();
    assert_eq!(snapshot.capabilities().format.id, TarVariant::Pax.id());
    assert_eq!(detail(&snapshot, "Short/a.txt", "Modified (exact)"), None);
    assert!(
        detail(&snapshot, "Short/Привет.txt", "Modified (exact)")
            .is_some_and(|time| time.contains(&exact["1700000000".len()..])),
        "{:?}",
        detail(&snapshot, "Short/Привет.txt", "Modified (exact)")
    );
    let output = folder.path("out");
    extract_all(&snapshot, &output);
    assert_eq!(tree(&output.join("Short")), tree(&root));
}

#[test]
fn ustar_refuses_what_it_cannot_hold_before_choosing_a_file() {
    let folder = Folder::new();
    let source = sample(&folder, true);
    let error = check_creation_options(
        &plan(std::slice::from_ref(&source)),
        &tar_options(TarVariant::Ustar, None),
        false,
        &StreamLimits::default(),
        &CancellationToken::new(),
    )
    .unwrap_err();
    assert!(
        matches!(&error, ArchiveError::InputUnavailable { reason, .. } if reason.contains("choose PAX or GNU")),
        "{error:?}"
    );
    let error = create(
        &folder,
        &source,
        "long.tar",
        &tar_options(TarVariant::Ustar, None),
    )
    .unwrap_err();
    assert!(
        matches!(error, ArchiveError::InputUnavailable { .. }),
        "ustar must refuse a path it cannot represent"
    );
    assert!(!folder.path("long.tar").exists());
}

#[test]
fn creation_canceled_or_out_of_space_leaves_no_file() {
    let folder = Folder::new();
    let source = sample(&folder, false);
    let cancel = CancellationToken::new();
    cancel.cancel();
    let error = create_archive(
        &plan(std::slice::from_ref(&source)),
        &folder.path("canceled.tar.gz"),
        &tar_options(TarVariant::Pax, Some(StreamFormat::Gzip)),
        &StreamLimits::default(),
        &cancel,
        &mut |_| {},
    )
    .unwrap_err();
    assert_eq!(error, ArchiveError::Cancelled);
    assert!(!folder.path("canceled.tar.gz").exists());

    let _space = test_space::set(FREE_SPACE_RESERVE + 1024);
    let error = create(
        &folder,
        &source,
        "full.tar.gz",
        &tar_options(TarVariant::Pax, Some(StreamFormat::Gzip)),
    )
    .unwrap_err();
    assert!(
        matches!(error, ArchiveError::InsufficientSpace { .. }),
        "the creation must report insufficient space"
    );
    assert!(!folder.path("full.tar.gz").exists());
    let names: Vec<_> = fs::read_dir(folder.path("."))
        .unwrap()
        .map(|item| item.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    assert!(
        names.iter().all(|name| !name.starts_with(".arcforge-save")),
        "{names:?}"
    );
}

static NO_CONVERSIONS: Utf8Conversions = Utf8Conversions::new();

fn edits<'a>(removed: &'a BTreeSet<u64>, renamed: &'a Renames) -> ArchiveEdits<'a> {
    ArchiveEdits {
        removed,
        renamed,
        utf8: &NO_CONVERSIONS,
        archive_comment: None,
        new_folders: &super::super::super::editing::NO_NEW_FOLDERS,
        files: &NO_STAGED_FILES,
    }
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
        .unwrap_or_else(|| panic!("no entry {name}"))
        .id
}

fn names(snapshot: &ArchiveSnapshot) -> Vec<String> {
    snapshot
        .entries
        .iter()
        .map(|entry| entry.name.display.clone())
        .collect()
}

/// A PAX archive with what a save must keep: owners, an extended
/// attribute, an ACL, a record nobody interprets, a GNU long name, a hard
/// link and a symbolic link.
fn rich_archive() -> Vec<u8> {
    let mut raw = Raw::default();
    raw.directory(Magic::Ustar, "./docs/");
    raw.pax(
        b'x',
        &[
            PaxRecord::new("mtime", "1700000000.5"),
            PaxRecord::new("SCHILY.xattr.user.tag", "blue"),
            PaxRecord::new("SCHILY.acl.access", "user::rw-,group::r--,other::r--"),
            PaxRecord::new("VENDOR.private", "kept as is"),
            PaxRecord::new("uname", "алиса"),
        ],
    );
    raw.file(Magic::Ustar, "./docs/report.txt", b"the report\n");
    raw.file(Magic::Ustar, "./docs/drop.txt", b"to be deleted\n");
    let long = format!("./docs/{}", "n".repeat(130));
    raw.gnu_long(b'L', long.as_bytes());
    raw.header(&Header::new(Magic::Gnu, &long.as_bytes()[..100], b'0', 5));
    raw.data(b"long\n");
    raw.link(b'1', "./docs/hard.txt", "./docs/report.txt");
    raw.link(b'2', "./docs/soft", "report.txt");
    raw.end()
}

fn gzip(bytes: &[u8]) -> Vec<u8> {
    use std::io::Write;
    let mut encoder = flate2::GzBuilder::new()
        .filename("rich.tar")
        .mtime(1_700_000_000)
        .write(Vec::new(), flate2::Compression::default());
    encoder.write_all(bytes).unwrap();
    encoder.finish().unwrap()
}

#[test]
fn a_save_keeps_every_member_byte_for_byte_and_renames_only_names() {
    let raw = rich_archive();
    for (name, bytes) in [("rich.tar", raw.clone()), ("rich.tar.gz", gzip(&raw))] {
        let folder = Folder::new();
        let path = folder.write(name, &bytes);
        let source = open(&path).unwrap();
        assert_eq!(source.capabilities().format.id, "tar-gnu", "{name}");
        let removed = BTreeSet::from([id(&source, "docs/drop.txt")]);
        let renamed = Renames::from([(
            id(&source, "docs/report.txt"),
            Arc::<str>::from("docs/final report.txt"),
        )]);
        let output = folder.path(&format!("saved-{name}"));
        let saved = save(
            &source,
            edits(&removed, &renamed),
            SaveTarget::NewFile(&output),
        )
        .unwrap_or_else(|error| panic!("{name}: {error}"));
        assert_eq!(saved.report.entries_removed, 1);
        assert_eq!(saved.report.entries_renamed, 1);
        let reopened = open(&output).unwrap();
        assert_eq!(
            names(&reopened),
            [
                "docs/",
                "docs/final report.txt",
                &format!("docs/{}", "n".repeat(130)),
                "docs/hard.txt",
                "docs/soft",
            ],
            "{name}"
        );
        let renamed_file = "docs/final report.txt";
        assert_eq!(
            detail(&reopened, renamed_file, "Other PAX records").as_deref(),
            Some("VENDOR.private"),
            "{name}"
        );
        assert_eq!(
            detail(&reopened, renamed_file, "Owner").as_deref(),
            detail(&source, "docs/report.txt", "Owner").as_deref(),
            "{name}"
        );
        assert!(detail(&reopened, renamed_file, "ACLs").is_some(), "{name}");
        assert_eq!(
            detail(&reopened, renamed_file, "Modified (exact)"),
            detail(&source, "docs/report.txt", "Modified (exact)"),
            "{name}"
        );
        // The hard link follows its renamed file.
        let extracted = folder.path(&format!("{name}-out"));
        extract_all(&reopened, &extracted);
        assert_eq!(
            fs::read(extracted.join("docs/hard.txt")).unwrap(),
            b"the report\n"
        );
        assert_eq!(
            fs::read(extracted.join("docs/final report.txt")).unwrap(),
            b"the report\n"
        );
        if name == "rich.tar" {
            // Members the save did not rename are the same bytes.
            let written = fs::read(&output).unwrap();
            let long_member = &raw[1536 + 2048..1536 + 2048 + 2048];
            assert!(
                written
                    .windows(long_member.len())
                    .any(|window| window == long_member),
                "the long-name member is copied as it is"
            );
        } else {
            let details = super::super::super::archive_properties(
                &reopened,
                &BTreeSet::new(),
                &BTreeSet::new(),
                &CancellationToken::new(),
            )
            .unwrap()
            .format_details;
            assert!(
                details
                    .iter()
                    .any(|detail| detail.label == "Stored name" && detail.value == "rich.tar"),
                "{details:?}"
            );
            // What the stream does not keep is said in the policy the save
            // reports and the review shows.
            let summary = saved.report.metadata_policy.unwrap().summary;
            assert!(
                summary.contains("name, time, comment, extra field, operating system"),
                "{summary}"
            );
            assert!(summary.contains("the XZ check type"), "{summary}");
            assert!(
                summary.contains("The review lists every other change"),
                "{summary}"
            );
        }
    }
}

#[test]
fn deleting_a_file_a_hard_link_reads_is_refused() {
    let folder = Folder::new();
    let path = folder.write("rich.tar", &rich_archive());
    let source = open(&path).unwrap();
    let removed = BTreeSet::from([id(&source, "docs/report.txt")]);
    let error = save(
        &source,
        edits(&removed, &Renames::new()),
        SaveTarget::NewFile(&folder.path("out.tar")),
    )
    .unwrap_err();
    assert!(
        matches!(&error, ArchiveError::Unsupported(message) if message.contains("hard link")),
        "{error:?}"
    );
    assert!(!folder.path("out.tar").exists());
    let removed = BTreeSet::from([id(&source, "docs/report.txt"), id(&source, "docs/hard.txt")]);
    save(
        &source,
        edits(&removed, &Renames::new()),
        SaveTarget::NewFile(&folder.path("out.tar")),
    )
    .unwrap();
}

#[test]
fn a_ustar_rename_must_fit_its_headers() {
    let mut raw = Raw::default();
    raw.file(Magic::Ustar, "short.txt", b"short");
    let folder = Folder::new();
    let path = folder.write("plain.tar", &raw.end());
    let source = open(&path).unwrap();
    assert_eq!(source.capabilities().format.id, "tar-ustar");
    let long = format!("{}/{}", "d".repeat(200), "f".repeat(101));
    let renamed = Renames::from([(0, Arc::<str>::from(long.as_str()))]);
    let error = save(
        &source,
        edits(&BTreeSet::new(), &renamed),
        SaveTarget::NewFile(&folder.path("out.tar")),
    )
    .unwrap_err();
    assert!(
        matches!(&error, ArchiveError::Unsupported(message) if message.contains("USTAR")),
        "{error:?}"
    );
    let fits = format!("{}/{}", "d".repeat(150), "f".repeat(90));
    let renamed = Renames::from([(0, Arc::<str>::from(fits.as_str()))]);
    let saved = save(
        &source,
        edits(&BTreeSet::new(), &renamed),
        SaveTarget::NewFile(&folder.path("out.tar")),
    )
    .unwrap();
    assert_eq!(names(&saved.snapshot), [fits]);
    assert_eq!(saved.snapshot.capabilities().format.id, "tar-ustar");
}

#[test]
fn a_pax_rename_to_a_long_unicode_name_gets_a_path_record() {
    let folder = Folder::new();
    let source_folder = sample(&folder, false);
    let created = create(
        &folder,
        &source_folder,
        "new.tar.xz",
        &tar_options(TarVariant::Pax, Some(StreamFormat::Xz)),
    )
    .unwrap();
    let source = created.snapshot;
    let new_name = format!("Field Notes/{}.csv", "данные".repeat(15));
    let renamed = Renames::from([(
        id(&source, "Field Notes/readings.csv"),
        Arc::<str>::from(new_name.as_str()),
    )]);
    let saved = save(
        &source,
        edits(&BTreeSet::new(), &renamed),
        SaveTarget::ReplaceSource,
    )
    .unwrap();
    assert!(names(&saved.snapshot).contains(&new_name));
    let reopened = open(&folder.path("new.tar.xz")).unwrap();
    assert!(names(&reopened).contains(&new_name));
    assert_eq!(
        detail(&reopened, &new_name, "Name stored in").as_deref(),
        Some("PAX path record")
    );
}

/// Save with a hook just before publication, and return the source's
/// bytes before and after, the folder's files and the error.
fn interrupted(
    compressed: bool,
    hook: impl FnOnce(&Path, &CancellationToken) + 'static,
) -> (Vec<u8>, Vec<u8>, Vec<String>, ArchiveError) {
    let folder = Folder::new();
    let raw = rich_archive();
    let bytes = if compressed { gzip(&raw) } else { raw };
    let only = folder.path("only");
    fs::create_dir(&only).unwrap();
    let path = only.join("source.tar");
    fs::write(&path, &bytes).unwrap();
    let source = open(&path).unwrap();
    let removed = BTreeSet::from([id(&source, "docs/drop.txt")]);
    let cancel = CancellationToken::new();
    let hook_path = path.clone();
    let hook_cancel = cancel.clone();
    rewrite::before_next_publish(move || hook(&hook_path, &hook_cancel));
    let error = save_archive(
        &source,
        edits(&removed, &Renames::new()),
        SaveTarget::ReplaceSource,
        &StreamLimits::default(),
        &cancel,
    )
    .unwrap_err();
    let mut files: Vec<_> = fs::read_dir(&only)
        .unwrap()
        .map(|item| item.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    files.sort();
    (bytes, fs::read(&path).unwrap(), files, error)
}

/// A saved TAR's session is stamped once no handle that wrote the file is
/// open. Windows updates a file's last write time when the last handle
/// that wrote it closes: one still open when the save returned, after the
/// stamp, would move that time, and the next read of the saved archive
/// would fail as changed. The pause before publication puts such a close
/// in a later tick of the clock.
#[test]
fn a_saved_tar_is_stamped_after_the_handles_that_wrote_it_close() {
    let raw = rich_archive();
    for (name, bytes, in_place) in [
        ("rich.tar", raw.clone(), false),
        ("rich.tar.gz", gzip(&raw), true),
    ] {
        let folder = Folder::new();
        let path = folder.write(name, &bytes);
        let source = open(&path).unwrap();
        let removed = BTreeSet::from([id(&source, "docs/drop.txt")]);
        let output = folder.path("saved.tar");
        let target = if in_place {
            SaveTarget::ReplaceSource
        } else {
            SaveTarget::NewFile(&output)
        };
        rewrite::before_next_publish(|| std::thread::sleep(Duration::from_millis(50)));
        let saved = save(&source, edits(&removed, &Renames::new()), target).unwrap();
        let preview = preview_entry(
            &saved.snapshot,
            id(&saved.snapshot, "docs/report.txt"),
            &ArchiveLimits::default(),
            &CancellationToken::new(),
        )
        .unwrap_or_else(|error| panic!("{name}: {error}"));
        assert_eq!(preview.bytes, b"the report\n", "{name}");
    }
}

#[test]
fn cancellation_and_a_changed_source_before_publication_leave_the_source() {
    for compressed in [false, true] {
        let (original, after, files, error) = interrupted(compressed, |_, cancel| cancel.cancel());
        assert_eq!(error, ArchiveError::Cancelled);
        assert_eq!(after, original);
        assert_eq!(files, ["source.tar"]);

        let (mut original, after, files, error) = interrupted(compressed, |path, _| {
            let mut bytes = fs::read(path).unwrap();
            bytes.extend_from_slice(b"appended");
            fs::write(path, bytes).unwrap();
        });
        assert_eq!(error, ArchiveError::SourceChanged);
        original.extend_from_slice(b"appended");
        assert_eq!(after, original);
        assert_eq!(files, ["source.tar"]);
    }
}

/// A save reports the entries it writes and then reads back, raw or
/// compressed, and Stop at either step publishes nothing and leaves no
/// stage beside the source.
#[test]
fn a_save_reports_the_entries_it_writes_and_reads_back_and_stops_at_each_step() {
    use std::sync::Mutex;

    use super::super::super::{WorkPhase, WorkProgressSink, save_archive_with_progress};

    for compressed in [false, true] {
        let folder = Folder::new();
        let raw = rich_archive();
        let bytes = if compressed { gzip(&raw) } else { raw };
        let path = folder.write("source.tar", &bytes);
        let source = open(&path).unwrap();
        let removed = BTreeSet::from([id(&source, "docs/drop.txt")]);
        let output = folder.path("edited.tar");
        let seen = Arc::new(Mutex::new(Vec::new()));
        let sink = {
            let seen = Arc::clone(&seen);
            WorkProgressSink::new(move |sample| seen.lock().unwrap().push(sample))
        };
        let saved = save_archive_with_progress(
            &source,
            edits(&removed, &Renames::new()),
            SaveTarget::NewFile(&output),
            &StreamLimits::user_started(),
            &CancellationToken::new(),
            &sink,
        )
        .unwrap();
        let total = saved.snapshot.entries.len() as u64;
        assert_eq!(total, source.entries.len() as u64 - 1);
        let seen = seen.lock().unwrap();
        let mut phases = Vec::new();
        for sample in seen.iter() {
            assert_eq!(sample.total, total, "{compressed}: {sample:?}");
            assert!(sample.done <= sample.total, "{compressed}: {sample:?}");
            if phases.last() != Some(&sample.phase) {
                phases.push(sample.phase);
            }
        }
        assert_eq!(
            phases,
            [WorkPhase::Writing, WorkPhase::CheckingWritten],
            "{compressed}"
        );
        drop(seen);
        fs::remove_file(&output).unwrap();

        for phase in [WorkPhase::Writing, WorkPhase::CheckingWritten] {
            let cancel = CancellationToken::new();
            let sink = {
                let cancel = cancel.clone();
                WorkProgressSink::new(move |sample| {
                    if sample.phase == phase {
                        cancel.cancel();
                    }
                })
            };
            let error = save_archive_with_progress(
                &source,
                edits(&removed, &Renames::new()),
                SaveTarget::NewFile(&output),
                &StreamLimits::user_started(),
                &cancel,
                &sink,
            )
            .unwrap_err();
            assert_eq!(error, ArchiveError::Cancelled, "{compressed}: {phase:?}");
            assert_eq!(fs::read(&path).unwrap(), bytes, "{compressed}: {phase:?}");
            let left: Vec<_> = fs::read_dir(&folder.0)
                .unwrap()
                .map(|item| item.unwrap().file_name().to_string_lossy().into_owned())
                .collect();
            assert_eq!(left, ["source.tar"], "{compressed}: {phase:?}");
        }
    }
}

#[test]
fn a_full_disk_while_saving_leaves_the_source() {
    for compressed in [false, true] {
        let folder = Folder::new();
        let raw = rich_archive();
        let bytes = if compressed { gzip(&raw) } else { raw };
        let path = folder.write("source.tar", &bytes);
        let source = open(&path).unwrap();
        let removed = BTreeSet::from([id(&source, "docs/drop.txt")]);
        let _space = test_space::set(FREE_SPACE_RESERVE + 100);
        let error = save(
            &source,
            edits(&removed, &Renames::new()),
            SaveTarget::ReplaceSource,
        )
        .unwrap_err();
        assert!(
            matches!(error, ArchiveError::InsufficientSpace { .. }),
            "{error:?}"
        );
        assert_eq!(fs::read(&path).unwrap(), bytes);
        // No stage is left beside the source.
        let names: Vec<_> = fs::read_dir(folder.path("."))
            .unwrap()
            .map(|item| item.unwrap().file_name().to_string_lossy().into_owned())
            .collect();
        assert_eq!(names, ["source.tar"], "compressed: {compressed}");
    }
}

#[test]
fn a_source_replaced_before_saving_is_not_read() {
    let folder = Folder::new();
    let path = folder.write("source.tar", &rich_archive());
    let source = open(&path).unwrap();
    let mut other = Raw::default();
    other.file(Magic::Ustar, "other.txt", b"another archive");
    let replacement = other.end();
    fs::write(&path, &replacement).unwrap();
    let removed = BTreeSet::from([id(&source, "docs/drop.txt")]);
    let error = save(
        &source,
        edits(&removed, &Renames::new()),
        SaveTarget::ReplaceSource,
    )
    .unwrap_err();
    assert_eq!(error, ArchiveError::SourceChanged);
    assert_eq!(fs::read(&path).unwrap(), replacement);
}

#[test]
fn editing_is_off_when_a_save_would_lose_trailing_data() {
    let mut bytes = rich_archive();
    bytes.extend_from_slice(b"not part of the archive");
    let folder = Folder::new();
    let path = folder.write("trailing.tar", &bytes);
    let source = open(&path).unwrap();
    assert!(!source.capabilities().supports(ArchiveCapability::SaveCopy));
    assert!(
        source
            .warnings
            .iter()
            .any(|warning| warning.starts_with("Editing is turned off")),
        "trailing data must disable editing"
    );
}

/// Padding after the end marker is zeros, however long: a tape or disk
/// image pads to its block. Only the first 1 MiB used to be read, and a
/// longer tail turned editing off (#543); the whole tail is read now, and a
/// byte that is not zero at its end still turns editing off. The tail is a
/// hole in a sparse file.
#[test]
fn a_long_tail_of_zeros_after_the_end_marker_keeps_editing_on() {
    let folder = Folder::new();
    let tail = 8 << 20;
    let zeros = folder.write("zeros.tar", &rich_archive());
    let file = fs::OpenOptions::new().write(true).open(&zeros).unwrap();
    file.set_len(file.metadata().unwrap().len() + tail).unwrap();
    let opened = |path: &Path| {
        super::super::super::open_archive(
            path,
            &super::super::super::FilenamePolicy::default(),
            &ArchiveLimits::user_started(),
            &CancellationToken::new(),
        )
        .unwrap()
    };
    let source = opened(&zeros);
    assert!(
        source.capabilities().supports(ArchiveCapability::SaveCopy),
        "{:?}",
        source.warnings
    );
    let output = folder.path("saved.tar");
    let removed = BTreeSet::from([id(&source, "docs/drop.txt")]);
    save(
        &source,
        edits(&removed, &Renames::new()),
        SaveTarget::NewFile(&output),
    )
    .unwrap();
    assert_eq!(opened(&output).entries.len(), source.entries.len() - 1);

    let mut bytes = fs::read(&zeros).unwrap();
    *bytes.last_mut().unwrap() = 1;
    let data = folder.write("data.tar", &bytes);
    let source = opened(&data);
    assert!(!source.capabilities().supports(ArchiveCapability::SaveCopy));
}

/// A TAR is written in Zstandard at each of its levels (#380): one frame
/// with a content checksum and no content size, which reads back.
#[test]
fn a_zstd_tar_is_written_at_each_level() {
    let folder = Folder::new();
    let source = sample(&folder, false);
    let mut frames = Vec::new();
    for level in StreamFormat::Zstd.levels().unwrap() {
        let options = CreateOptions {
            format: CreateFormat::Tar(TarWriteOptions {
                variant: TarVariant::Pax,
                compression: Some(StreamWriteOptions {
                    format: StreamFormat::Zstd,
                    level,
                }),
            }),
            ..CreateOptions::default()
        };
        let name = format!("level-{level}.tar.zst");
        create(&folder, &source, &name, &options)
            .unwrap_or_else(|_| panic!("{name}: archive creation failed"));
        let bytes = fs::read(folder.path(&name)).unwrap();
        assert_eq!(bytes[..4], [0x28, 0xb5, 0x2f, 0xfd], "{name}");
        assert_eq!(bytes[4], 0x04, "{name}: a checksum and no content size");
        frames.push(bytes);
        let snapshot = open(&folder.path(&name)).unwrap();
        assert_eq!(
            snapshot.capabilities().format.id,
            TarVariant::Pax.id(),
            "{name}"
        );
        let output = folder.path(&format!("{name}-out"));
        extract_all(&snapshot, &output);
        assert_eq!(tree(&output.join("Field Notes")), tree(&source), "{name}");
    }
    // Each level is its own encoder setting. Which is smallest depends on
    // the data: on this sample's noise, level 2 writes more than level 1.
    assert!(
        frames[0] != frames[1] && frames[1] != frames[2] && frames[0] != frames[2],
        "each level writes its own frame"
    );
}

#[test]
fn a_saved_copy_keeps_both_suffixes_of_a_compressed_tar() {
    use super::super::split_name;
    assert_eq!(split_name("notes.tar.gz"), ("notes", "tar.gz"));
    assert_eq!(split_name("Field.Notes.TAR.XZ"), ("Field.Notes", "TAR.XZ"));
    assert_eq!(split_name("notes.tgz"), ("notes", "tgz"));
    assert_eq!(split_name("notes.tar"), ("notes", "tar"));
    assert_eq!(split_name("notes"), ("notes", "tar"));
    assert_eq!(split_name(".tar.gz"), (".tar", "gz"));
    assert_eq!(split_name("старт.tar.zst"), ("старт", "tar.zst"));
}

#[test]
fn a_legacy_encoded_archive_takes_only_ascii_new_names() {
    let mut raw = Raw::default();
    raw.header(&Header::new(Magic::Ustar, b"caf\xe9.txt", b'0', 4));
    raw.data(b"cafe");
    raw.file(Magic::Ustar, "plain.txt", b"plain");
    let folder = Folder::new();
    let path = folder.write("legacy.tar", &raw.end());
    let source = open(&path).unwrap();
    let plain = id(&source, "plain.txt");
    let renamed = Renames::from([(plain, Arc::<str>::from("naïve.txt"))]);
    let error = save(
        &source,
        edits(&BTreeSet::new(), &renamed),
        SaveTarget::NewFile(&folder.path("out.tar")),
    )
    .unwrap_err();
    assert!(
        matches!(&error, ArchiveError::Unsupported(message) if message.contains("legacy encoding")),
        "{error:?}"
    );
    assert!(!folder.path("out.tar").exists());
    let renamed = Renames::from([(plain, Arc::<str>::from("simple.txt"))]);
    let saved = save(
        &source,
        edits(&BTreeSet::new(), &renamed),
        SaveTarget::NewFile(&folder.path("out.tar")),
    )
    .unwrap();
    assert!(names(&saved.snapshot).contains(&"simple.txt".to_owned()));
    // The legacy name is copied as its bytes.
    let written = fs::read(folder.path("out.tar")).unwrap();
    assert_eq!(&written[..8], b"caf\xe9.txt");
}

#[test]
fn each_variant_states_what_it_holds() {
    use super::super::super::metadata_policy::MetadataOperation;
    use super::super::super::support::{SupportOperation, support_report};

    let descriptor = super::super::TarProvider::descriptor_static();
    let created = |id: &str| {
        descriptor
            .variants
            .iter()
            .find(|variant| variant.id == id)
            .unwrap()
            .metadata_policies
            .iter()
            .find(|policy| policy.operation == MetadataOperation::Create)
            .unwrap()
            .summary
    };
    let report = support_report();
    let record = |id: &str, operation: SupportOperation| {
        report
            .formats
            .iter()
            .find(|format| format.record.id == id)
            .unwrap()
            .record
            .operations
            .iter()
            .find(|record| record.operation == operation)
            .unwrap()
            .note
    };
    for text in [
        created("tar-ustar"),
        record("tar-ustar", SupportOperation::Create),
    ] {
        for limit in [
            "255 bytes",
            "link targets up to 100 bytes",
            "8 GiB",
            "1970 to 2242",
            "whole seconds",
        ] {
            assert!(text.contains(limit), "{limit}: {text}");
        }
    }
    for text in [
        created("tar-gnu"),
        record("tar-gnu", SupportOperation::Create),
    ] {
        assert!(text.contains("any name, link target and size"), "{text}");
        assert!(text.contains("whole seconds"), "{text}");
    }
    for text in [
        created("tar-pax"),
        record("tar-pax", SupportOperation::Create),
    ] {
        assert!(text.contains("any name, link target and size"), "{text}");
        assert!(text.contains("nanosecond"), "{text}");
    }
    assert!(record("tar-ustar", SupportOperation::Rewrite).contains("231 in a star header"));
    assert!(record("tar-pax", SupportOperation::Rewrite).contains("PAX path record"));
    assert!(record("tar-gnu", SupportOperation::Rewrite).contains("GNU long-name record"));
}

#[test]
fn compressed_tar_preflight_charges_only_fresh_reads_to_the_decode_budget() {
    use crate::archive::begin_stream;
    let folder = Folder::new();
    let input = folder.write(
        "note.txt",
        &b"measure the compressed header read".repeat(4096),
    );
    let cancel = CancellationToken::new();
    for (name, format, reads_headers) in [
        ("archive.tar.xz", StreamFormat::Xz, false),
        ("archive.tar.zst", StreamFormat::Zstd, true),
    ] {
        let created = create(
            &folder,
            &input,
            name,
            &tar_options(TarVariant::Pax, Some(format)),
        )
        .unwrap();
        let limits = StreamLimits::user_started();
        let mut stream = begin_stream(&created.snapshot, &limits, &cancel).unwrap();
        stream.preflight_entries(&mut [0].into_iter()).unwrap();
        let header_bytes = stream.totals().bytes_read;
        // Opening XZ already walked the block headers. Zstandard checks
        // every frame during extraction preflight.
        assert_eq!(header_bytes > 0, reads_headers, "{name}");
        stream.finish().unwrap();

        let fresh = open(&folder.path(name)).unwrap();
        let limits = StreamLimits {
            max_read_bytes: header_bytes,
            ..limits
        };
        let mut stream = begin_stream(&fresh, &limits, &cancel).unwrap();
        stream.preflight_entries(&mut [0].into_iter()).unwrap();
        assert_eq!(stream.totals().bytes_read, header_bytes, "{name}");
        let mut payload = Vec::new();
        let result = stream.copy_entry(0, &mut payload, &mut |_| {});
        assert!(
            matches!(result, Err(ArchiveError::LimitExceeded(_))),
            "{name}"
        );
        assert!(payload.is_empty(), "{name}");
    }
}

#[test]
fn positioned_reads_hold_the_published_file_after_creation() {
    let folder = Folder::new();
    let source = folder.write("notes.txt", b"first");
    let created = create(
        &folder,
        &source,
        "notes.tar",
        &tar_options(TarVariant::Ustar, None),
    )
    .unwrap();
    let limits = ArchiveLimits::default();
    let cancel = CancellationToken::new();
    let snapshot = created.snapshot;
    let reads = snapshot.positioned_reads(&limits, &cancel).unwrap();
    let reader = reads.open(0, &limits, &cancel).unwrap().unwrap();
    assert_eq!(reader.read_at(0, 5, &limits, &cancel).unwrap(), b"first");
    let path = folder.path("notes.tar");
    let modified = fs::metadata(&path).unwrap().modified().unwrap();
    let mut bytes = fs::read(&path).unwrap();
    let start = bytes.windows(5).position(|part| part == b"first").unwrap();
    bytes[start..start + 5].copy_from_slice(b"later");
    std::thread::sleep(Duration::from_millis(20));
    fs::write(&path, bytes).unwrap();
    fs::File::options()
        .write(true)
        .open(&path)
        .unwrap()
        .set_times(fs::FileTimes::new().set_modified(modified))
        .unwrap();
    assert_eq!(
        reader.read_at(0, 5, &limits, &cancel),
        Err(ArchiveError::SourceChanged)
    );
}

#[test]
fn report_only_keeps_the_session_out_of_selected_folders() {
    use crate::archive::inputs::tape::{Tape, with_small_pages};
    use crate::archive::temporary::{process_session, use_process_root};

    // Session configuration is process-wide. Do not disturb parallel tests.
    const CHILD: &str = "ARCFORGE_TEST_TAR_SESSION";
    if std::env::var_os(CHILD).is_none() {
        let run = std::process::Command::new(std::env::current_exe().unwrap())
            .args([
                "--exact",
                "archive::tar::tests::write::report_only_keeps_the_session_out_of_selected_folders",
                "--nocapture",
            ])
            .env(CHILD, "1")
            .output()
            .unwrap();
        assert!(run.status.success(), "{run:?}");
        assert!(
            String::from_utf8_lossy(&run.stdout).contains("1 passed"),
            "{run:?}"
        );
        return;
    }
    let dir = Folder::new();
    let source = dir.path("input");
    fs::create_dir(&source).unwrap();
    fs::write(source.join("a"), b"a").unwrap();
    fs::write(source.join("b"), b"b").unwrap();
    let sources = [source];
    let private = sources[0].join("sessions");
    use_process_root(private.clone());
    let path = dir.path("created.tar");
    with_small_pages(|| {
        super::super::create_tar_report(
            &sources,
            &path,
            &TarWriteOptions::default(),
            false,
            &StreamLimits::default(),
            &CancellationToken::new(),
            &mut |_| {},
        )
    })
    .unwrap();
    assert!(path.is_file());
    assert!(!private.exists());

    // A changed setting does not move a live session. Both locations matter.
    let live = process_session().unwrap();
    let other = dir.path("other");
    fs::create_dir(&other).unwrap();
    use_process_root(other.join("new"));
    assert!(!Tape::<String>::for_sources(&sources).can_spill());
    assert!(!Tape::<String>::for_sources(&[other]).can_spill());
    drop(live);
    assert!(Tape::<String>::for_sources(&sources).can_spill());
}

#[test]
fn report_only_checks_each_tar_byte_once_without_reopening_a_document() {
    for compression in [None, Some(StreamFormat::Gzip)] {
        let folder = Folder::new();
        let source = sample(&folder, true);
        let options = tar_options(TarVariant::Pax, compression);
        let CreateFormat::Tar(tar) = &options.format else {
            unreachable!()
        };
        let reference = folder.path("reference.tar");
        let archive = create(&folder, &source, "reference.tar", &options).unwrap();
        let written = archive.report.bytes_written;
        let output = folder.path("report.tar");
        let run = |read_limit| {
            super::super::create_tar_report(
                std::slice::from_ref(&source),
                &output,
                tar,
                false,
                &StreamLimits {
                    max_read_bytes: read_limit,
                    ..StreamLimits::default()
                },
                &CancellationToken::new(),
                &mut |_| {},
            )
        };
        assert!(matches!(
            run(written - 1),
            Err(ArchiveError::LimitExceeded(_))
        ));
        assert!(!output.exists());
        // Recognition reads the first block. The stream header (when
        // present) is counted independently from payload verification.
        let header = if let Some(format) = compression {
            let mut file = fs::File::open(&reference).unwrap();
            let meter = super::super::ReadMeter::default();
            super::super::outer_facts(
                &mut file,
                format,
                &meter,
                &ArchiveLimits::user_started(),
                &CancellationToken::new(),
                &mut |_| {},
            )
            .unwrap()
            .1
        } else {
            0
        };
        let (report, warnings) = run(written + 512 + header)
            .unwrap_or_else(|e| panic!("{compression:?} verification: {e:?}"));
        assert!(warnings.is_empty());
        assert_eq!(report.files, archive.report.files);
        assert_eq!(report.folders, archive.report.folders);
        assert_eq!(report.bytes_written, written);
        assert_eq!(fs::read(&output).unwrap(), fs::read(&reference).unwrap());
    }
}

#[test]
fn report_only_respects_destination_and_input_error_order() {
    let dir = Folder::new();
    let output = dir.path("out.tar");
    let missing = dir.path("missing");
    let name = dir.path(&"a".repeat(110));
    fs::write(&name, "cannot use a USTAR name this long").unwrap();
    let run = || {
        super::super::create_tar_report(
            &[name.clone(), missing.clone()],
            &output,
            &TarWriteOptions {
                variant: TarVariant::Ustar,
                compression: None,
            },
            false,
            &StreamLimits::default(),
            &CancellationToken::new(),
            &mut |_| {},
        )
    };
    fs::write(&output, "existing").unwrap();
    assert!(matches!(run(), Err(ArchiveError::DestinationExists(_))));
    assert_eq!(fs::read(&output).unwrap(), b"existing");
    fs::remove_file(&output).unwrap();
    assert!(matches!(run(), Err(ArchiveError::InputUnavailable { .. })));
    assert!(!output.exists());
}

#[test]
fn report_only_time_limit_includes_input_inspection() {
    let dir = Folder::new();
    let output = dir.path("out.tar");
    let error = super::super::create_tar_report(
        &[dir.path("missing")],
        &output,
        &TarWriteOptions::default(),
        false,
        &StreamLimits {
            operation_timeout: Duration::ZERO,
            ..StreamLimits::default()
        },
        &CancellationToken::new(),
        &mut |_| {},
    )
    .unwrap_err();
    assert!(matches!(error, ArchiveError::LimitExceeded(_)), "{error:?}");
    assert!(!output.exists());
}

#[cfg(unix)]
#[test]
fn report_only_spilled_link_warnings_match_a_review_in_archive_order() {
    use std::os::unix::fs::symlink;
    let dir = Folder::new();
    let source = dir.path("src");
    fs::create_dir(&source).unwrap();
    fs::create_dir(source.join("dir")).unwrap();
    for (name, target) in [
        ("a", "missing-z"),
        ("b", "last"),
        ("c", "dir"),
        ("d", "missing-a"),
        ("e", "../.."),
        ("f", "missing-z"),
        ("g", "last"),
        ("h", "c"),
    ] {
        symlink(target, source.join(name)).unwrap();
    }
    fs::write(source.join("last"), "included").unwrap();
    let sources = [source];
    let expected = plan(&sources).preview().warnings();
    assert_eq!(expected.len(), 4);
    let output = dir.path("links.tar");
    let (_, actual) = super::super::super::inputs::tape::with_small_pages(|| {
        super::super::create_tar_report(
            &sources,
            &output,
            &TarWriteOptions::default(),
            false,
            &StreamLimits::default(),
            &CancellationToken::new(),
            &mut |_| {},
        )
    })
    .unwrap();
    assert_eq!(actual, expected);
}
