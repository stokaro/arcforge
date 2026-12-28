//! Files from disk that a filter or a `.gitignore` file leaves out.

use super::add_files::{actions, no_edits, pairs, save_plan, timed, write_file};
use super::*;

/// A folder of its own for the files of a test.
struct TempFiles(TempArchive);

impl TempFiles {
    fn new() -> Self {
        Self(TempArchive::new(b""))
    }

    fn path(&self, name: &str) -> PathBuf {
        self.0.directory.join("files").join(name)
    }
}

pub(super) fn rules(json: serde_json::Value) -> InputFilter {
    let rules = FilterRules::from_value(&json).unwrap();
    InputFilter {
        program: Some(FilterProgram::compile(&rules).unwrap()),
        clock: FilterClock::system(),
        gitignore: false,
    }
}

fn gitignore() -> InputFilter {
    InputFilter {
        program: None,
        clock: FilterClock::system(),
        gitignore: true,
    }
}

fn new_archive(sources: &[PathBuf], filter: &InputFilter) -> InputPlan {
    plan_filtered_archive_inputs(
        sources,
        Some(filter),
        &InputLimits::default(),
        &CancellationToken::new(),
    )
    .unwrap()
    .preview()
    .clone()
}

fn into(
    source: &ArchiveSnapshot,
    disk: &Path,
    mode: UpdateMode,
    filter: &InputFilter,
) -> Result<InputPlan, ArchiveError> {
    plan_inputs(
        source,
        no_edits(&BTreeSet::new(), &StagedFiles::new()),
        &InputRequest {
            sources: &[disk.to_owned()],
            destination: "",
            mode,
            filter: Some(filter),
        },
        &InputLimits::default(),
        &CancellationToken::new(),
    )
}

/// The paths a plan adds, without the folders.
fn added(plan: &InputPlan) -> Vec<&str> {
    plan.items
        .iter()
        .filter(|item| item.action == InputAction::Add && !item.directory)
        .map(|item| item.path.as_str())
        .collect()
}

#[test]
fn a_folder_goes_in_with_the_files_the_filter_takes_from_it() {
    let files = TempFiles::new();
    let disk = files.path("project");
    for path in ["src/main.rs", "src/old.log", "logs/a.log", "deep/er/x.rs"] {
        write_file(&disk.join(path), b"data", None);
    }
    let only_code = new_archive(
        std::slice::from_ref(&disk),
        &rules(serde_json::json!({
            "version": 1, "include": {"name": {"test": "glob", "value": "*.rs"}}
        })),
    );
    assert_eq!(
        actions(&only_code),
        pairs(&[
            ("project/", "add"),
            ("project/deep/", "add"),
            ("project/deep/er/", "add"),
            ("project/deep/er/x.rs", "add"),
            ("project/logs/", "skip:Filtered"),
            ("project/logs/a.log", "skip:Filtered"),
            ("project/src/", "add"),
            ("project/src/main.rs", "add"),
            ("project/src/old.log", "skip:Filtered"),
        ])
    );
    let without_logs = new_archive(
        &[disk],
        &rules(serde_json::json!({
            "version": 1, "include": "everything",
            "exclude": {"name": {"test": "glob", "value": "*.log"}}
        })),
    );
    let summary = without_logs.summary();
    assert_eq!((summary.skipped, summary.problems), (2, 0));
    assert_eq!(summary.bytes, 8, "only what goes in");
    assert_eq!(
        actions(&without_logs)[4],
        ("project/logs/".into(), "add".into()),
        "the folder itself was not excluded"
    );
}

#[test]
fn a_filter_does_not_hide_an_input_that_does_not_exist() {
    let files = TempFiles::new();
    let plan = new_archive(
        &[files.path("gone.log")],
        &rules(serde_json::json!({
            "version": 1, "include": "everything",
            "exclude": {"name": {"test": "glob", "value": "*.log"}}
        })),
    );
    assert_eq!(actions(&plan), pairs(&[("gone.log", "skip:Missing")]));
}

