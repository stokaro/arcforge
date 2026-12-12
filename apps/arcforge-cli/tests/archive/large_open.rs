//! `list` opens an archive with more entries and a larger central directory
//! than the background budget allows, and a script can still set a limit
//! on opening (#454).

use super::*;

#[path = "../../../../tests/support/many_entries.rs"]
pub(super) mod many_entries;

use many_entries::{many_entries_name, write_many_entries};

#[test]
fn list_opens_an_archive_over_the_background_budget_unless_a_script_sets_a_limit() {
    let fixture = Fixture::new();
    let path = fixture.0.join("many.zip");
    let count = 100_001;
    let directory = write_many_entries(&path, count, 300).unwrap();
    assert!(directory > 32 * 1024 * 1024);

    let listed = cli("list", &path, &[]);
    assert!(
        listed.status.success(),
        "{}",
        String::from_utf8_lossy(&listed.stderr)
    );
    // Standard error is not a terminal here, so it has no progress line.
    assert!(listed.stderr.is_empty());
    let text = String::from_utf8(listed.stdout).unwrap();
    let rows: Vec<_> = text.lines().skip(3).collect();
    assert_eq!(rows.len(), count as usize);
    assert!(rows[0].ends_with(&format!("\t{}", many_entries_name(0))));
    assert!(rows[rows.len() - 1].starts_with(&format!("{}\t1\t1\t0\t", count - 1)));
    assert!(rows[rows.len() - 1].ends_with(&many_entries_name(count - 1)));

    for args in [
        &["--json", "--max-entries", "100000"][..],
        &["--json", "--max-read-bytes", "1048576"][..],
    ] {
        let limited = cli("list", &path, args);
        assert_eq!(limited.status.code(), Some(4), "{args:?}");
        assert!(limited.stdout.is_empty());
        let error: Value = serde_json::from_slice(&limited.stderr).unwrap();
        assert_eq!(error["data"]["error"]["kind"], "limit_exceeded", "{args:?}");
    }
    let limited = cli("info", &path, &["--json", "--max-entries", "100000"]);
    assert_eq!(limited.status.code(), Some(4));
    // A limit that only bounds writing is still refused for a listing.
    let refused = cli("list", &path, &["--max-entry-bytes", "1"]);
    assert_eq!(refused.status.code(), Some(2));
}

#[test]
fn every_command_that_opens_an_archive_accepts_the_open_limits() {
    let fixture = Fixture::new();
    let path = fixture.0.join("two.zip");
    write_many_entries(&path, 2, 0).unwrap();
    let listing = fixture.0.join("listing.csv");
    let listing = listing.to_str().unwrap();
    let commands: [(&str, &[&str]); 8] = [
        ("test", &["--json"]),
        ("hash", &["--json"]),
        ("preview", &["--json", "--entry", "0"]),
        ("inventory", &[]),
        ("filename-preview", &["--json"]),
        (
            "export-listing",
            &["--json", "--format", "csv", "--output", listing],
        ),
        ("list", &["--json"]),
        ("portable-cleanup", &["--json", "--dry-run"]),
    ];
    for (command, args) in commands {
        // A limit the archive is over refuses the open, not the option.
        let limited = cli(command, &path, &[args, &["--max-entries", "1"]].concat());
        assert_eq!(
            limited.status.code(),
            Some(4),
            "{command}: {}",
            String::from_utf8_lossy(&limited.stderr)
        );
        let error: Value = serde_json::from_slice(&limited.stderr).unwrap();
        assert_eq!(
            error["data"]["error"]["kind"], "limit_exceeded",
            "{command}"
        );
        let _ = fs::remove_file(listing);
        // Generous limits let it run.
        let bounded = cli(
            command,
            &path,
            &[
                args,
                &[
                    "--max-entries",
                    "10",
                    "--max-read-bytes",
                    "100000000",
                    "--time-limit-seconds",
                    "600",
                ],
            ]
            .concat(),
        );
        assert!(
            bounded.status.success(),
            "{command}: {}",
            String::from_utf8_lossy(&bounded.stderr)
        );
        let _ = fs::remove_file(listing);
    }
}

