//! The manifest's own checks, its coverage of providers, records and
//! negative categories, the harness's ability to fail, and the run.

use std::collections::{BTreeMap, BTreeSet};

use super::manifest::{
    Fixture, Manifest, REQUIRED_CATEGORIES, load, repository, sha256, source_bytes,
};
use super::mutate::{Mutation, apply};
use super::readers::{self, Attempt, ReadEntry};
use super::report::{self, Outcome};
use super::run::{Run, compare_tree, read_changed, restored_times};
use crate::archive::source::{TraversalBudget, TraversalLimits};
use crate::archive::stream::StreamFormat;
use crate::archive::support::{PROVIDERS, RECORDS, SupportOperation};
use crate::archive::{ArchiveError, ArchiveLimits, CancellationToken, builtin_registry};

/// The operations a reference fixture runs through.
const FIXTURE_OPERATIONS: [&str; 6] = [
    "detect",
    "list",
    "metadata",
    "read_stream",
    "raw_extract",
    "test",
];

/// The targets `release/targets.json` says ArcForge is released for.
fn release_targets() -> Vec<String> {
    let path = repository().join("release/targets.json");
    let targets: serde_json::Value = serde_json::from_slice(&std::fs::read(path).unwrap()).unwrap();
    targets["targets"]
        .as_array()
        .unwrap()
        .iter()
        .map(|target| target["target"].as_str().unwrap().to_owned())
        .collect()
}

fn operation_names() -> BTreeSet<&'static str> {
    SupportOperation::ALL
        .iter()
        .map(|operation| operation.name())
        .collect()
}

#[test]
fn manifest_inputs_are_pinned_and_well_formed() {
    let manifest = load();
    let operations = operation_names();
    assert!(!manifest.note.is_empty(), "the manifest says what it is");
    let mut ids = BTreeSet::new();
    for fixture in &manifest.fixtures {
        if let Some(generator) = &fixture.creator.generator {
            assert!(
                repository().join(generator).is_file(),
                "{}: {generator}",
                fixture.id
            );
        }
        for item in &fixture.unwritten {
            assert!(
                fixture.entries.iter().any(|entry| entry.path == item.path)
                    && !item.reason.is_empty(),
                "{}: {}",
                fixture.id,
                item.path
            );
        }
        assert!(ids.insert(fixture.id.as_str()), "{} twice", fixture.id);
        let (format, label) = fixture.id.split_once('/').unwrap();
        assert_eq!(
            format, fixture.format,
            "{}: the ID starts with its format",
            fixture.id
        );
        assert!(!label.is_empty() && !label.contains('/'), "{}", fixture.id);
        assert_eq!(
            sha256(&manifest.bytes(fixture)),
            fixture.input_sha256,
            "{}: the source's bytes changed; run scripts/update_conformance_manifest.py",
            fixture.id
        );
        assert!(
            !fixture.expected_by.name.contains("ArcForge"),
            "{}: expectations come from an independent reader",
            fixture.id
        );
        assert!(
            ["verified", "unverified", "not_offered"].contains(&fixture.test.as_str()),
            "{}",
            fixture.id
        );
        // The release check expects a `test` case unless the fixture says
        // Test is not offered, and the runner skips it when the record does
        // not offer Test: both must agree.
        let offers_test =
            crate::archive::support::format_record(&fixture.format).is_some_and(|record| {
                record
                    .status(crate::archive::support::SupportOperation::Test)
                    .offered()
            });
        assert_eq!(
            fixture.test != "not_offered",
            offers_test,
            "{}: `test` is {:?}, and the record of {} offers Test: {offers_test}",
            fixture.id,
            fixture.test,
            fixture.format
        );
        let mut entry_ids = BTreeSet::new();
        for entry in &fixture.entries {
            assert!(
                entry_ids.insert(entry.id),
                "{}: entry {} twice",
                fixture.id,
                entry.id
            );
            assert!(
                ["file", "directory", "symlink", "special"].contains(&entry.kind.as_str()),
                "{}: {}",
                fixture.id,
                entry.path
            );
            assert_eq!(
                entry.is_file(),
                entry.size.is_some() && entry.sha256.is_some(),
                "{}: {} has a size and hash exactly when it is a file",
                fixture.id,
                entry.path
            );
        }
        if let Some(transformed) = &fixture.transformed {
            for member in &transformed.members {
                assert!(
                    fixture
                        .entries
                        .iter()
                        .any(|entry| entry.path == member.member),
                    "{}: {} is not an entry",
                    fixture.id,
                    member.member
                );
            }
        }
    }
    for case in &manifest.negative {
        assert!(ids.insert(case.id.as_str()), "{} twice", case.id);
        manifest.fixture(&case.from);
        assert_eq!(
            case.id,
            format!("{}/{}", case.from, case.category),
            "a negative case is named for its fixture and category"
        );
        assert!(
            REQUIRED_CATEGORIES.contains(&case.category.as_str()),
            "{}: unknown category",
            case.id
        );
        assert!(
            operations.contains(case.expect.operation.as_str()),
            "{}",
            case.id
        );
        assert!(
            case.expect.contained || case.expect.error.is_some() || case.expect.test.is_some(),
            "{}: a negative case names its result",
            case.id
        );
        assert!(
            !case.note.is_empty(),
            "{}: say what the case changes",
            case.id
        );
        let opens = ["detect", "list"].contains(&case.expect.operation.as_str());
        assert_eq!(
            opens && case.expect.error.is_some(),
            case.expect.diagnosis.is_some(),
            "{}: an open that fails names its diagnosis",
            case.id
        );
    }
    for case in &manifest.negative {
        assert_eq!(
            case.source
                .as_deref()
                .map(|source| sha256(&source_bytes(source))),
            case.source_sha256,
            "{}: the source's bytes changed; run scripts/update_conformance_manifest.py",
            case.id
        );
        let expect = &case.expect;
        match expect.operation.as_str() {
            // Which files must fail says that the others must not.
            "read_stream" => assert!(
                expect.error.is_some() && !expect.fails.is_empty(),
                "{}: a read names the files that fail and their error",
                case.id
            ),
            "test" => assert!(
                expect.test.is_some(),
                "{}: a test names its outcome",
                case.id
            ),
            _ => assert!(
                expect.fails.is_empty(),
                "{}: only read_stream and test fail by file",
                case.id
            ),
        }
        assert!(
            expect.changed.is_empty() || expect.operation == "read_stream",
            "{}: only read_stream reads files that the case changes",
            case.id
        );
        assert_eq!(
            expect.contained && expect.operation == "raw_extract",
            !expect.written.is_empty(),
            "{}: an extraction that succeeds names what it writes",
            case.id
        );
    }
    for write in &manifest.writes {
        assert!(ids.insert(write.id.as_str()), "{} twice", write.id);
        // A rewrite is named for its fixture, so a set that names the
        // fixture's cases has the fixture in its digest.
        if let Some(fixture) = &write.fixture {
            assert_eq!(write.id, format!("{fixture}/rewrite"));
            manifest.fixture(fixture);
        }
        assert!(
            write.id.starts_with(&format!("{}/", write.format))
                && write.id.ends_with(&format!("/{}", write.operation)),
            "{}: <format>/<label>/<operation>",
            write.id
        );
        assert!(
            ["create", "rewrite"].contains(&write.operation.as_str()),
            "{}",
            write.id
        );
        assert_eq!(
            write.operation == "create",
            write.create.is_some(),
            "{}",
            write.id
        );
        assert_eq!(
            write.operation == "rewrite",
            write.fixture.is_some(),
            "{}",
            write.id
        );
        assert!(
            !write.readers.is_empty(),
            "{}: name an independent reader",
            write.id
        );
        for reader in &write.readers {
            let (kind, name) = reader.split_once(':').unwrap_or_default();
            assert!(
                ["python", "tool"].contains(&kind) && !name.is_empty(),
                "{}: {reader}",
                write.id
            );
        }
    }
    for item in &manifest.not_applicable {
        assert!(REQUIRED_CATEGORIES.contains(&item.category.as_str()));
        assert!(
            !item.reason.is_empty(),
            "{} {}",
            item.provider,
            item.category
        );
    }
}