#[test]
fn synchronize_keeps_what_the_filter_leaves_out() {
    let old = 1_700_000_000;
    let archive = TempArchive::new(
        &zip_fixture(
            &[
                timed(b"gone.txt", b"1", old),
                timed(b"gone.log", b"2", old),
                EntryFixture::stored(b"old/", b""),
                timed(b"old/gone.log", b"3", old),
                timed(b"old/gone.txt", b"4", old),
                EntryFixture::stored(b"stale/", b""),
                timed(b"stale/gone.txt", b"5", old),
            ],
            b"",
        )
        .bytes,
    );
    let source = archive.open();
    let disk = archive.directory.join("disk");
    write_file(&disk.join("new.log"), b"new", None);
    write_file(&disk.join("new.txt"), b"new", None);
    let plan = into(
        &source,
        &disk,
        UpdateMode::Synchronize,
        &rules(serde_json::json!({
            "version": 1, "include": "everything",
            "exclude": {"name": {"test": "glob", "value": "*.log"}}
        })),
    )
    .unwrap();
    assert_eq!(
        actions(&plan),
        pairs(&[
            ("new.log", "skip:Filtered"),
            ("new.txt", "add"),
            ("gone.log", "keep:Filtered"),
            ("gone.txt", "delete"),
            ("old/", "keep:Filtered"),
            ("old/gone.log", "keep:Filtered"),
            ("old/gone.txt", "delete"),
            ("stale/", "delete"),
            ("stale/gone.txt", "delete"),
        ])
    );
    let saved = save_plan(&source, &plan, &archive.directory.join("saved.zip")).unwrap();
    let names: Vec<_> = saved
        .snapshot
        .entries
        .iter()
        .map(|entry| entry.name.display.as_str())
        .collect();
    assert_eq!(names, ["gone.log", "old/", "old/gone.log", "new.txt"]);
}

#[test]
fn a_date_rule_reads_the_disk_and_the_archive() {
    let archive = TempArchive::new(
        &zip_fixture(
            &[
                timed(b"gone-old.txt", b"1", 1_000_000_000),
                timed(b"gone-new.txt", b"2", 1_700_000_000),
                EntryFixture::stored(b"gone-undated.txt", b"3"),
            ],
            b"",
        )
        .bytes,
    );
    let disk = archive.directory.join("disk");
    write_file(&disk.join("old.txt"), b"old", Some(1_000_000_000));
    write_file(&disk.join("new.txt"), b"new", Some(1_700_000_000));
    let plan = into(
        &archive.open(),
        &disk,
        UpdateMode::Synchronize,
        &rules(serde_json::json!({
            "version": 1, "include": {"modified": {"test": "before", "value": "2010-01-01"}}
        })),
    )
    .unwrap();
    assert_eq!(
        actions(&plan),
        pairs(&[
            ("new.txt", "skip:Filtered"),
            ("old.txt", "add"),
            ("gone-new.txt", "keep:Filtered"),
            ("gone-old.txt", "delete"),
            ("gone-undated.txt", "keep:Filtered"),
        ])
    );
}

#[test]
fn limits_count_only_what_goes_in() {
    let files = TempFiles::new();
    let disk = files.path("project");
    write_file(&disk.join("big.bin"), &[0; 5000], None);
    write_file(&disk.join("small.txt"), b"small", None);
    let limits = InputLimits {
        max_total_bytes: 1000,
        ..InputLimits::default()
    };
    let filter = rules(serde_json::json!({
        "version": 1, "include": "everything", "exclude": {"size": {"test": "larger_than", "value": 1000}}
    }));
    let plan = |filter| {
        plan_filtered_archive_inputs(
            std::slice::from_ref(&disk),
            filter,
            &limits,
            &CancellationToken::new(),
        )
    };
    assert!(matches!(plan(None), Err(ArchiveError::LimitExceeded(_))));
    assert_eq!(
        added(plan(Some(&filter)).unwrap().preview()),
        ["project/small.txt"]
    );
}

