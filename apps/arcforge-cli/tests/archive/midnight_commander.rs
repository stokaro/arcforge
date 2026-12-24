use super::*;
use std::io::Write;
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
use std::os::unix::process::CommandExt;
use std::process::{Child, Stdio};
use std::time::{Duration, Instant};

fn packet(source: &Path, other: &[u8], selection: &[u8]) -> Vec<u8> {
    let mut packet = source.as_os_str().as_bytes().to_vec();
    packet.extend_from_slice(b"\n|other|\n");
    packet.extend_from_slice(other);
    packet.extend_from_slice(b"\n|selection|\n");
    packet.extend_from_slice(selection);
    packet.push(b'\n');
    packet
}

fn start_menu_action(fixture: &Fixture, options: &[&std::ffi::OsStr], packet: &[u8]) -> Child {
    let mut command = Command::new(env!("CARGO_BIN_EXE_afc"));
    command.arg("__mc-extract").args(options);
    start_action(fixture, command, packet)
}

fn start_action(fixture: &Fixture, mut command: Command, packet: &[u8]) -> Child {
    let mut child = command
        .current_dir(&fixture.0)
        .env("XDG_STATE_HOME", fixture.0.join("state"))
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    child.stdin.take().unwrap().write_all(packet).unwrap();
    child
}

fn menu_action(fixture: &Fixture, options: &[&std::ffi::OsStr], packet: &[u8]) -> Output {
    start_menu_action(fixture, options, packet)
        .wait_with_output()
        .unwrap()
}

#[test]
fn mc_extract_keeps_the_selection_identity_after_an_escaped_newline() {
    let fixture = Fixture::new();
    let source = fs::canonicalize(&fixture.0).unwrap();
    let exact = source.join("a\nb.zip");
    fs::rename(fixture.path(), &exact).unwrap();
    let original = fs::read(&exact).unwrap();
    fs::write(source.join("ab.zip"), b"the colliding file is not selected").unwrap();
    let target = source.join("destination");
    fs::create_dir(&target).unwrap();
    let packet = packet(&source, target.as_os_str().as_bytes(), b"a\\\nb.zip");

    let result = menu_action(&fixture, &["--other-panel".as_ref()], &packet);
    assert!(
        result.status.success(),
        "{}",
        String::from_utf8_lossy(&result.stderr)
    );
    assert!(target.join("a\nb/hello.txt").is_file());
    assert!(!target.join("ab").exists());
    assert_eq!(fs::read(exact).unwrap(), original);
}

#[test]
fn mc_extract_rejects_a_vfs_path_even_if_the_collapsed_path_is_local() {
    let fixture = Fixture::new();
    let source = fs::canonicalize(&fixture.0).unwrap();
    let shadow = source.join("other.tar/utar:/inside");
    fs::create_dir_all(&shadow).unwrap();
    let vfs = source.join("other.tar/utar://inside");
    let packet = packet(&source, vfs.as_os_str().as_bytes(), b"sample.zip");
    let result = menu_action(&fixture, &["--other-panel".as_ref()], &packet);
    assert_eq!(result.status.code(), Some(2));
    assert!(String::from_utf8_lossy(&result.stderr).contains("local"));
    assert_eq!(fs::read_dir(shadow).unwrap().count(), 0);
}

#[test]
fn mc_extract_keeps_good_outputs_and_reports_a_mixed_marked_batch() {
    let fixture = Fixture::new();
    let source = fs::canonicalize(&fixture.0).unwrap();
    fs::rename(fixture.path(), source.join("-good file.zip")).unwrap();
    fs::write(source.join("bad.zip"), b"invalid archive").unwrap();
    let target = source.join("destination");
    fs::create_dir(&target).unwrap();
    let packet = packet(&source, b"", b"./-good\\ file.zip bad.zip ");

    let result = menu_action(
        &fixture,
        &["--destination".as_ref(), target.as_os_str()],
        &packet,
    );
    assert_eq!(result.status.code(), Some(4));
    let report = String::from_utf8_lossy(&result.stderr);
    assert!(report.contains("1 succeeded, 1 failed"));
    assert!(report.contains("bad.zip"));
    assert!(target.join("-good file/hello.txt").is_file());
    assert!(!target.join("bad").exists());
    let path = source.join("state/arcforge/mc-reports");
    let mut reports = fs::read_dir(path).unwrap();
    let saved = reports.next().unwrap().unwrap().path();
    assert!(reports.next().is_none());
    assert_eq!(
        fs::metadata(&saved).unwrap().permissions().mode() & 0o777,
        0o600
    );
    let contents = fs::read_to_string(saved).unwrap();
    assert!(contents.contains("1 succeeded, 1 failed, 0 skipped"));
    assert!(contents.contains("bad.zip"));
    assert!(contents.contains("-good file.zip"));
}