/// The fewest bytes an open of `path` alone needs: `list` does nothing
/// after it.
pub(super) fn fewest_bytes_to_open(path: &Path) -> u64 {
    let opens = |bytes: u64| {
        cli("list", path, &["--max-read-bytes", &bytes.to_string()])
            .status
            .success()
    };
    let (mut low, mut high) = (1_u64, 64 * 1024 * 1024);
    assert!(opens(high));
    while low < high {
        let middle = low + (high - low) / 2;
        if opens(middle) {
            high = middle;
        } else {
            low = middle + 1;
        }
    }
    assert!(!opens(low - 1));
    low
}

#[test]
fn a_read_limit_is_one_budget_for_the_open_and_the_extraction() {
    let fixture = Fixture::new();
    let path = fixture.0.join("many.zip");
    write_many_entries(&path, 5_000, 0).unwrap();
    let open_bytes = fewest_bytes_to_open(&path);

    // With that cap the open fits, but nothing is left for the extraction,
    // which the old double budget would have let read as much again.
    let destination = fixture.0.join("out");
    let limited = extract(
        &path,
        &destination,
        &["--entry", "0", "--max-read-bytes", &open_bytes.to_string()],
    );
    let error = archive_failure(limited);
    assert_eq!(error["data"]["error"]["kind"], "limit_exceeded");
    let extracted = extract(
        &path,
        &destination,
        &[
            "--entry",
            "0",
            "--max-read-bytes",
            &(open_bytes * 3).to_string(),
        ],
    );
    assert!(
        extracted.status.success(),
        "{}",
        String::from_utf8_lossy(&extracted.stderr)
    );
}

/// A listing export and a cleanup review have no read limit of their own,
/// but a script's read limit is one budget for the open and the review: the
/// entry headers they recheck are read from what the open left.
#[test]
fn a_read_limit_is_one_budget_for_the_open_and_the_review() {
    let fixture = Fixture::new();
    let path = fixture.0.join("many.zip");
    write_many_entries(&path, 5_000, 0).unwrap();
    let open_bytes = fewest_bytes_to_open(&path);
    let listing = fixture.0.join("listing.csv");
    let listing = listing.to_str().unwrap();
    let commands: [(&str, &[&str]); 2] = [
        (
            "export-listing",
            &["--json", "--format", "csv", "--output", listing],
        ),
        ("portable-cleanup", &["--json", "--dry-run"]),
    ];
    for (command, args) in commands {
        let limited = cli(
            command,
            &path,
            &[args, &["--max-read-bytes", &open_bytes.to_string()]].concat(),
        );
        assert_eq!(
            limited.status.code(),
            Some(4),
            "{command}: {}",
            String::from_utf8_lossy(&limited.stderr)
        );
        let error: Value = serde_json::from_slice(&limited.stderr).unwrap();
        assert_eq!(
            error["data"]["error"]["kind"], "limit_exceeded",
            "{command}"
        );
        assert!(!Path::new(listing).exists(), "{command}");
        let bounded = cli(
            command,
            &path,
            &[args, &["--max-read-bytes", &(open_bytes * 3).to_string()]].concat(),
        );
        assert!(
            bounded.status.success(),
            "{command}: {}",
            String::from_utf8_lossy(&bounded.stderr)
        );
        let _ = fs::remove_file(listing);
    }
}