/// An exception says which written format no independent reader can read on
/// which release target, and why.
#[test]
fn reader_exceptions_name_a_written_format_a_release_target_and_a_reason() {
    let manifest = load();
    let targets = release_targets();
    let mut seen = BTreeSet::new();
    for item in &manifest.reader_exceptions {
        let name = format!("{} on {}", item.format, item.target);
        assert!(
            manifest
                .writes
                .iter()
                .any(|write| write.format == item.format),
            "{name}: ArcForge does not write that format"
        );
        assert!(targets.contains(&item.target), "{name}: no release target");
        assert!(!item.reason.is_empty(), "{name}");
        assert!(seen.insert(name.clone()), "{name} twice");
    }
}

/// A write without an independent reader that passed is reported, on every
/// target but the excepted ones; an exception that is not needed any more
/// is reported too.
#[test]
fn a_write_without_a_passing_reader_is_reported_unless_excepted() {
    let manifest = load();
    let exception = &manifest.reader_exceptions[0];
    let mut run = Run::new(&manifest);
    let write = manifest
        .writes
        .iter()
        .find(|write| write.format == exception.format)
        .unwrap();
    run.write(write);
    let mut case = run.cases.remove(0);
    let mut unread = |outcome: Option<&'static str>, target: &str| {
        case.independent_reader = outcome.map(|outcome| report::ReaderOutcome {
            name: "UnRAR".into(),
            version: "7.23".into(),
            outcome,
            reason: String::new(),
        });
        report::unread_writes(&manifest, std::slice::from_ref(&case), Some(target)).len()
    };
    let (elsewhere, excepted) = ("aarch64-apple-darwin", exception.target.as_str());
    assert_ne!(elsewhere, excepted);
    assert_eq!(unread(Some("passed"), elsewhere), 0);
    assert_eq!(unread(Some("unavailable"), elsewhere), 1);
    assert_eq!(unread(None, elsewhere), 1);
    assert_eq!(unread(Some("unavailable"), excepted), 0);
    assert_eq!(unread(Some("failed"), excepted), 1);
    assert_eq!(unread(Some("passed"), excepted), 1);
}

