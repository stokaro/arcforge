use std::path::PathBuf;

use jiff::tz::TimeZone;
use serde::Deserialize;

use super::evaluate::evaluate_within;
use super::*;
use crate::archive::{
    ArchiveLimits, FilenameChoice, FilenameEncoding, FilenamePolicy, NewFolders, Renames,
    StagedFiles, Utf8Conversions, open_archive, reinterpret,
};

/// The cases the CLI runs too (`apps/arcforge-cli/tests/filters.rs`).
const CASES: &str = include_str!(concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../../tests/fixtures/filter-cases.json"
));

#[derive(Deserialize)]
struct Fixture {
    archive: String,
    entries: Vec<String>,
    cases: Vec<Case>,
    invalid: Vec<Invalid>,
}

#[derive(Deserialize)]
struct Case {
    name: String,
    rules: FilterRules,
    entries: Vec<EntryId>,
    undecided: Vec<EntryId>,
    #[serde(default)]
    partial_folders: usize,
    filename_encoding: Option<String>,
}

#[derive(Deserialize)]
struct Invalid {
    name: String,
    rules: serde_json::Value,
    error: String,
}

fn fixture() -> Fixture {
    serde_json::from_str(CASES).expect("filter cases")
}

/// The archive of the cases, in a file of its own.
struct Archive {
    path: PathBuf,
}

impl Archive {
    fn new() -> Self {
        let bytes: Vec<u8> = fixture()
            .archive
            .as_bytes()
            .chunks(2)
            .map(|pair| u8::from_str_radix(std::str::from_utf8(pair).unwrap(), 16).unwrap())
            .collect();
        let mut random = [0_u8; 8];
        getrandom::fill(&mut random).unwrap();
        let path = std::env::temp_dir().join(format!("arcforge-filter-{random:02x?}.zip"));
        std::fs::write(&path, bytes).unwrap();
        Self { path }
    }

    fn open(&self) -> ArchiveSnapshot {
        open_archive(
            &self.path,
            &FilenamePolicy::default(),
            &ArchiveLimits::default(),
            &CancellationToken::new(),
        )
        .unwrap()
    }
}

impl Drop for Archive {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.path);
    }
}

/// Far from the dates of the fixture, in a zone that is not UTC.
fn clock() -> FilterClock {
    FilterClock::new(
        "2026-12-11T12:00:00Z".parse().unwrap(),
        TimeZone::fixed(jiff::tz::offset(5)),
    )
}

#[derive(Default)]
struct Edits {
    removed: BTreeSet<EntryId>,
    renamed: Renames,
    utf8: Utf8Conversions,
    new_folders: NewFolders,
    files: StagedFiles,
}

impl Edits {
    fn as_edits(&self) -> ArchiveEdits<'_> {
        ArchiveEdits {
            removed: &self.removed,
            renamed: &self.renamed,
            utf8: &self.utf8,
            archive_comment: None,
            new_folders: &self.new_folders,
            files: &self.files,
        }
    }
}

fn run(snapshot: &ArchiveSnapshot, edits: &Edits, rules: &FilterRules) -> FilterSelection {
    filter_archive(
        &FilterProgram::compile(rules).unwrap(),
        snapshot,
        edits.as_edits(),
        &clock(),
        1,
        &CancellationToken::new(),
    )
    .unwrap()
}

fn ids(selection: &FilterSelection) -> Vec<EntryId> {
    selection
        .entries(selection.scope())
        .unwrap()
        .into_iter()
        .collect()
}

fn undecided(selection: &FilterSelection) -> Vec<EntryId> {
    selection
        .undecided()
        .iter()
        .map(|undecided| match undecided.item {
            ArchiveItem::Entry(id) => id,
            _ => panic!("a staged item"),
        })
        .collect()
}

fn text(test: TextTest, value: &str) -> TextRule {
    TextRule {
        test,
        value: value.into(),
        match_case: false,
    }
}

fn glob(value: &str) -> FilterRule {
    FilterRule::Name(text(TextTest::Glob, value))
}