/// An archive with a file that cannot be read is no success (#1035).
#[test]
fn mc_extract_counts_an_archive_with_unread_files_as_failed() {
    let fixture = Fixture::new();
    let source = fs::canonicalize(&fixture.0).unwrap();
    let samples =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../research/game-archives/fixtures");
    for name in ["v1_dir.vpk", "v1_000.vpk"] {
        fs::copy(samples.join(name), source.join(name)).unwrap();
    }
    let target = source.join("destination");
    fs::create_dir(&target).unwrap();
    let packet = packet(&source, b"", b"v1_dir.vpk ");

    let result = menu_action(
        &fixture,
        &["--destination".as_ref(), target.as_os_str()],
        &packet,
    );
    assert_eq!(result.status.code(), Some(4));
    let report = String::from_utf8_lossy(&result.stderr);
    assert!(report.contains("and 1 could not be read"), "{report}");
    assert!(report.contains("0 succeeded, 1 failed"), "{report}");
    assert!(target.join("v1_dir/text/readme.txt").is_file());
}

#[test]
fn mc_extract_requires_a_terminal_for_interactive_choices() {
    let fixture = Fixture::new();
    let source = fs::canonicalize(&fixture.0).unwrap();
    // The preflight rejects the action before it reads any selection data.
    let result = Command::new(env!("CARGO_BIN_EXE_afc"))
        .args(["__mc-extract", "--interactive"])
        .current_dir(&source)
        .env("XDG_STATE_HOME", source.join("state"))
        .stdin(Stdio::null())
        .output()
        .unwrap();
    assert_eq!(result.status.code(), Some(2));
    assert!(String::from_utf8_lossy(&result.stderr).contains("terminal"));
    assert!(!source.join("sample").exists());
    assert!(!source.join("state").exists());
}

#[test]
fn mc_extract_does_not_start_if_the_batch_report_cannot_be_created() {
    let fixture = Fixture::new();
    let source = fs::canonicalize(&fixture.0).unwrap();
    let target = source.join("destination");
    fs::create_dir(&target).unwrap();
    fs::write(source.join("state"), b"unrelated file").unwrap();
    let packet = packet(&source, target.as_os_str().as_bytes(), b"sample.zip");

    let result = menu_action(&fixture, &["--other-panel".as_ref()], &packet);
    assert_eq!(result.status.code(), Some(1));
    assert!(String::from_utf8_lossy(&result.stderr).contains("report"));
    assert_eq!(fs::read_dir(target).unwrap().count(), 0);
    assert_eq!(fs::read(source.join("state")).unwrap(), b"unrelated file");
}

#[test]
fn mc_extract_refuses_a_symlinked_report_directory() {
    let fixture = Fixture::new();
    let source = fs::canonicalize(&fixture.0).unwrap();
    let target = source.join("destination");
    fs::create_dir(&target).unwrap();
    let shared = source.join("unrelated");
    fs::create_dir(&shared).unwrap();
    fs::create_dir_all(source.join("state/arcforge")).unwrap();
    std::os::unix::fs::symlink(&shared, source.join("state/arcforge/mc-reports")).unwrap();
    let packet = packet(&source, target.as_os_str().as_bytes(), b"sample.zip");

    let result = menu_action(&fixture, &["--other-panel".as_ref()], &packet);
    assert_eq!(result.status.code(), Some(1));
    assert!(String::from_utf8_lossy(&result.stderr).contains("report"));
    assert_eq!(fs::read_dir(shared).unwrap().count(), 0);
    assert_eq!(fs::read_dir(target).unwrap().count(), 0);
}

#[cfg(target_os = "macos")]
#[test]
fn mc_extract_clears_an_inherited_read_grant_before_writing_report_data() {
    let fixture = Fixture::new();
    let source = fs::canonicalize(&fixture.0).unwrap();
    let target = source.join("destination");
    fs::create_dir(&target).unwrap();
    let reports = source.join("state/arcforge/mc-reports");
    fs::create_dir_all(&reports).unwrap();
    fs::set_permissions(&reports, fs::Permissions::from_mode(0o700)).unwrap();
    let status = Command::new("/bin/chmod")
        .args(["+a", "everyone allow read,file_inherit,only_inherit"])
        .arg(&reports)
        .status()
        .unwrap();
    assert!(status.success());

    let packet = packet(&source, target.as_os_str().as_bytes(), b"sample.zip");
    let result = menu_action(&fixture, &["--other-panel".as_ref()], &packet);
    assert!(
        result.status.success(),
        "{}",
        String::from_utf8_lossy(&result.stderr)
    );
    let report = fs::read_dir(reports)
        .unwrap()
        .next()
        .unwrap()
        .unwrap()
        .path();
    let listing = Command::new("/bin/ls")
        .args(["-le"])
        .arg(&report)
        .output()
        .unwrap();
    assert!(listing.status.success());
    assert!(!String::from_utf8_lossy(&listing.stdout).contains("allow read"));
    assert!(fs::read_to_string(report).unwrap().contains("1 succeeded"));
}

