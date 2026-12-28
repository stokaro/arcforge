//! What the level that the user has opens (#1161). The table of the formats is tested
//! in `level.rs`, and `conformance/tests.rs` opens a file of each format with each
//! level.

use super::*;
use crate::Level;
use crate::archive::source::{OpenRequest, TraversalBudget, TraversalLimits};
use crate::archive::stream::{StreamFormat, StreamWriteOptions};
use crate::archive::tar::TarWriteOptions;

fn open_with(
    level: Level,
    path: &Path,
    open_as: Option<&str>,
) -> Result<ArchiveSnapshot, ArchiveError> {
    let (policy, limits) = (FilenamePolicy::default(), ArchiveLimits::default());
    let budget = TraversalBudget::new(TraversalLimits::default(), &CancellationToken::new());
    let mut request = OpenRequest::new(&policy, &limits, &budget);
    request.level = level;
    request.open_as = open_as;
    builtin_registry().open_request(path, &request)
}

fn needed(result: Result<ArchiveSnapshot, ArchiveError>) -> Option<(String, Level)> {
    match result {
        Ok(_) => None,
        Err(ArchiveError::NeedsLevel { label, level, .. }) => Some((label, level)),
        Err(other) => panic!("{other:?}"),
    }
}

fn named(name: &str, bytes: &[u8]) -> TempArchive {
    let mut file = TempArchive::new(b"");
    file.path = file.directory.join(name);
    fs::write(&file.path, bytes).unwrap();
    file
}

/// `source` as a new archive called `name`.
fn created(source: &Path, name: &str, format: CreateFormat) -> PathBuf {
    let (limits, cancel) = (StreamLimits::default(), CancellationToken::new());
    let inputs =
        plan_new_archive_inputs(&[source.to_owned()], &InputLimits::from(&limits), &cancel)
            .unwrap();
    let destination = source.with_file_name(name);
    let options = CreateOptions {
        format,
        ..CreateOptions::default()
    };
    create_archive(
        &inputs,
        &destination,
        &options,
        &limits,
        &cancel,
        &mut |_| {},
    )
    .unwrap();
    destination
}

fn streams() -> impl Iterator<Item = (StreamFormat, StreamWriteOptions)> {
    StreamFormat::ALL
        .into_iter()
        .filter_map(|format| match CreateFormat::stream(format) {
            Some(CreateFormat::Stream(options)) => Some((format, options)),
            _ => None,
        })
}

/// The stream around a TAR decides, and the stream alone is a tool of its own.
#[test]
fn a_tar_is_free_in_gzip_and_xz_and_not_in_other_streams() {
    let source = named("notes.txt", b"only text\n");
    let tar = |compression| {
        CreateFormat::Tar(TarWriteOptions {
            compression,
            ..TarWriteOptions::default()
        })
    };
    let raw = created(&source.path, "notes.tar", tar(None));
    assert_eq!(needed(open_with(Level::Free, &raw, None)), None);
    for (format, options) in streams() {
        let name = format!("notes.tar.{}", format.extension());
        let packed = created(&source.path, &name, tar(Some(options)));
        assert_eq!(needed(open_with(Level::Pro, &packed, None)), None, "{name}");
        let told = needed(open_with(Level::Free, &packed, None));
        if matches!(format, StreamFormat::Gzip | StreamFormat::Xz) {
            assert_eq!(told, None, "{name}");
        } else {
            let (label, level) = told.unwrap_or_else(|| panic!("{name} opened"));
            assert_eq!(level, Level::Pro, "{name}");
            assert!(label.contains("TAR"), "{name}: {label}");
        }
        let alone = created(
            &source.path,
            &format!("notes.txt.{}", format.extension()),
            CreateFormat::Stream(options),
        );
        assert_eq!(needed(open_with(Level::Pro, &alone, None)), None, "{name}");
        let (_, level) = needed(open_with(Level::Free, &alone, None)).unwrap();
        assert_eq!(level, Level::Pro, "{name}");
    }
}

/// The ZIP in a program that extracts itself is a ZIP. What the program has besides
/// needs a level that looks into programs.
#[test]
fn a_program_with_a_zip_is_the_zip_for_a_level_that_does_not_read_programs() {
    let zip = zip_fixture(&[EntryFixture::stored(b"notes.txt", b"notes")], b"");
    let program = include_bytes!("../../../../../tests/fixtures/object-views/program.bin");
    let file = named("Setup.exe", &[&program[..], &zip.bytes].concat());
    let opened = open_with(Level::Free, &file.path, None).unwrap();
    assert_eq!(opened.capabilities().format.id, "zip");
    // The other reading is not named to somebody who cannot open it.
    let location = opened.location.as_ref().unwrap();
    assert!(location.alternatives(Level::Free).is_empty());
    assert!(!location.alternatives(Level::Ultimate).is_empty());
    let alone = named("Tool.exe", program);
    assert_eq!(
        needed(open_with(Level::Pro, &alone.path, None)).unwrap().1,
        Level::Ultimate
    );
}

/// Quick Look asks before it shows anything, and only a file that ArcForge knows can
/// be above a level.
#[test]
fn a_file_is_known_to_be_above_a_level_before_it_is_opened() {
    let zip = zip_fixture(&[EntryFixture::stored(b"notes.txt", b"notes")], b"");
    let seven = super::sevenz::fixture_bytes(include_str!(
        "../../../../../tests/fixtures/7zip-26.06-solid.hex"
    ));
    let above = |level, name: &str, bytes: &[u8]| {
        let file = named(name, bytes);
        builtin_registry().is_above_level(level, &file.path, &CancellationToken::new())
    };
    assert!(above(Level::Free, "a.7z", &seven));
    assert!(!above(Level::Pro, "a.7z", &seven));
    assert!(!above(Level::Free, "a.zip", &zip.bytes));
    assert!(!above(Level::Free, "a.7z", b"no archive at all"));
    assert!(!above(Level::Free, "a.zip", &zip.bytes[..40]));
}