/// The lzip trailer ends with the member's own size, and the reader checks
/// it as lzip does.
#[test]
fn the_lzip_reader_refuses_a_wrong_member_size() {
    if readers::python().is_none() {
        return;
    }
    let folder = std::env::temp_dir().join(format!("arcforge-lzip-{}", std::process::id()));
    std::fs::create_dir_all(&folder).unwrap();
    let path = folder.join("text.lz");
    let mut bytes = source_bytes("tests/fixtures/stream-corpus.txt#lzip/text.lz");
    let read = |bytes: &[u8]| {
        std::fs::write(&path, bytes).unwrap();
        readers::read_with(&["python:lzip".into()], &path, None, &folder)
    };
    let before = read(&bytes);
    let member_size = bytes.len() - 8;
    bytes[member_size] ^= 1;
    let after = read(&bytes);
    std::fs::remove_dir_all(&folder).unwrap();
    assert!(matches!(before, Attempt::Read(_)), "{before:?}");
    assert!(matches!(after, Attempt::Refused { .. }), "{after:?}");
}

/// Every provider the application registers, each format it opens, and
/// every record with an offered operation has a reference fixture.
#[test]
fn every_provider_and_format_has_a_reference_fixture() {
    let manifest = load();
    let covered: BTreeSet<(&str, &str)> = manifest
        .fixtures
        .iter()
        .map(|fixture| (fixture.provider.as_str(), fixture.format.as_str()))
        .collect();
    let mut missing = Vec::new();
    for descriptor in builtin_registry().descriptors() {
        for variant in &descriptor.variants {
            if !covered.contains(&(descriptor.id.as_str(), variant.id.as_str())) {
                missing.push(format!("{} {}", descriptor.id, variant.id));
            }
        }
    }
    for record in RECORDS {
        let offered = record
            .operations
            .iter()
            .any(|operation| operation.status.offered());
        if offered && !covered.iter().any(|(_, format)| *format == record.id) {
            missing.push(format!("record {}", record.id));
        }
    }
    for fixture in &manifest.fixtures {
        assert!(
            PROVIDERS
                .iter()
                .any(|provider| provider.id == fixture.provider),
            "{}: no provider record {}",
            fixture.id,
            fixture.provider
        );
        assert!(
            RECORDS.iter().any(|record| record.id == fixture.format),
            "{}: no format record {}",
            fixture.id,
            fixture.format
        );
    }
    assert!(missing.is_empty(), "no reference fixture for {missing:#?}");
}

/// The shared negative cases reach every provider: each answers every
/// category with a case or with the reason it cannot arise.
#[test]
fn every_provider_answers_every_negative_category() {
    let manifest = load();
    let providers: BTreeSet<&str> = manifest
        .fixtures
        .iter()
        .map(|fixture| fixture.provider.as_str())
        .collect();
    let mut missing = Vec::new();
    for provider in &providers {
        for category in REQUIRED_CATEGORIES {
            let cases = manifest
                .negative
                .iter()
                .filter(|case| case.category == category)
                .filter(|case| manifest.fixture(&case.from).provider == *provider)
                .count();
            let exempt = manifest
                .not_applicable
                .iter()
                .any(|item| item.provider == *provider && item.category == category);
            match (cases, exempt) {
                (0, false) => missing.push(format!("{provider} {category}")),
                (1.., true) => panic!("{provider} {category} has cases and an exemption"),
                _ => {}
            }
        }
    }
    for item in &manifest.not_applicable {
        assert!(
            providers.contains(item.provider.as_str()),
            "{}",
            item.provider
        );
    }
    assert!(missing.is_empty(), "no negative case for {missing:#?}");
}

/// What a record offers, the harness runs, or the manifest says why not.
#[test]
fn records_offer_only_operations_the_harness_runs() {
    let manifest = load();
    let mut missing = Vec::new();
    let mut exempted = BTreeSet::new();
    for record in RECORDS {
        for operation in record
            .operations
            .iter()
            .filter(|operation| operation.status.offered())
        {
            let name = operation.operation.name();
            let fixtures = || {
                manifest
                    .fixtures
                    .iter()
                    .filter(|fixture| fixture.format == record.id)
            };
            let run = match name {
                "transformed_export" => fixtures().any(|fixture| fixture.transformed.is_some()),
                "create" | "rewrite" => manifest
                    .writes
                    .iter()
                    .any(|write| write.format == record.id && write.operation == name),
                _ if FIXTURE_OPERATIONS.contains(&name) => fixtures().next().is_some(),
                _ => false,
            };
            let exemption = manifest
                .exemptions
                .iter()
                .find(|item| item.format == record.id && item.operation == name);
            match (run, exemption) {
                (true, Some(_)) => panic!("{} {name} runs and is exempt", record.id),
                (false, None) => missing.push(format!("{} {name}", record.id)),
                (false, Some(_)) => {
                    exempted.insert((record.id, name));
                }
                (true, None) => {}
            }
        }
    }
    for item in &manifest.exemptions {
        assert!(
            !item.reason.is_empty(),
            "{} {}",
            item.format,
            item.operation
        );
        assert!(
            exempted.contains(&(item.format.as_str(), item.operation.as_str())),
            "{} {} is exempt but not offered: remove the exemption",
            item.format,
            item.operation
        );
    }
    assert!(missing.is_empty(), "offered but never run: {missing:#?}");
}