/// The commands the user runs over an opened archive (export-listing,
/// filename-preview, convert-filenames and portable-cleanup reviews) have
/// no entry, size or time limit either (#458).
#[test]
fn listing_filename_and_cleanup_commands_have_no_default_limit() {
    let fixture = Fixture::new();
    let path = fixture.0.join("many.zip");
    let count = 100_001;
    let directory = write_many_entries(&path, count, 300).unwrap();
    assert!(directory > 32 * 1024 * 1024);

    let listing = fixture.0.join("listing.csv");
    let exported = success(cli(
        "export-listing",
        &path,
        &["--json", "--output", listing.to_str().unwrap()],
    ));
    assert_eq!(exported["data"]["records"], count);
    let text = fs::read_to_string(&listing).unwrap();
    assert!(text.contains(&many_entries_name(count - 1)));

    let preview = success(cli("filename-preview", &path, &["--json"]));
    assert_eq!(preview["kind"], "filename_preview");
    assert_eq!(
        preview["data"]["rows"].as_array().unwrap().len(),
        count as usize
    );

    let plan = success(cli("convert-filenames", &path, &["--json", "--dry-run"]));
    assert_eq!(plan["kind"], "convert_filenames_preview");
    assert_eq!(
        plan["data"]["rows"].as_array().unwrap().len(),
        count as usize
    );
    // A limit a script sets still bounds it.
    let limited = cli(
        "convert-filenames",
        &path,
        &["--json", "--dry-run", "--max-entries", "100000"],
    );
    assert_eq!(limited.status.code(), Some(4));

    let cleanup = success(cli("portable-cleanup", &path, &["--json", "--dry-run"]));
    assert_eq!(cleanup["kind"], "portable-cleanup-plan");
    assert_eq!(cleanup["data"]["removals"], json!([]));

    // Nothing was written beside the archive and the listing.
    let mut left: Vec<_> = fs::read_dir(&fixture.0)
        .unwrap()
        .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    left.sort();
    assert_eq!(left, ["listing.csv", "many.zip", "sample.zip"]);
}

/// A ZIP create and a ZIP save need no option for more than 100,000
/// entries: like the desktop's default No Limits profile they have no entry,
/// size, read or time limit. `--zip-write-limits standard` still applies the
/// Standard limits, refusing the same create and save and leaving nothing
/// behind (#458).
#[test]
fn a_zip_create_and_save_of_many_entries_need_no_option_and_standard_refuses_them() {
    let fixture = Fixture::new();
    let inputs = fixture.0.join("in");
    // 100 folders of 1,001 empty files: 100,201 entries with the folders.
    for folder in 0..100 {
        let folder = inputs.join(format!("d{folder:03}"));
        fs::create_dir_all(&folder).unwrap();
        for index in 0..1001 {
            fs::File::create(folder.join(format!("f{index:04}"))).unwrap();
        }
    }
    let create = |output: &Path, args: &[&str]| {
        Command::new(env!("CARGO_BIN_EXE_arcforge-cli"))
            .args(["create", "--json", "--compression", "stored"])
            .args(args)
            .arg("--output")
            .arg(output)
            .arg("--")
            .arg(&inputs)
            .output()
            .unwrap()
    };

    let created = fixture.0.join("created.zip");
    let report = success(create(&created, &[]));
    assert_eq!(report["data"]["report"]["files"], 100_100);
    assert!(report["data"]["report"]["folders"].as_u64().unwrap() >= 100);
    let standard = fixture.0.join("standard.zip");
    let refused = archive_failure(create(&standard, &["--zip-write-limits", "standard"]));
    assert_eq!(refused["data"]["error"]["kind"], "limit_exceeded");
    assert!(!standard.exists());

    let original = fs::read(&created).unwrap();
    let rename = |output: &Path, args: &[&str]| {
        let output = output.to_str().unwrap();
        cli(
            "rename",
            &created,
            &[
                &[
                    "--json", "--folder", "in", "--name", "renamed", "--output", output,
                ][..],
                args,
            ]
            .concat(),
        )
    };
    let renamed = fixture.0.join("renamed.zip");
    let saved = success(rename(&renamed, &[]));
    assert!(saved["data"]["entries_renamed"].as_u64().unwrap() > 100_000);
    let refused = archive_failure(rename(&standard, &["--zip-write-limits", "standard"]));
    assert_eq!(refused["data"]["error"]["kind"], "limit_exceeded");
    assert!(!standard.exists());
    assert_eq!(fs::read(&created).unwrap(), original);

    let mut left: Vec<_> = fs::read_dir(&fixture.0)
        .unwrap()
        .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    left.sort();
    assert_eq!(left, ["created.zip", "in", "renamed.zip", "sample.zip"]);
}