#[test]
fn the_fixture_has_the_entries_its_list_names() {
    let archive = Archive::new();
    let snapshot = archive.open();
    let listed = fixture().entries;
    assert_eq!(snapshot.entries.len(), listed.len());
    for (entry, line) in snapshot.entries.iter().zip(listed) {
        let size = entry.size;
        assert!(line.starts_with(&format!("{}: ", entry.id)), "{line}");
        assert!(line.contains(&format!(" {size} ")), "{line}: {size}");
        assert_eq!(
            line.ends_with("no date"),
            entry.modified_time == ModifiedTime::default(),
            "{line}"
        );
    }
}

#[test]
fn each_case_takes_exactly_its_entries() {
    let archive = Archive::new();
    for case in fixture().cases {
        let mut snapshot = archive.open();
        if let Some(encoding) = &case.filename_encoding {
            snapshot = reinterpret(
                &snapshot,
                &FilenamePolicy {
                    archive: FilenameChoice {
                        encoding: FilenameEncoding::parse(encoding),
                        ..FilenameChoice::default()
                    },
                    ..FilenamePolicy::default()
                },
                &CancellationToken::new(),
            )
            .unwrap();
        }
        let selection = run(&snapshot, &Edits::default(), &case.rules);
        assert_eq!(ids(&selection), case.entries, "{}", case.name);
        assert_eq!(undecided(&selection), case.undecided, "{}", case.name);
        assert_eq!(
            selection.counts().partial_folders,
            case.partial_folders,
            "{}",
            case.name
        );
        let again = FilterRules::from_json(case.rules.to_json().as_bytes());
        assert_eq!(again.as_ref(), Ok(&case.rules), "{}", case.name);
    }
}

#[test]
fn a_wrong_filter_is_an_error_that_names_the_rule() {
    for case in fixture().invalid {
        let bytes = serde_json::to_vec(&case.rules).unwrap();
        for error in [
            FilterRules::from_json(&bytes).unwrap_err(),
            FilterRules::from_value(&case.rules).unwrap_err(),
        ] {
            let error = error.to_string();
            assert!(error.contains(&case.error), "{}: {error}", case.name);
        }
    }
}

/// The example in docs/filters.md is a filter, and an error names a rule
/// the way the page says.
#[test]
fn the_documented_example_is_a_filter() {
    let page = include_str!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../docs/filters.md"
    ));
    let (_, example) = page.split_once("```json\n").expect("an example");
    let (example, _) = example.split_once("```").expect("its end");
    FilterRules::from_json(example.as_bytes()).unwrap();

    let broken = example.replace("^IMG_", "(IMG_");
    let error = FilterRules::from_json(broken.as_bytes()).expect_err("an open group");
    let place = "include.all[2].none[1].name";
    assert!(error.to_string().contains(place), "{error}");
    assert!(page.contains(&format!("`{place}`")));
}

#[test]
fn the_counts_tell_matches_from_the_contents_of_matched_folders() {
    let archive = Archive::new();
    let snapshot = archive.open();
    let selection = run(
        &snapshot,
        &Edits::default(),
        &FilterRules::new(
            FilterRule::Any(vec![glob("build"), glob("*.o"), glob("empty")]),
            None,
        ),
    );
    assert_eq!(
        selection.counts(),
        FilterCounts {
            files: 3,
            // build and build/out without a record, empty and empty/inner.
            folders: 4,
            matched_files: 2,
            matched_folders: 2,
            files_through_folders: 1,
            bytes: 4011,
            unknown_sizes: 0,
            undecided: 1,
            partial_folders: 0,
        }
    );
    assert_eq!(selection.implied_folders(), ["build", "build/out"]);
    let folders: Vec<_> = selection
        .matched_folders()
        .iter()
        .map(|folder| (folder.path.as_str(), folder.contents))
        .collect();
    assert_eq!(folders, [("build", 1), ("empty", 1)]);
}