fn failures(run: &Run<'_>) -> Vec<String> {
    run.cases
        .iter()
        .filter(|case| case.outcome == Outcome::Failed)
        .map(|case| format!("{}: {}", case.id, case.problems.join("; ")))
        .collect()
}

/// Every reference fixture through every operation of its provider. The
/// report goes to `ARCFORGE_CONFORMANCE_REPORT` when it is set.
#[test]
fn providers_conform_on_reference_fixtures() {
    let manifest = load();
    let mut run = Run::new(&manifest);
    for fixture in &manifest.fixtures {
        run.positive(fixture);
    }
    for case in &manifest.negative {
        run.negative(case);
    }
    for write in &manifest.writes {
        run.write(write);
    }
    let mut failed = failures(&run);
    failed.extend(report::evidence_without_cases(&run.cases));
    if let Some(path) = report::write(&run.cases) {
        eprintln!("conformance report: {}", path.display());
        if readers::in_ci() {
            failed.extend(report::unread_writes(
                &manifest,
                &run.cases,
                report::target(),
            ));
        }
    }
    assert!(
        failed.is_empty(),
        "{} cases failed:\n{}",
        failed.len(),
        failed.join("\n")
    );
}

/// With the option for it, an extraction sets the time that the list shows, in
/// every format that has one (#1130).
#[test]
fn an_extraction_restores_the_time_that_the_list_shows() {
    let manifest = load();
    let mut formats = BTreeSet::new();
    let mut problems = Vec::new();
    for fixture in &manifest.fixtures {
        match restored_times(&manifest, fixture) {
            Ok(0) => {}
            Ok(_) => {
                formats.insert(fixture.format.as_str());
            }
            Err(problem) => problems.push(format!("{}: {problem}", fixture.id)),
        }
    }
    assert!(problems.is_empty(), "{}", problems.join("\n"));
    for format in [
        "squashfs",
        "ext2",
        "ext3",
        "ext4",
        "ntfs",
        "fat",
        "exfat",
        "hfs",
        "hfsplus",
        "hfsx",
        "apfs",
        "iso9660",
        "udf",
        "cab",
        "arj",
        "ace",
        "arc",
        "lha",
        "installshield-z",
        "stuffit",
        "tnef",
        "zip",
        "wim",
    ] {
        assert!(
            formats.contains(format),
            "{format} is not among {formats:?}"
        );
    }
}

/// Search for a panic: read many copies of each sample with changed bytes, in as many
/// rounds as `ARCFORGE_ROUNDS` says, 5 at a time. The hook sees the threads of the
/// decoders too, whose panic is only an error to the caller, and says where they were.
/// `ARCFORGE_FORMAT` is for one format alone.
#[test]
#[ignore = "search: ARCFORGE_ROUNDS=100 cargo test -p arcforge-core --lib search_for_a_panic -- --ignored"]
fn search_for_a_panic() {
    let number = |name: &str| std::env::var(name).ok()?.parse::<u64>().ok();
    let (first, rounds) = (
        number("ARCFORGE_SEED").unwrap_or(1),
        number("ARCFORGE_ROUNDS").unwrap_or(10),
    );
    let format = std::env::var("ARCFORGE_FORMAT").ok();
    let manifest = load();
    let found = std::sync::Arc::new(std::sync::Mutex::new(BTreeMap::<String, u64>::new()));
    let seen = std::sync::Arc::clone(&found);
    std::panic::set_hook(Box::new(move |panic| {
        let place = panic
            .location()
            .map_or_else(String::new, ToString::to_string);
        // A sample that cannot get its checksums again is read without them.
        if place.contains("conformance") {
            return;
        }
        *seen.lock().unwrap().entry(place).or_default() += 1;
    }));
    let work: Vec<_> = (manifest.fixtures.iter())
        .filter(|fixture| {
            format
                .as_ref()
                .is_none_or(|format| fixture.format == *format)
        })
        .flat_map(|fixture| (first..first + rounds).map(move |seed| (fixture, seed)))
        .collect();
    let next = std::sync::atomic::AtomicUsize::new(0);
    let lost = std::sync::Mutex::new(Vec::new());
    std::thread::scope(|scope| {
        for _ in 0..5 {
            scope.spawn(|| {
                while let Some((fixture, seed)) =
                    work.get(next.fetch_add(1, std::sync::atomic::Ordering::Relaxed))
                {
                    let read =
                        std::panic::AssertUnwindSafe(|| read_changed(&manifest, fixture, *seed));
                    if std::panic::catch_unwind(read).is_err() {
                        lost.lock().unwrap().push(format!("{} {seed}", fixture.id));
                    }
                }
            });
        }
    });
    let _ = std::panic::take_hook();
    eprintln!(
        "{} copies; places: {:#?}",
        work.len(),
        found.lock().unwrap()
    );
    let lost = lost.into_inner().unwrap();
    assert!(lost.is_empty(), "{lost:#?}");
}

