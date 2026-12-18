//! ZIP methods and encrypted ZIPs through the CLI (#77). The archives that
//! are read come from other programs: `tests/fixtures/zip-method-corpus.hex`.
//! No output, of success or failure, shows a password.

use sha2::{Digest as _, Sha256};

use super::passwords::{archive_command, with_stdin};
use super::*;

#[path = "../../../../tests/support/zip_method_corpus.rs"]
mod corpus;

use corpus::{corpus, payload};

/// The password of the corpus.
const PASSWORD: &str = "arcforge-77";
/// The password of archives written here.
const SENTINEL: &str = "zip-sentinel-Пароль";

/// `output` as JSON, from standard output or, for a failure, standard
/// error, with its exit code. It must show neither password.
fn answer(output: &Output, code: i32) -> Value {
    let text = [&output.stdout[..], &output.stderr[..]].concat();
    let shown = String::from_utf8_lossy(&text);
    assert_eq!(output.status.code(), Some(code), "{shown}");
    for secret in [PASSWORD, "sentinel", "wrong-password"] {
        assert!(!shown.contains(secret), "{shown}");
    }
    serde_json::from_slice(&text).unwrap_or_else(|error| panic!("{error}: {shown}"))
}

fn run(command: &str, archive: &Path, flags: &[&str], input: &str, code: i32) -> Value {
    let mut all = vec!["--json"];
    all.extend(flags);
    answer(&archive_command(command, archive, &all, input), code)
}

pub(super) fn archive(fixture: &Fixture, name: &str) -> PathBuf {
    let path = fixture.0.join(name);
    fs::write(&path, corpus(name)).unwrap();
    path
}

/// The verdict of each entry `test` reads.
fn verdicts(report: &Value) -> Vec<String> {
    report["data"]["report"]["entries"]
        .as_array()
        .unwrap()
        .iter()
        .map(|entry| entry["result"].as_str().unwrap().to_owned())
        .collect()
}

#[test]
fn archives_of_other_programs_are_tested_hashed_and_extracted() {
    let fixture = Fixture::new();
    for (name, encrypted) in [
        ("7zip-plain.zip", false),
        ("cpython-plain.zip", false),
        ("libarchive-zstd.zip", false),
        ("7zip-aes256.zip", true),
        ("7zip-zipcrypto.zip", true),
        ("pyzipper-ae1.zip", true),
    ] {
        let path = archive(&fixture, name);
        let (flags, input): (&[&str], _) = if encrypted {
            (&["--password-stdin"], "arcforge-77\n")
        } else {
            (&[], "")
        };
        let tested = run("test", &path, flags, input, 0);
        assert!(
            verdicts(&tested)
                .iter()
                .all(|verdict| verdict == "verified"),
            "{tested}"
        );
        let out = fixture.0.join(format!("{name}-out"));
        let mut extract = flags.to_vec();
        extract.extend(["--output", out.to_str().unwrap()]);
        run("extract", &path, &extract, input, 0);
        let hashed = archive_command("hash", &path, flags, input);
        let sums = String::from_utf8(hashed.stdout).unwrap();
        let mut files = 0;
        for item in fs::read_dir(&out).unwrap() {
            let item = item.unwrap();
            let file = item.file_name().into_string().unwrap();
            let data = fs::read(item.path()).unwrap();
            if file != "empty.txt" {
                assert_eq!(data, payload(&file), "{name}: {file}");
            }
            let sum = format!("{:x}  {file}", Sha256::digest(&data));
            assert!(sums.contains(&sum), "{sums}");
            files += 1;
        }
        assert_eq!(files, verdicts(&tested).len(), "{name}");
    }
}