/// Ctrl+C stops a command that runs without a limit by itself: an export
/// over an `--inner` archive removes its private stage, publishes nothing
/// and reports that it was canceled; the command then removes the private
/// copy and its session folder and ends by the signal, which a shell
/// reports as exit status 130 (#458, #53).
#[cfg(any(target_os = "linux", target_os = "macos"))]
#[test]
fn ctrl_c_stops_an_export_and_leaves_no_stage_copy_or_session() {
    use std::os::unix::process::ExitStatusExt as _;
    use std::process::Stdio;
    use std::time::{Duration, Instant};

    use super::nested::{create_zip, session_folders, work_folders};

    let fixture = Fixture::new();
    let many = fixture.0.join("many.zip");
    write_many_entries(&many, 100_001, 300).unwrap();
    let outer = create_zip(
        &fixture.0,
        "outer.zip",
        &[("many.zip", &fs::read(&many).unwrap())],
    );
    let temporary = fixture.0.join("tmp");
    let destination = fixture.0.join("out");
    fs::create_dir(&temporary).unwrap();
    fs::create_dir(&destination).unwrap();
    let listing = destination.join("listing.csv");
    let mut child = Command::new(env!("CARGO_BIN_EXE_arcforge-cli"))
        .args(["export-listing", "--json", "--inner", "0", "--output"])
        .arg(&listing)
        .arg("--")
        .arg(&outer)
        .env("TMPDIR", &temporary)
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    // Press Ctrl+C once the export has created its stage.
    let deadline = Instant::now() + Duration::from_secs(600);
    let staged = loop {
        let staged = fs::read_dir(&destination).unwrap().any(|entry| {
            entry
                .unwrap()
                .file_name()
                .to_string_lossy()
                .starts_with(".arcforge-listing-")
        });
        if staged || child.try_wait().unwrap().is_some() || Instant::now() > deadline {
            break staged;
        }
        std::thread::sleep(Duration::from_millis(1));
    };
    assert!(staged, "the export ended before it staged the listing");
    assert_eq!(work_folders(&temporary).len(), 1, "no private copy");
    rustix::process::kill_process(
        rustix::process::Pid::from_child(&child),
        rustix::process::Signal::INT,
    )
    .unwrap();
    let output = child.wait_with_output().unwrap();
    assert_eq!(
        output.status.signal(),
        Some(2),
        "{}: {}",
        output.status,
        String::from_utf8_lossy(&output.stderr)
    );
    assert!(output.stdout.is_empty());
    // The command waits for the operation's own end, so it always reports.
    let error: Value = serde_json::from_slice(&output.stderr).unwrap();
    assert_eq!(error["data"]["error"]["kind"], "cancelled");
    assert_eq!(error["data"]["exit_code"], 130);
    assert_eq!(error["schema_version"], 1);
    assert_eq!(fs::read_dir(&destination).unwrap().count(), 0);
    assert_eq!(session_folders(&temporary), Vec::<PathBuf>::new());
}