#[test]
fn mc_extract_ctrl_c_leaves_a_report_and_skips_remaining_archives() {
    const SLAVE_ENV: &str = "ARCFORGE_TEST_F2_TERMINAL";
    if let Some(slave) = std::env::var_os(SLAVE_ENV) {
        rustix::process::setsid().unwrap();
        let terminal = fs::OpenOptions::new()
            .read(true)
            .write(true)
            .open(slave)
            .unwrap();
        rustix::process::ioctl_tiocsctty(&terminal).unwrap();
        rustix::termios::tcsetpgrp(&terminal, rustix::process::getpgrp()).unwrap();
        let mut settings = rustix::termios::tcgetattr(&terminal).unwrap();
        settings
            .local_modes
            .insert(rustix::termios::LocalModes::ISIG);
        settings
            .local_modes
            .remove(rustix::termios::LocalModes::ECHO);
        settings.special_codes[rustix::termios::SpecialCodeIndex::VINTR] = 3;
        rustix::termios::tcsetattr(&terminal, rustix::termios::OptionalActions::Now, &settings)
            .unwrap();
        let error = Command::new(env!("CARGO_BIN_EXE_afc"))
            .args(["__mc-extract", "--other-panel"])
            .exec();
        panic!("could not launch CLI in the test terminal: {error}");
    }

    use rustix::pty::{OpenptFlags, grantpt, openpt, ptsname, unlockpt};
    let master = openpt(OpenptFlags::RDWR | OpenptFlags::NOCTTY).unwrap();
    rustix::io::fcntl_setfd(&master, rustix::io::FdFlags::CLOEXEC).unwrap();
    grantpt(&master).unwrap();
    unlockpt(&master).unwrap();
    let slave = ptsname(&master, Vec::new()).unwrap();
    let slave_path = std::ffi::OsStr::from_bytes(slave.as_bytes());
    // Keep the slave alive while the helper execs with piped stdio.
    let _slave_guard = fs::OpenOptions::new()
        .read(true)
        .write(true)
        .custom_flags(rustix::fs::OFlags::NOCTTY.bits() as i32)
        .open(slave_path)
        .unwrap();
    let mut master = fs::File::from(master);
    let fixture = Fixture::new();
    let source = fs::canonicalize(&fixture.0).unwrap();
    let target = source.join("destination");
    fs::create_dir(&target).unwrap();
    let mut names = Vec::new();
    for index in 0..256 {
        let name = format!("marked-{index:03}.zip");
        fs::hard_link(fixture.path(), source.join(&name)).unwrap();
        names.push(name);
    }
    let selection = names.join(" ");
    let packet = packet(&source, target.as_os_str().as_bytes(), selection.as_bytes());
    let mut command = Command::new(std::env::current_exe().unwrap());
    command
        .args([
            "--exact",
            "midnight_commander::mc_extract_ctrl_c_leaves_a_report_and_skips_remaining_archives",
        ])
        .env(SLAVE_ENV, slave_path);
    let child = start_action(&fixture, command, &packet);
    let reports = source.join("state/arcforge/mc-reports");
    let deadline = Instant::now() + Duration::from_secs(10);
    let (active, started) = loop {
        let active = fs::read_dir(&reports)
            .ok()
            .and_then(|mut entries| entries.next())
            .and_then(Result::ok)
            .map(|entry| entry.path());
        let started = active
            .as_ref()
            .and_then(|path| fs::read_to_string(path).ok())
            .is_some_and(|text| text.contains("Extracting "));
        if started || Instant::now() >= deadline {
            break (active, started);
        }
        std::thread::sleep(Duration::from_millis(2));
    };
    let signal = master.write_all(b"\x03");
    let result = child.wait_with_output().unwrap();
    assert!(started, "did not observe a started batch");
    signal.unwrap();
    assert_eq!(
        result.status.code(),
        Some(130),
        "{}",
        String::from_utf8_lossy(&result.stderr)
    );
    let report = fs::read_to_string(active.unwrap()).unwrap();
    assert!(report.contains("Batch canceled."));
    assert!(report.contains("marked-255.zip: skipped"));
    assert!(!target.join("marked-255").exists());
}