/// No password, a wrong one, encryption ArcForge does not read, and damage
/// are four outcomes with four exit codes.
#[test]
fn the_four_ways_an_encrypted_zip_fails_stay_apart() {
    let fixture = Fixture::new();
    for name in ["7zip-aes256.zip", "7zip-zipcrypto.zip"] {
        let path = archive(&fixture, name);
        let out = fixture.0.join("out");
        let into = ["--output", out.to_str().unwrap()];
        let failure = run("extract", &path, &into, "", 15);
        assert_eq!(failure["data"]["error"]["kind"], "password_required");
        let report = run("test", &path, &[], "", 11);
        assert!(
            verdicts(&report)
                .iter()
                .all(|verdict| verdict == "encrypted")
        );

        let mut flags = into.to_vec();
        flags.push("--password-stdin");
        // ZipCrypto takes one wrong password in 256 at the check byte; this
        // one it refuses for the first file already.
        let failure = run("extract", &path, &flags, "wrong-password\n", 14);
        let shown = failure.to_string();
        assert!(shown.contains("wrong_password"), "{shown}");
        assert!(!out.exists(), "nothing is written");
    }

    // A vendor version WinZip never defined.
    let mut bytes = corpus("libarchive-zstd-aes256.zip");
    let field = |window: &[u8]| window[..4] == [1, 0x99, 7, 0] && window[6..] == *b"AE";
    let mut at = 0;
    while let Some(found) = bytes[at..].windows(8).position(field) {
        bytes[at + found + 4] = 9;
        at += found + 8;
    }
    assert!(at > 0);
    let path = fixture.0.join("unknown.zip");
    fs::write(&path, &bytes).unwrap();
    for flags in [&[][..], &["--password-stdin"]] {
        let report = run("test", &path, flags, "arcforge-77\n", 11);
        assert_eq!(verdicts(&report), ["unsupported"]);
        let mut flags = flags.to_vec();
        flags.extend(["--entry", "0"]);
        let failure = run("preview", &path, &flags, "arcforge-77\n", 4);
        assert_eq!(failure["data"]["error"]["kind"], "unsupported");
    }

    // The last byte of the authentication code, right before the directory.
    let mut bytes = corpus("libarchive-zstd-aes256.zip");
    let end = bytes.len() - 22;
    let directory = u32::from_le_bytes(bytes[end + 16..end + 20].try_into().unwrap()) as usize;
    let descriptor = bytes[directory - 16..directory].starts_with(b"PK\x07\x08");
    bytes[directory - 1 - if descriptor { 16 } else { 0 }] ^= 1;
    let path = fixture.0.join("damaged.zip");
    fs::write(&path, &bytes).unwrap();
    let report = run("test", &path, &["--password-stdin"], "arcforge-77\n", 10);
    assert_eq!(verdicts(&report), ["damaged"]);
    let failure = run(
        "preview",
        &path,
        &["--password-stdin", "--entry", "0"],
        "arcforge-77\n",
        4,
    );
    assert_eq!(failure["data"]["error"]["kind"], "invalid_archive");
}

