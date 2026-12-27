//! The `--after-*` options: the plan before the work, the two results apart,
//! and every source still there after anything that was not done.

use std::collections::BTreeMap;

use super::*;

/// A folder with `in`, `out` and `done`, and the inputs of an archive.
fn folder() -> Fixture {
    let fixture = Fixture::new();
    for name in ["in/Project/Empty", "out", "done"] {
        fs::create_dir_all(fixture.0.join(name)).unwrap();
    }
    fs::write(fixture.0.join("in/Project/-rf.txt"), "not an option").unwrap();
    fs::write(fixture.0.join("in/letter.txt"), "a letter").unwrap();
    fixture
}

/// Every item below `root` with its content.
fn census(root: &Path) -> BTreeMap<PathBuf, Option<Vec<u8>>> {
    let mut found = BTreeMap::new();
    let mut waiting = vec![root.to_owned()];
    while let Some(folder) = waiting.pop() {
        for entry in fs::read_dir(folder).unwrap() {
            let path = entry.unwrap().path();
            let content = if path.is_dir() {
                waiting.push(path.clone());
                None
            } else {
                Some(fs::read(&path).unwrap())
            };
            found.insert(path.strip_prefix(root).unwrap().to_owned(), content);
        }
    }
    found
}

fn command(fixture: &Fixture, args: &[&str]) -> Command {
    let mut command = Command::new(env!("CARGO_BIN_EXE_afc"));
    command
        .args(args)
        .current_dir(&fixture.0)
        .env_remove("DISPLAY")
        .env_remove("WAYLAND_DISPLAY")
        .env_remove("DBUS_SESSION_BUS_ADDRESS")
        .env_remove("XDG_RUNTIME_DIR");
    command
}

fn run(fixture: &Fixture, args: &[&str]) -> Output {
    command(fixture, args).output().unwrap()
}

fn text(bytes: &[u8]) -> &str {
    std::str::from_utf8(bytes).unwrap()
}

fn document(bytes: &[u8]) -> Value {
    serde_json::from_slice(bytes).unwrap_or_else(|error| panic!("{error}: {}", text_lossy(bytes)))
}

fn text_lossy(bytes: &[u8]) -> String {
    String::from_utf8_lossy(bytes).into_owned()
}

#[test]
fn inputs_move_after_the_archive_was_compared_and_the_plan_comes_first() {
    let fixture = folder();
    let before = census(&fixture.0.join("in"));
    let output = run(
        &fixture,
        &[
            "create",
            "out/new.zip",
            "in/Project",
            "in/letter.txt",
            "--after-move-sources",
            "done",
            "--json",
        ],
    );
    assert_eq!(output.status.code(), Some(0), "{}", text(&output.stderr));
    // One line before the work, one document after it.
    assert_eq!(text(&output.stderr).lines().count(), 1);
    let plan = document(&output.stderr);
    assert_eq!(plan["kind"], "post-actions");
    assert_eq!(plan["data"]["plan"]["sources"]["action"], "move");
    let sentence = plan["data"]["actions"][0]["text"].as_str().unwrap();
    assert!(
        sentence.contains("only after the archive was compared with them"),
        "{sentence}"
    );
    let result = document(&output.stdout);
    assert_eq!(result["kind"], "create");
    assert_eq!(result["data"]["report"]["files"], 2);
    let after = &result["data"]["post_actions"];
    assert_eq!(after["succeeded"], true);
    assert_eq!(after["steps"][0]["step"], "sources");
    assert_eq!(after["steps"][0]["status"], "succeeded");
    assert_eq!(after["steps"][0]["sources"][0]["result"], "moved");
    assert!(census(&fixture.0.join("in")).is_empty());
    assert_eq!(census(&fixture.0.join("done")), before);
}