#[test]
fn separate_archives_skip_an_input_the_filter_leaves_out() {
    let files = TempFiles::new();
    let (log, text) = (files.path("a.log"), files.path("a.txt"));
    write_file(&log, b"log", None);
    write_file(&text, b"text", None);
    let filter = rules(serde_json::json!({
        "version": 1, "include": {"name": {"test": "glob", "value": "*.txt"}}
    }));
    let plan = plan_create_batch(
        &[log, text],
        BatchOutput::Zip,
        Some(&filter),
        &InputLimits::default(),
        &CancellationToken::new(),
    )
    .unwrap();
    let names: Vec<_> = plan
        .archives()
        .iter()
        .map(|archive| archive.filename.as_deref())
        .collect();
    assert_eq!(names, [None, Some("a.txt.zip")]);
}

/// The `.gitignore` files of a tree and its other files.
const IGNORE_FILES: &[(&str, &str)] = &[
    (
        "",
        "\u{feff}# a comment\r\n*.o\n!keep.o\n/rooted.txt\nbuild/\nlog[0-9].txt\n\
         docs/*.tmp\n**/cache/**\na/**/z.txt\nspaced\\ \ntrail   \n\\#hash\n\\!bang\n\
         unclosed[\nback\\\n*.TXT\nonly-a-folder/\n{x,y}\nodd***name\nnested/\n!nested/in\n",
    ),
    ("sub/", "!*.o\nown\n/here.txt\n"),
    ("sub/deeper/", "*.o\n"),
];

/// Files with whether Git leaves them out. `a/b` is a file in a folder `a`.
const IGNORED: &[(&str, bool)] = &[
    ("#hash", true),
    ("!bang", true),
    ("a/b/c/z.txt", true),
    ("a/z.txt", true),
    ("back\\", false),
    ("build/in/keep.o", true),
    ("cache/x", true),
    ("docs/a.tmp", true),
    ("docs/more/a.tmp", false),
    ("keep.o", false),
    ("log1.txt", true),
    ("loga.txt", false),
    ("main.o", true),
    ("nested/in", true),
    ("odd--name", true),
    ("only-a-folder", false),
    ("rooted.txt", true),
    ("spaced ", true),
    ("sub/build/x", true),
    ("sub/cache/deep/x", true),
    ("sub/deeper/main.o", true),
    ("sub/here.txt", true),
    ("sub/main.o", false),
    ("sub/more/here.txt", false),
    ("sub/more/own", true),
    ("sub/own", true),
    ("sub/rooted.txt", false),
    ("sub/UP.TXT", true),
    ("trail", true),
    ("unclosed[", false),
    ("x", false),
    ("{x,y}", true),
];

/// Windows has no names with these characters, or with a space at the end.
fn possible(path: &str) -> bool {
    !cfg!(windows) || !path.contains('\\') && !path.ends_with(' ')
}

fn repository(root: &Path) {
    for (folder, lines) in IGNORE_FILES {
        write_file(
            &root.join(folder).join(".gitignore"),
            lines.as_bytes(),
            None,
        );
    }
    for (path, _) in IGNORED.iter().filter(|(path, _)| possible(path)) {
        write_file(&root.join(path), b"data", None);
    }
}

fn kept() -> Vec<String> {
    let mut kept: Vec<_> = IGNORED
        .iter()
        .filter(|(path, ignored)| !ignored && possible(path))
        .map(|(path, _)| (*path).to_owned())
        .chain(
            IGNORE_FILES
                .iter()
                .map(|(folder, _)| format!("{folder}.gitignore")),
        )
        .collect();
    kept.sort();
    kept
}

#[test]
fn gitignore_files_leave_out_what_git_does() {
    let files = TempFiles::new();
    let root = files.path("repository");
    repository(&root);
    write_file(&root.join(".git/config"), b"[core]", None);
    let plan = new_archive(std::slice::from_ref(&root), &gitignore());
    // Not what is added: a name with a backslash is a problem of its own.
    let mut paths: Vec<_> = plan
        .items
        .iter()
        .filter(|item| {
            let ignored = InputAction::Skip {
                reason: InputSkip::Ignored,
            };
            !item.directory && item.action != ignored
        })
        .map(|item| item.path.strip_prefix("repository/").unwrap().to_owned())
        .collect();
    paths.sort();
    assert_eq!(paths, kept());
    let reason = |wanted: &str| {
        actions(&plan)
            .into_iter()
            .find(|(path, _)| path == wanted)
            .unwrap()
            .1
    };
    assert_eq!(reason("repository/.git/"), "skip:Ignored");
    assert_eq!(reason("repository/build/"), "skip:Ignored");

    // The same selection made from inside: the files of the folders above
    // it count because they belong to one repository. `rooted.txt` is named
    // there, and by the user too.
    let inside = new_archive(
        &[
            root.join("sub/deeper"),
            root.join("sub/main.o"),
            root.join("rooted.txt"),
        ],
        &gitignore(),
    );
    assert_eq!(
        added(&inside),
        ["deeper/.gitignore", "main.o", "rooted.txt"]
    );
    assert_eq!(inside.summary().skipped, 1, "deeper/main.o");
}

