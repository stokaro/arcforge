//! Programs, with shell scripts of the test as the programs.

use std::os::unix::fs::PermissionsExt;
use std::time::{Duration, Instant};

use super::*;
use crate::archive::{ExtractionOptions, ExtractionSelection};

/// A script of the test that can be run directly.
fn script(folder: &Folder, name: &str, body: &str) -> PathBuf {
    let path = folder.write(name, format!("#!/bin/sh\n{body}\n").as_bytes());
    fs::set_permissions(&path, fs::Permissions::from_mode(0o755)).unwrap();
    path
}

fn text(arguments: &[&str]) -> Vec<ProgramArgument> {
    arguments
        .iter()
        .map(|argument| ProgramArgument::Text((*argument).to_owned()))
        .collect()
}

fn program_plan(program: ProgramAction) -> PostActionPlan {
    PostActionPlan {
        programs: vec![program],
        ..trash_plan()
    }
}

const FIRST: PostActionStep = PostActionStep::Program { index: 0 };

/// Whether the process whose ID is in `file` still runs.
fn runs(file: &Path) -> bool {
    let id = fs::read_to_string(file).unwrap().trim().to_owned();
    let state = std::process::Command::new("ps")
        .args(["-o", "stat=", "-p", &id])
        .output()
        .unwrap();
    let state = String::from_utf8(state.stdout).unwrap();
    !state.trim().is_empty() && !state.trim().starts_with('Z')
}

#[track_caller]
fn wait_for(what: &str, mut done: impl FnMut() -> bool) {
    let started = Instant::now();
    while !done() {
        assert!(started.elapsed() < Duration::from_secs(20), "{what}");
        std::thread::sleep(Duration::from_millis(20));
    }
}

#[test]
fn arguments_arrive_exactly_and_the_context_on_standard_input() {
    let folder = Folder::new();
    let host = FakeHost::new(&folder);
    // An archive cannot hold a name with a line break, but the folders above
    // an input can have one.
    let hard = folder.write("in/two\nlines/-rf $(touch pwned) 'x'.txt", b"data");
    let dump = script(
        &folder,
        "dump",
        &format!(
            "cd '{}'\nprintf '%s\\0' \"$@\" > args\ncat > context\nenv > environment",
            folder.0.display()
        ),
    );
    let mut arguments = text(&["--flag=$HOME", "a b", "", "*", "`id`", "line\nbreak"]);
    arguments.extend(Placeholder::ALL.map(ProgramArgument::Placeholder));
    let plan = PostActionPlan {
        programs: vec![ProgramAction {
            arguments,
            ..ProgramAction::new(dump)
        }],
        ..PostActionPlan::default()
    };
    let options = CreateOptions {
        format: crate::archive::CreateFormat::Rar(Default::default()),
        ..CreateOptions::default()
    };
    let secret = "correct horse battery";
    let name = "-new\narchive.rar";
    let sources = [hard.clone()];
    let mut actions = create_with(
        &folder,
        &host,
        &plan,
        &sources,
        name,
        &options,
        Some(secret),
    );
    let report = run(&mut actions, &host);
    assert!(report.succeeded(), "{report:?}");

    let archive = folder.at("out").join(name);
    let args = fs::read(folder.at("args")).unwrap();
    let args: Vec<&[u8]> = args
        .strip_suffix(b"\0")
        .unwrap()
        .split(|b| *b == 0)
        .collect();
    let path = archive.to_str().unwrap().as_bytes();
    assert_eq!(
        args,
        [
            b"--flag=$HOME".as_slice(),
            b"a b",
            b"",
            b"*",
            b"`id`",
            b"line\nbreak",
            path,
            path,
            b"create"
        ]
    );
    assert!(!folder.at("pwned").exists());

    let context = fs::read_to_string(folder.at("context")).unwrap();
    let document: serde_json::Value = serde_json::from_str(&context).unwrap();
    assert_eq!(document["kind"], "arcforge.post_action_context");
    assert_eq!(document["version"], 1);
    assert_eq!(document["operation"], "create");
    assert_eq!(document["archives"][0]["encrypted"], true);
    let hex: String = path.iter().map(|byte| format!("{byte:02x}")).collect();
    for place in [&document["archives"][0]["path"], &document["result"]] {
        assert_eq!(place["native_path"]["hex"], hex);
    }
    let hex: String = hard
        .to_str()
        .unwrap()
        .bytes()
        .map(|byte| format!("{byte:02x}"))
        .collect();
    assert_eq!(document["sources"][0]["native_path"]["hex"], hex);

    // The password is nowhere the program or a log could see it.
    let environment = fs::read_to_string(folder.at("environment")).unwrap();
    let json = serde_json::to_string(&report).unwrap();
    let args = String::from_utf8_lossy(&fs::read(folder.at("args")).unwrap()).into_owned();
    for text in [context, environment, json, args] {
        assert!(!text.contains(secret));
    }
}