/// Another program changes the archive while it is read, or takes it away (#1141). That
/// is what the user is told, and not that the archive is damaged.
#[cfg(unix)]
#[test]
fn an_archive_that_changes_while_it_is_read_is_not_called_damaged() {
    use super::run::{Change, During, read_while};
    use std::sync::atomic::{AtomicUsize, Ordering};
    let manifest = load();
    let mut cases = Vec::new();
    for fixture in &manifest.fixtures {
        for during in [
            During::Open,
            During::Test,
            During::Extract,
            During::Messages,
            During::Preview,
            During::PrivateCopy,
            During::Save,
            During::Convert,
        ] {
            for change in [
                Change::Written,
                Change::Cut,
                Change::Removed,
                Change::Replaced,
            ] {
                // These share their reads with the others.
                let less = matches!(
                    during,
                    During::Messages | During::PrivateCopy | During::Convert
                );
                if less && matches!(change, Change::Cut | Change::Replaced) {
                    continue;
                }
                cases.push((fixture, false, change, during));
                // One that changes before its first read is another file.
                if !fixture.sidecars.is_empty() && !matches!(during, During::Open) {
                    cases.push((fixture, true, change, during));
                }
            }
        }
    }
    let (next, wrong) = (AtomicUsize::new(0), std::sync::Mutex::new(Vec::new()));
    std::thread::scope(|scope| {
        for _ in 0..4 {
            scope.spawn(|| {
                while let Some(&(fixture, beside, change, during)) =
                    cases.get(next.fetch_add(1, Ordering::Relaxed))
                {
                    if let Err(told) = read_while((&manifest, fixture), beside, change, during) {
                        let case = format!("{} {during:?} {change:?} {beside}", fixture.id);
                        wrong.lock().unwrap().push(format!("{case}: {told}"));
                    }
                }
            });
        }
    });
    let mut wrong = wrong.into_inner().unwrap();
    wrong.sort();
    assert!(wrong.is_empty(), "{}\n{}", wrong.len(), wrong.join("\n"));
}

/// Bytes on a disk that fails from its read number `left` on.
#[derive(Debug)]
struct Failing {
    bytes: Vec<u8>,
    left: std::sync::atomic::AtomicUsize,
    identity: crate::archive::source::SourceIdentity,
}

impl crate::archive::source::ReadSource for Failing {
    fn len(&self) -> u64 {
        self.bytes.len() as u64
    }

    fn read_at(&self, offset: u64, buffer: &mut [u8]) -> Result<usize, ArchiveError> {
        use std::sync::atomic::Ordering::Relaxed;
        let left = self
            .left
            .try_update(Relaxed, Relaxed, |left| left.checked_sub(1));
        if left.is_err() {
            return Err(ArchiveError::Io("the disk failed".into()));
        }
        let rest = usize::try_from(offset)
            .ok()
            .and_then(|at| self.bytes.get(at..))
            .unwrap_or_default();
        let count = rest.len().min(buffer.len());
        buffer[..count].copy_from_slice(&rest[..count]);
        Ok(count)
    }

    fn identity(&self) -> &crate::archive::source::SourceIdentity {
        &self.identity
    }

    fn check_unchanged(&self) -> Result<(), ArchiveError> {
        Ok(())
    }
}

/// What a file is depends on what it holds. One that cannot be read is not a file of
/// another kind, whatever read fails.
#[test]
fn a_disk_that_fails_does_not_change_what_a_file_is() {
    use crate::archive::source::{ReadSource, SourceIdentity, detect};
    let (manifest, registry) = (load(), builtin_registry());
    let mut wrong = Vec::new();
    for fixture in &manifest.fixtures {
        let bytes = manifest.bytes(fixture);
        let look = |reads: usize| {
            let source: std::sync::Arc<dyn ReadSource> = std::sync::Arc::new(Failing {
                bytes: bytes.clone(),
                left: reads.into(),
                identity: SourceIdentity { layers: Vec::new() },
            });
            let budget =
                TraversalBudget::new(TraversalLimits::default(), &CancellationToken::new());
            let limits = ArchiveLimits::default();
            detect(registry, &source, &fixture.name, &budget, &limits)
                .map(|found| format!("{:?}", found.interpretations))
        };
        let healthy = look(usize::MAX).unwrap();
        for reads in 0..200 {
            match look(reads) {
                Err(ArchiveError::Io(reason)) if reason.ends_with("the disk failed") => {}
                Ok(found) if found == healthy => break,
                found => wrong.push(format!("{} {reads}: {found:?}", fixture.id)),
            }
        }
    }
    assert!(wrong.is_empty(), "{}\n{}", wrong.len(), wrong.join("\n"));
}