#[test]
fn a_folder_matched_in_part_is_named_with_what_it_brings() {
    let archive = Archive::new();
    let snapshot = archive.open();
    let selection = run(
        &snapshot,
        &Edits::default(),
        &FilterRules::new(glob("build"), Some(glob("keep.txt"))),
    );
    assert_eq!(ids(&selection), [5, 6]);
    assert_eq!(selection.counts().folders, 0, "nothing is taken whole");
    assert_eq!(
        selection.matched_folders(),
        [MatchedFolder {
            path: "build".into(),
            contents: 2
        }]
    );
}

#[test]
fn rules_see_the_staged_names_files_and_folders() {
    let archive = Archive::new();
    let snapshot = archive.open();
    let mut edits = Edits::default();
    edits.removed.insert(2);
    edits.renamed.insert(0, "docs/read me.txt".into());
    edits.new_folders.insert("docs/new/".into());
    edits.files.copied.insert("copies/guide.txt".into(), 3);
    let everything = run(
        &snapshot,
        &edits,
        &FilterRules::new(FilterRule::Path(text(TextTest::Is, "docs")), None),
    );
    let taken = ids(&everything);
    assert!(taken.contains(&0), "the new name is in docs");
    assert!(!taken.contains(&2), "a removed entry is gone");
    assert!(
        everything
            .items()
            .iter()
            .any(|taken| taken.item == ArchiveItem::NewFolder("docs/new/".into()))
    );
    let guides = run(
        &snapshot,
        &edits,
        &FilterRules::new(glob("guide.txt"), None),
    );
    assert_eq!(ids(&guides), [] as [EntryId; 0]);
    assert_eq!(
        guides.items(),
        [FilteredItem {
            item: ArchiveItem::Copied("copies/guide.txt".into()),
            folder: None
        }]
    );
    let empty = run(
        &snapshot,
        &edits,
        &FilterRules::new(FilterRule::Kind(FilterKind::EmptyFolder), None),
    );
    assert_eq!(empty.counts().folders, 4, "the new folder too");
}

#[test]
fn a_selection_of_an_earlier_state_is_refused() {
    let archive = Archive::new();
    let snapshot = archive.open();
    let selection = run(
        &snapshot,
        &Edits::default(),
        &FilterRules::new(glob("*.o"), None),
    );
    let scope = selection.scope().clone();
    assert!(selection.entries(&scope).is_ok());
    let next = FilterScope::new(&snapshot, scope.generation + 1);
    assert_eq!(selection.entries(&next), Err(ArchiveError::StaleSelection));
    let reopened = FilterScope::new(&archive.open(), scope.generation);
    assert_eq!(
        selection.entries(&reopened),
        Err(ArchiveError::StaleSelection)
    );
}

#[test]
fn a_canceled_run_ends_without_a_result() {
    let archive = Archive::new();
    let snapshot = archive.open();
    let cancel = CancellationToken::new();
    cancel.cancel();
    let result = filter_archive(
        &FilterProgram::compile(&FilterRules::new(glob("*"), None)).unwrap(),
        &snapshot,
        Edits::default().as_edits(),
        &clock(),
        1,
        &cancel,
    );
    assert_eq!(result.unwrap_err(), ArchiveError::Cancelled);
}

#[test]
fn rules_groups_and_candidates_are_bounded() {
    let too_large = |rules| {
        let error = FilterProgram::compile(&rules).unwrap_err();
        assert!(matches!(error, FilterError::TooLarge { .. }), "{error}");
    };
    let names = |count| FilterRule::Any((0..count).map(|_| glob("a")).collect());
    assert!(FilterProgram::compile(&FilterRules::new(names(MAX_FILTER_RULES - 1), None)).is_ok());
    too_large(FilterRules::new(names(MAX_FILTER_RULES), None));
    let mut deep = glob("a");
    for _ in 0..MAX_FILTER_DEPTH {
        deep = FilterRule::All(vec![deep]);
    }
    assert!(FilterProgram::compile(&FilterRules::new(deep.clone(), None)).is_ok());
    too_large(FilterRules::new(FilterRule::All(vec![deep]), None));
    assert!(matches!(
        FilterProgram::compile(&FilterRules::new(glob(&"a".repeat(5000)), None)),
        Err(FilterError::Rule { .. })
    ));
    let program = FilterProgram::compile(&FilterRules::new(glob("*"), None)).unwrap();
    let candidates: Vec<_> = ["a/b/c", "a/d"]
        .into_iter()
        .map(|path| Candidate {
            path: path.into(),
            named: true,
            kind: FilterKind::File,
            size: None,
            modified: ModifiedTime::default(),
        })
        .collect();
    let evaluate = |limit| {
        evaluate_within(
            &program,
            &clock(),
            &candidates,
            limit,
            &CancellationToken::new(),
        )
    };
    assert!(evaluate(4).is_ok(), "two files in two folders");
    assert!(matches!(evaluate(3), Err(ArchiveError::LimitExceeded(_))));
}