#[test]
fn a_failed_program_keeps_the_sources_until_a_retry_succeeds() {
    let folder = Folder::new();
    let host = FakeHost::new(&folder);
    let sources = folder.inputs();
    let before = census(&folder.at("in"));
    let flag = folder.at("ready");
    let check = script(
        &folder,
        "check",
        &format!(
            "echo checked; echo problem >&2; test -e '{}' || exit 7",
            flag.display()
        ),
    );
    let after = script(
        &folder,
        "after",
        &format!("echo x >> '{}'", folder.at("after-runs").display()),
    );
    let plan = PostActionPlan {
        programs: vec![ProgramAction::new(check), ProgramAction::new(after)],
        notify: true,
        ..trash_plan()
    };
    let mut actions = create(&folder, &host, &plan, &sources);
    let report = run(&mut actions, &host);
    assert_eq!(
        report.steps[0].outcome,
        StepOutcome::Failed {
            reason: "it ended with exit code 7".into()
        }
    );
    let program = report.steps[0].program.as_ref().unwrap();
    assert_eq!(program.exit_code, Some(7));
    assert_eq!(program.stdout, "checked\n");
    assert_eq!(program.stderr, "problem\n");
    for step in [1, 2] {
        assert!(matches!(
            report.steps[step].outcome,
            StepOutcome::NotRun { .. }
        ));
    }
    assert!(!folder.at("after-runs").exists());
    assert_eq!(census(&folder.at("in")), before);
    // The sources wait for the programs, also in a retry of their own.
    let report = retry(&mut actions, PostActionStep::Sources, &host);
    assert!(matches!(
        report.steps[2].outcome,
        StepOutcome::NotRun { .. }
    ));
    assert_eq!(census(&folder.at("in")), before);

    fs::write(&flag, b"").unwrap();
    let report = retry(&mut actions, FIRST, &host);
    assert_eq!(report.steps[0].outcome, StepOutcome::Succeeded);
    assert_eq!(report.steps[0].attempts, 2);
    assert!(
        matches!(report.steps[2].outcome, StepOutcome::NotRun { .. }),
        "only the one that was asked for"
    );
    let report = run(&mut actions, &host);
    assert!(report.succeeded(), "{report:?}");
    assert_eq!(report.steps[0].attempts, 2, "not run a third time");
    assert_eq!(fs::read(folder.at("after-runs")).unwrap(), b"x\n");
    assert_eq!(host.notices.borrow().len(), 1);
}

/// A program that does not end, with a child in its group, one in a group
/// and session of its own, and no reaction to the polite request.
fn hanging(folder: &Folder, stubborn: bool) -> PathBuf {
    let at = folder.0.display();
    let trap = if stubborn { "trap '' TERM" } else { ":" };
    script(
        folder,
        "hang",
        &format!(
            "{trap}\n\
             sleep 600 &\necho $! > '{at}/child'\n\
             perl -e 'setpgrp(0, 0); $SIG{{TERM}} = \"IGNORE\" if {}; sleep 600' &\necho $! > '{at}/apart'\n\
             echo $$ > '{at}/itself'\nwait\nsleep 600",
            i32::from(stubborn)
        ),
    )
}

#[test]
fn a_program_that_hangs_ends_with_everything_it_started() {
    for (stubborn, cancelled) in [(false, false), (true, false), (false, true), (true, true)] {
        let folder = Folder::new();
        let host = FakeHost::new(&folder);
        let sources = folder.inputs();
        let before = census(&folder.at("in"));
        let program = ProgramAction {
            time_limit_seconds: if cancelled { 600 } else { 2 },
            ..ProgramAction::new(hanging(&folder, stubborn))
        };
        let mut actions = create(&folder, &host, &program_plan(program), &sources);
        let cancel = CancellationToken::new();
        let started = Instant::now();
        let stop = std::thread::spawn({
            let (cancel, itself) = (cancel.clone(), folder.at("itself"));
            move || {
                if cancelled {
                    wait_for("the program starts", || {
                        fs::read_to_string(&itself).is_ok_and(|id| id.ends_with('\n'))
                    });
                    cancel.cancel();
                }
            }
        });
        let report = actions.run(&host, &cancel, &mut |_| {}).clone();
        stop.join().unwrap();
        assert!(started.elapsed() < Duration::from_secs(30));
        if cancelled {
            assert_eq!(report.steps[0].outcome, StepOutcome::Cancelled);
        } else {
            assert!(
                matches!(&report.steps[0].outcome, StepOutcome::Failed { reason } if reason.contains("after 2 seconds")),
                "{report:?}"
            );
        }
        for name in ["itself", "child", "apart"] {
            wait_for(name, || !runs(&folder.at(name)));
        }
        assert!(matches!(
            report.steps[1].outcome,
            StepOutcome::NotRun { .. }
        ));
        assert_eq!(census(&folder.at("in")), before);
        assert_eq!(host.trashed.get(), 0);
    }
}