/// Every fixture with every level. What a level does not have is named with the level
/// that has it, and never called damaged or unknown.
#[test]
fn each_format_opens_from_its_level_on() {
    use crate::archive::source::OpenRequest;
    use crate::archive::{ArchiveError, FilenamePolicy};
    use crate::level::{Level, needed, tar_level};
    let (manifest, mut wrong) = (load(), Vec::new());
    for fixture in &manifest.fixtures {
        // Scan for Entries is its own command, and free as the ZIP that it reads.
        if fixture.entry_point == super::manifest::EntryPoint::Scan {
            continue;
        }
        let folder = std::env::temp_dir().join(format!(
            "arcforge-levels-{}-{}",
            std::process::id(),
            fixture.id.replace('/', "-")
        ));
        std::fs::create_dir_all(&folder).unwrap();
        let path = folder.join(&fixture.name);
        std::fs::write(&path, manifest.bytes(fixture)).unwrap();
        for sidecar in &fixture.sidecars {
            std::fs::write(folder.join(&sidecar.name), source_bytes(&sidecar.source)).unwrap();
        }
        let password = fixture
            .password
            .as_deref()
            .map(|text| crate::archive::ArchivePassword::from_utf8(text.into()).unwrap());
        let open = |level: Level| {
            let (policy, limits) = (FilenamePolicy::default(), ArchiveLimits::user_started());
            let budget =
                TraversalBudget::new(TraversalLimits::default(), &CancellationToken::new());
            let mut request = OpenRequest::new(&policy, &limits, &budget);
            request.level = level;
            request.password = password.as_ref();
            if fixture.entry_point == super::manifest::EntryPoint::Explicit {
                request.open_as = Some(&fixture.format);
            }
            builtin_registry().open_request(&path, &request)
        };
        let whole = open(Level::Ultimate).unwrap_or_else(|error| panic!("{}: {error}", fixture.id));
        let layer = whole.location.as_ref().unwrap().current().unwrap();
        // The format that the file is known as, when this is another view of it.
        let around = layer
            .alternatives
            .iter()
            .map(|item| item.format.as_str())
            .filter(|format| matches!(*format, "iso9660" | "udf" | "dmg"));
        let stream = layer.alternatives.iter().find_map(|item| {
            StreamFormat::ALL
                .into_iter()
                .find(|it| it.id() == item.format)
        });
        let expected = match stream {
            Some(stream) if layer.format.starts_with("tar-") => tar_level(stream),
            _ => needed(&layer.format, around),
        };
        for level in Level::ALL {
            let told = open(level);
            let right = match &told {
                // A program that extracts itself is the archive in it for a level that
                // does not read programs.
                Ok(snapshot) if level < expected => {
                    let opened = &snapshot
                        .location
                        .as_ref()
                        .unwrap()
                        .current()
                        .unwrap()
                        .format;
                    let mut others = layer.alternatives.iter();
                    needed(opened, []) <= level && others.any(|item| item.format == *opened)
                }
                Ok(_) => true,
                Err(ArchiveError::NeedsLevel { level: named, .. }) => {
                    level < expected && *named == expected
                }
                Err(_) => false,
            };
            if !right {
                let told = told.map(|snapshot| snapshot.capabilities().format.id.clone());
                wrong.push(format!(
                    "{} {level:?}, not {expected:?}: {told:?}",
                    fixture.id
                ));
            }
        }
        // Some providers keep the source open in the snapshot. Release
        // the reference view before asking Windows to delete its files.
        drop(whole);
        std::fs::remove_dir_all(&folder)
            .unwrap_or_else(|error| panic!("cleaning up {}: {error}", fixture.id));
    }
    assert!(wrong.is_empty(), "{}\n{}", wrong.len(), wrong.join("\n"));
}

/// The harness fails a fixture whose bytes do not match, so a pass means
/// the comparison ran.
#[test]
fn a_wrong_expectation_fails_its_case() {
    let manifest = load();
    let mut fixture = manifest
        .fixtures
        .iter()
        .find(|fixture| fixture.entries.iter().any(|entry| entry.is_file()))
        .unwrap()
        .clone();
    let file = fixture
        .entries
        .iter_mut()
        .find(|entry| entry.is_file())
        .unwrap();
    file.sha256 = Some("0".repeat(64));
    let mut run = Run::new(&manifest);
    run.positive(&fixture);
    let failed: BTreeSet<&str> = run
        .cases
        .iter()
        .filter(|case| case.outcome == Outcome::Failed)
        .map(|case| case.operation.as_str())
        .collect();
    assert!(failed.contains("raw_extract"), "{failed:?}");
    assert!(failed.contains("read_stream"), "{failed:?}");
    assert!(!failed.contains("detect"), "{failed:?}");
}

