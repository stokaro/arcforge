//! Encrypted RAR archives through the CLI (#49): the password comes from
//! standard input with --password-stdin or from the terminal with
//! --ask-password, never from the command line; a missing password exits
//! 15, a wrong one 14, and neither the password nor what was typed appears
//! in any output.

use std::io::Write;
use std::process::Stdio;

use super::*;

/// The password of rars's encrypted fixtures, from their README.
const FIXTURE_PASSWORD: &str = "password";
/// The password of archives created here; it must never be printed.
const SENTINEL: &str = "sentinel-c4e1-Пароль";

fn vendored(name: &str, fixture: &Fixture) -> PathBuf {
    let path = fixture
        .0
        .join(Path::new(name).file_name().expect("a fixture file name"));
    fs::copy(
        Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../tests/fixtures/rars")
            .join(name),
        &path,
    )
    .unwrap();
    path
}

/// Run the CLI with `input` on its standard input.
pub(super) fn with_stdin(args: &[&std::ffi::OsStr], input: &[u8]) -> Output {
    let mut child = Command::new(env!("CARGO_BIN_EXE_afc"))
        .args(args)
        .env_remove("DISPLAY")
        .env_remove("WAYLAND_DISPLAY")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("run the CLI");
    // A command that refuses its options ends without reading its input,
    // so the write can find the pipe closed.
    if let Err(error) = child.stdin.take().unwrap().write_all(input) {
        assert_eq!(error.kind(), std::io::ErrorKind::BrokenPipe, "{error}");
    }
    child.wait_with_output().unwrap()
}

pub(super) fn archive_command(
    command: &str,
    archive: &Path,
    flags: &[&str],
    input: &str,
) -> Output {
    let mut args: Vec<&std::ffi::OsStr> = vec![command.as_ref()];
    args.extend(flags.iter().map(std::ffi::OsStr::new));
    args.push("--".as_ref());
    args.push(archive.as_os_str());
    with_stdin(&args, input.as_bytes())
}