#[test]
fn mc_extract_takes_more_marked_archives_than_the_former_limits() {
    // 5,001 marked names in a selection of more than 1 MiB: the menu
    // refused both before, at 4,096 names and 1 MiB.
    let fixture = Fixture::new();
    let source = fs::canonicalize(&fixture.0).unwrap();
    fs::rename(fixture.path(), source.join("marked.zip")).unwrap();
    let target = source.join("destination");
    fs::create_dir(&target).unwrap();
    let mut selection = b"marked.zip".to_vec();
    let padding = "n".repeat(200);
    for index in 0..5_000 {
        selection.extend_from_slice(format!(" missing-{index:04}-{padding}.zip").as_bytes());
    }
    let packet = packet(&source, b"", &selection);
    assert!(packet.len() > 1024 * 1024);

    let result = menu_action(
        &fixture,
        &["--destination".as_ref(), target.as_os_str()],
        &packet,
    );
    let report = String::from_utf8_lossy(&result.stderr);
    assert_eq!(result.status.code(), Some(4), "{report}");
    assert!(
        report.contains("1 succeeded, 5000 failed, 0 skipped"),
        "{report}"
    );
    assert!(target.join("marked/hello.txt").is_file());
}

#[test]
fn mc_extract_refuses_a_malformed_selection_before_creating_output() {
    let fixture = Fixture::new();
    let target = fixture.0.join("destination");
    fs::create_dir(&target).unwrap();
    // Longer than the former 1 MiB limit, and without the menu's framing.
    let packet = vec![b'x'; 1_048_577];
    let result = menu_action(
        &fixture,
        &["--destination".as_ref(), target.as_os_str()],
        &packet,
    );
    assert_eq!(result.status.code(), Some(2));
    assert!(
        String::from_utf8_lossy(&result.stderr).contains("incomplete Midnight Commander selection")
    );
    assert_eq!(fs::read_dir(target).unwrap().count(), 0);
}

/// Midnight Commander's extraction follows the command line: it takes
/// `--max-memory-bytes`, and an archive whose decoder needs more is
/// refused with the amount, how to decode it anyway, and no output.
#[test]
fn mc_extract_names_the_memory_a_decoder_needs_and_the_option() {
    let fixture = Fixture::new();
    let source = fs::canonicalize(&fixture.0).unwrap();
    let corpus = include_str!("../../../../tests/fixtures/stream-corpus.txt");
    let line = corpus
        .lines()
        .find(|line| line.starts_with("zstd/checksum.zst "))
        .unwrap();
    let mut bytes = fixture_bytes(line.split(' ').nth(3).unwrap());
    // A 2 GiB window and no content size, as zstd --long=31 writes from a
    // pipe. ruzstd takes the window, 256 KiB for two blocks and 2 MiB of
    // tables for it.
    bytes[5] = 21 << 3;
    fs::write(source.join("long.txt.zst"), bytes).unwrap();
    let target = source.join("destination");
    fs::create_dir(&target).unwrap();
    let packet = packet(&source, b"", b"long.txt.zst ");

    let result = menu_action(
        &fixture,
        &[
            "--destination".as_ref(),
            target.as_os_str(),
            "--max-memory-bytes".as_ref(),
            "1048576".as_ref(),
        ],
        &packet,
    );
    assert_eq!(result.status.code(), Some(4));
    let report = String::from_utf8_lossy(&result.stderr);
    assert!(
        report
            .contains("long.txt.zst: decoding needs 2 GiB of memory, more than the 1 MiB allowed"),
        "{report}"
    );
    assert!(
        report.contains(
            "To decode it anyway, extract it with 'afc extract' and --max-memory-bytes 2149842945 or more."
        ),
        "{report}"
    );
    assert!(fs::read_dir(&target).unwrap().next().is_none());
}

#[test]
fn mc_extract_reports_an_encrypted_archive_without_asking_for_its_password() {
    let fixture = Fixture::new();
    let source = fs::canonicalize(&fixture.0).unwrap();
    let encrypted = super::zip_passwords::archive(&fixture, "7zip-aes256.zip");
    let original = fs::read(&encrypted).unwrap();
    let target = source.join("destination");
    fs::create_dir(&target).unwrap();
    let name = encrypted.file_name().unwrap().as_bytes();
    let packet = packet(&source, b"", name);

    // The menu action reads its selection from standard input and has no
    // way to ask for a password safely, so it must not try.
    let result = menu_action(
        &fixture,
        &["--destination".as_ref(), target.as_os_str()],
        &packet,
    );
    let report = String::from_utf8_lossy(&result.stderr);
    assert_eq!(result.status.code(), Some(4), "{report}");
    assert!(report.contains("0 succeeded, 1 failed"), "{report}");
    assert!(report.contains("password"), "{report}");
    assert_eq!(fs::read(&encrypted).unwrap(), original);
    let saved = fs::read_dir(source.join("state/arcforge/mc-reports"))
        .unwrap()
        .next()
        .unwrap()
        .unwrap()
        .path();
    let contents = fs::read_to_string(saved).unwrap();
    assert!(contents.contains("7zip-aes256.zip"));
}
