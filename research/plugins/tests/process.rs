//! Real processes on macOS and Linux: the toy provider against the fixture,
//! and programs that are no workers, hang or leave others behind.
#![cfg(unix)]

use std::ffi::OsStr;
use std::path::Path;
use std::process::Command;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use arcforge_plugins_research::host::{Fault, Limits, Session};
use arcforge_plugins_research::manifest::Expected;
use arcforge_plugins_research::message::{Format, Identity, Operation};
use arcforge_plugins_research::process::{Rules, start};

const PROBE: &str = env!("CARGO_BIN_EXE_plugin-probe");
const PROVIDER: &str = env!("CARGO_BIN_EXE_toy-provider");

#[test]
fn the_toy_provider_passes_its_fixture_and_a_changed_one_does_not_start() {
    let folder = std::env::temp_dir().join(format!("arcforge-conformance-{}", std::process::id()));
    std::fs::create_dir(&folder).unwrap();
    let program = folder.join("toy-provider");
    std::fs::copy(PROVIDER, &program).unwrap();
    let manifest = Command::new(PROBE)
        .arg("manifest")
        .arg(&program)
        .output()
        .unwrap();
    assert!(manifest.status.success());
    std::fs::write(folder.join("provider.json"), manifest.stdout).unwrap();
    let check = |fixture: &str| {
        let fixture = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("fixtures")
            .join(fixture);
        Command::new(PROBE)
            .arg("conformance")
            .arg(folder.join("provider.json"))
            .arg(fixture)
            .output()
            .unwrap()
    };
    for fixture in ["toy.json", "minimal.json"] {
        let passed = check(fixture);
        assert!(passed.status.success(), "{passed:?}");
    }
    let mut changed = std::fs::read(&program).unwrap();
    changed.push(0);
    std::fs::write(&program, changed).unwrap();
    let refused = check("toy.json");
    assert_eq!(refused.status.code(), Some(2));
    assert!(String::from_utf8_lossy(&refused.stderr).contains("changed since"));
    std::fs::remove_dir_all(&folder).unwrap();
}

#[test]
fn the_fixture_is_the_one_the_code_writes() {
    let written = Command::new(PROBE).arg("fixture").output().unwrap().stdout;
    let kept = std::fs::read(Path::new(env!("CARGO_MANIFEST_DIR")).join("fixtures/toy.json"));
    assert!(
        written == kept.unwrap(),
        "run `plugin-probe fixture > fixtures/toy.json`"
    );
}

/// Connect to a shell script in place of a worker.
fn shell(script: &str, rules: Rules) -> (Fault, Duration) {
    let expected = Expected {
        provider: Identity {
            id: "org.example.toy".into(),
            version: "1.0.0".into(),
        },
        formats: vec![Format {
            id: "org.example.toy.archive".into(),
            operations: vec![Operation::List],
        }],
        module: None,
    };
    let started = Instant::now();
    let arguments = [OsStr::new("-c"), OsStr::new(script)];
    let fault = start(Path::new("/bin/sh"), &arguments, rules)
        .and_then(|link| Session::connect(link, &expected, Limits::default()))
        .err()
        .expect("a script is no worker");
    (fault, started.elapsed())
}

#[test]
fn programs_that_are_no_workers_end_soon() {
    let (fault, _) = shell("echo Usage: tool", Rules::default());
    assert!(
        matches!(&fault, Fault::Protocol(text) if text.contains("Usage: tool")),
        "{fault:?}"
    );
    let (fault, _) = shell("echo the reason >&2; exit 7", Rules::default());
    let ended = Fault::Ended {
        status: Some(7),
        diagnostics: "the reason".into(),
    };
    assert_eq!(fault, ended);
    let (fault, _) = shell("kill -SEGV $$", Rules::default());
    assert!(
        matches!(
            fault,
            Fault::Ended {
                status: Some(139),
                ..
            }
        ),
        "{fault:?}"
    );
    let (fault, _) = shell("exec yes", Rules::default());
    assert!(matches!(fault, Fault::Protocol(_)), "{fault:?}");
}

#[test]
fn a_hang_ends_at_the_time_limit_or_at_a_cancel() {
    let rules = Rules {
        time: Some(Duration::from_millis(300)),
        ..Rules::default()
    };
    let (fault, time) = shell("sleep 60", rules);
    assert_eq!(fault, Fault::LimitExceeded("time".into()));
    assert!(time < Duration::from_secs(5), "{time:?}");
    let cancel = Arc::new(AtomicBool::new(true));
    let rules = Rules {
        cancel: Arc::clone(&cancel),
        grace: Duration::from_millis(200),
        ..Rules::default()
    };
    let (fault, time) = shell("sleep 60", rules);
    assert_eq!(fault, Fault::Cancelled { forced: true });
    assert!(time < Duration::from_secs(5), "{time:?}");
    assert!(cancel.load(Ordering::Relaxed));
}

#[test]
fn a_process_left_behind_does_not_hold_the_host() {
    let marker = std::env::temp_dir().join(format!("arcforge-left-{}", std::process::id()));
    let script = format!("(sleep 2; echo alive > '{}') & exit 0", marker.display());
    let (fault, time) = shell(&script, Rules::default());
    // It said that all is well, and never spoke the protocol.
    assert!(
        matches!(&fault, Fault::Protocol(text) if text.contains("ended 8 bytes")),
        "{fault:?}"
    );
    assert!(time < Duration::from_secs(2), "{time:?}");
    std::thread::sleep(Duration::from_millis(2500));
    assert!(!marker.exists(), "the child outlived its worker");
}