/// Run Git in `folder` without the user's configuration. `None` where this
/// computer has no Git.
fn git(folder: &Path, arguments: &[&str]) -> Option<String> {
    let run = |arguments: &[&str]| {
        let mut command = std::process::Command::new("git");
        for name in ["GIT_DIR", "GIT_WORK_TREE", "GIT_INDEX_FILE"] {
            command.env_remove(name);
        }
        command
            .env("GIT_CONFIG_GLOBAL", folder.join("no-such-file"))
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .args(["-c", "core.excludesFile=", "-c", "core.ignoreCase=false"])
            .arg("-C")
            .arg(folder)
            .args(arguments)
            .output()
    };
    run(&["--version"])
        .ok()
        .filter(|output| output.status.success())?;
    let output = run(arguments).unwrap();
    assert!(output.status.success(), "{output:?}");
    Some(String::from_utf8(output.stdout).unwrap())
}

/// The files Git would add in the repository `root`.
fn git_keeps(root: &Path) -> Option<Vec<String>> {
    let listed = git(root, &["ls-files", "--others", "--exclude-standard", "-z"])?;
    let mut listed: Vec<_> = listed.split_terminator('\0').map(str::to_owned).collect();
    listed.sort();
    Some(listed)
}

/// Dotfiles in a repository around every project, and a library with its own
/// repository in a project: nothing but its own files counts in each.
#[test]
fn a_repository_inside_another_one_has_only_its_own_rules() {
    let files = TempFiles::new();
    let (home, site) = (files.path("home"), files.path("home/projects/site"));
    let (project, library) = (files.path("project"), files.path("project/vendor/lib"));
    write_file(&home.join(".gitignore"), b"*\n!.zshrc\n", None);
    write_file(&site.join(".gitignore"), b"*.log\n", None);
    write_file(&site.join("index.html"), b"data", None);
    write_file(&site.join("debug.log"), b"data", None);
    write_file(&project.join(".gitignore"), b"dist/\n*.tmp\n", None);
    write_file(&project.join("dist/app.js"), b"data", None);
    write_file(&project.join("main.js"), b"data", None);
    write_file(&library.join(".gitignore"), b"*.map\n", None);
    write_file(&library.join("dist/lib.js"), b"data", None);
    write_file(&library.join("dist/lib.map"), b"data", None);
    write_file(&library.join("src/lib.tmp"), b"data", None);
    for root in [&home, &site, &project] {
        if git(root.as_path(), &["init", "--quiet"]).is_none() {
            write_file(&root.join(".git/HEAD"), b"ref: refs/heads/main\n", None);
        }
    }
    // A submodule names its repository in a file.
    let modules = files.path("modules");
    let separate = format!("--separate-git-dir={}", modules.display());
    if git(&library, &["init", "--quiet", &separate]).is_none() {
        write_file(&library.join(".git"), b"gitdir: ../../modules\n", None);
    }
    assert!(library.join(".git").is_file());

    let kept = |selected: &Path, below: &str| -> Vec<String> {
        let plan = new_archive(&[selected.to_owned()], &gitignore());
        let mut names: Vec<_> = added(&plan)
            .into_iter()
            .filter_map(|path| path.strip_prefix(below))
            .map(str::to_owned)
            .collect();
        names.sort();
        names
    };
    let of_site = [".gitignore", "index.html"];
    let of_library = [".gitignore", "dist/lib.js", "src/lib.tmp"];
    assert_eq!(kept(&site, "site/"), of_site);
    assert_eq!(kept(&library, "lib/"), of_library);
    assert_eq!(kept(&project, "project/vendor/lib/"), of_library);
    assert_eq!(
        kept(&project, "project/")
            .iter()
            .filter(|path| !path.starts_with("vendor/"))
            .collect::<Vec<_>>(),
        [".gitignore", "main.js"]
    );
    // From the library's own folder too: its repository starts above.
    assert_eq!(
        kept(&library.join("dist"), "dist/"),
        ["lib.js"],
        "the project's line names dist"
    );
    for (root, expected) in [(&site, &of_site[..]), (&library, &of_library)] {
        if let Some(listed) = git_keeps(root) {
            assert_eq!(listed, expected, "what Git does in {}", root.display());
        }
    }
}