/// A fixture's sidecars are written beside it and held to their digests:
/// without them, or with other bytes, the fixture fails to open.
#[test]
fn a_fixture_fails_without_its_sidecars_or_with_other_bytes() {
    let manifest = load();
    let fixture = manifest
        .fixtures
        .iter()
        .find(|fixture| !fixture.sidecars.is_empty())
        .unwrap();
    let failed = |fixture: &Fixture| -> BTreeSet<String> {
        let mut run = Run::new(&manifest);
        run.positive(fixture);
        run.cases
            .iter()
            .filter(|case| case.outcome == Outcome::Failed)
            .map(|case| case.operation.clone())
            .collect()
    };
    assert!(failed(fixture).is_empty(), "{}", fixture.id);
    let mut changed = fixture.clone();
    changed.sidecars[0].sha256 = "0".repeat(64);
    assert!(failed(&changed).contains("detect"), "{}", fixture.id);
    let mut alone = fixture.clone();
    alone.sidecars.clear();
    assert!(failed(&alone).contains("detect"), "{}", fixture.id);
}

/// A negative case that expects another error fails.
#[test]
fn a_negative_case_with_another_error_fails() {
    let manifest = load();
    let mut case = manifest
        .negative
        .iter()
        .find(|case| case.expect.error.is_some() && case.expect.operation == "detect")
        .unwrap()
        .clone();
    case.expect.error = Some("no_such_error".into());
    let mut run = Run::new(&manifest);
    run.negative(&case);
    assert_eq!(run.cases[0].outcome, Outcome::Failed);
}

#[test]
fn reseal_leaves_a_sealed_fixture_as_it_was() {
    let manifest = load();
    for (format, id) in [
        ("tar", "tar-pax/pax.tar"),
        ("7z", "7z/7zip-26.06-stored"),
        ("rar5", "rar/rar-6.24-field-notes"),
    ] {
        let bytes = manifest.bytes(manifest.fixture(id));
        let resealed = apply(id, bytes.clone(), &[Mutation::Reseal(format.into())]);
        assert!(resealed == bytes, "{id}: reseal changed a sealed fixture");
    }
}

#[test]
fn mutations_change_only_what_they_name() {
    let bytes = b"abcdefabc".to_vec();
    let cases: [(Mutation, &[u8]); 8] = [
        (Mutation::DropFirst(7), b"bc"),
        (Mutation::Truncate(-2), b"abcdefa"),
        (Mutation::Truncate(3), b"abc"),
        (
            Mutation::CutAt {
                hex: "6162".into(),
                last: true,
            },
            b"abcdef",
        ),
        (Mutation::Flip { offset: -1, xor: 1 }, b"abcdefabb"),
        (
            Mutation::Set {
                offset: 1,
                hex: "5859".into(),
            },
            b"aXYdefabc",
        ),
        (
            Mutation::Insert {
                offset: 0,
                hex: "2e".into(),
            },
            b".abcdefabc",
        ),
        (
            Mutation::Replace {
                from: "abc".into(),
                to: "xyz".into(),
                utf16: false,
                count: 2,
            },
            b"xyzdefxyz",
        ),
    ];
    for (mutation, expected) in cases {
        assert_eq!(
            apply("test", bytes.clone(), std::slice::from_ref(&mutation)),
            expected,
            "{mutation:?}"
        );
    }
}

#[test]
fn a_corpus_member_and_a_hex_set_member_are_read_by_name() {
    let corpus = source_bytes("tests/fixtures/stream-corpus.txt#gzip/no-name.gz");
    assert_eq!(&corpus[..2], [0x1f, 0x8b]);
    let set = source_bytes("tests/fixtures/rar-field-notes.hex");
    assert!(set.starts_with(b"Rar!\x1a\x07\x01\x00"));
}

fn entry(path: &str, kind: &str, content: Option<&str>) -> ReadEntry {
    ReadEntry {
        path: path.into(),
        kind: kind.into(),
        size: content.map(|text| text.len() as u64),
        sha256: content.map(|text| sha256(text.as_bytes())),
    }
}

#[test]
fn tree_comparison_names_each_difference() {
    let expected = vec![
        entry("Notes", "directory", None),
        entry("Notes/a.txt", "file", Some("a")),
        entry("b.txt", "file", Some("b")),
    ];
    // A folder implied by a file inside it counts as present.
    assert!(compare_tree(&expected, &expected[1..]).is_empty());
    let found = vec![
        entry("Notes/a.txt", "file", Some("changed")),
        entry("c.txt", "file", Some("c")),
        entry("Other", "directory", None),
    ];
    let problems = compare_tree(&expected, &found).join("\n");
    for needle in [
        "Notes/a.txt:",
        "file b.txt is missing",
        "unexpected file c.txt",
        "unexpected folder Other",
    ] {
        assert!(problems.contains(needle), "{needle} in {problems}");
    }
}