fn text(output: &Output) -> String {
    format!(
        "{}{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    )
}

#[test]
fn encrypted_headers_need_the_password_and_a_wrong_one_exits_14() {
    let fixture = Fixture::new();
    let path = vendored("rar50/header_encrypted.rar", &fixture);

    let missing = cli("list", &path, &[]);
    assert_eq!(missing.status.code(), Some(15), "{}", text(&missing));
    let message = text(&missing);
    assert!(message.contains("--ask-password"), "{message}");
    assert!(message.contains("--password-stdin"), "{message}");

    let wrong = archive_command("list", &path, &["--json", "--password-stdin"], "wrong\n");
    assert_eq!(wrong.status.code(), Some(14), "{}", text(&wrong));
    let failure: Value = serde_json::from_slice(&wrong.stderr).unwrap();
    assert_eq!(failure["data"]["exit_code"], 14);
    assert_eq!(failure["data"]["open_failure"]["kind"], "wrong_password");
    assert_eq!(
        failure["data"]["open_failure"]["evidence"], "check_value",
        "RAR 5 checks the password before decrypting: {failure}"
    );

    let listed = archive_command(
        "list",
        &path,
        &["--json", "--password-stdin"],
        "password\r\n",
    );
    assert!(listed.status.success(), "{}", text(&listed));
    let value: Value = serde_json::from_slice(&listed.stdout).unwrap();
    assert!(!value["data"]["entries"].as_array().unwrap().is_empty());

    let tested = archive_command("test", &path, &["--password-stdin"], FIXTURE_PASSWORD);
    assert!(tested.status.success(), "{}", text(&tested));
}

/// An encrypted DMG (#1230) takes the password once for all of its layers.
#[test]
fn an_encrypted_dmg_needs_its_password_and_gives_the_files_in_it() {
    let fixture = Fixture::new();
    let path = fixture.0.join("Field.dmg");
    let packed = include_bytes!("../../../../tests/fixtures/disk/encrypted-des-zlib.dmg.gz");
    let mut image = Vec::new();
    std::io::Read::read_to_end(&mut flate2::read::GzDecoder::new(&packed[..]), &mut image).unwrap();
    fs::write(&path, &image).unwrap();

    let missing = cli("list", &path, &[]);
    assert_eq!(missing.status.code(), Some(15), "{}", text(&missing));
    let out = fixture.0.join("out");
    let flags = ["--password-stdin", "--inner", "0", "--output"];
    let flags = [&flags[..], &[out.to_str().unwrap()]].concat();
    let wrong = archive_command("extract", &path, &flags, "wrong\n");
    assert_eq!(wrong.status.code(), Some(14), "{}", text(&wrong));
    assert!(!out.exists(), "a wrong password wrote something");

    let extracted = archive_command("extract", &path, &flags, "Field-Notes-1\n");
    assert!(extracted.status.success(), "{}", text(&extracted));
    let notes = fs::read(out.join("Documents/Field notes.txt")).unwrap();
    assert_eq!(notes, b"Field notes\n");
    let info = archive_command("info", &path, &["--password-stdin"], "Field-Notes-1\n");
    assert!(info.status.success(), "{}", text(&info));
    assert!(text(&info).contains("AES-128"), "{}", text(&info));
    assert_eq!(fs::read(&path).unwrap(), image);
}

/// `--password-stdin` gives one password to the archive and to every
/// `--inner` archive in it (#458).
#[test]
fn one_password_from_standard_input_opens_an_encrypted_inner_archive() {
    let fixture = Fixture::new();
    let rar = vendored("rar50/header_encrypted.rar", &fixture);
    let outer = super::nested::create_zip(
        &fixture.0,
        "outer-enc.zip",
        &[("enc.rar", &fs::read(&rar).unwrap())],
    );
    let missing = cli("list", &outer, &["--inner", "0"]);
    assert_eq!(missing.status.code(), Some(15), "{}", text(&missing));
    let message = text(&missing);
    assert!(
        message.contains("entry 0 (“enc.rar”) of “outer-enc.zip”"),
        "{message}"
    );
    assert!(message.contains("--ask-password"), "{message}");

    let listed = archive_command(
        "list",
        &outer,
        &["--json", "--inner", "0", "--password-stdin"],
        "password\n",
    );
    assert!(listed.status.success(), "{}", text(&listed));
    let value: Value = serde_json::from_slice(&listed.stdout).unwrap();
    assert!(!value["data"]["entries"].as_array().unwrap().is_empty());

    let wrong = archive_command(
        "list",
        &outer,
        &["--json", "--inner", "0", "--password-stdin"],
        "wrong\n",
    );
    assert_eq!(wrong.status.code(), Some(14), "{}", text(&wrong));
    let failure: Value = serde_json::from_slice(&wrong.stderr).unwrap();
    assert_eq!(failure["data"]["exit_code"], 14);
    assert_eq!(failure["data"]["inner"]["name"], "enc.rar");
}

/// A format with a value to check the password with refuses a wrong one when
/// the archive opens, also as an inner archive that gets the outer one. The
/// list itself needs none.
#[test]
fn a_wrong_password_for_the_files_is_refused_at_open() {
    let fixture = Fixture::new();
    let inno = fixture.0.join("setup.exe");
    let bytes = include_bytes!("../../../../tests/fixtures/inno/encrypted.bin");
    fs::write(&inno, bytes).unwrap();
    for path in [vendored("rar50/password_aes.rar", &fixture), inno] {
        let name = path.file_name().unwrap().to_str().unwrap();
        let zip = format!("{name}.zip");
        let content = fs::read(&path).unwrap();
        let outer = super::nested::create_zip(&fixture.0, &zip, &[(name, &content)]);
        for (path, options) in [
            (&path, &["--json"][..]),
            (&outer, &["--json", "--inner", "0"]),
        ] {
            let open = cli("list", path, options);
            assert!(open.status.success(), "{name}: {}", text(&open));
            let options = [options, &["--password-stdin"]].concat();
            let wrong = archive_command("list", path, &options, "wrong\n");
            assert_eq!(wrong.status.code(), Some(14), "{name}: {}", text(&wrong));
            let failure: Value = serde_json::from_slice(&wrong.stderr).unwrap();
            let error = &failure["data"]["error"];
            assert_eq!(error["kind"], "wrong_password", "{name}: {failure}");
            assert_eq!(error["detail"]["evidence"], "check_value");
        }
    }
}

#[test]
fn encrypted_files_extract_with_the_password_and_not_without() {
    let fixture = Fixture::new();
    let path = vendored("rar50/password_aes.rar", &fixture);

    // Listing needs no password: only the file data is encrypted.
    let listed = success(cli("info", &path, &["--json"]));
    let details = listed["data"]["properties"]["format_details"]
        .as_array()
        .unwrap();
    let detail = |label: &str| {
        details
            .iter()
            .find(|detail| detail["label"] == label)
            .and_then(|detail| detail["value"].as_str())
            .map(str::to_owned)
    };
    assert_eq!(
        detail("Content encryption").as_deref(),
        Some("1 of 1 entries, AES-256")
    );
    assert_eq!(detail("Header encryption").as_deref(), Some("No"));
    assert_eq!(detail("Password").as_deref(), Some("Not given"));

    let refused = fixture.0.join("refused");
    let missing = extract(&path, &refused, &[]);
    assert_eq!(missing.status.code(), Some(15), "{}", text(&missing));
    assert!(!refused.exists());

    let out = fixture.0.join("out");
    let wrong = archive_command(
        "extract",
        &path,
        &["--password-stdin", "--output", out.to_str().unwrap()],
        "wrong\n",
    );
    assert_eq!(wrong.status.code(), Some(14), "{}", text(&wrong));
    assert!(!out.exists());

    let done = archive_command(
        "extract",
        &path,
        &["--password-stdin", "--output", out.to_str().unwrap()],
        "password\n",
    );
    assert!(done.status.success(), "{}", text(&done));
    assert_eq!(
        fs::read(out.join("hello.txt")).unwrap(),
        b"Hello, RAR 5.0 fixture world.\n"
    );
}

#[test]
fn a_rar4_wrong_password_is_reported_as_one_with_damage_as_the_other_cause() {
    let fixture = Fixture::new();
    let path = vendored("rar15_40/encrypted/rar4_password.rar", &fixture);
    // RAR 4 has no password check: the wrong password opens, and the test
    // finds that it does not decrypt the file.
    let tested = archive_command("test", &path, &["--password-stdin"], "wrong\n");
    assert_eq!(tested.status.code(), Some(11), "{}", text(&tested));
    let report = text(&tested);
    assert!(report.contains("Wrong password"), "{report}");
    assert!(report.contains("damaged"), "{report}");

    let previewed = archive_command(
        "preview",
        &path,
        &["--json", "--entry", "0", "--password-stdin"],
        "wrong\n",
    );
    assert_eq!(previewed.status.code(), Some(14), "{}", text(&previewed));

    let right = archive_command("test", &path, &["--password-stdin"], "password\n");
    assert!(right.status.success(), "{}", text(&right));
}

#[test]
fn create_writes_an_encrypted_rar_from_a_password_on_standard_input() {
    let fixture = Fixture::new();
    let input = fixture.0.join("notes");
    fs::create_dir(&input).unwrap();
    fs::write(input.join("secret.txt"), b"only with the password\n").unwrap();
    let output = fixture.0.join("secret.rar");
    let created = with_stdin(
        &[
            "create".as_ref(),
            output.as_os_str(),
            "--json".as_ref(),
            "--format".as_ref(),
            "rar".as_ref(),
            "--password-stdin".as_ref(),
            "--encrypt-names".as_ref(),
            input.as_os_str(),
        ],
        format!("{SENTINEL}\n").as_bytes(),
    );
    assert!(created.status.success(), "{}", text(&created));
    let value: Value = serde_json::from_slice(&created.stdout).unwrap();
    assert_eq!(value["data"]["encrypted"], true);
    assert_eq!(value["data"]["names_encrypted"], true);
    assert!(!text(&created).contains(SENTINEL));

    let locked = cli("list", &output, &["--json"]);
    assert_eq!(locked.status.code(), Some(15));
    let listed = archive_command("list", &output, &["--json", "--password-stdin"], SENTINEL);
    assert!(listed.status.success(), "{}", text(&listed));
    let value: Value = serde_json::from_slice(&listed.stdout).unwrap();
    assert!(
        value["data"]["entries"]
            .as_array()
            .unwrap()
            .iter()
            .any(|entry| entry["name"]["display"] == "notes/secret.txt"),
        "{value}"
    );
    assert!(!text(&listed).contains(SENTINEL));

    // Names need a password.
    let names = cli(
        "create",
        &input,
        &[
            "--format",
            "rar",
            "--encrypt-names",
            "--output",
            fixture.0.join("names.rar").to_str().unwrap(),
        ],
    );
    assert_eq!(names.status.code(), Some(2), "{}", text(&names));
}

/// A RAR 5 archive whose headers RAR 7.23 encrypted, with a quick-open
/// record (#402): delete, rename and comment save it with the password from
/// standard input, and the saved archive still needs it to be listed.
#[test]
fn a_rar_with_encrypted_headers_and_quick_open_is_edited_with_its_password() {
    const PASSWORD: &str = "quick-open\n";
    let fixture = Fixture::new();
    // The fixture's first archive, with a comment and a recovery record.
    let hex: String =
        include_str!("../../../../tests/fixtures/rar-header-encrypted-quick-open.hex")
            .lines()
            .skip_while(|line| *line != "services.rar")
            .skip(1)
            .take_while(|line| !line.contains('.'))
            .collect();
    let path = fixture.0.join("services.rar");
    fs::write(&path, fixture_bytes(&hex)).unwrap();
    let original = fs::read(&path).unwrap();
    let listed = |archive: &Path| -> Value {
        let output = archive_command("list", archive, &["--json", "--password-stdin"], PASSWORD);
        assert!(output.status.success(), "{}", text(&output));
        serde_json::from_slice(&output.stdout).unwrap()
    };
    let id = |archive: &Path, name: &str| -> String {
        listed(archive)["data"]["entries"]
            .as_array()
            .unwrap()
            .iter()
            .find(|entry| entry["name"]["display"] == name)
            .unwrap_or_else(|| panic!("{name}"))["id"]
            .to_string()
    };
    let saved = |output: Output| assert!(output.status.success(), "{}", text(&output));

    let deleted = fixture.0.join("deleted.rar");
    saved(archive_command(
        "delete",
        &path,
        &[
            "--json",
            "--entry",
            &id(&path, "Quick Open/notes/gamma.txt"),
            "--output",
            deleted.to_str().unwrap(),
            "--password-stdin",
        ],
        PASSWORD,
    ));
    assert_eq!(fs::read(&path).unwrap(), original);
    let missing = cli("list", &deleted, &[]);
    assert_eq!(missing.status.code(), Some(15), "{}", text(&missing));

    saved(archive_command(
        "rename",
        &deleted,
        &[
            "--entry",
            &id(&deleted, "Quick Open/beta.txt"),
            "--name",
            "renamed.txt",
            "--in-place",
            "--password-stdin",
        ],
        PASSWORD,
    ));
    saved(archive_command(
        "comment",
        &deleted,
        &["--text", "Second edition", "--in-place", "--password-stdin"],
        PASSWORD,
    ));

    let names: Vec<String> = listed(&deleted)["data"]["entries"]
        .as_array()
        .unwrap()
        .iter()
        .map(|entry| entry["name"]["display"].as_str().unwrap().to_owned())
        .collect();
    assert!(
        names.contains(&"Quick Open/renamed.txt".to_owned()),
        "{names:?}"
    );
    assert!(
        !names.iter().any(|name| name.contains("gamma")),
        "{names:?}"
    );
    let info = archive_command("info", &deleted, &["--json", "--password-stdin"], PASSWORD);
    assert!(info.status.success(), "{}", text(&info));
    let info: Value = serde_json::from_slice(&info.stdout).unwrap();
    assert_eq!(
        info["data"]["properties"]["comment"]["text"],
        "Second edition"
    );
    let detail = |label: &str| {
        info["data"]["properties"]["format_details"]
            .as_array()
            .unwrap()
            .iter()
            .find(|detail| detail["label"] == label)
            .map(|detail| detail["value"].as_str().unwrap().to_owned())
    };
    assert_eq!(
        detail("Header encryption").as_deref(),
        Some("Yes; names and the list of entries are encrypted")
    );
    assert_eq!(detail("Recovery record").as_deref(), Some("Yes"));
    let tested = archive_command("test", &deleted, &["--json", "--password-stdin"], PASSWORD);
    assert!(tested.status.success(), "{}", text(&tested));
    let tested: Value = serde_json::from_slice(&tested.stdout).unwrap();
    assert_eq!(tested["data"]["report"]["outcome"], "verified");
}

/// RAR 5 and RAR 4 archives whose files are encrypted behind readable
/// headers (#507): delete and rename save them with the password from
/// standard input; without it they exit 15 and with a wrong one 14, and
/// neither writes anything.
#[test]
fn encrypted_files_behind_readable_headers_are_edited_with_the_password() {
    for format in ["rar", "rar4"] {
        let fixture = Fixture::new();
        let input = fixture.0.join("notes");
        fs::create_dir(&input).unwrap();
        fs::write(input.join("a.txt"), "first file\n".repeat(50)).unwrap();
        fs::write(input.join("b.txt"), "second file\n".repeat(50)).unwrap();
        let path = fixture.0.join("locked.rar");
        let created = with_stdin(
            &[
                "create".as_ref(),
                path.as_os_str(),
                "--format".as_ref(),
                format.as_ref(),
                "--password-stdin".as_ref(),
                input.as_os_str(),
            ],
            format!("{SENTINEL}\n").as_bytes(),
        );
        assert!(created.status.success(), "{format}: {}", text(&created));
        let original = fs::read(&path).unwrap();
        // The names are readable without the password.
        let id = |archive: &Path, name: &str| {
            let listed = cli("list", archive, &["--json"]);
            assert!(listed.status.success(), "{format}: {}", text(&listed));
            let listed: Value = serde_json::from_slice(&listed.stdout).unwrap();
            listed["data"]["entries"]
                .as_array()
                .unwrap()
                .iter()
                .find(|entry| entry["name"]["display"] == name)
                .unwrap_or_else(|| panic!("{name}"))["id"]
                .to_string()
        };
        let remove_id = id(&path, "notes/a.txt");
        let output = fixture.0.join("saved.rar");
        let delete = |input: &str| {
            archive_command(
                "delete",
                &path,
                &[
                    "--entry",
                    &remove_id,
                    "--output",
                    output.to_str().unwrap(),
                    "--password-stdin",
                ],
                input,
            )
        };
        let missing = cli(
            "delete",
            &path,
            &["--entry", &remove_id, "--output", output.to_str().unwrap()],
        );
        assert_eq!(
            missing.status.code(),
            Some(15),
            "{format}: {}",
            text(&missing)
        );
        assert!(
            text(&missing).contains(&format!(
                "entry {remove_id} is encrypted and needs a password"
            )),
            "{format}: {}",
            text(&missing)
        );
        let wrong = delete("not the password\n");
        assert_eq!(wrong.status.code(), Some(14), "{format}: {}", text(&wrong));
        assert!(!output.exists());
        assert_eq!(fs::read(&path).unwrap(), original);

        let saved = delete(&format!("{SENTINEL}\n"));
        assert!(saved.status.success(), "{format}: {}", text(&saved));
        let renamed = archive_command(
            "rename",
            &output,
            &[
                "--entry",
                &id(&output, "notes/b.txt"),
                "--name",
                "renamed.txt",
                "--in-place",
                "--password-stdin",
            ],
            &format!("{SENTINEL}\n"),
        );
        assert!(renamed.status.success(), "{format}: {}", text(&renamed));
        let tested = archive_command(
            "test",
            &output,
            &["--json", "--password-stdin"],
            &format!("{SENTINEL}\n"),
        );
        assert!(tested.status.success(), "{format}: {}", text(&tested));
        let tested: Value = serde_json::from_slice(&tested.stdout).unwrap();
        assert_eq!(tested["data"]["report"]["outcome"], "verified", "{format}");
        let entries = tested["data"]["report"]["entries"].as_array().unwrap();
        assert!(
            entries
                .iter()
                .any(|entry| entry["name"] == "notes/renamed.txt" && entry["result"] == "verified"),
            "{format}: {tested}"
        );
        let unpacked = fixture.0.join("unpacked");
        let extracted = archive_command(
            "extract",
            &output,
            &["--output", unpacked.to_str().unwrap(), "--password-stdin"],
            &format!("{SENTINEL}\n"),
        );
        assert!(extracted.status.success(), "{format}: {}", text(&extracted));
        assert_eq!(
            fs::read(unpacked.join("notes/renamed.txt")).unwrap(),
            fs::read(input.join("b.txt")).unwrap()
        );
        assert!(!unpacked.join("notes/a.txt").exists());
        assert_eq!(fs::read(&path).unwrap(), original);
        for output in [&missing, &wrong, &saved, &renamed, &extracted] {
            assert!(!text(output).contains(SENTINEL), "{format}");
        }
    }
}

#[test]
fn an_empty_or_unreadable_password_on_standard_input_is_refused() {
    let fixture = Fixture::new();
    let path = vendored("rar50/header_encrypted.rar", &fixture);
    let empty = archive_command("list", &path, &["--password-stdin"], "\n");
    assert_eq!(empty.status.code(), Some(2), "{}", text(&empty));
    let both = archive_command(
        "list",
        &path,
        &["--password-stdin", "--ask-password"],
        "password\n",
    );
    assert_eq!(both.status.code(), Some(2), "{}", text(&both));
}

/// The terminal prompt, in a pseudo-terminal that this test binary makes the
/// CLI's controlling terminal: echo is off, a wrong password is asked
/// again, and Ctrl+C at the prompt cancels and restores the terminal.
#[cfg(any(target_os = "linux", target_os = "macos", target_os = "freebsd"))]
mod terminal {
    use std::io::Read;
    use std::os::unix::ffi::OsStrExt;
    use std::os::unix::fs::OpenOptionsExt;
    use std::os::unix::process::CommandExt;
    use std::time::{Duration, Instant};

    use super::*;

    const SLAVE_ENV: &str = "ARCFORGE_TEST_PASSWORD_TERMINAL";
    const ARGS_ENV: &str = "ARCFORGE_TEST_PASSWORD_ARGS";
    /// Between arguments in `ARGS_ENV`, which cannot hold a NUL. The test
    /// paths never contain it.
    const SEPARATOR: u8 = 0x1f;

    /// In the re-executed test process: take the terminal named in the
    /// environment as the controlling terminal, or none at all when it is
    /// empty, then become the CLI.
    fn become_cli() {
        let Some(slave) = std::env::var_os(SLAVE_ENV) else {
            return;
        };
        rustix::process::setsid().unwrap();
        if !slave.is_empty() {
            let terminal = fs::OpenOptions::new()
                .read(true)
                .write(true)
                .open(&slave)
                .unwrap();
            rustix::process::ioctl_tiocsctty(&terminal).unwrap();
        }
        let args = std::env::var_os(ARGS_ENV).unwrap();
        let args: Vec<&std::ffi::OsStr> = args
            .as_bytes()
            .split(|&byte| byte == SEPARATOR)
            .map(std::ffi::OsStr::from_bytes)
            .collect();
        let error = Command::new(env!("CARGO_BIN_EXE_afc"))
            .args(args)
            .env_remove(SLAVE_ENV)
            .env_remove(ARGS_ENV)
            .exec();
        panic!("could not start the CLI: {error}");
    }

    /// As [`become_cli`], but run the CLI as a child of the session leader
    /// instead of becoming it, so the terminal outlives it: print its
    /// process ID, wait for it, then print how it ended and the terminal's
    /// local modes as it left them. (A session leader's exit revokes the
    /// terminal, and macOS resets the settings of a revoked one.)
    fn watch_cli() {
        use std::io::Write as _;
        use std::os::unix::process::ExitStatusExt as _;

        let Some(slave) = std::env::var_os(SLAVE_ENV) else {
            return;
        };
        rustix::process::setsid().unwrap();
        let terminal = fs::OpenOptions::new()
            .read(true)
            .write(true)
            .open(&slave)
            .unwrap();
        rustix::process::ioctl_tiocsctty(&terminal).unwrap();
        let args = std::env::var_os(ARGS_ENV).unwrap();
        let args: Vec<&std::ffi::OsStr> = args
            .as_bytes()
            .split(|&byte| byte == SEPARATOR)
            .map(std::ffi::OsStr::from_bytes)
            .collect();
        let mut cli = Command::new(env!("CARGO_BIN_EXE_afc"))
            .args(args)
            .env_remove(SLAVE_ENV)
            .env_remove(ARGS_ENV)
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .unwrap();
        let mut stdout = std::io::stdout();
        writeln!(stdout, "cli-pid {}", cli.id()).unwrap();
        stdout.flush().unwrap();
        // A second prompt after cancellation would otherwise block the
        // parent waiting for a status line indefinitely.
        let deadline = Instant::now() + Duration::from_secs(30);
        let status = loop {
            if let Some(status) = cli.try_wait().unwrap() {
                break status;
            }
            if Instant::now() >= deadline {
                let _ = cli.kill();
                let _ = cli.wait();
                panic!("CLI did not leave the password prompt");
            }
            std::thread::sleep(Duration::from_millis(10));
        };
        writeln!(stdout, "cli-code {}", status.code().unwrap_or(-1)).unwrap();
        let modes = rustix::termios::tcgetattr(&terminal).unwrap().local_modes;
        writeln!(
            stdout,
            "cli-ended {} {}",
            status.signal().unwrap_or(0),
            modes.bits()
        )
        .unwrap();
        stdout.flush().unwrap();
        std::process::exit(0);
    }

    fn joined(args: &[&std::ffi::OsStr]) -> std::ffi::OsString {
        let mut bytes = Vec::new();
        for (index, arg) in args.iter().enumerate() {
            if index > 0 {
                bytes.push(SEPARATOR);
            }
            bytes.extend_from_slice(arg.as_bytes());
        }
        std::ffi::OsString::from(std::ffi::OsStr::from_bytes(&bytes))
    }

    /// A pseudo-terminal whose output a thread reads all the time: a
    /// session leader that exits waits until its terminal output is read.
    struct Pty {
        master: fs::File,
        slave: std::ffi::OsString,
        slave_guard: fs::File,
        seen: std::sync::Arc<std::sync::Mutex<Vec<u8>>>,
        /// How much of `seen` the waits have passed.
        cursor: std::cell::Cell<usize>,
    }

    fn pty() -> Pty {
        use rustix::pty::{OpenptFlags, grantpt, openpt, ptsname, unlockpt};
        let master = openpt(OpenptFlags::RDWR | OpenptFlags::NOCTTY).unwrap();
        rustix::io::fcntl_setfd(&master, rustix::io::FdFlags::CLOEXEC).unwrap();
        grantpt(&master).unwrap();
        unlockpt(&master).unwrap();
        let slave = ptsname(&master, Vec::new()).unwrap();
        let slave = std::ffi::OsStr::from_bytes(slave.as_bytes()).to_owned();
        // Keep the slave open so the master does not see a hang-up before
        // the CLI opens it.
        let slave_guard = fs::OpenOptions::new()
            .read(true)
            .write(true)
            .custom_flags(rustix::fs::OFlags::NOCTTY.bits() as i32)
            .open(&slave)
            .unwrap();
        let master = fs::File::from(master);
        let seen = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
        let mut reader = master.try_clone().unwrap();
        let shared = std::sync::Arc::clone(&seen);
        // Ends when the last slave closes and the master reads an error.
        std::thread::spawn(move || {
            let mut buffer = [0_u8; 256];
            while let Ok(count) = reader.read(&mut buffer) {
                if count == 0 {
                    break;
                }
                shared.lock().unwrap().extend_from_slice(&buffer[..count]);
            }
        });
        Pty {
            master,
            slave,
            slave_guard,
            seen,
            cursor: std::cell::Cell::new(0),
        }
    }

    impl Pty {
        /// Wait until the terminal has shown `wanted` since the last call,
        /// or fail after a while.
        fn wait_for(&self, wanted: &str) {
            let deadline = Instant::now() + Duration::from_secs(20);
            loop {
                {
                    let seen = self.seen.lock().unwrap();
                    let start = self.cursor.get().min(seen.len());
                    if let Some(at) = seen[start..]
                        .windows(wanted.len())
                        .position(|window| window == wanted.as_bytes())
                    {
                        self.cursor.set(start + at + wanted.len());
                        return;
                    }
                    assert!(
                        Instant::now() < deadline,
                        "waited for {wanted:?}; the terminal shows {:?}",
                        String::from_utf8_lossy(&seen)
                    );
                }
                std::thread::sleep(Duration::from_millis(10));
            }
        }

        /// Everything the terminal showed.
        fn transcript(&self) -> String {
            String::from_utf8_lossy(&self.seen.lock().unwrap()).into_owned()
        }
    }

    fn spawn(
        test: &str,
        slave: &std::ffi::OsStr,
        args: &[&std::ffi::OsStr],
    ) -> std::process::Child {
        Command::new(std::env::current_exe().unwrap())
            .args(["--exact", test, "--nocapture"])
            .env(SLAVE_ENV, slave)
            .env(ARGS_ENV, joined(args))
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap()
    }

    #[test]
    fn ask_password_retries_a_wrong_password_without_echo() {
        become_cli();
        let fixture = Fixture::new();
        let path = vendored("rar50/header_encrypted.rar", &fixture);
        let mut pty = pty();
        let child = spawn(
            "passwords::terminal::ask_password_retries_a_wrong_password_without_echo",
            &pty.slave,
            &[
                "list".as_ref(),
                "--json".as_ref(),
                "--ask-password".as_ref(),
                "--".as_ref(),
                path.as_os_str(),
            ],
        );
        pty.wait_for("Password for “header_encrypted.rar”: ");
        pty.master.write_all(b"wrong-typed\r").unwrap();
        pty.wait_for("is not correct");
        pty.wait_for("Password for");
        // Backspace removes the last character typed.
        pty.master.write_all(b"passwordx\x7f\r").unwrap();
        let output = child.wait_with_output().unwrap();
        assert!(
            output.status.success(),
            "{}{}",
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        );
        let terminal = pty.transcript();
        assert!(!terminal.contains("wrong-typed"), "echoed: {terminal}");
        assert!(!terminal.contains("passwordx"), "echoed: {terminal}");
        // The re-executed test harness prints its header before the CLI
        // takes over.
        let stdout = String::from_utf8_lossy(&output.stdout);
        let json = &stdout[stdout.find('{').expect("JSON from the CLI")..];
        let value: Value = serde_json::from_str(json).unwrap();
        assert!(!value["data"]["entries"].as_array().unwrap().is_empty());
        assert!(!String::from_utf8_lossy(&output.stdout).contains("wrong-typed"));
    }

    fn encrypted_zip(fixture: &Fixture) -> std::path::PathBuf {
        let path = fixture.0.join("secret.zip");
        let input = fixture.0.join("note.txt");
        fs::write(&input, b"a note").unwrap();
        let args: [&std::ffi::OsStr; 4] = [
            "create".as_ref(),
            path.as_os_str(),
            "--password-stdin".as_ref(),
            input.as_os_str(),
        ];
        assert!(with_stdin(&args, b"old-typed\n").status.success());
        path
    }

    /// Keep a session leader alive so a terminal reset on its exit cannot
    /// mask a missing restoration by the command under test.
    #[test]
    fn zip_prompt_restores_terminal_flags_before_its_session_ends() {
        use rustix::termios::{LocalModes, tcgetattr};
        use std::io::BufRead as _;

        watch_cli();
        let fixture = Fixture::new();
        let archive = encrypted_zip(&fixture);
        let saved = fs::read(&archive).unwrap();
        for signal in [false, true] {
            let pty = pty();
            let before = tcgetattr(&pty.slave_guard).unwrap().local_modes;
            let mut watcher = spawn(
                "passwords::terminal::zip_prompt_restores_terminal_flags_before_its_session_ends",
                &pty.slave,
                &[
                    "password".as_ref(),
                    "--ask-password".as_ref(),
                    "--ask-new-password".as_ref(),
                    "--in-place".as_ref(),
                    "--".as_ref(),
                    archive.as_os_str(),
                ],
            );
            let mut lines = std::io::BufReader::new(watcher.stdout.take().unwrap())
                .lines()
                .map(Result::unwrap);
            let mut field = |key: &str| {
                lines
                    .find_map(|line| line.strip_prefix(key).map(str::to_owned))
                    .unwrap_or_else(|| {
                        panic!(
                            "no {key} from watcher, terminal showed {:?}",
                            pty.transcript()
                        )
                    })
            };
            let pid = field("cli-pid ").parse().unwrap();
            pty.wait_for("Password for “secret.zip”: ");
            assert!(
                !tcgetattr(&pty.slave_guard)
                    .unwrap()
                    .local_modes
                    .contains(LocalModes::ECHO)
            );
            if signal {
                rustix::process::kill_process(
                    rustix::process::Pid::from_raw(pid).unwrap(),
                    rustix::process::Signal::TERM,
                )
                .unwrap();
            } else {
                (&pty.master).write_all(b"partial\x03").unwrap();
            }
            let code = field("cli-code ");
            assert_eq!(
                code,
                if signal { "-1" } else { "15" },
                "{}",
                pty.transcript()
            );
            let end = field("cli-ended ");
            let (ended, flags) = end.split_once(' ').unwrap();
            assert_eq!(ended, if signal { "15" } else { "0" });
            let after = LocalModes::from_bits_retain(flags.parse().unwrap());
            let changed =
                LocalModes::ECHO | LocalModes::ICANON | LocalModes::ISIG | LocalModes::IEXTEN;
            assert_eq!(after & changed, before & changed);
            assert!(watcher.wait().unwrap().success());
            assert_eq!(fs::read(&archive).unwrap(), saved);
        }
    }

    /// `password --ask-new-password` asks for the password the ZIP has, then
    /// twice for the new one, and again when the two differ (#77).
    #[test]
    fn a_new_password_is_asked_for_twice() {
        become_cli();
        let fixture = Fixture::new();
        let path = encrypted_zip(&fixture);
        let mut pty = pty();
        let child = spawn(
            "passwords::terminal::a_new_password_is_asked_for_twice",
            &pty.slave,
            &[
                "password".as_ref(),
                "--ask-password".as_ref(),
                "--ask-new-password".as_ref(),
                "--in-place".as_ref(),
                "--".as_ref(),
                path.as_os_str(),
            ],
        );
        pty.wait_for("Password for “secret.zip”: ");
        pty.master.write_all(b"old-typed\r").unwrap();
        pty.wait_for("New password: ");
        pty.master.write_all(b"new-typed\r").unwrap();
        pty.wait_for("Enter it again: ");
        pty.master.write_all(b"mistyped\r").unwrap();
        pty.wait_for("do not match");
        pty.wait_for("New password: ");
        pty.master.write_all(b"new-typed\r").unwrap();
        pty.wait_for("Enter it again: ");
        pty.master.write_all(b"new-typed\r").unwrap();
        let output = child.wait_with_output().unwrap();
        assert!(output.status.success(), "{}", text(&output));
        assert!(text(&output).contains("New password; 1 file encrypted with AES-256"));
        let shown = pty.transcript() + &text(&output);
        assert!(!shown.contains("typed"), "echoed: {shown}");
        let tested = archive_command("test", &path, &["--password-stdin"], "new-typed\n");
        assert!(tested.status.success(), "{}", text(&tested));
    }

    #[test]
    fn ctrl_c_at_the_prompt_cancels_with_the_terminal_restored() {
        become_cli();
        let fixture = Fixture::new();
        let path = vendored("rar50/password_aes.rar", &fixture);
        let mut pty = pty();
        let before = rustix::termios::tcgetattr(&pty.slave_guard).unwrap();
        let out = fixture.0.join("out");
        let child = spawn(
            "passwords::terminal::ctrl_c_at_the_prompt_cancels_with_the_terminal_restored",
            &pty.slave,
            &[
                "extract".as_ref(),
                "--ask-password".as_ref(),
                "--output".as_ref(),
                out.as_os_str(),
                "--".as_ref(),
                path.as_os_str(),
            ],
        );
        pty.wait_for("Password for “password_aes.rar”: ");
        pty.master.write_all(b"abc\x03").unwrap();
        let output = child.wait_with_output().unwrap();
        // Cancelled: the encrypted file still needs its password.
        assert_eq!(
            output.status.code(),
            Some(15),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
        assert!(!out.exists());
        // The CLI was the session leader, so its exit revoked the open
        // slave; a new opening reads the settings it left.
        let reopened = fs::OpenOptions::new()
            .read(true)
            .write(true)
            .custom_flags(rustix::fs::OFlags::NOCTTY.bits() as i32)
            .open(&pty.slave)
            .unwrap();
        let after = rustix::termios::tcgetattr(&reopened).unwrap();
        assert_eq!(after.local_modes, before.local_modes);
    }

    /// An encrypted archive inside one that needs no password asks for
    /// its own, naming the layer (#458).
    #[test]
    fn ask_password_asks_for_an_encrypted_inner_archive_by_its_layer() {
        become_cli();
        let fixture = Fixture::new();
        let rar = vendored("rar50/header_encrypted.rar", &fixture);
        let outer = super::super::nested::create_zip(
            &fixture.0,
            "outer-enc.zip",
            &[("enc.rar", &fs::read(&rar).unwrap())],
        );
        let mut pty = pty();
        let child = spawn(
            "passwords::terminal::ask_password_asks_for_an_encrypted_inner_archive_by_its_layer",
            &pty.slave,
            &[
                "list".as_ref(),
                "--json".as_ref(),
                "--ask-password".as_ref(),
                "--inner".as_ref(),
                "0".as_ref(),
                "--".as_ref(),
                outer.as_os_str(),
            ],
        );
        pty.wait_for("Password for entry 0 (“enc.rar”) of “outer-enc.zip”: ");
        pty.master.write_all(b"wrong-typed\r").unwrap();
        pty.wait_for("The password for entry 0 (“enc.rar”) of “outer-enc.zip” is not correct.");
        pty.wait_for("Password for entry 0 (“enc.rar”) of “outer-enc.zip”: ");
        pty.master.write_all(b"password\r").unwrap();
        let output = child.wait_with_output().unwrap();
        assert!(
            output.status.success(),
            "{}{}",
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        );
        let terminal = pty.transcript();
        assert!(!terminal.contains("wrong-typed"), "echoed: {terminal}");
        // The outer archive needed no password, so nothing asked for it.
        assert!(
            !terminal.contains("Password for “outer-enc.zip”"),
            "{terminal}"
        );
        let stdout = String::from_utf8_lossy(&output.stdout);
        let json = &stdout[stdout.find('{').expect("JSON from the CLI")..];
        let value: Value = serde_json::from_str(json).unwrap();
        assert!(!value["data"]["entries"].as_array().unwrap().is_empty());
    }

    /// An inner archive whose files are encrypted asks for their password
    /// when the command reads them (#458).
    #[test]
    fn ask_password_asks_for_the_files_of_an_inner_archive_it_extracts() {
        become_cli();
        let fixture = Fixture::new();
        let rar = vendored("rar50/password_aes.rar", &fixture);
        let outer = super::super::nested::create_zip(
            &fixture.0,
            "outer.zip",
            &[("aes.rar", &fs::read(&rar).unwrap())],
        );
        let out = fixture.0.join("out");
        let mut pty = pty();
        let child = spawn(
            "passwords::terminal::ask_password_asks_for_the_files_of_an_inner_archive_it_extracts",
            &pty.slave,
            &[
                "extract".as_ref(),
                "--ask-password".as_ref(),
                "--inner".as_ref(),
                "0".as_ref(),
                "--output".as_ref(),
                out.as_os_str(),
                "--".as_ref(),
                outer.as_os_str(),
            ],
        );
        pty.wait_for("Password for entry 0 (“aes.rar”) of “outer.zip”: ");
        pty.master.write_all(b"password\r").unwrap();
        let output = child.wait_with_output().unwrap();
        assert!(
            output.status.success(),
            "{}{}",
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        );
        assert!(fs::read_dir(&out).unwrap().next().is_some());
    }

    /// SIGTERM while the prompt waits: the prompt does not see it and no
    /// work has started, so the handler ends the process at once, and puts
    /// the terminal's echo back first (#458, #57).
    #[test]
    fn sigterm_at_the_prompt_ends_the_command_with_the_terminal_restored() {
        use std::io::BufRead as _;

        use rustix::termios::LocalModes;

        watch_cli();
        let fixture = Fixture::new();
        let path = vendored("rar50/header_encrypted.rar", &fixture);
        let pty = pty();
        let before = rustix::termios::tcgetattr(&pty.slave_guard).unwrap();
        let mut watcher = spawn(
            "passwords::terminal::sigterm_at_the_prompt_ends_the_command_with_the_terminal_restored",
            &pty.slave,
            &[
                "list".as_ref(),
                "--ask-password".as_ref(),
                "--".as_ref(),
                path.as_os_str(),
            ],
        );
        let mut lines = std::io::BufReader::new(watcher.stdout.take().unwrap()).lines();
        let mut field = |prefix: &str| loop {
            let line = lines.next().expect("a line from the watcher").unwrap();
            if let Some(rest) = line.strip_prefix(prefix) {
                break rest.to_owned();
            }
        };
        let cli: i32 = field("cli-pid ").parse().unwrap();
        pty.wait_for("Password for “header_encrypted.rar”: ");
        let during = rustix::termios::tcgetattr(&pty.slave_guard).unwrap();
        assert!(!during.local_modes.contains(LocalModes::ECHO));
        let sent = std::time::Instant::now();
        rustix::process::kill_process(
            rustix::process::Pid::from_raw(cli).unwrap(),
            rustix::process::Signal::TERM,
        )
        .unwrap();
        let ended = field("cli-ended ");
        // At once: well before the two seconds a hang-up allows.
        assert!(sent.elapsed() < std::time::Duration::from_millis(1500));
        let (signal, modes) = ended.split_once(' ').unwrap();
        assert_eq!(signal, "15", "{ended}");
        // The settings the prompt changes. The kernel may add a state bit
        // such as PENDIN when canonical mode comes back.
        let changed = LocalModes::ECHO | LocalModes::ICANON | LocalModes::ISIG | LocalModes::IEXTEN;
        let after = LocalModes::from_bits_retain(modes.parse().unwrap());
        assert_eq!(after & changed, before.local_modes & changed, "{ended}");
        assert!(watcher.wait().unwrap().success());
    }

    #[test]
    fn ask_password_without_a_terminal_is_a_usage_error() {
        become_cli();
        let fixture = Fixture::new();
        let path = vendored("rar50/header_encrypted.rar", &fixture);
        let output = spawn(
            "passwords::terminal::ask_password_without_a_terminal_is_a_usage_error",
            std::ffi::OsStr::new(""),
            &[
                "list".as_ref(),
                "--ask-password".as_ref(),
                "--".as_ref(),
                path.as_os_str(),
            ],
        )
        .wait_with_output()
        .unwrap();
        assert_eq!(
            output.status.code(),
            Some(2),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
        assert!(String::from_utf8_lossy(&output.stderr).contains("--password-stdin"));
    }

    /// The open before --ask-password asks, which fails for want of the
    /// password, leaves the command's budget for the open with it: an
    /// encrypted-header volume set with a volume given by --sidecar, and an
    /// encrypted archive opened with --open-as, both open once the password
    /// is typed (#84).
    #[test]
    fn ask_password_opens_a_set_with_a_sidecar_and_an_archive_opened_as_rar() {
        become_cli();
        let fixture = Fixture::new();
        let input = fixture.0.join("notes");
        fs::create_dir(&input).unwrap();
        let mut state = 0x2545_f491_4f6c_dd1d_u64;
        let noise: Vec<u8> = (0..40_000)
            .map(|_| {
                state ^= state << 13;
                state ^= state >> 7;
                state ^= state << 17;
                (state >> 40) as u8
            })
            .collect();
        fs::write(input.join("noise.bin"), noise).unwrap();
        let first = fixture.0.join("locked.rar");
        let created = with_stdin(
            &[
                "create".as_ref(),
                first.as_os_str(),
                "--format".as_ref(),
                "rar".as_ref(),
                "--password-stdin".as_ref(),
                "--encrypt-names".as_ref(),
                "--volume-size".as_ref(),
                "8KiB".as_ref(),
                input.as_os_str(),
            ],
            format!("{SENTINEL}\n").as_bytes(),
        );
        assert!(created.status.success(), "{}", text(&created));
        let mut volumes: Vec<PathBuf> = fs::read_dir(&fixture.0)
            .unwrap()
            .map(|entry| entry.unwrap().path())
            .filter(|path| {
                path.file_name()
                    .unwrap()
                    .to_string_lossy()
                    .starts_with("locked.part")
            })
            .collect();
        volumes.sort();
        assert!(volumes.len() > 2, "{volumes:?}");
        let elsewhere = fixture.0.join("elsewhere");
        fs::create_dir(&elsewhere).unwrap();
        let second_name = volumes[1].file_name().unwrap().to_owned();
        let moved = elsewhere.join(&second_name);
        fs::rename(&volumes[1], &moved).unwrap();
        let mut sidecar = second_name;
        sidecar.push("=");
        sidecar.push(&moved);
        let single = vendored("rar50/header_encrypted.rar", &fixture);

        for (args, password) in [
            (
                vec![
                    "list".as_ref(),
                    "--json".as_ref(),
                    "--ask-password".as_ref(),
                    "--sidecar".as_ref(),
                    sidecar.as_os_str(),
                    "--".as_ref(),
                    volumes[0].as_os_str(),
                ],
                SENTINEL,
            ),
            (
                vec![
                    "list".as_ref(),
                    "--json".as_ref(),
                    "--ask-password".as_ref(),
                    "--open-as".as_ref(),
                    "rar".as_ref(),
                    "--".as_ref(),
                    single.as_os_str(),
                ],
                FIXTURE_PASSWORD,
            ),
        ] {
            let mut pty = pty();
            let child = spawn(
                "passwords::terminal::ask_password_opens_a_set_with_a_sidecar_and_an_archive_opened_as_rar",
                &pty.slave,
                &args,
            );
            pty.wait_for("Password for");
            pty.master
                .write_all(format!("{password}\r").as_bytes())
                .unwrap();
            let output = child.wait_with_output().unwrap();
            assert!(
                output.status.success(),
                "{args:?}: {}{}",
                String::from_utf8_lossy(&output.stdout),
                String::from_utf8_lossy(&output.stderr)
            );
            let stdout = String::from_utf8_lossy(&output.stdout);
            let json = &stdout[stdout.find('{').expect("JSON from the CLI")..];
            let value: Value = serde_json::from_str(json).unwrap();
            assert!(
                !value["data"]["entries"].as_array().unwrap().is_empty(),
                "{args:?}"
            );
        }
    }

    /// An edit of a RAR whose headers are readable asks for the password
    /// its save writes the encrypted file with, and asks again after a
    /// wrong one (#507).
    #[test]
    fn an_edit_asks_for_the_password_its_save_needs() {
        become_cli();
        let fixture = Fixture::new();
        let path = vendored("rar50/password_aes.rar", &fixture);
        let listed: Value =
            serde_json::from_slice(&cli("list", &path, &["--json"]).stdout).unwrap();
        let entry = listed["data"]["entries"][0]["id"].to_string();
        let output_path = fixture.0.join("renamed.rar");
        let mut pty = pty();
        let child = spawn(
            "passwords::terminal::an_edit_asks_for_the_password_its_save_needs",
            &pty.slave,
            &[
                "rename".as_ref(),
                "--entry".as_ref(),
                entry.as_ref(),
                "--name".as_ref(),
                "renamed.txt".as_ref(),
                "--output".as_ref(),
                output_path.as_os_str(),
                "--ask-password".as_ref(),
                "--".as_ref(),
                path.as_os_str(),
            ],
        );
        pty.wait_for("Password for “password_aes.rar”: ");
        pty.master.write_all(b"wrong-typed\r").unwrap();
        pty.wait_for("is not correct");
        pty.wait_for("Password for");
        pty.master.write_all(b"password\r").unwrap();
        let output = child.wait_with_output().unwrap();
        assert!(
            output.status.success(),
            "{}{}",
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        );
        let listed: Value =
            serde_json::from_slice(&cli("list", &output_path, &["--json"]).stdout).unwrap();
        assert_eq!(
            listed["data"]["entries"][0]["name"]["display"],
            "renamed.txt"
        );
        let tested = archive_command(
            "test",
            &output_path,
            &["--json", "--password-stdin"],
            "password\n",
        );
        assert!(tested.status.success(), "{}", text(&tested));
        assert!(!pty.transcript().contains("wrong-typed"));
    }

    #[test]
    fn create_asks_twice_and_refuses_a_mismatch() {
        become_cli();
        let fixture = Fixture::new();
        let input = fixture.0.join("notes");
        fs::create_dir(&input).unwrap();
        fs::write(input.join("a.txt"), b"a\n").unwrap();
        let output_path = fixture.0.join("new.rar");
        let mut pty = pty();
        let child = spawn(
            "passwords::terminal::create_asks_twice_and_refuses_a_mismatch",
            &pty.slave,
            &[
                "create".as_ref(),
                output_path.as_os_str(),
                "--format".as_ref(),
                "rar4".as_ref(),
                "--ask-password".as_ref(),
                input.as_os_str(),
            ],
        );
        pty.wait_for("Password for the new archive: ");
        pty.master.write_all(b"first\r").unwrap();
        pty.wait_for("Enter it again: ");
        pty.master.write_all(b"other\r").unwrap();
        pty.wait_for("do not match");
        pty.wait_for("Password for the new archive: ");
        pty.master.write_all(b"same-one\r").unwrap();
        pty.wait_for("Enter it again: ");
        pty.master.write_all(b"same-one\r").unwrap();
        let output = child.wait_with_output().unwrap();
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
        let reopened = archive_command("test", &output_path, &["--password-stdin"], "same-one\n");
        assert!(reopened.status.success(), "{}", text(&reopened));
        assert!(!pty.transcript().contains("same-one"));
    }
}