#[test]
fn a_process_left_running_neither_blocks_the_result_nor_is_ended() {
    let folder = Folder::new();
    let host = FakeHost::new(&folder);
    let sources = folder.inputs();
    let leave = script(
        &folder,
        "leave",
        &format!(
            "sleep 600 &\necho $! > '{}'\necho done",
            folder.at("left").display()
        ),
    );
    let mut actions = create(
        &folder,
        &host,
        &program_plan(ProgramAction::new(leave)),
        &sources,
    );
    let started = Instant::now();
    let report = run(&mut actions, &host);
    assert!(started.elapsed() < Duration::from_secs(20));
    let left = runs(&folder.at("left"));
    let id = fs::read_to_string(folder.at("left")).unwrap();
    std::process::Command::new("kill")
        .arg(id.trim())
        .status()
        .unwrap();
    assert!(left);
    assert!(report.succeeded(), "{report:?}");
    assert_eq!(report.steps[0].program.as_ref().unwrap().stdout, "done\n");
}

#[test]
fn output_is_read_to_the_end_and_only_its_last_part_kept() {
    let folder = Folder::new();
    let host = FakeHost::new(&folder);
    let sources = folder.inputs();
    let noisy = script(
        &folder,
        "noisy",
        "head -c 3000000 /dev/zero | tr '\\0' 'x'\necho the end\nhead -c 200000 /dev/zero >&2",
    );
    let report = run(
        &mut create(
            &folder,
            &host,
            &program_plan(ProgramAction::new(noisy)),
            &sources,
        ),
        &host,
    );
    assert!(report.succeeded(), "{report:?}");
    let program = report.steps[0].program.as_ref().unwrap();
    assert!(program.output_truncated);
    assert!(program.stdout.ends_with("xthe end\n"));
    assert_eq!(program.stdout.len(), 64 * 1024);
    assert_eq!(program.stderr.len(), 64 * 1024);
}

#[test]
fn a_program_that_cannot_run_is_refused_before_the_work() {
    let folder = Folder::new();
    let host = FakeHost::new(&folder);
    let sources = folder.inputs();
    let plain = folder.write("plain", b"#!/bin/sh\n");
    for (program, why) in [
        (folder.at("missing"), "is not there"),
        (folder.at("in"), "is a folder"),
        (plain, "no permission to run"),
    ] {
        let archive = folder.at("out/new.zip");
        let error = PreparedPostActions::for_inputs(
            &program_plan(ProgramAction::new(program)),
            PostActionOperation::Create,
            &sources,
            std::slice::from_ref(&archive),
            &archive,
            &host,
        )
        .map(drop)
        .unwrap_err()
        .to_string();
        assert!(error.contains(why), "{error}");
    }
}

#[test]
fn a_program_that_changed_during_the_work_does_not_run() {
    let folder = Folder::new();
    let host = FakeHost::new(&folder);
    let sources = folder.inputs();
    let before = census(&folder.at("in"));
    let program = script(&folder, "tool", "exit 0");
    let mut actions = create(
        &folder,
        &host,
        &program_plan(ProgramAction::new(&program)),
        &sources,
    );
    let ran = folder.at("ran");
    script(&folder, "tool", &format!("touch '{}'", ran.display()));
    let report = run(&mut actions, &host);
    assert!(
        matches!(&report.steps[0].outcome, StepOutcome::Failed { reason } if reason.contains("not the program it was")),
        "{report:?}"
    );
    assert!(!ran.exists());
    assert_eq!(census(&folder.at("in")), before);
}

/// A ZIP at `in/data.zip` with one script that leaves a file at `ran`.
fn archive_with_script(folder: &Folder, ran: &Path) -> PathBuf {
    script(
        folder,
        "made/setup.sh",
        &format!("touch '{}'", ran.display()),
    );
    let archive = folder.at("in/data.zip");
    write_archive(
        &plan_inputs(&[folder.at("made/setup.sh")]),
        &archive,
        &CreateOptions::default(),
        None,
    );
    archive
}