#[test]
fn a_kept_source_is_an_exit_code_of_its_own_beside_a_good_archive() {
    let fixture = folder();
    fs::write(fixture.0.join("done/letter.txt"), "another letter").unwrap();
    let before = census(&fixture.0.join("in"));
    let done = census(&fixture.0.join("done"));
    for json in [true, false] {
        let mut args = vec![
            "create",
            if json { "out/a.zip" } else { "out/b.zip" },
            "in/letter.txt",
            "--after-move-sources",
            "done",
        ];
        if json {
            args.push("--json");
        }
        let output = run(&fixture, &args);
        assert_eq!(output.status.code(), Some(19));
        assert!(fixture.0.join(args[1]).exists());
        assert_eq!(census(&fixture.0.join("in")), before);
        assert_eq!(census(&fixture.0.join("done")), done);
        if json {
            let result = document(&output.stdout);
            assert_eq!(result["kind"], "create", "the archive is no error");
            let step = &result["data"]["post_actions"]["steps"][0];
            assert_eq!(step["status"], "failed");
            assert_eq!(step["sources"][0]["reason"], "refused");
        } else {
            let (stdout, stderr) = (text(&output.stdout), text(&output.stderr));
            assert!(stdout.starts_with("Created "), "{stdout}");
            assert!(stdout.contains("letter.txt” was kept: "), "{stdout}");
            assert!(stderr.starts_with("After the archive work succeeds:\n  Move “letter.txt” to"));
            assert!(stderr.ends_with("but not every action after it was done\n"));
        }
    }
}

#[test]
fn an_extracted_archive_moves_only_when_everything_came_out() {
    let fixture = folder();
    let archive = fixture.path();
    let original = fs::read(&archive).unwrap();
    let args = |output: &'static str| {
        vec![
            "extract",
            "sample.zip",
            "--output",
            output,
            "--after-move-sources",
            "done",
            "--json",
        ]
    };
    let mut part = args("out/part");
    part.extend(["--entry", "0"]);
    let output = run(&fixture, &part);
    assert_eq!(output.status.code(), Some(19), "{}", text(&output.stderr));
    let result = document(&output.stdout);
    assert_eq!(result["data"]["report"]["status"], "completed");
    let source = &result["data"]["post_actions"]["steps"][0]["sources"][0];
    assert_eq!(source["reason"], "incomplete");
    assert_eq!(fs::read(&archive).unwrap(), original);

    // One that left out what it cannot read says so with its own exit code
    // (#1035), and the archive stays, too.
    let fixtures =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../research/game-archives/fixtures");
    for name in ["v1_dir.vpk", "v1_000.vpk"] {
        fs::copy(fixtures.join(name), fixture.0.join(name)).unwrap();
    }
    let mut unread = args("out/unread");
    unread[1] = "v1_dir.vpk";
    let output = run(&fixture, &unread);
    assert_eq!(output.status.code(), Some(11), "{}", text(&output.stderr));
    let result = document(&output.stdout);
    let steps = &result["data"]["post_actions"]["steps"];
    assert_eq!(steps[0]["sources"][0]["reason"], "incomplete");
    assert!(fixture.0.join("v1_dir.vpk").is_file());

    // An extraction that fails runs nothing and keeps its own exit code.
    fs::create_dir(fixture.0.join("out/taken")).unwrap();
    let output = run(&fixture, &args("out/taken"));
    assert_eq!(output.status.code(), Some(4));
    let error = document(text(&output.stderr).lines().last().unwrap().as_bytes());
    assert_eq!(error["kind"], "error");
    assert_eq!(
        error["data"]["post_actions"]["steps"][0]["status"],
        "not_run"
    );
    assert_eq!(fs::read(&archive).unwrap(), original);

    let output = run(&fixture, &args("out/all"));
    assert_eq!(output.status.code(), Some(0), "{}", text(&output.stderr));
    assert!(!archive.exists());
    assert_eq!(
        fs::read(fixture.0.join("done/sample.zip")).unwrap(),
        original
    );
}