/// A command started with SIGINT ignored, as a shell without job control
/// starts one in the background with `&`, keeps ignoring it, also a second
/// one that would end a handled command at once; SIGTERM is still handled,
/// and a second one ends the blocked command (#458, #57). Only Linux can
/// tell, from /proc.
#[cfg(target_os = "linux")]
#[test]
fn a_command_started_with_sigint_ignored_keeps_ignoring_it() {
    use std::os::unix::process::ExitStatusExt as _;
    use std::process::Stdio;
    use std::time::Duration;

    let fixture = Fixture::new();
    let output_path = fixture.0.join("blocked.rar");
    let mut child = Command::new("sh")
        .args(["-c", "trap '' INT; exec \"$0\" \"$@\""])
        .arg(env!("CARGO_BIN_EXE_arcforge-cli"))
        .arg("create")
        .arg(fixture.path())
        .arg("--output")
        .arg(&output_path)
        .args(["--format", "rar", "--password-stdin"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    // Held open, so the command waits for the password.
    let input = child.stdin.take();
    std::thread::sleep(Duration::from_secs(1));
    assert!(child.try_wait().unwrap().is_none());
    let pid = rustix::process::Pid::from_child(&child);
    for _ in 0..2 {
        rustix::process::kill_process(pid, rustix::process::Signal::INT).unwrap();
        std::thread::sleep(Duration::from_millis(200));
    }
    std::thread::sleep(Duration::from_secs(1));
    assert!(
        child.try_wait().unwrap().is_none(),
        "the ignored SIGINT stopped the command"
    );
    rustix::process::kill_process(pid, rustix::process::Signal::TERM).unwrap();
    std::thread::sleep(Duration::from_millis(500));
    assert!(
        child.try_wait().unwrap().is_none(),
        "one SIGTERM ended a command whose operation had not returned"
    );
    rustix::process::kill_process(pid, rustix::process::Signal::TERM).unwrap();
    let output = child.wait_with_output().unwrap();
    drop(input);
    assert_eq!(output.status.signal(), Some(15), "{}", output.status);
    assert!(!output_path.exists());
}

/// An operation that does not stop by itself, here one waiting for a
/// password on standard input: after the first Ctrl+C or SIGTERM the
/// command waits for it, as it waits for any operation to report its true
/// end, and a second signal ends it at once. After SIGHUP nobody is left to
/// send one, so it ends two seconds later. Either way by the signal,
/// without a report and without a file (#458, #53, #57).
#[cfg(any(target_os = "linux", target_os = "macos"))]
#[test]
fn a_blocked_command_waits_for_a_second_signal_or_ends_after_a_hang_up() {
    use std::os::unix::process::ExitStatusExt as _;
    use std::process::Stdio;
    use std::time::{Duration, Instant};

    use rustix::process::Signal;

    let fixture = Fixture::new();
    // Start the binary once, so the system has read and checked it before
    // the timed runs.
    let version = Command::new(env!("CARGO_BIN_EXE_arcforge-cli"))
        .arg("--version")
        .output()
        .unwrap();
    assert!(version.status.success());
    for (index, (signals, ends_by)) in [
        (&[Signal::INT, Signal::INT][..], 2),
        (&[Signal::TERM, Signal::INT], 2),
        (&[Signal::HUP], 1),
    ]
    .into_iter()
    .enumerate()
    {
        let output_path = fixture.0.join(format!("blocked-{index}.rar"));
        let mut child = Command::new(env!("CARGO_BIN_EXE_arcforge-cli"))
            .arg("create")
            .arg(fixture.path())
            .arg("--output")
            .arg(&output_path)
            .args(["--format", "rar", "--password-stdin"])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        // Held open, so the command waits for the password and does not
        // see the end of its input.
        let input = child.stdin.take();
        // Let it install its handler and block reading the password.
        std::thread::sleep(Duration::from_secs(1));
        assert!(child.try_wait().unwrap().is_none());
        let pid = rustix::process::Pid::from_child(&child);
        let sent = Instant::now();
        rustix::process::kill_process(pid, signals[0]).unwrap();
        if let Some(&second) = signals.get(1) {
            // Past the two seconds a hang-up allows: still waiting.
            std::thread::sleep(Duration::from_millis(2500));
            assert!(
                child.try_wait().unwrap().is_none(),
                "{signals:?}: one signal ended a command whose operation had not returned"
            );
            let again = Instant::now();
            rustix::process::kill_process(pid, second).unwrap();
            let output = child.wait_with_output().unwrap();
            // At once, well before another grace period could pass.
            assert!(again.elapsed() < Duration::from_millis(1500), "{signals:?}");
            assert_eq!(output.status.signal(), Some(ends_by), "{signals:?}");
            assert!(output.stdout.is_empty(), "{signals:?}");
            assert!(output.stderr.is_empty(), "{signals:?}");
        } else {
            let output = child.wait_with_output().unwrap();
            let waited = sent.elapsed();
            assert!(waited >= Duration::from_millis(1900), "{waited:?}");
            assert_eq!(output.status.signal(), Some(ends_by), "{signals:?}");
            assert!(output.stdout.is_empty(), "{signals:?}");
            assert!(output.stderr.is_empty(), "{signals:?}");
        }
        drop(input);
        assert!(!output_path.exists(), "{signals:?}");
    }
}