/// The user names the selected items too, so no line takes them away. The
/// lines decide about what is in them, and `.git` never goes in.
#[test]
fn what_is_selected_goes_in_and_its_contents_are_looked_at() {
    let files = TempFiles::new();
    let root = files.path("project");
    write_file(&root.join(".git/HEAD"), b"data", None);
    write_file(&root.join(".gitignore"), b"build/\n*.o\nsecret.txt\n", None);
    for name in [
        "a.o",
        "build/report/index.html",
        "build/report/main.o",
        "secret.txt",
    ] {
        write_file(&root.join(name), b"data", None);
    }
    let taken = |selected: &[&str]| -> Vec<String> {
        let selected: Vec<_> = selected.iter().map(|name| root.join(name)).collect();
        added(&new_archive(&selected, &gitignore()))
            .into_iter()
            .map(str::to_owned)
            .collect()
    };
    assert_eq!(taken(&["build"]), ["build/report/index.html"]);
    assert_eq!(taken(&["build/report"]), ["report/index.html"]);
    assert_eq!(taken(&["secret.txt", "a.o"]), ["a.o", "secret.txt"]);
    assert_eq!(taken(&[".git", "a.o"]), ["a.o"]);
    let everything = new_archive(std::slice::from_ref(&root), &gitignore());
    assert_eq!(added(&everything), ["project/.gitignore"]);
    // Outside a repository a selected folder brings its file for all of it,
    // also for a folder in it that is selected beside it.
    let plain = files.path("plain");
    write_file(&plain.join(".gitignore"), b"sub/\n*.o\n", None);
    write_file(&plain.join("sub/a.c"), b"data", None);
    write_file(&plain.join("sub/a.o"), b"data", None);
    let both = new_archive(&[plain.clone(), plain.join("sub")], &gitignore());
    assert!(
        !added(&both).iter().any(|path| path.ends_with(".o")),
        "{:?}",
        added(&both)
    );
}

/// `IGNORED` against Git itself: run it after a change of the table.
#[test]
#[ignore = "runs git"]
fn the_gitignore_table_is_what_git_does() {
    let files = TempFiles::new();
    let root = files.path("repository");
    repository(&root);
    git(&root, &["init", "--quiet"]).expect("this computer has Git");
    let listed = git_keeps(&root).unwrap();
    assert_eq!(listed, kept());
}

#[test]
fn outside_a_repository_only_the_selected_folders_count() {
    let files = TempFiles::new();
    write_file(&files.path(".gitignore"), b"*\n", None);
    let root = files.path("plain");
    write_file(&root.join(".gitignore"), b"*.o\n", None);
    write_file(&root.join("a.o"), b"data", None);
    write_file(&root.join("a.c"), b"data", None);
    let plan = new_archive(&[root], &gitignore());
    assert_eq!(added(&plan), ["plain/.gitignore", "plain/a.c"]);
}