/// An archive that brings a script with the name the plan's program reads,
/// and one with the name of the program itself.
#[test]
fn an_archive_cannot_bring_the_program_or_its_script() {
    let folder = Folder::new();
    let host = FakeHost::new(&folder);
    let archive = archive_with_script(&folder, &folder.at("ran"));
    let destination = folder.at("out/data");
    let snapshot = open(&archive);
    let refusal = |program: ProgramAction| {
        PreparedPostActions::for_extraction(&program_plan(program), &snapshot, &destination, &host)
            .map(drop)
            .unwrap_err()
            .to_string()
    };
    let inside = destination.join("setup.sh");
    let inside = inside.to_str().unwrap();
    let around = folder.at("out").join("more/../data/setup.sh");
    let mine = folder.write("mine.sh", b"exit 0");
    let mine = mine.to_str().unwrap();
    for exists in [false, true] {
        if exists {
            script(&folder, "out/data/setup.sh", "exit 0");
        }
        for argument in [
            inside.to_owned(),
            destination.to_str().unwrap().to_owned(),
            around.to_str().unwrap().to_owned(),
            format!("--require={inside}"),
            format!("-I{inside}"),
        ] {
            // For every program, not only for a known interpreter.
            for program in [PathBuf::from("/bin/sh"), PathBuf::from("/bin/cat")] {
                let error = refusal(ProgramAction {
                    arguments: text(&[&argument, mine]),
                    ..ProgramAction::new(program)
                });
                assert!(
                    error.contains("the folder the archive is extracted to"),
                    "{argument}: {error}"
                );
            }
        }
    }
    // A program in the folder is refused before anything is extracted too.
    let error = refusal(ProgramAction::new(destination.join("setup.sh")));
    assert!(error.contains("could replace it"), "{error}");
    assert!(!folder.at("ran").exists());
}

/// The path leads into the folder only once the extraction has made it, for
/// example through a link that was put there meanwhile.
#[test]
fn a_path_that_leads_into_the_extraction_later_is_refused_then() {
    let folder = Folder::new();
    let host = FakeHost::new(&folder);
    let ran = folder.at("ran");
    let archive = archive_with_script(&folder, &ran);
    let destination = folder.at("out/data");
    let snapshot = open(&archive);
    let mine = script(&folder, "mine/setup.sh", "exit 0");
    let prepared = PreparedPostActions::for_extraction(
        &program_plan(ProgramAction {
            arguments: text(&[mine.to_str().unwrap()]),
            ..ProgramAction::new("/bin/sh")
        }),
        &snapshot,
        &destination,
        &host,
    )
    .unwrap();
    let extraction = crate::archive::extract_archive_with(
        &snapshot,
        &ExtractionSelection::All,
        &destination,
        &ExtractionOptions::default(),
        &extraction_limits(),
        &CancellationToken::new(),
        &mut |_| {},
    )
    .unwrap();
    fs::rename(folder.at("mine"), folder.at("away")).unwrap();
    std::os::unix::fs::symlink(&destination, folder.at("mine")).unwrap();
    let report = run(
        &mut prepared.after_extraction(&snapshot, &extraction),
        &host,
    );
    assert!(
        matches!(report.steps[0].outcome, StepOutcome::Failed { .. }),
        "{report:?}"
    );
    assert!(!ran.exists());
    assert!(archive.exists());
}

