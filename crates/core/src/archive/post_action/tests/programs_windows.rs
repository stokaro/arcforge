//! Programs on Windows, with PowerShell as the program: the job object and
//! the argument quoting.

use std::process::Command;
use std::time::{Duration, Instant};

use super::*;

const POWERSHELL: &str = r"C:\Windows\System32\WindowsPowerShell\v1.0\powershell.exe";

fn powershell(command: &str, limit: u32) -> ProgramAction {
    ProgramAction {
        arguments: ["-NoProfile", "-NonInteractive", "-Command", command]
            .map(|argument| ProgramArgument::Text(argument.into()))
            .into(),
        time_limit_seconds: limit,
        ..ProgramAction::new(POWERSHELL)
    }
}

fn with(program: ProgramAction) -> PostActionPlan {
    PostActionPlan {
        programs: vec![program],
        ..trash_plan()
    }
}

fn runs(file: &Path) -> bool {
    let id = fs::read_to_string(file).unwrap();
    let listed = Command::new(r"C:\Windows\System32\tasklist.exe")
        .args(["/NH", "/FI", &format!("PID eq {}", id.trim())])
        .output()
        .unwrap();
    String::from_utf8_lossy(&listed.stdout).contains(id.trim())
}

#[test]
fn a_program_that_hangs_ends_with_everything_it_started() {
    for cancelled in [false, true] {
        let folder = Folder::new();
        let host = FakeHost::new(&folder);
        let sources = folder.inputs();
        let before = census(&folder.at("in"));
        let command = format!(
            "$p = Start-Process ping -ArgumentList '-n','600','127.0.0.1' -PassThru; \
             [IO.File]::WriteAllText('{0}\\itself', \"$PID\"); \
             [IO.File]::WriteAllText('{0}\\child', \"$($p.Id) \"); Start-Sleep 600",
            folder.0.display()
        );
        // The limit must run out after PowerShell has started its child.
        // PowerShell took more than 20 seconds to get that far on a loaded
        // Windows ARM64 runner (#825).
        let limit = if cancelled { 600 } else { 90 };
        let mut actions = create(&folder, &host, &with(powershell(&command, limit)), &sources);
        let cancel = CancellationToken::new();
        let child = folder.at("child");
        let mut ran = false;
        let report = actions
            .run(&host, &cancel, &mut |_| {
                let started = fs::read_to_string(&child).is_ok_and(|id| id.ends_with(' '));
                if started && !ran {
                    ran = runs(&child);
                    assert!(ran);
                    if cancelled {
                        cancel.cancel();
                    }
                }
            })
            .clone();
        assert!(ran, "{report:?}");
        if cancelled {
            assert_eq!(report.steps[0].outcome, StepOutcome::Cancelled);
        } else {
            assert!(
                matches!(&report.steps[0].outcome, StepOutcome::Failed { reason } if reason.contains("after 90 seconds")),
                "{report:?}"
            );
        }
        let started = Instant::now();
        for name in ["itself", "child"] {
            while runs(&folder.at(name)) {
                assert!(started.elapsed() < Duration::from_secs(20), "{name}");
                std::thread::sleep(Duration::from_millis(50));
            }
        }
        assert_eq!(census(&folder.at("in")), before);
        assert_eq!(host.trashed.get(), 0);
    }
}

#[test]
fn a_program_gets_its_arguments_and_the_context_and_its_failure_keeps_the_sources() {
    let folder = Folder::new();
    let host = FakeHost::new(&folder);
    let sources = folder.inputs();
    let before = census(&folder.at("in"));
    let command = format!(
        "[IO.File]::WriteAllText('{}\\context', [Console]::In.ReadToEnd()); \
         Write-Output \"50% \"\"of\"\" it\"; exit 7",
        folder.0.display()
    );
    let mut actions = create(&folder, &host, &with(powershell(&command, 300)), &sources);
    let report = run(&mut actions, &host);
    let program = report.steps[0].program.as_ref().unwrap();
    assert_eq!(program.exit_code, Some(7), "{report:?}");
    assert_eq!(program.stdout.trim(), "50% \"of\" it");
    let context = fs::read_to_string(folder.at("context")).unwrap();
    let document: serde_json::Value = serde_json::from_str(&context).unwrap();
    assert_eq!(document["kind"], "arcforge.post_action_context");
    assert_eq!(document["sources"].as_array().unwrap().len(), 2);
    assert_eq!(census(&folder.at("in")), before);
}
