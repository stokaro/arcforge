use std::path::PathBuf;

use super::*;

/// A full path on every system.
fn full(name: &str) -> PathBuf {
    if cfg!(windows) {
        PathBuf::from(format!(r"C:\tools\{name}"))
    } else {
        PathBuf::from(format!("/tools/{name}"))
    }
}

fn program(name: &str, arguments: &[&str]) -> PostActionPlan {
    PostActionPlan {
        programs: vec![ProgramAction {
            arguments: arguments
                .iter()
                .map(|text| ProgramArgument::parse(text).unwrap())
                .collect(),
            ..ProgramAction::new(full(name))
        }],
        ..PostActionPlan::default()
    }
}

fn whole() -> PostActionPlan {
    let mut plan = program("send", &["--file", "{archive}", "{{archive}", "-n a"]);
    plan.programs[0].time_limit_seconds = 90;
    plan.sources = SourceAction::Move {
        folder: full("Done"),
    };
    plan.reveal = true;
    plan.notify = true;
    plan
}

#[test]
fn the_default_plan_does_nothing_and_keeps_the_sources() {
    let plan = PostActionPlan::default();
    assert!(plan.is_empty());
    assert_eq!(plan.sources, SourceAction::Keep);
    assert_eq!(plan.steps(), []);
    // A file that says nothing about the sources keeps them too.
    let read = PostActionPlan::from_json(br#"{"version":1,"notify":true}"#).unwrap();
    assert_eq!(read.sources, SourceAction::Keep);
    assert_eq!(read.steps(), [PostActionStep::Notify]);
}

#[test]
fn a_plan_round_trips_through_json() {
    let plan = whole();
    let text = plan.to_json();
    assert_eq!(PostActionPlan::from_json(text.as_bytes()).unwrap(), plan);
    let value: serde_json::Value = serde_json::from_str(&text).unwrap();
    assert_eq!(value["version"], 1);
    assert_eq!(value["sources"]["action"], "move");
    assert_eq!(value["programs"][0]["arguments"][1], "{archive}");
    assert_eq!(
        value["programs"][0]["arguments"][2], "{{archive}",
        "text that looks like a placeholder stays text"
    );
    // It can be a part of another document, as in a preset.
    let within: PostActionPlan = serde_json::from_value(value).unwrap();
    assert_eq!(within, plan);
}

#[cfg(unix)]
#[test]
fn a_path_that_is_not_unicode_round_trips() {
    use std::os::unix::ffi::OsStringExt;
    let folder = PathBuf::from(std::ffi::OsString::from_vec(b"/done/\xff\n-x".to_vec()));
    let plan = PostActionPlan {
        sources: SourceAction::Move {
            folder: folder.clone(),
        },
        ..PostActionPlan::default()
    };
    let read = PostActionPlan::from_json(plan.to_json().as_bytes()).unwrap();
    assert_eq!(read.sources, SourceAction::Move { folder });
    let foreign = br#"{"version":1,"sources":{"action":"move","folder":{"encoding":"windows-utf16le","hex":"4100"}}}"#;
    assert!(matches!(
        PostActionPlan::from_json(foreign),
        Err(PlanError::Malformed { .. })
    ));
}

#[test]
fn a_plan_is_refused_rather_than_read_in_part() {
    let malformed = [
        "",
        "[]",
        "{}",
        r#"{"version":0}"#,
        r#"{"version":1,"delete":true}"#,
        r#"{"version":1,"sources":{"action":"delete"}}"#,
        r#"{"version":1,"sources":{"action":"trash","folder":"/a"}}"#,
        r#"{"version":1,"sources":{"action":"move"}}"#,
        r#"{"version":1,"sources":"trash"}"#,
        r#"{"version":1,"programs":[{"program":"/a","shell":true}]}"#,
        r#"{"version":1,"programs":[{"program":"/a","arguments":["{achive}"]}]}"#,
    ];
    for text in malformed {
        assert!(
            matches!(
                PostActionPlan::from_json(text.as_bytes()),
                Err(PlanError::Malformed { .. })
            ),
            "{text}"
        );
    }
    // The version is looked at before the fields it would explain.
    assert_eq!(
        PostActionPlan::from_json(br#"{"version":2,"upload":"x"}"#),
        Err(PlanError::NewerVersion { version: 2 })
    );
    let large = format!(r#"{{"version":1}}{}"#, " ".repeat(MAX_PLAN_BYTES));
    assert_eq!(
        PostActionPlan::from_json(large.as_bytes()),
        Err(PlanError::TooLarge)
    );
}

#[test]
fn the_actions_run_in_one_order_with_the_sources_after_the_programs() {
    assert_eq!(
        whole().steps(),
        [
            PostActionStep::Program { index: 0 },
            PostActionStep::Sources,
            PostActionStep::Reveal,
            PostActionStep::Notify,
        ]
    );
}

#[cfg_attr(arcforge_variant = "app-store", ignore = "it runs no programs")]
#[test]
fn an_edit_never_moves_its_archive_and_paths_must_be_full() {
    assert_eq!(whole().check(PostActionOperation::Create), Ok(()));
    assert_eq!(whole().check(PostActionOperation::Extract), Ok(()));
    assert!(whole().check(PostActionOperation::Edit).is_err());
    let relative = PostActionPlan {
        sources: SourceAction::Move {
            folder: "Done".into(),
        },
        ..PostActionPlan::default()
    };
    assert!(relative.check(PostActionOperation::Create).is_err());
    let mut plan = program("send", &[]);
    assert_eq!(plan.check(PostActionOperation::Edit), Ok(()));
    plan.programs[0].program = "send".into();
    assert!(plan.check(PostActionOperation::Edit).is_err());
}

#[cfg_attr(arcforge_variant = "app-store", ignore = "it runs no programs")]
#[test]
fn time_limits_and_arguments_have_bounds() {
    for (seconds, good) in [
        (0, false),
        (1, true),
        (MAX_TIME_LIMIT_SECONDS, true),
        (MAX_TIME_LIMIT_SECONDS + 1, false),
    ] {
        let mut plan = program("send", &[]);
        plan.programs[0].time_limit_seconds = seconds;
        assert_eq!(
            plan.check(PostActionOperation::Create).is_ok(),
            good,
            "{seconds}"
        );
    }
    let mut plan = program("send", &[]);
    plan.programs[0].arguments = vec![ProgramArgument::Text("a\0b".into())];
    assert!(plan.check(PostActionOperation::Create).is_err());
}

#[cfg_attr(arcforge_variant = "app-store", ignore = "it runs no programs")]
#[test]
fn an_archive_is_never_given_to_an_interpreter_as_its_script() {
    let refused: &[(&str, &[&str])] = &[
        ("sh", &["{archive}"]),
        ("bash", &["-c", "{archive}"]),
        ("bash", &["-c", "cat", "mine", "{archive}"]),
        ("python3", &["{archive}"]),
        ("python3", &["-m", "upload", "{archive}"]),
        ("python3.12", &["-u", "{result}"]),
        ("java", &["-jar", "{archive}"]),
        ("env", &["{archive}"]),
        ("cmd.exe", &["/c", "mine.bat", "{archive}"]),
        ("powershell.exe", &["-Command", "Copy-Item", "{archive}"]),
        ("pwsh", &["{archive}"]),
        ("notify.bat", &[]),
        ("notify.CMD", &["{archive}"]),
    ];
    for (name, arguments) in refused {
        assert!(
            program(name, arguments)
                .check(PostActionOperation::Extract)
                .is_err(),
            "{name} {arguments:?}"
        );
    }
    let allowed: &[(&str, &[&str])] = &[
        ("sh", &["/tools/mine.sh", "{archive}"]),
        ("bash", &["-c", "cat mine"]),
        ("python3", &["-m", "upload"]),
        (
            "powershell.exe",
            &["-NoProfile", "-File", "a.ps1", "{archive}"],
        ),
        ("cmd.exe", &["/c", "mine.exe"]),
        ("rsync", &["{archive}", "host:"]),
    ];
    for (name, arguments) in allowed {
        assert_eq!(
            program(name, arguments).check(PostActionOperation::Extract),
            Ok(()),
            "{name} {arguments:?}"
        );
    }
}

#[test]
fn a_description_names_each_action_in_order() {
    let sources = [full("a\nb.txt"), full("-rf"), full("c")];
    let subject = PlanSubject {
        operation: PostActionOperation::Create,
        sources: &sources,
    };
    let lines = describe_plan(&whole(), subject);
    let steps: Vec<_> = lines.iter().map(|line| line.step).collect();
    assert_eq!(steps, whole().steps());
    let separator = std::path::MAIN_SEPARATOR;
    assert!(
        lines[0].text.contains(&format!("tools{separator}send”"))
            && lines[0].text.contains("the archive's path")
            && lines[0].text.ends_with("for at most 90 seconds."),
        "{}",
        lines[0].text
    );
    assert!(
        lines[1]
            .text
            .starts_with(r"Move “a\nb.txt” and 2 more items to “"),
        "{}",
        lines[1].text
    );
    assert!(lines.iter().all(|line| !line.text.contains('\n')));

    let trash = PostActionPlan {
        sources: SourceAction::Trash,
        ..PostActionPlan::default()
    };
    let text = |sources: &[PathBuf]| {
        describe_plan(
            &trash,
            PlanSubject {
                operation: PostActionOperation::Extract,
                sources,
            },
        )[0]
        .text
        .clone()
    };
    let place = if cfg!(windows) {
        "the Recycle Bin"
    } else {
        "the Trash"
    };
    assert_eq!(
        text(&[]),
        format!("Move the archive to {place}, only if everything in it was extracted.")
    );
    assert_eq!(
        text(&[full("a.part1.rar"), full("a.part2.rar")]),
        format!(
            "Move the archive “a.part1.rar” with all its 2 files to {place}, only if everything in it was extracted."
        )
    );
    assert_eq!(describe_plan(&PostActionPlan::default(), subject), []);
}

#[test]
fn a_report_succeeds_only_when_every_action_did() {
    let step = |step, outcome| StepReport {
        step,
        outcome,
        attempts: 1,
        program: None,
        sources: Vec::new(),
    };
    let failed = StepOutcome::Failed {
        reason: "the Trash is full".into(),
    };
    let mut report = PostActionReport {
        steps: vec![
            step(PostActionStep::Program { index: 0 }, StepOutcome::Succeeded),
            step(PostActionStep::Sources, failed),
            step(PostActionStep::Reveal, StepOutcome::Succeeded),
        ],
    };
    assert!(!report.succeeded());
    let json = serde_json::to_value(&report).unwrap();
    assert_eq!(json["steps"][0]["step"], "program");
    assert_eq!(json["steps"][0]["index"], 0);
    assert_eq!(json["steps"][0]["status"], "succeeded");
    assert_eq!(json["steps"][1]["reason"], "the Trash is full");
    report.steps[1].outcome = StepOutcome::Succeeded;
    assert!(report.succeeded());
}

/// The App Sandbox refuses the user's own programs, so a plan with one is
/// refused before the archive work and not after it.
#[cfg(arcforge_variant = "app-store")]
#[test]
fn a_sandboxed_edition_refuses_programs_and_keeps_the_rest() {
    let mut plan = program("/usr/bin/true", &[]);
    plan.notify = true;
    let refused = plan.check(PostActionOperation::Create).unwrap_err();
    assert_eq!(
        refused.to_string(),
        "this edition of ArcForge does not run programs"
    );
    assert_eq!(
        PostActionPlan::from_json(plan.to_json().as_bytes()).unwrap(),
        plan
    );
    plan.programs.clear();
    plan.check(PostActionOperation::Create).unwrap();
}