/// An interpreter runs a script that is a file of the user, before anything
/// the archive has a part in. The interpreters here are scripts of the test.
#[test]
fn an_interpreter_needs_a_script_that_is_there_before() {
    let folder = Folder::new();
    let host = FakeHost::new(&folder);
    let archive = archive_with_script(&folder, &folder.at("ran"));
    let destination = folder.at("out/data");
    let snapshot = open(&archive);
    let mine = folder.write("tools/mine", b"a script");
    let mine = mine.to_str().unwrap();
    let inner = script(&folder, "bin/python3", "exit 0");
    let inner = inner.to_str().unwrap();
    let prepare = |name: &str, arguments: &[&str]| {
        let program = script(&folder, &format!("bin/{name}"), "exit 0");
        let arguments = arguments
            .iter()
            .map(|argument| ProgramArgument::parse(argument).unwrap())
            .collect();
        PreparedPostActions::for_extraction(
            &program_plan(ProgramAction {
                arguments,
                ..ProgramAction::new(program)
            }),
            &snapshot,
            &destination,
            &host,
        )
        .map(drop)
    };
    for (name, arguments) in [
        ("python3", vec!["-W", "ignore", "{archive}"]),
        ("python3", vec!["-W", mine, "{result}"]),
        ("python3", vec!["-m", "http.server", "{result}"]),
        ("python3", vec!["-c", "import this", "{archive}"]),
        ("python3", vec!["missing.py", "{archive}"]),
        ("python3", vec!["/", "{archive}"]),
        ("python3", vec!["-X", "dev", "-u"]),
        ("python3", vec![]),
        ("perl", vec!["-I", mine, "{archive}"]),
        ("perl", vec!["-e", "print", "{archive}"]),
        ("ruby", vec!["-r", mine, "{archive}"]),
        ("node", vec!["--require=./hook.js", "{archive}"]),
        ("node", vec!["--require", mine, "{archive}"]),
        ("node", vec!["--eval", "0", "{archive}"]),
        ("bash", vec!["-o", mine, "{archive}"]),
        ("bash", vec!["--rcfile", mine, "{archive}"]),
        ("sh", vec!["-c", "cat", "{archive}"]),
        ("sh", vec!["-s", mine, "{archive}"]),
        ("env", vec!["A=b", "{archive}"]),
        ("env", vec![inner, "{archive}"]),
        ("env", vec!["-S", inner, "{archive}"]),
        ("env", vec!["A=b", inner, "-W", "ignore", "{archive}"]),
        ("env", vec!["python3", mine, "{archive}"]),
        ("pwsh", vec!["-Command", mine, "{archive}"]),
        ("pwsh", vec!["-ExecutionPolicy", mine, "{archive}"]),
        ("pwsh", vec!["-WorkingDirectory", "{result}", "-File", mine]),
        ("java", vec!["-cp", mine, "{archive}"]),
        ("java", vec!["-jar", "{archive}"]),
    ] {
        assert!(
            prepare(name, &arguments).is_err(),
            "{name} {arguments:?} was accepted"
        );
    }
    for (name, arguments) in [
        ("python3", vec![mine, "{archive}"]),
        ("python3", vec!["-W", "ignore", mine, "{archive}"]),
        ("python3.12", vec!["-Wignore", "-u", mine, "{result}"]),
        ("perl", vec!["-w", mine, "--out", "{result}"]),
        ("ruby", vec!["-W0", mine, "{archive}"]),
        ("bash", vec!["-eu", "-o", "pipefail", mine, "{archive}"]),
        ("sh", vec!["--", mine, "{archive}"]),
        ("sh", vec!["-c", "true"]),
        ("node", vec!["--no-warnings", mine, "{archive}"]),
        ("env", vec!["-i", "A=b", inner, mine, "{archive}"]),
        ("env", vec!["/bin/cat", "{archive}"]),
        (
            "pwsh",
            vec!["-NoProfile", "-File", mine, "-Path", "{archive}"],
        ),
        ("java", vec!["-Xmx1g", "-jar", mine, "{archive}"]),
        ("rsync", vec!["-a", "{archive}", "host:"]),
    ] {
        assert_eq!(prepare(name, &arguments), Ok(()), "{name} {arguments:?}");
    }
}

#[test]
fn a_program_that_deletes_the_result_keeps_the_archive() {
    let folder = Folder::new();
    let host = FakeHost::new(&folder);
    let archive = archive_with_script(&folder, &folder.at("ran"));
    let destination = folder.at("out/data");
    let snapshot = open(&archive);
    let upload = script(&folder, "upload", "rm -r \"$1\"");
    let prepared = PreparedPostActions::for_extraction(
        &program_plan(ProgramAction {
            arguments: vec![ProgramArgument::Placeholder(Placeholder::Result)],
            ..ProgramAction::new(upload)
        }),
        &snapshot,
        &destination,
        &host,
    )
    .unwrap();
    let extraction = crate::archive::extract_archive_with(
        &snapshot,
        &ExtractionSelection::All,
        &destination,
        &ExtractionOptions::default(),
        &extraction_limits(),
        &CancellationToken::new(),
        &mut |_| {},
    )
    .unwrap();
    let report = run(
        &mut prepared.after_extraction(&snapshot, &extraction),
        &host,
    );
    assert_eq!(report.steps[0].outcome, StepOutcome::Succeeded);
    assert_eq!(kept(&report, &archive).0, KeptReason::NotVerified);
    assert!(archive.exists());
    assert_eq!(host.trashed.get(), 0);
}