#[test]
fn an_expensive_pattern_runs_in_time_linear_in_the_name() {
    // The classic case that never ends with a backtracking engine, and a
    // long name with a large automaton.
    let long = "a".repeat(60_000);
    let path = format!("{long}/{long}");
    for pattern in ["^(a+)+$", "(a|a)*b", r"(a*)*(a*)*b$", r"^(\w+\s?)*[!]$"] {
        let program = FilterProgram::compile(&FilterRules::new(
            FilterRule::Path(text(TextTest::Regex, pattern)),
            None,
        ))
        .unwrap();
        let candidates = [Candidate {
            path: path.as_str().into(),
            named: true,
            kind: FilterKind::File,
            size: None,
            modified: ModifiedTime::default(),
        }];
        let started = std::time::Instant::now();
        evaluate(&program, &clock(), &candidates, &CancellationToken::new()).unwrap();
        // Generous for a debug build on a busy machine: a backtracking
        // engine would need longer than the age of the universe.
        assert!(started.elapsed().as_secs() < 60, "{pattern}");
    }
}

#[test]
fn a_date_is_on_the_clock_and_an_offset_is_not() {
    // 2001-02-03 12:00 in the fixture, which an MS-DOS time records without
    // a zone, so the clock's zone does not matter for a date without one.
    let archive = Archive::new();
    let snapshot = archive.open();
    let takes = |value: &str| {
        let rules = FilterRules::new(
            FilterRule::All(vec![
                glob("README.md"),
                FilterRule::Modified(DateRule {
                    test: DateTest::Before,
                    value: value.into(),
                }),
            ]),
            None,
        );
        !run(&snapshot, &Edits::default(), &rules).is_empty()
    };
    assert!(takes("2001-02-03 12:01"));
    assert!(!takes("2001-02-03 12:00"), "before is strict");
    // Noon at +05:00 is 07:00 UTC.
    assert!(takes("2001-02-03T07:01Z"));
    assert!(!takes("2001-02-03T07:00Z"));
    assert!(!takes("2001-02-03T09:00+02:00"));
}

#[test]
fn no_rule_takes_an_entry_both_for_and_against_a_missing_value() {
    let archive = Archive::new();
    let snapshot = archive.open();
    let rules = [
        FilterRule::Modified(DateRule {
            test: DateTest::OlderThan,
            value: "30d".into(),
        }),
        glob("*.txt"),
        FilterRule::Path(text(TextTest::StartsWith, "docs")),
        FilterRule::Size(SizeRule {
            test: SizeTest::LargerThan,
            value: 10,
        }),
    ];
    for rule in rules {
        let yes = run(
            &snapshot,
            &Edits::default(),
            &FilterRules::new(rule.clone(), None),
        );
        let no = run(
            &snapshot,
            &Edits::default(),
            &FilterRules::new(FilterRule::None(vec![rule.clone()]), None),
        );
        let both: Vec<_> = ids(&yes)
            .into_iter()
            .filter(|id| ids(&no).contains(id))
            .collect();
        assert_eq!(both, [] as [EntryId; 0], "{rule:?}");
        assert_eq!(undecided(&yes), undecided(&no), "{rule:?}");
    }
}