#[test]
fn a_zip_is_created_changed_and_unlocked_with_passwords_from_standard_input() {
    let fixture = Fixture::new();
    let input = fixture.0.join("notes");
    fs::create_dir(&input).unwrap();
    fs::write(input.join("a.txt"), b"the first file").unwrap();
    fs::write(input.join("b.txt"), b"the second file").unwrap();
    let zip = fixture.0.join("new.zip");
    let create = |target: &[&str], flags: &[&str], code| {
        let mut args: Vec<&std::ffi::OsStr> = vec!["create".as_ref(), "--json".as_ref()];
        args.extend(target.iter().map(std::ffi::OsStr::new));
        args.extend([input.as_os_str(), "--password-stdin".as_ref()]);
        args.extend(flags.iter().map(std::ffi::OsStr::new));
        let output = with_stdin(&args, format!("{SENTINEL}\n").as_bytes());
        if code == 2 {
            assert_eq!(output.status.code(), Some(2));
            return String::from_utf8(output.stderr).unwrap();
        }
        answer(&output, code).to_string()
    };
    let path = zip.to_str().unwrap().to_owned();
    let created: Value = serde_json::from_str(&create(&[&path], &[], 0)).unwrap();
    assert_eq!(created["data"]["encrypted"], true);
    let names = create(&[&path], &["--encrypt-names"], 2);
    assert!(names.contains("cannot hide the names"), "{names}");
    let tar = fixture.0.join("new.tar");
    let refused = create(&[tar.to_str().unwrap()], &[], 2);
    assert!(
        refused.contains("only into ZIP, RAR and 7z archives"),
        "{refused}"
    );
    assert!(!tar.exists());

    let tested = |path: &Path, password: &str| {
        let report = run(
            "test",
            path,
            &["--password-stdin"],
            &format!("{password}\n"),
            0,
        );
        verdicts(&report).len()
    };
    assert_eq!(tested(&zip, SENTINEL), 3);

    // Each output of --each under the same password.
    let folder = fixture.0.join("each");
    fs::create_dir(&folder).unwrap();
    let batch: Value = serde_json::from_str(&create(
        &["--each", folder.to_str().unwrap(), "--format", "zip"],
        &[],
        0,
    ))
    .unwrap();
    assert_eq!(batch["data"]["encrypted"], true);
    assert_eq!(tested(&folder.join("notes.zip"), SENTINEL), 3);

    // An edit needs the password, keeps what it does not touch and locks
    // what it adds.
    let more = fixture.0.join("more.txt");
    fs::write(&more, b"added later").unwrap();
    let original = fs::read(&zip).unwrap();
    let update = |password: &str, code| {
        let args: [&std::ffi::OsStr; 6] = [
            "update".as_ref(),
            "--json".as_ref(),
            "--password-stdin".as_ref(),
            "--in-place".as_ref(),
            zip.as_os_str(),
            more.as_os_str(),
        ];
        answer(&with_stdin(&args, password.as_bytes()), code)
    };
    update("wrong-password\n", 14);
    let failure = run("delete", &zip, &["--in-place", "--entry", "1"], "", 15);
    assert_eq!(failure["data"]["error"]["kind"], "password_required");
    assert_eq!(fs::read(&zip).unwrap(), original);
    let updated = update(&format!("{SENTINEL}\n"), 0);
    assert_eq!(
        updated["data"]["report"]["encryption"],
        json!({"password": "kept", "files_encrypted": 1, "files_decrypted": 0})
    );
    assert_eq!(tested(&zip, SENTINEL), 4);

    // The password the archive has, then the new one, on two lines.
    let changed = run(
        "password",
        &zip,
        &["--password-stdin", "--new-password-stdin", "--in-place"],
        &format!("{SENTINEL}\nanother sentinel\n"),
        0,
    );
    assert_eq!(changed["kind"], "password");
    assert_eq!(
        changed["data"]["encryption"],
        json!({"password": "changed", "files_encrypted": 3, "files_decrypted": 0})
    );
    run("test", &zip, &["--password-stdin"], SENTINEL, 14);
    assert_eq!(tested(&zip, "another sentinel"), 4);

    let review = run(
        "password",
        &zip,
        &[
            "--password-stdin",
            "--remove-password",
            "--in-place",
            "--dry-run",
        ],
        "another sentinel\n",
        0,
    );
    assert_eq!(review["data"]["encryption"]["password"], "removed");
    let plain = fixture.0.join("plain.zip");
    run(
        "password",
        &zip,
        &[
            "--password-stdin",
            "--remove-password",
            "--output",
            plain.to_str().unwrap(),
        ],
        "another sentinel\n",
        0,
    );
    let report = run("test", &plain, &[], "", 0);
    assert_eq!(verdicts(&report).len(), 4);
    let failure = run(
        "password",
        &plain,
        &["--remove-password", "--in-place"],
        "",
        4,
    );
    assert_eq!(failure["data"]["error"]["kind"], "unsupported");

    // And a password for an archive that had none.
    let locked = run(
        "password",
        &plain,
        &["--new-password-stdin", "--in-place"],
        SENTINEL,
        0,
    );
    assert_eq!(locked["data"]["encryption"]["password"], "set");
    assert_eq!(tested(&plain, SENTINEL), 4);
}

#[test]
fn the_password_command_refuses_what_it_cannot_do() {
    let fixture = Fixture::new();
    let path = archive(&fixture, "7zip-plain.zip");
    let refused = |command: &str, flags: &[&str]| {
        let output = archive_command(command, &path, flags, "");
        assert_eq!(output.status.code(), Some(2), "{flags:?}");
        String::from_utf8(output.stderr).unwrap()
    };
    assert!(refused("password", &["--in-place"]).contains("--new-password-stdin"));
    assert!(refused("password", &["--new-password-stdin"]).contains("--output"));
    assert!(
        refused(
            "password",
            &["--new-password-stdin", "--remove-password", "--in-place"]
        )
        .contains("cannot be combined with '--")
    );
    assert!(
        refused("comment", &["--clear", "--remove-password", "--in-place"]).contains("password")
    );
    // Nothing on standard input is not an empty password.
    refused("password", &["--new-password-stdin", "--in-place"]);

    let tar = fixture.0.join("other.tar.gz");
    let created = create(&tar, &path, &[]);
    assert!(created.status.success());
    let failure = run(
        "password",
        &tar,
        &["--new-password-stdin", "--in-place"],
        SENTINEL,
        4,
    );
    assert_eq!(failure["data"]["error"]["kind"], "unsupported");
}
