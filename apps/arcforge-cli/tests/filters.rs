//! Filters on the command line, over the cases the core tests too.

use std::collections::BTreeSet;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use std::sync::atomic::{AtomicU64, Ordering};

use serde_json::{Value, json};

static SEQUENCE: AtomicU64 = AtomicU64::new(0);

struct Fixture {
    folder: PathBuf,
    data: Value,
}

impl Fixture {
    /// The archive of the shared cases.
    fn new() -> Self {
        let folder = std::env::temp_dir().join(format!(
            "arcforge-cli-filters-{}-{}",
            std::process::id(),
            SEQUENCE.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir(&folder).unwrap();
        let data: Value = serde_json::from_str(include_str!(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../tests/fixtures/filter-cases.json"
        )))
        .unwrap();
        let hex = data["archive"].as_str().unwrap();
        let bytes: Vec<_> = (0..hex.len())
            .step_by(2)
            .map(|at| u8::from_str_radix(&hex[at..at + 2], 16).unwrap())
            .collect();
        let fixture = Self { folder, data };
        fs::write(fixture.archive(), bytes).unwrap();
        fixture
    }

    fn path(&self, name: &str) -> PathBuf {
        self.folder.join(name)
    }

    fn archive(&self) -> PathBuf {
        self.path("sample.zip")
    }

    fn rules(&self, rules: &Value) -> String {
        let path = self.path("rules.json");
        fs::write(&path, serde_json::to_vec(rules).unwrap()).unwrap();
        path.to_str().unwrap().to_owned()
    }

    fn file(&self, name: &str, data: &str) {
        let path = self.path(name);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, data).unwrap();
    }
}

impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.folder);
    }
}

fn run(arguments: &[&str], paths: &[&Path]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_afc"))
        .args(arguments)
        .arg("--")
        .args(paths)
        .output()
        .unwrap()
}