#[test]
fn synchronize_keeps_what_gitignore_leaves_out() {
    let archive = TempArchive::new(
        &zip_fixture(
            &[
                EntryFixture::stored(b"gone.c", b"1"),
                EntryFixture::stored(b"gone.o", b"2"),
                EntryFixture::stored(b"sub/gone.x", b"3"),
                EntryFixture::stored(b"sub/gone.c", b"4"),
                EntryFixture::stored(b"old/", b""),
                EntryFixture::stored(b"old/in/", b""),
                EntryFixture::stored(b"old/in/gone.o", b"5"),
                EntryFixture::stored(b"stale/", b""),
                EntryFixture::stored(b"stale/gone.c", b"6"),
            ],
            b"",
        )
        .bytes,
    );
    let disk = archive.directory.join("disk");
    write_file(&disk.join(".gitignore"), b"*.o\n", None);
    write_file(&disk.join("sub/.gitignore"), b"*.x\n", None);
    let plan = into(
        &archive.open(),
        &disk,
        UpdateMode::Synchronize,
        &gitignore(),
    )
    .unwrap();
    assert_eq!(
        actions(&plan),
        pairs(&[
            (".gitignore", "add"),
            ("sub/", "merge"),
            ("sub/.gitignore", "add"),
            ("gone.c", "delete"),
            ("gone.o", "keep:Filtered"),
            ("old/", "keep:Filtered"),
            ("old/in/", "keep:Filtered"),
            ("old/in/gone.o", "keep:Filtered"),
            ("stale/", "delete"),
            ("stale/gone.c", "delete"),
            ("sub/gone.c", "delete"),
            ("sub/gone.x", "keep:Filtered"),
        ])
    );
}

#[test]
fn a_gitignore_file_that_cannot_be_used_stops_the_plan() {
    let files = TempFiles::new();
    let root = files.path("project");
    write_file(&root.join("a.txt"), b"data", None);
    let plan = |lines: &[u8]| {
        write_file(&root.join(".gitignore"), lines, None);
        plan_filtered_archive_inputs(
            std::slice::from_ref(&root),
            Some(&gitignore()),
            &InputLimits::default(),
            &CancellationToken::new(),
        )
        .unwrap_err()
        .to_string()
    };
    let error = plan(format!("ok\n{}\n", "x".repeat(5000)).as_bytes());
    assert!(error.contains("line 2 of"), "{error}");
    let error = plan(&vec![b'#'; 1024 * 1024 + 1]);
    assert!(error.contains("larger than 1024 KiB"), "{error}");
}

/// A `.gitignore` that is a link is not followed, as Git does not follow
/// it, and one that is a FIFO is neither waited on nor read: the file is
/// opened itself, and what was opened is checked.
#[test]
fn a_gitignore_link_or_fifo_is_not_read() {
    let files = TempFiles::new();
    let elsewhere = files.path("elsewhere");
    write_file(&elsewhere.join("rules"), b"*.txt\n", None);
    let linked = files.path("linked");
    write_file(&linked.join("a.txt"), b"data", None);
    #[cfg(unix)]
    std::os::unix::fs::symlink(elsewhere.join("rules"), linked.join(".gitignore")).unwrap();
    #[cfg(windows)]
    std::os::windows::fs::symlink_file(elsewhere.join("rules"), linked.join(".gitignore")).unwrap();
    #[cfg_attr(not(unix), allow(unused_mut))]
    let mut roots = vec![linked];
    #[cfg(unix)]
    {
        let piped = files.path("piped");
        write_file(&piped.join("a.txt"), b"data", None);
        let made = std::process::Command::new("mkfifo")
            .arg(piped.join(".gitignore"))
            .status()
            .unwrap();
        assert!(made.success());
        roots.push(piped);
    }
    for root in roots {
        let plan = new_archive(std::slice::from_ref(&root), &gitignore());
        let name = root.file_name().unwrap().to_string_lossy().into_owned();
        let kept = format!("{name}/a.txt");
        assert!(
            plan.items
                .iter()
                .any(|item| item.path == kept && item.action == InputAction::Add),
            "{:#?}",
            plan.items
        );
    }
}

#[test]
fn a_long_gitignore_file_is_read_in_parts() {
    let files = TempFiles::new();
    let root = files.path("project");
    let mut lines: String = (0..3000).map(|number| format!("*.x{number}\n")).collect();
    lines.push_str("!b.x17\n");
    write_file(&root.join(".gitignore"), lines.as_bytes(), None);
    for name in ["a.x0", "a.x2999", "a.x3000", "b.x17", "c.x17"] {
        write_file(&root.join(name), b"data", None);
    }
    let plan = new_archive(&[root], &gitignore());
    assert_eq!(
        added(&plan),
        ["project/.gitignore", "project/a.x3000", "project/b.x17"]
    );
}