#[test]
fn a_plan_that_cannot_be_carried_out_stops_the_command_before_it_starts() {
    let fixture = folder();
    let before = census(&fixture.0);
    fs::write(fixture.0.join("newer.json"), r#"{"version":2}"#).unwrap();
    fs::write(
        fixture.0.join("extra.json"),
        r#"{"version":1,"sources":{"action":"trash"},"delete":true}"#,
    )
    .unwrap();
    for (args, why) in [
        (
            vec!["in/Project/new.zip", "--after-move-sources", "done"],
            "which the plan moves",
        ),
        (
            vec!["out/a.zip", "--after-move-sources", "missing"],
            "cannot be used",
        ),
        (vec!["out/a.zip", "--after-run", "missing"], "is not there"),
        (
            vec!["out/a.zip", "--after-run-argument", "x"],
            "need '--after-run'",
        ),
        (
            vec!["out/a.zip", "--after-reveal", "--after-reveal"],
            "'--after-reveal' was given more than once",
        ),
        (
            vec![
                "out/a.zip",
                "--after-trash-sources",
                "--after-move-sources",
                "done",
            ],
            "cannot be combined with",
        ),
        (
            vec!["out/a.zip", "--after-plan", "newer.json"],
            "has version 2",
        ),
        (
            vec!["out/a.zip", "--after-plan", "extra.json"],
            "unknown field",
        ),
        (
            vec!["out/a.zip", "--after-plan", "extra.json", "--after-reveal"],
            "'--after-plan' has every action in it",
        ),
    ] {
        let args: Vec<&str> = ["create", args[0], "in/Project"]
            .into_iter()
            .chain(args[1..].iter().copied())
            .collect();
        let output = run(&fixture, &args);
        assert_eq!(output.status.code(), Some(2), "{args:?}");
        assert!(output.stdout.is_empty());
        assert!(
            text(&output.stderr).contains(why),
            "{args:?}: {}",
            text(&output.stderr)
        );
    }
    let edits = [
        vec!["list", "sample.zip", "--after-reveal"],
        vec![
            "delete",
            "sample.zip",
            "--entry",
            "0",
            "--in-place",
            "--after-trash-sources",
        ],
        vec![
            "update",
            "sample.zip",
            "in/Project",
            "--mode",
            "sync",
            "--in-place",
            "--after-move-sources",
            "done",
        ],
    ];
    for args in edits {
        assert_eq!(run(&fixture, &args).status.code(), Some(2), "{args:?}");
    }
    let mut after = census(&fixture.0);
    after.remove(Path::new("newer.json"));
    after.remove(Path::new("extra.json"));
    assert_eq!(after, before);
}

/// An extraction gives the files in a PDF and never its pages (#1072).
#[test]
fn a_pdf_is_never_taken_for_extracted_or_converted() {
    let fixture = folder();
    let source = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/fixtures/pdf/files.pdf");
    fs::copy(source, fixture.0.join("in/report.pdf")).unwrap();
    let before = census(&fixture.0);
    let open = ["in/report.pdf", "--open-as", "pdf"];
    for (command, args) in [
        (
            "extract",
            &["-o", "out/files", "--after-move-sources", "done"][..],
        ),
        ("extract", &["-o", "out/files", "--after-trash-sources"]),
        ("convert", &["--format", "zip", "--output", "out/files.zip"]),
    ] {
        let args = [&[command], &open[..], args].concat();
        let output = run(&fixture, &args);
        assert_ne!(output.status.code(), Some(0), "{args:?}");
        assert_eq!(census(&fixture.0), before, "{args:?}");
        let error = text(&output.stderr);
        // FreeBSD has no Trash, and Linux may lack the program for it. The
        // command stops there before it opens the document.
        let no_trash = args.contains(&"--after-trash-sources")
            && error.contains("nothing can be moved to the Trash");
        assert!(
            no_trash || error.contains("the pages of the document"),
            "{error}"
        );
    }
    let output = run(
        &fixture,
        &["extract", open[0], open[1], open[2], "-o", "out/files"],
    );
    assert_eq!(output.status.code(), Some(0), "{}", text(&output.stderr));
    assert!(fixture.0.join("out/files/notes.txt").exists());
}

#[test]
fn a_dry_run_shows_the_plan_and_runs_nothing() {
    let fixture = folder();
    let before = census(&fixture.0);
    let args = [
        "create",
        "out/new.zip",
        "in/Project",
        "--after-move-sources",
        "done",
        "--dry-run",
    ];
    let output = run(&fixture, &args);
    assert_eq!(output.status.code(), Some(0));
    assert!(output.stderr.is_empty());
    let shown = text(&output.stdout);
    assert!(
        shown.contains("After the archive work succeeds:\n  Move “Project” to “"),
        "{shown}"
    );
    let output = command(&fixture, &args).arg("--json").output().unwrap();
    let plan = document(&output.stdout);
    assert_eq!(plan["kind"], "create-plan");
    assert_eq!(
        plan["data"]["post_actions"]["actions"][0]["step"],
        "sources"
    );
    // A dry run that fails says only why.
    let args = ["delete", "none.zip", "--entry", "0", "--in-place"];
    let output = command(&fixture, &args)
        .args(["--dry-run", "--json", "--after-run", "sample.zip"])
        .output()
        .unwrap();
    assert!(!output.status.success());
    assert!(!text(&output.stderr).contains("After the archive work"));
    assert!(!text(&output.stderr).contains("post_actions"));
    assert_eq!(census(&fixture.0), before);
}

#[test]
fn each_separate_archive_lets_its_own_input_go() {
    let fixture = folder();
    let before = census(&fixture.0.join("in"));
    let output = run(
        &fixture,
        &[
            "create",
            "--each",
            "out",
            "--format",
            "zip",
            "in/Project",
            "in/letter.txt",
            "--after-move-sources",
            "done",
            "--json",
        ],
    );
    assert_eq!(output.status.code(), Some(0), "{}", text(&output.stderr));
    assert_eq!(census(&fixture.0.join("done")), before);
    assert_eq!(census(&fixture.0.join("out")).len(), 2);
}

#[test]
fn an_update_moves_what_it_saved_and_does_nothing_without_a_change() {
    let fixture = folder();
    let letter = fs::read(fixture.0.join("in/letter.txt")).unwrap();
    let args = |mode| {
        vec![
            "update",
            "sample.zip",
            "in/letter.txt",
            "--mode",
            mode,
            "--in-place",
            "--after-move-sources",
            "done",
            "--json",
        ]
    };
    // Freshen adds nothing, so there is nothing to change.
    let output = run(&fixture, &args("freshen"));
    assert_eq!(output.status.code(), Some(0), "{}", text(&output.stderr));
    let result = document(&output.stdout);
    assert_eq!(result["data"]["changed"], false);
    let step = &result["data"]["post_actions"]["steps"][0];
    assert_eq!(step["reason"], "no archive was written");
    assert_eq!(fs::read(fixture.0.join("in/letter.txt")).unwrap(), letter);

    let output = run(&fixture, &args("add"));
    assert_eq!(output.status.code(), Some(0), "{}", text(&output.stderr));
    assert!(!fixture.0.join("in/letter.txt").exists());
    assert_eq!(fs::read(fixture.0.join("done/letter.txt")).unwrap(), letter);
}

#[cfg(unix)]
mod programs {
    use std::os::unix::fs::PermissionsExt;
    use std::time::{Duration, Instant};

    use rustix::process::{Pid, Signal, kill_process};

    use super::*;

    fn script(fixture: &Fixture, body: &str) {
        let path = fixture.0.join("tool");
        fs::write(
            &path,
            format!("#!/bin/sh\ncd \"$(dirname \"$0\")\"\n{body}\n"),
        )
        .unwrap();
        fs::set_permissions(&path, fs::Permissions::from_mode(0o755)).unwrap();
    }

    #[test]
    fn a_program_gets_exact_arguments_and_its_failure_keeps_the_sources() {
        let fixture = folder();
        let before = census(&fixture.0.join("in"));
        script(
            &fixture,
            "printf '%s\\n' \"$@\" > args; cat > context; printf 'one\\033[31m\\n'; exit 7",
        );
        let args = [
            "create",
            "out/-new.zip",
            "in/Project",
            "--after-run",
            "tool",
            "--after-run-argument",
            "--json",
            "--after-run-argument",
            "$(touch pwned) *",
            "--after-run-argument",
            "{archive}",
            "--after-move-sources",
            "done",
        ];
        let output = run(&fixture, &args);
        assert_eq!(output.status.code(), Some(19), "{}", text(&output.stderr));
        let archive = fixture.0.canonicalize().unwrap().join("out/-new.zip");
        let given = fs::read_to_string(fixture.0.join("args")).unwrap();
        let given: Vec<&str> = given.lines().collect();
        assert_eq!(given[..2], ["--json", "$(touch pwned) *"]);
        assert_eq!(Path::new(given[2]).canonicalize().unwrap(), archive);
        assert_eq!(given.len(), 3);
        assert!(!fixture.0.join("pwned").exists());
        let context = document(&fs::read(fixture.0.join("context")).unwrap());
        assert_eq!(context["kind"], "arcforge.post_action_context");
        assert_eq!(census(&fixture.0.join("in")), before);
        let stdout = text(&output.stdout);
        assert!(stdout.contains("Reason: it ended with exit code 7."));
        assert!(stdout.contains("Not started: Move “Project”"), "{stdout}");
        assert!(
            !stdout.contains('\u{1b}'),
            "no escape sequence of a program"
        );
    }

    /// Of an archive in several files, a program gets the one that opens it.
    /// An older archive with the name of the whole one is none of its files.
    #[test]
    fn a_program_gets_the_file_that_opens_a_set() {
        let mut state = 0x2545_f491_u32;
        let noise: Vec<u8> = (0..200_000)
            .map(|_| {
                state ^= state << 13;
                state ^= state >> 17;
                state ^= state << 5;
                state as u8
            })
            .collect();
        for (name, options, opens) in [
            ("a.7z", &[][..], "a.7z.001"),
            ("a.tar", &[], "a.tar.001"),
            ("a.cab", &[], "a.cab.001"),
            ("a.wim", &[], "a.wim.001"),
            ("a.zip", &["--volume-kind", "numbered"], "a.zip.001"),
            ("a.zip", &[], "a.zip"),
            ("a.rar", &[], "a.part01.rar"),
            ("a.rar", &["--format", "rar4"], "a.rar"),
        ] {
            let fixture = folder();
            fs::write(fixture.0.join("in/noise.bin"), &noise).unwrap();
            script(&fixture, "printf '%s\\n' \"$@\" > args; cat > context");
            // Beside a set in numbered files the name of the whole is free.
            let older = opens.ends_with(".001");
            if older {
                fs::write(fixture.0.join("out").join(name), b"older").unwrap();
            }
            let archive = format!("out/{name}");
            let mut args = vec!["create", &archive, "in/noise.bin"];
            args.extend(options);
            args.extend(["--volume-size", "64KiB", "--after-run", "tool"]);
            args.extend(["--after-run-argument", "{archive}"]);
            args.extend(["--after-run-argument", "{result}"]);
            args.extend(["--after-move-sources", "done"]);
            let output = run(&fixture, &args);
            assert_eq!(
                output.status.code(),
                Some(0),
                "{name} {}",
                text(&output.stderr)
            );
            let expected = fixture.0.canonicalize().unwrap().join("out").join(opens);
            assert!(expected.is_file(), "{name}");
            let given = fs::read_to_string(fixture.0.join("args")).unwrap();
            let given: Vec<PathBuf> = given
                .lines()
                .map(|line| Path::new(line).canonicalize().unwrap())
                .collect();
            assert_eq!(given, [expected.clone(), expected], "{name}");
            let context = document(&fs::read(fixture.0.join("context")).unwrap());
            let files = context["archives"][0]["files"].as_array().unwrap();
            assert!(files.len() > 2, "{name}: {context}");
            assert!(fixture.0.join("done/noise.bin").is_file(), "{name}");
            if older {
                assert_eq!(
                    fs::read(fixture.0.join("out").join(name)).unwrap(),
                    b"older"
                );
            }
        }
    }

    #[test]
    fn an_edit_can_be_followed_by_the_programs_of_a_plan_file() {
        let fixture = folder();
        script(&fixture, "printf '%s ' \"$@\" >> ran");
        let tool = fixture.0.join("tool");
        fs::write(
            fixture.0.join("plan.json"),
            json!({"version": 1, "programs": [
                {"program": tool, "arguments": ["first", "{operation}"]},
                {"program": tool, "arguments": ["second"], "time_limit_seconds": 5},
            ]})
            .to_string(),
        )
        .unwrap();
        let output = run(
            &fixture,
            &[
                "comment",
                "sample.zip",
                "--text",
                "new",
                "--in-place",
                "--after-plan",
                "plan.json",
                "--json",
            ],
        );
        assert_eq!(output.status.code(), Some(0), "{}", text(&output.stderr));
        let result = document(&output.stdout);
        assert_eq!(result["kind"], "comment");
        assert_eq!(result["data"]["post_actions"]["succeeded"], true);
        assert_eq!(
            fs::read_to_string(fixture.0.join("ran")).unwrap(),
            "first edit second "
        );
    }

    #[test]
    fn ctrl_c_ends_the_program_and_its_children_and_keeps_the_archive_and_the_sources() {
        let fixture = folder();
        let before = census(&fixture.0.join("in"));
        script(
            &fixture,
            "sleep 600 &\necho $! > child.new; mv child.new child; wait",
        );
        let process = command(
            &fixture,
            &[
                "create",
                "out/new.zip",
                "in/Project",
                "--after-run",
                "tool",
                "--after-move-sources",
                "done",
                "--json",
            ],
        )
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .spawn()
        .unwrap();
        let child = fixture.0.join("child");
        let started = Instant::now();
        while !child.exists() {
            assert!(started.elapsed() < Duration::from_secs(30));
            std::thread::sleep(Duration::from_millis(20));
        }
        send(&process, Signal::INT);
        let output = process.wait_with_output().unwrap();
        assert!(!output.status.success());
        let result = document(&output.stdout);
        assert_eq!(result["kind"], "create", "the archive is complete");
        let steps = &result["data"]["post_actions"]["steps"];
        assert_eq!(steps[0]["status"], "cancelled");
        assert_eq!(steps[1]["status"], "not_run");
        assert!(fixture.0.join("out/new.zip").exists());
        assert_eq!(census(&fixture.0.join("in")), before);
        wait_for_the_end_of(&child);
    }

    /// Whether the process whose ID is in `file` still runs.
    fn runs(file: &Path) -> bool {
        let id = fs::read_to_string(file).unwrap();
        // A process that ended and waits for its parent is a zombie.
        let state = Command::new("ps")
            .args(["-o", "stat=", "-p", id.trim()])
            .output()
            .unwrap();
        !matches!(text(&state.stdout).trim().chars().next(), None | Some('Z'))
    }

    #[track_caller]
    fn wait_for_the_end_of(file: &Path) {
        let started = Instant::now();
        while runs(file) {
            assert!(
                started.elapsed() < Duration::from_secs(10),
                "{} still runs",
                file.display()
            );
            std::thread::sleep(Duration::from_millis(20));
        }
    }

    const CREATE: [&str; 8] = [
        "create",
        "out/new.zip",
        "in/Project",
        "--after-run",
        "tool",
        "--after-move-sources",
        "done",
        "--json",
    ];

    /// Start `command`, whose program writes the file `ready` when it runs.
    fn started(fixture: &Fixture, mut command: Command) -> std::process::Child {
        let process = command
            .stdout(std::process::Stdio::piped())
            .stderr(std::process::Stdio::piped())
            .spawn()
            .unwrap();
        let began = Instant::now();
        while !fixture.0.join("ready").exists() {
            assert!(began.elapsed() < Duration::from_secs(30));
            std::thread::sleep(Duration::from_millis(20));
        }
        process
    }

    fn send(process: &std::process::Child, signal: Signal) {
        kill_process(Pid::from_child(process), signal).unwrap();
    }

    /// The stop comes when the program is done already. The sources are the
    /// next step, and they stay.
    #[test]
    fn a_stop_after_the_last_program_still_keeps_the_sources() {
        let fixture = folder();
        let before = census(&fixture.0.join("in"));
        script(&fixture, "kill -INT $PPID; sleep 0.2");
        let output = run(&fixture, &CREATE);
        assert!(!output.status.success());
        let result = document(&output.stdout);
        assert_eq!(result["kind"], "create", "the archive is complete");
        let steps = &result["data"]["post_actions"]["steps"];
        assert_eq!(steps[1]["status"], "not_run", "{steps}");
        assert!(fixture.0.join("out/new.zip").exists());
        assert_eq!(census(&fixture.0.join("in")), before);
        assert!(census(&fixture.0.join("done")).is_empty());
    }

    /// A program that does not react to the polite request, with a child.
    /// Neither may outlive the command, however it ends: at the second
    /// Ctrl+C, or when the terminal closes.
    #[test]
    fn no_program_outlives_a_command_that_ends_at_once() {
        use std::os::unix::process::ExitStatusExt;
        for (signals, last) in [
            ([Signal::INT, Signal::INT].as_slice(), 2),
            (&[Signal::TERM, Signal::INT], 2),
            (&[Signal::HUP], 1),
        ] {
            let fixture = folder();
            let before = census(&fixture.0.join("in"));
            script(
                &fixture,
                "trap '' TERM HUP\nsleep 600 &\necho $! > child\necho $$ > itself\n\
                 echo > ready\nwait\nsleep 600",
            );
            let process = started(&fixture, command(&fixture, &CREATE));
            for (index, &signal) in signals.iter().enumerate() {
                if index != 0 {
                    // Before the program would be ended by force.
                    std::thread::sleep(Duration::from_millis(200));
                }
                send(&process, signal);
            }
            let output = process.wait_with_output().unwrap();
            assert_eq!(output.status.signal(), Some(last), "{signals:?}");
            for name in ["itself", "child"] {
                wait_for_the_end_of(&fixture.0.join(name));
            }
            assert!(fixture.0.join("out/new.zip").exists());
            assert_eq!(census(&fixture.0.join("in")), before, "{signals:?}");
            assert!(census(&fixture.0.join("done")).is_empty());
        }
    }

    /// As with `nohup`: the terminal closes, and the work goes on.
    #[test]
    fn a_command_that_ignores_the_end_of_the_terminal_goes_on() {
        let fixture = folder();
        let mut before = census(&fixture.0.join("in"));
        before.remove(Path::new("letter.txt"));
        script(
            &fixture,
            "echo > ready; while ! test -e go; do sleep 0.05; done",
        );
        let mut shell = Command::new("/bin/sh");
        shell
            .args(["-c", "trap '' HUP; exec \"$0\" \"$@\""])
            .arg(env!("CARGO_BIN_EXE_afc"))
            .args(CREATE)
            .current_dir(&fixture.0);
        let process = started(&fixture, shell);
        send(&process, Signal::HUP);
        std::thread::sleep(Duration::from_millis(300));
        fs::write(fixture.0.join("go"), b"").unwrap();
        let output = process.wait_with_output().unwrap();
        assert_eq!(output.status.code(), Some(0), "{}", text(&output.stderr));
        assert_eq!(census(&fixture.0.join("done")), before);
    }
}

/// With a home folder of the test, so the Trash is a folder of the test.
#[cfg(target_os = "linux")]
#[test]
fn the_trash_of_the_desktop_takes_the_sources() {
    let fixture = folder();
    let before = census(&fixture.0.join("in"));
    let args = [
        "create",
        "out/new.zip",
        "in/Project",
        "in/letter.txt",
        "--after-trash-sources",
    ];
    // Without the program for it, the command does not even start.
    let output = command(&fixture, &args).env("PATH", "").output().unwrap();
    assert_eq!(output.status.code(), Some(2));
    assert!(text(&output.stderr).contains("“gio” is not installed"));
    assert!(!fixture.0.join("out/new.zip").exists());

    if Command::new("gio").arg("version").output().is_err() {
        return;
    }
    let data = fixture.0.join("data");
    fs::create_dir(&data).unwrap();
    let output = command(&fixture, &args)
        .env("HOME", &fixture.0)
        .env("XDG_DATA_HOME", &data)
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(0), "{}", text(&output.stdout));
    assert!(text(&output.stdout).contains("letter.txt” is in the Trash."));
    assert!(census(&fixture.0.join("in")).is_empty());
    assert_eq!(census(&data.join("Trash/files")), before);
}