fn ok(arguments: &[&str], paths: &[&Path]) -> String {
    let output = run(arguments, paths);
    assert!(
        output.status.success(),
        "{arguments:?}: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8(output.stdout).unwrap()
}

fn json_of(arguments: &[&str], paths: &[&Path]) -> Value {
    serde_json::from_str(&ok(arguments, paths)).unwrap()
}

fn refused(arguments: &[&str], paths: &[&Path], code: i32) -> String {
    let output = run(arguments, paths);
    let error = String::from_utf8(output.stderr).unwrap();
    assert_eq!(output.status.code(), Some(code), "{arguments:?}: {error}");
    assert!(output.stdout.is_empty(), "{arguments:?}");
    error
}

fn ids(entries: &Value) -> Value {
    entries
        .as_array()
        .unwrap()
        .iter()
        .map(|entry| entry["id"].clone())
        .collect()
}

#[test]
fn every_shared_case_takes_the_same_entries_as_the_core() {
    let fixture = Fixture::new();
    let archive = fixture.archive();
    for case in fixture.data["cases"].as_array().unwrap() {
        let name = case["name"].as_str().unwrap();
        let rules = fixture.rules(&case["rules"]);
        let mut ways = vec![vec!["--filter".to_owned(), rules]];
        if let Some(options) = case["options"].as_array() {
            ways.push(
                options
                    .iter()
                    .map(|option| option.as_str().unwrap().to_owned())
                    .collect(),
            );
        }
        for way in ways {
            let mut arguments: Vec<&str> = way.iter().map(String::as_str).collect();
            if let Some(encoding) = case.get("filename_encoding") {
                arguments.extend(["--filename-encoding", encoding.as_str().unwrap()]);
            }
            let affected = json_of(
                &[&["test", "--list-affected", "--json"], &arguments[..]].concat(),
                &[&archive],
            );
            assert_eq!(affected["kind"], "affected", "{name}");
            let data = &affected["data"];
            assert_eq!(ids(&data["entries"]), case["entries"], "{name}: {way:?}");
            assert_eq!(ids(&data["undecided"]), case["undecided"], "{name}");
            assert_eq!(
                data["counts"]["undecided"],
                case["undecided"].as_array().unwrap().len(),
                "{name}"
            );
            let listed = json_of(&[&["list", "--json"], &arguments[..]].concat(), &[&archive]);
            assert_eq!(
                ids(&listed["data"]["entries"]),
                case["entries"],
                "{name}: {way:?}"
            );
        }
    }
}

#[test]
fn a_wrong_rules_file_names_the_file_and_the_rule() {
    let fixture = Fixture::new();
    for case in fixture.data["invalid"].as_array().unwrap() {
        let rules = fixture.rules(&case["rules"]);
        let error = refused(&["list", "--filter", &rules], &[&fixture.archive()], 2);
        let expected = case["error"].as_str().unwrap();
        assert!(error.contains(expected), "{}: {error}", case["name"]);
        assert!(error.contains("rules.json"), "{error}");
    }
    let missing = fixture.path("none.json");
    let error = refused(
        &["list", "--filter", missing.to_str().unwrap()],
        &[&fixture.archive()],
        2,
    );
    assert!(error.contains("could not read"), "{error}");
}

#[test]
fn the_csv_has_the_ids_and_the_folder_that_brought_them() {
    let fixture = Fixture::new();
    let csv = ok(
        &[
            "delete",
            "--include",
            "empty",
            "--include",
            "b.o",
            "--list-affected",
            "--csv",
        ],
        &[&fixture.archive()],
    );
    let rows: Vec<Vec<&str>> = csv.lines().map(|line| line.split(',').collect()).collect();
    assert_eq!(
        rows[0],
        [
            "entry_id",
            "metadata_revision",
            "kind",
            "size",
            "folder",
            "path",
            "raw_name_hex"
        ]
    );
    let chosen: Vec<_> = rows[1..]
        .iter()
        .map(|row| (row[0], row[2], row[3], row[4], row[5]))
        .collect();
    assert_eq!(
        chosen,
        [
            ("6", "file", "10", "", "\"build/out/b.o\""),
            ("11", "directory", "0", "", "\"empty/\""),
            ("12", "directory", "0", "\"empty\"", "\"empty/inner/\""),
        ]
    );
    assert_eq!(rows[1][1].len(), 64);
}

#[test]
fn the_text_says_what_was_taken_and_what_could_not_be_decided() {
    let fixture = Fixture::new();
    let text = ok(
        &[
            "extract",
            "--older-than",
            "30d",
            "--include",
            "no-date.txt",
            "--include",
            "dup.txt",
            "--list-affected",
        ],
        &[&fixture.archive()],
    );
    assert!(text.contains("\n15\t2\t-\tdup.txt\n"), "{text}");
    assert!(
        text.contains("\n1 file and 0 folders, 2 bytes.\n"),
        "{text}"
    );
    assert!(text.contains("\n17\tno date\tno-date.txt\n"), "{text}");
    assert!(text.contains("\n19\tno readable name\t"), "{text}");
    assert!(
        !text.contains("16\t"),
        "the new duplicate stays out: {text}"
    );
}

#[test]
fn a_filtered_delete_removes_exactly_the_listed_entries() {
    let fixture = Fixture::new();
    let archive = fixture.archive();
    let filter = [
        "--include",
        "build",
        "--include",
        "*.log",
        // A save refuses an archive that keeps a link.
        "--include",
        "link",
        "--exclude",
        "keep.txt",
    ];
    let affected = json_of(
        &[&["delete", "--json", "--list-affected"], &filter[..]].concat(),
        &[&archive],
    );
    let taken = ids(&affected["data"]["entries"]);
    assert_eq!(taken, json!([4, 5, 6, 20]));
    let output = fixture.path("smaller.zip");
    let before = json_of(&["list", "--json"], &[&archive]);
    let delete = [
        &["delete", "--json", "--output", output.to_str().unwrap()],
        &filter[..],
    ]
    .concat();
    let result = run(&delete, &[&archive]);
    assert!(result.status.success());
    let note = String::from_utf8(result.stderr).unwrap();
    assert!(
        note.contains("1 entry was left out: the filter needs a value"),
        "{note}"
    );
    let report: Value = serde_json::from_slice(&result.stdout).unwrap();
    assert_eq!(report["data"]["entries_removed"], 4);
    let names = |list: &Value| -> Vec<String> {
        list["data"]["entries"]
            .as_array()
            .unwrap()
            .iter()
            .map(|entry| entry["raw_name_hex"].as_str().unwrap().to_owned())
            .collect()
    };
    let kept: Vec<_> = names(&before)
        .into_iter()
        .enumerate()
        .filter(|(id, _)| !taken.as_array().unwrap().contains(&json!(id)))
        .map(|(_, name)| name)
        .collect();
    assert_eq!(names(&json_of(&["list", "--json"], &[&output])), kept);
}

#[test]
fn a_filter_that_takes_nothing_deletes_nothing_and_fails_a_test() {
    let fixture = Fixture::new();
    let archive = fixture.archive();
    let before = fs::read(&archive).unwrap();
    let none = ["--include", "*.none"];
    let text = ok(
        &[&["delete", "--in-place"], &none[..]].concat(),
        &[&archive],
    );
    assert!(text.contains("no archive was written"), "{text}");
    assert_eq!(fs::read(&archive).unwrap(), before);
    let destination = fixture.path("out");
    for command in [
        vec!["test"],
        vec!["hash"],
        vec!["extract", "--output", destination.to_str().unwrap()],
    ] {
        let error = refused(&[&command[..], &none[..]].concat(), &[&archive], 4);
        assert!(error.contains("the filter takes no entries"), "{error}");
    }
    assert!(!destination.exists());
}

#[test]
fn extract_and_test_use_the_same_entries() {
    let fixture = Fixture::new();
    let archive = fixture.archive();
    let destination = fixture.path("out");
    ok(
        &[
            "extract",
            "--output",
            destination.to_str().unwrap(),
            "--include",
            "build/**",
            "--exclude",
            "b.o",
        ],
        &[&archive],
    );
    let mut found = Vec::new();
    let mut folders = vec![destination.clone()];
    while let Some(folder) = folders.pop() {
        for entry in fs::read_dir(folder).unwrap() {
            let entry = entry.unwrap();
            if entry.file_type().unwrap().is_dir() {
                folders.push(entry.path());
            } else {
                found.push(entry.path().strip_prefix(&destination).unwrap().to_owned());
            }
        }
    }
    found.sort();
    assert_eq!(
        found,
        [
            Path::new("build/out/a.o").to_owned(),
            Path::new("build/out/keep.txt").to_owned()
        ]
    );
    let report = json_of(
        &[
            "test",
            "--json",
            "--include",
            "build/**",
            "--exclude",
            "b.o",
        ],
        &[&archive],
    );
    let tested: BTreeSet<_> = report["data"]["report"]["entries"]
        .as_array()
        .unwrap()
        .iter()
        .map(|entry| entry["entry_id"].as_u64().unwrap())
        .collect();
    assert_eq!(tested, BTreeSet::from([5, 7]));
}

#[test]
fn options_that_do_not_fit_together_are_refused() {
    let fixture = Fixture::new();
    let archive = fixture.archive();
    let rules = fixture.rules(&json!({"version": 1, "include": "everything"}));
    for (arguments, reason) in [
        (
            vec!["delete", "--in-place", "--exclude", "*.txt"],
            "would delete everything else",
        ),
        (
            vec!["test", "--entry", "1", "--include", "*"],
            "'--entry' cannot be combined with '--include'",
        ),
        (
            vec!["list", "--filter", &rules, "--include", "*"],
            "cannot be combined",
        ),
        (
            vec!["list", "--filter", &rules, "--match-case"],
            "cannot be combined",
        ),
        (vec!["list", "--match-case"], "'--match-case' is about"),
        (
            vec!["list", "--gitignore"],
            "unknown option '--gitignore' for 'list'",
        ),
        (vec!["list", "--list-affected"], "needs a filter"),
        (
            vec!["info", "--include", "*"],
            "unknown option '--include' for 'info'",
        ),
        (
            vec!["test", "--csv", "--include", "*"],
            "'--csv' is about the listing of '--list-affected'",
        ),
        (
            vec!["list", "--kind", "socket"],
            "'--kind' takes file, folder, empty-folder, link or special, not 'socket'",
        ),
        (
            vec!["list", "--larger-than", "big"],
            "'--larger-than' does not accept 'big'",
        ),
        (vec!["list", "--older-than", "yesterday"], "enter a date"),
        (
            vec!["list", "--include", "a[b"],
            "the [ at character 2 is not closed",
        ),
        (
            vec!["list", "--older-than", "1d", "--older-than", "2d"],
            "was given more than once",
        ),
        (
            vec!["create", "x.zip", "--list-affected"],
            "'create' shows what it takes with '--dry-run', not with '--list-affected'",
        ),
    ] {
        let error = refused(&arguments, &[&archive], 2);
        assert!(error.contains(reason), "{arguments:?}: {error}");
    }
}

#[test]
fn create_and_update_leave_out_what_the_filter_and_gitignore_do() {
    let fixture = Fixture::new();
    fixture.file("project/.gitignore", "*.o\nbuild/\n");
    for name in [
        "main.c",
        "main.o",
        "notes.md",
        "build/main.c",
        ".git/config",
    ] {
        fixture.file(&format!("project/{name}"), "data");
    }
    let project = fixture.path("project");
    let output = fixture.path("new.zip");
    let output = output.to_str().unwrap();
    let create = [
        "create",
        output,
        "--json",
        "--gitignore",
        "--exclude",
        "*.md",
    ];
    let plan = json_of(&[&create[..], &["--dry-run"]].concat(), &[&project]);
    let reasons: Vec<_> = plan["data"]["plan"]["items"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|item| item["action"] == "skip")
        .map(|item| {
            (
                item["path"].as_str().unwrap(),
                item["reason"]["kind"].as_str().unwrap(),
            )
        })
        .collect();
    for expected in [
        ("project/.git/", "ignored"),
        ("project/build/main.c", "ignored"),
        ("project/main.o", "ignored"),
        ("project/notes.md", "filtered"),
    ] {
        assert!(reasons.contains(&expected), "{expected:?} in {reasons:?}");
    }
    ok(&create, &[&project]);
    let names = || -> Vec<String> {
        json_of(&["list", "--json"], &[Path::new(output)])["data"]["entries"]
            .as_array()
            .unwrap()
            .iter()
            .map(|entry| entry["name"]["display"].as_str().unwrap().to_owned())
            .collect()
    };
    let mut created = names();
    created.sort();
    assert_eq!(
        created,
        ["project/", "project/.gitignore", "project/main.c"]
    );

    fixture.file("project/new.c", "data");
    fixture.file("project/new.o", "data");
    ok(
        &["update", "--in-place", "--gitignore", "--include", "*.c"],
        &[Path::new(output), &project],
    );
    let mut updated = names();
    updated.sort();
    assert_eq!(
        updated,
        [
            "project/",
            "project/.gitignore",
            "project/main.c",
            "project/new.c"
        ]
    );
}