/// A writer that stores a path twice is caught even when the last entry
/// of that name is the right one.
#[test]
fn tree_comparison_names_a_repeated_path() {
    let expected = vec![
        entry("a.txt", "file", Some("a")),
        entry("Notes", "directory", None),
    ];
    let mut found = expected.clone();
    found.insert(0, entry("a.txt", "file", Some("another")));
    found.push(entry("Notes", "directory", None));
    let problems = compare_tree(&expected, &found).join("\n");
    for needle in [
        "file a.txt is there 2 times",
        "directory Notes is there 2 times",
    ] {
        assert!(problems.contains(needle), "{needle} in {problems:?}");
    }
    // One name for a file and a folder is a repeated path too.
    let found = [&expected[..], &[entry("Notes", "file", Some(""))]].concat();
    assert!(!compare_tree(&expected, &found).is_empty());
}

/// What a case is includes the shared inputs when it archives them, so
/// changing an input changes the digest of every `create` case and of no
/// other.
#[test]
fn a_create_case_is_defined_by_the_inputs_it_archives() {
    let manifest = load();
    let digest = |id: &str, cut: bool| {
        let mut run = Run::new(&manifest);
        if cut {
            let tree = run.raw["inputs"]["tree"].as_array_mut().unwrap();
            assert!(tree.len() > 1);
            tree.truncate(1);
        }
        let write = manifest.writes.iter().find(|write| write.id == id);
        run.write(write.unwrap());
        run.cases.remove(0).case_sha256
    };
    for (id, archives_inputs) in [
        ("zip/manifest-inputs/create", true),
        ("gzip/manifest-inputs/create", true),
        ("zip/cpython-zipfile/rewrite", false),
    ] {
        assert_eq!(
            digest(id, false) != digest(id, true),
            archives_inputs,
            "{id}"
        );
    }
}

/// A read that must fail for one entry fails the case when it fails for
/// the others too: here every entry claims the method that only one does.
#[test]
fn a_read_that_refuses_every_entry_fails_its_case() {
    let manifest = load();
    let mut case = manifest
        .negative
        .iter()
        .find(|case| case.id == "zip/cpython-zipfile/unsupported_method")
        .unwrap()
        .clone();
    let bytes = manifest.bytes(manifest.fixture(&case.from));
    let directory = bytes.windows(4).position(|at| at == b"PK\x01\x02").unwrap();
    // The first entry, hello.txt, at offset 8 of its local header and 10
    // of its central record.
    for offset in [8, directory + 10] {
        case.mutation.push(Mutation::Set {
            offset: i64::try_from(offset).unwrap(),
            hex: "1200".into(),
        });
    }
    let mut run = Run::new(&manifest);
    run.negative(&case);
    assert_eq!(run.cases[0].outcome, Outcome::Failed);
    let problems = run.cases[0].problems.join("\n");
    assert!(problems.contains("hello.txt"), "{problems}");
}

#[test]
fn the_report_carries_the_packaged_evidence_fields() {
    let manifest = load();
    let mut run = Run::new(&manifest);
    run.positive(manifest.fixture("zip/cpython-zipfile"));
    let path = std::env::temp_dir().join(format!(
        "arcforge-conformance-report-{}.json",
        std::process::id()
    ));
    report::write_to(&path, &run.cases);
    let value: serde_json::Value = serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
    std::fs::remove_file(&path).unwrap();
    assert_eq!(value["schema"], report::REPORT_SCHEMA);
    assert_eq!(value["version"], report::REPORT_VERSION);
    assert_eq!(
        value.get("translation").and_then(|value| value.as_str()),
        report::translation()
    );
    // Each evidence set lists the cases it names, so a report that lost one
    // is told apart from a complete one.
    let zip = value["evidence"]
        .as_array()
        .unwrap()
        .iter()
        .find(|set| set["id"] == "zip")
        .unwrap();
    let ids: Vec<&str> = run.cases.iter().map(|case| case.id.as_str()).collect();
    assert_eq!(zip["cases"], serde_json::json!(ids));
    let case = &value["cases"][0];
    for field in [
        "id",
        "provider",
        "format",
        "operation",
        "fixture",
        "input_sha256",
        "creator",
        "case_sha256",
        "outcome",
    ] {
        assert!(!case[field].is_null(), "{field} in {case}");
    }
    assert_eq!(case["id"], "zip/cpython-zipfile/detect");
    let ids: BTreeMap<&str, &str> = run
        .cases
        .iter()
        .map(|case| (case.id.as_str(), case.operation.as_str()))
        .collect();
    let operations = operation_names();
    for (id, operation) in ids {
        assert!(operations.contains(operation), "{id}");
        assert!(id.contains(&format!("/{operation}")), "{id}");
    }
}

/// A derived fixture changes its parent's bytes, never another file's.
#[test]
fn derived_fixtures_name_an_existing_parent() {
    let manifest: Manifest = load();
    for fixture in manifest
        .fixtures
        .iter()
        .filter(|fixture| fixture.from.is_some())
    {
        let parent = manifest.fixture(fixture.from.as_deref().unwrap());
        assert_eq!(parent.source, fixture.source, "{}", fixture.id);
    }
}
