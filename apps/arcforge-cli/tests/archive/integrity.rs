//! sha256sum lists of entry contents, checking them, and testing a listing
//! recovered by --scan-entries (#45, #190).

use super::*;

/// Digests from `shasum -a 256` of the sample's two files.
const HELLO: &str = "10bc4978287c4ed20b57480eeaa7353c4fa765b6236da396e2d77280c58f642d";
const PRIVET: &str = "e59405aebeef69ac1991beab31ab49f335f318524e5cd48e3dfebbed5f183ec6";

fn check(archive: &Path, list: &Path, args: &[&str]) -> Output {
    let mut all = vec!["--check", list.to_str().unwrap()];
    all.extend_from_slice(args);
    cli("hash", archive, &all)
}

#[test]
fn hash_prints_a_sha256sum_list_that_checks_clean_against_the_archive() {
    let fixture = Fixture::new();
    let path = fixture.path();
    let output = cli("hash", &path, &[]);
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert!(output.stderr.is_empty());
    let list = String::from_utf8(output.stdout).unwrap();
    assert_eq!(
        list,
        format!("{HELLO}  hello.txt\n{PRIVET}  folder/Привет.txt\n")
    );

    let file = fixture.0.join("SHA256SUMS");
    fs::write(&file, &list).unwrap();
    let checked = check(&path, &file, &[]);
    assert!(checked.status.success());
    assert_eq!(
        String::from_utf8(checked.stdout).unwrap(),
        "hello.txt: OK\nfolder/Привет.txt: OK\n"
    );
    let json = success(check(&path, &file, &["--json"]));
    assert_eq!(json["kind"], "hash_check");
    assert_eq!(json["data"]["byte_domain"], "uncompressed_entry");
    assert_eq!(json["data"]["report"]["outcome"], "verified");
    assert_eq!(json["data"]["report"]["matches"], 2);
}

#[test]
fn a_different_or_missing_file_fails_the_check_with_its_own_exit_code() {
    let fixture = Fixture::new();
    let path = fixture.path();
    let file = fixture.0.join("SHA256SUMS");
    let other = "0".repeat(64);
    fs::write(
        &file,
        format!("{HELLO}  hello.txt\n{other}  folder/Привет.txt\n"),
    )
    .unwrap();
    let output = check(&path, &file, &[]);
    assert_eq!(output.status.code(), Some(10));
    assert_eq!(
        String::from_utf8(output.stdout).unwrap(),
        "hello.txt: OK\nfolder/Привет.txt: FAILED\n"
    );
    let notes = String::from_utf8(output.stderr).unwrap();
    assert!(
        notes.contains("1 of 2 listed files did not match"),
        "{notes}"
    );

    fs::write(&file, format!("{HELLO}  hello.txt\n{HELLO}  gone.txt\n")).unwrap();
    let output = check(&path, &file, &["--json"]);
    assert_eq!(output.status.code(), Some(11));
    let report: Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(report["data"]["report"]["checks"][1]["result"], "missing");
    assert_eq!(report["data"]["report"]["not_listed"], 1);
}

#[test]
fn a_list_with_an_unsafe_or_repeated_path_is_refused_before_reading() {
    let fixture = Fixture::new();
    let path = fixture.path();
    let file = fixture.0.join("SHA256SUMS");
    for (list, reason) in [
        (format!("{HELLO}  ../hello.txt\n"), ". or .."),
        (format!("{HELLO}  /hello.txt\n"), "not a relative path"),
        (
            format!("{HELLO}  hello.txt\n{HELLO}  hello.txt\n"),
            "listed twice",
        ),
        ("hello.txt\n".to_owned(), "64-digit"),
    ] {
        fs::write(&file, &list).unwrap();
        let output = check(&path, &file, &[]);
        assert_eq!(output.status.code(), Some(2), "{list}");
        let error = String::from_utf8(output.stderr).unwrap();
        assert!(error.contains(reason), "{list}: {error}");
    }
    let output = cli(
        "hash",
        &path,
        &["--check", file.to_str().unwrap(), "--entry", "0"],
    );
    assert_eq!(output.status.code(), Some(2));
}

#[test]
fn names_with_line_breaks_are_escaped_as_sha256sum_escapes_them() {
    let fixture = Fixture::new();
    let path = fixture.path();
    let mut bytes = fs::read(&path).unwrap();
    // The same length as hello.txt, in both headers.
    let odd = b"a\nb\\c\rd.t";
    let offsets: Vec<_> = bytes
        .windows(9)
        .enumerate()
        .filter_map(|(offset, window)| (window == b"hello.txt").then_some(offset))
        .collect();
    assert_eq!(offsets.len(), 2);
    for offset in offsets {
        bytes[offset..offset + 9].copy_from_slice(odd);
    }
    fs::write(&path, &bytes).unwrap();
    let output = cli("hash", &path, &[]);
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let list = String::from_utf8(output.stdout).unwrap();
    assert_eq!(
        list.lines().next(),
        Some(&*format!("\\{HELLO}  a\\nb\\\\c\\rd.t"))
    );

    let file = fixture.0.join("SHA256SUMS");
    fs::write(&file, &list).unwrap();
    let checked = success(check(&path, &file, &["--json"]));
    assert_eq!(
        checked["data"]["report"]["checks"][0]["path"],
        "a\nb\\c\rd.t"
    );
    assert_eq!(checked["data"]["report"]["checks"][0]["result"], "matches");
}

#[test]
fn a_recovered_listing_is_tested_but_never_verified() {
    let fixture = Fixture::new();
    let bytes = fs::read(fixture.path()).unwrap();
    let directory = bytes
        .windows(4)
        .position(|window| window == b"PK\x01\x02")
        .unwrap();
    let path = fixture.0.join("download.zip");
    fs::write(&path, &bytes[..directory]).unwrap();

    let output = cli("test", &path, &["--scan-entries", "--json"]);
    assert_eq!(
        output.status.code(),
        Some(11),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let report: Value = serde_json::from_slice(&output.stdout).unwrap();
    let report = &report["data"]["report"];
    assert_eq!(report["recovered"], true);
    assert_eq!(report["verified"], 2);
    assert_eq!(report["outcome"], "unverified");

    let text = String::from_utf8(cli("test", &path, &["--scan-entries"]).stdout).unwrap();
    assert!(text.contains("The archive is not verified"), "{text}");
    assert!(!text.contains("Verified archive"), "{text}");

    // A file cut inside the second entry: that entry does not pass.
    let second = bytes
        .windows(4)
        .enumerate()
        .filter(|(_, window)| *window == b"PK\x03\x04")
        .nth(1)
        .unwrap()
        .0;
    // Its header (30 bytes and a 23-byte name) and 7 bytes of data.
    fs::write(&path, &bytes[..second + 60]).unwrap();
    let output = cli("hash", &path, &["--scan-entries"]);
    assert_eq!(output.status.code(), Some(10));
    assert_eq!(
        String::from_utf8(output.stdout).unwrap(),
        format!("{HELLO}  hello.txt\n")
    );
    let notes = String::from_utf8(output.stderr).unwrap();
    assert!(
        notes.contains("not in the list: folder/Привет.txt"),
        "{notes}"
    );
}

#[test]
fn an_empty_list_or_a_recovered_listing_never_checks_as_verified() {
    let fixture = Fixture::new();
    let path = fixture.path();
    let file = fixture.0.join("SHA256SUMS");

    // An empty or truncated list must not pass a gate.
    fs::write(&file, "\n").unwrap();
    let output = check(&path, &file, &[]);
    assert_eq!(output.status.code(), Some(2));
    assert!(output.stdout.is_empty());
    let message = String::from_utf8(output.stderr).unwrap();
    assert!(message.contains("no checksum lines"), "{message}");

    // The same list with Windows line ends checks as before.
    fs::write(
        &file,
        format!("{HELLO}  hello.txt\r\n{PRIVET}  folder/Привет.txt\r\n"),
    )
    .unwrap();
    assert!(check(&path, &file, &[]).status.success());

    // A list as `find . -type f -exec sha256sum {} +` writes it.
    let found = fixture.0.join("FOUND");
    fs::write(
        &found,
        format!("{HELLO}  ./hello.txt\n{PRIVET}  ./folder/Привет.txt\n"),
    )
    .unwrap();
    let output = check(&path, &found, &[]);
    assert!(output.status.success());
    assert_eq!(
        String::from_utf8(output.stdout).unwrap(),
        "hello.txt: OK\nfolder/Привет.txt: OK\n"
    );

    // Every digest matches, but no directory confirms a recovered listing.
    let bytes = fs::read(&path).unwrap();
    let directory = bytes
        .windows(4)
        .position(|window| window == b"PK\x01\x02")
        .unwrap();
    let cut = fixture.0.join("download.zip");
    fs::write(&cut, &bytes[..directory]).unwrap();
    let output = check(&cut, &file, &["--scan-entries"]);
    assert_eq!(output.status.code(), Some(11));
    assert_eq!(
        String::from_utf8(output.stdout).unwrap(),
        "hello.txt: OK\nfolder/Привет.txt: OK\n"
    );
    let notes = String::from_utf8(output.stderr).unwrap();
    assert!(
        notes.contains("no directory confirms the archive"),
        "{notes}"
    );

    // --expect compares the digest itself: it matches, and the exit code
    // still says the listing is unverified. stdout stays a checksum list.
    let output = cli(
        "hash",
        &cut,
        &[
            "--scan-entries",
            "--entry",
            "0",
            "--expect",
            HELLO,
            "--json",
        ],
    );
    assert_eq!(output.status.code(), Some(11));
    let report: Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(report["data"]["matches_expected"], true);
    let output = cli("hash", &path, &["--entry", "0", "--expect", HELLO]);
    assert!(output.status.success());
    assert_eq!(
        String::from_utf8(output.stdout).unwrap(),
        format!("{HELLO}  hello.txt\n")
    );
}

#[test]
fn a_path_a_list_cannot_carry_is_left_out_and_explained() {
    let fixture = Fixture::new();
    let path = fixture.path();
    let mut bytes = fs::read(&path).unwrap();
    // The same length as hello.txt, in both headers: an empty path part.
    let odd = b"he//o.txt";
    let offsets: Vec<_> = bytes
        .windows(9)
        .enumerate()
        .filter_map(|(offset, window)| (window == b"hello.txt").then_some(offset))
        .collect();
    assert_eq!(offsets.len(), 2);
    for offset in offsets {
        bytes[offset..offset + 9].copy_from_slice(odd);
    }
    fs::write(&path, &bytes).unwrap();

    // The list has only the line its own check accepts, and stderr says
    // why the exit code is 11 although nothing is damaged.
    let output = cli("hash", &path, &[]);
    assert_eq!(output.status.code(), Some(11));
    let list = String::from_utf8(output.stdout).unwrap();
    assert_eq!(list, format!("{PRIVET}  folder/Привет.txt\n"));
    let notes = String::from_utf8(output.stderr).unwrap();
    assert!(notes.contains("not in the list: he//o.txt"), "{notes}");
    assert!(notes.contains("the list leaves out 1 of them"), "{notes}");
    assert!(!notes.contains("Verified archive"), "{notes}");
    let file = fixture.0.join("SHA256SUMS");
    fs::write(&file, &list).unwrap();
    assert!(check(&path, &file, &[]).status.success());

    // JSON names the paths left out.
    let output = cli("hash", &path, &["--json"]);
    assert_eq!(output.status.code(), Some(11));
    let report: Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(report["data"]["report"]["outcome"], "verified");
    assert_eq!(report["data"]["left_out"][0]["path"], "he//o.txt");

    // --expect asks about that entry's digest, whatever its path.
    let output = cli("hash", &path, &["--entry", "0", "--expect", HELLO]);
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert_eq!(
        String::from_utf8(output.stdout).unwrap(),
        format!("{HELLO}  he//o.txt\n")
    );
    let matched = success(cli(
        "hash",
        &path,
        &["--entry", "0", "--expect", HELLO, "--json"],
    ));
    assert_eq!(matched["data"]["matches_expected"], true);
    assert!(matched["data"].get("left_out").is_none());
}

/// `hash --check` refused a list of more than 100,000 lines or 64 MiB
/// (#543). It now reads the list a line at a time and writes each result
/// as it goes.
#[test]
fn a_list_of_more_than_100000_lines_is_checked() {
    use std::io::Write as _;
    let fixture = Fixture::new();
    let path = fixture.path();
    let file = fixture.0.join("SHA256SUMS");
    let missing = 100_001;
    {
        let mut list = std::io::BufWriter::new(fs::File::create(&file).unwrap());
        writeln!(list, "{HELLO}  hello.txt").unwrap();
        for index in 0..missing {
            writeln!(list, "{}  gone/{index}.txt", "0".repeat(64)).unwrap();
        }
        writeln!(list, "{PRIVET}  folder/Привет.txt").unwrap();
    }

    let output = check(&path, &file, &[]);
    assert_eq!(
        output.status.code(),
        Some(11),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let text = String::from_utf8(output.stdout).unwrap();
    let lines: Vec<&str> = text.lines().collect();
    assert_eq!(lines.len(), missing + 2);
    assert_eq!(lines[0], "hello.txt: OK");
    assert_eq!(lines[1], "gone/0.txt: MISSING: no such file in the archive");
    assert_eq!(lines[missing + 1], "folder/Привет.txt: OK");
    let notes = String::from_utf8(output.stderr).unwrap();
    assert!(
        notes.contains(&format!("{missing} listed files were not checked")),
        "{notes}"
    );

    let output = check(&path, &file, &["--json"]);
    assert_eq!(output.status.code(), Some(11));
    let json: Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(json["kind"], "hash_check");
    assert_eq!(json["data"]["algorithm"], "sha256");
    let report = &json["data"]["report"];
    assert_eq!(report["outcome"], "unverified");
    assert_eq!(report["matches"], 2);
    assert_eq!(report["missing"], missing);
    let checks = report["checks"].as_array().unwrap();
    assert_eq!(checks.len(), missing + 2);
    assert_eq!(checks[0]["path"], "hello.txt");
    assert_eq!(checks[0]["result"], "matches");
    assert_eq!(checks[missing + 1]["result"], "matches");
}

/// A list from a pipe, as a shell's process substitution gives it, is
/// copied to a private file so it can be read again: the check reads the
/// list more than once (#543).
#[cfg(unix)]
#[test]
fn a_list_from_a_pipe_is_checked() {
    let fixture = Fixture::new();
    let path = fixture.path();
    let list = format!(
        "{HELLO}  hello.txt\n{}  folder/Привет.txt\n",
        "0".repeat(64)
    );
    let output = super::passwords::with_stdin(
        &[
            "hash".as_ref(),
            path.as_os_str(),
            "--check".as_ref(),
            "/dev/stdin".as_ref(),
        ],
        list.as_bytes(),
    );
    assert_eq!(
        output.status.code(),
        Some(10),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert_eq!(
        String::from_utf8(output.stdout).unwrap(),
        "hello.txt: OK\nfolder/Привет.txt: FAILED\n"
    );
}

/// An archive that was not read to its end (#1066). What was read is
/// extracted, and the exit code says that it can be less than all. A list
/// is given with its warning.
#[test]
fn an_archive_that_ends_too_early_has_an_exit_code_of_its_own() {
    let fixture = Fixture::new();
    let folder = fixture.0.join("in");
    fs::create_dir_all(folder.join("notes")).unwrap();
    // Noise, so that half of the archive has the first files.
    let mut state = 0x2545_f491_4f6c_dd1d_u64;
    let mut noise = || -> Vec<u8> {
        std::iter::repeat_with(|| {
            state ^= state << 13;
            state ^= state >> 7;
            state ^= state << 17;
            state as u8
        })
        .take(40_000)
        .collect()
    };
    for name in ["a.bin", "b.bin", "c.bin", "d.bin"] {
        fs::write(folder.join("notes").join(name), noise()).unwrap();
    }
    for format in ["tar.gz", "tar"] {
        let archive = fixture.0.join(format!("whole.{format}"));
        let created = Command::new(env!("CARGO_BIN_EXE_afc"))
            .arg("create")
            .args([&archive, &folder.join("notes")])
            .output()
            .unwrap();
        assert!(created.status.success(), "{created:?}");
        let bytes = fs::read(&archive).unwrap();
        let cut = fixture.0.join(format!("cut.{format}"));
        fs::write(&cut, &bytes[..bytes.len() * 3 / 5]).unwrap();

        for command in ["list", "info"] {
            let shown = cli(command, &cut, &[]);
            assert_eq!(shown.status.code(), Some(0), "{command}: {shown:?}");
            let text = [shown.stdout, shown.stderr].concat();
            let text = String::from_utf8_lossy(&text);
            assert!(text.contains("damaged at byte"), "{command}: {text}");
        }
        let tested = cli("test", &cut, &[]);
        assert_eq!(tested.status.code(), Some(10), "{tested:?}");

        // In one pass, and with a filter, which needs the list first.
        for (name, args) in [("all", &[][..]), ("some", &["--exclude", "*/b.bin"][..])] {
            let output = fixture.0.join(format!("{name}-{format}"));
            let report = left_out(extract(&cut, &output, args));
            assert_eq!(report["status"], "completed", "{name}: {report}");
            assert_eq!(report["skipped"], serde_json::json!([]), "{name}");
            let damage = report["archive_damage"].as_str().unwrap();
            assert!(damage.starts_with("The archive is damaged at byte "));
            assert_eq!(report["warnings"], serde_json::json!([damage]), "{name}");
            let whole = fs::read(folder.join("notes/a.bin")).unwrap();
            assert_eq!(fs::read(output.join("notes/a.bin")).unwrap(), whole);
            assert!(!output.join("notes/d.bin").exists(), "{name}");
            assert_eq!(output.join("notes/b.bin").exists(), name == "all");
        }
        let output = fixture.0.join(format!("text-{format}"));
        let extracted = cli("extract", &cut, &["--output", output.to_str().unwrap()]);
        assert_eq!(extracted.status.code(), Some(11), "{extracted:?}");
        let text = String::from_utf8_lossy(&extracted.stdout).into_owned();
        assert!(
            text.contains(
                "Extraction finished, but the archive is damaged, so entries may be missing."
            ),
            "{text}"
        );
        assert!(extracted.stderr.is_empty(), "{extracted:?}");

        // A file that was chosen by its number is all that was asked for.
        let listed = success(cli("list", &cut, &["--json"]));
        let entries = listed["data"]["entries"].as_array().unwrap();
        let file = entries
            .iter()
            .find(|entry| entry["is_directory"] == false)
            .unwrap();
        let output = fixture.0.join(format!("one-{format}"));
        let id = file["id"].to_string();
        success(extract(&cut, &output, &["--entry", &id]));
    }
    // Other programs end a TAR without its two empty blocks.
    let bytes = fs::read(fixture.0.join("whole.tar")).unwrap();
    let end = bytes.iter().rposition(|&byte| byte != 0).unwrap() + 1;
    let open = fixture.0.join("open.tar");
    fs::write(&open, &bytes[..end.next_multiple_of(512)]).unwrap();
    success(extract(&open, &fixture.0.join("open"), &[]));
    // Not damaged. A TAR has no checksums, so nothing confirms its data.
    assert_eq!(cli("test", &open, &[]).status.code(), Some(11));

    // The checksum of the stream is wrong, so any file can have wrong bytes.
    let mut bytes = fs::read(fixture.0.join("whole.tar.gz")).unwrap();
    let checksum = bytes.len() - 8;
    bytes[checksum] ^= 1;
    let doubt = fixture.0.join("doubt.tar.gz");
    fs::write(&doubt, &bytes).unwrap();
    for (name, args) in [("d", &[][..]), ("e", &["--exclude", "*/b.bin"][..])] {
        let output = fixture.0.join(name);
        let report = left_out(extract(&doubt, &output, args));
        assert_eq!(report["contents_in_doubt"], true, "{report}");
        assert!(output.join("notes/d.bin").exists());
    }
    let output = fixture.0.join("doubt");
    let extracted = cli("extract", &doubt, &["--output", output.to_str().unwrap()]);
    assert_eq!(extracted.status.code(), Some(11), "{extracted:?}");
    let text = String::from_utf8_lossy(&extracted.stdout).into_owned();
    assert!(
        text.contains("the contents of the extracted files can be wrong."),
        "{text}"
    );
}

/// Zeros at the end of a compressed file are padding. Other data is left out
/// with a warning, as gzip does (#1071).
#[test]
fn data_behind_a_compressed_file_is_a_warning() {
    let fixture = Fixture::new();
    let source = fixture.0.join("notes.txt");
    fs::write(&source, "Some notes.\n").unwrap();
    let packed = fixture.0.join("notes.txt.gz");
    let created = Command::new(env!("CARGO_BIN_EXE_afc"))
        .arg("create")
        .args([&packed, &source])
        .output()
        .unwrap();
    assert!(created.status.success(), "{created:?}");
    let bytes = fs::read(&packed).unwrap();
    for (name, tail, warned) in [("zeros", &[0; 512][..], false), ("text", b"text", true)] {
        fs::write(&packed, [&bytes[..], tail].concat()).unwrap();
        let tested = cli("test", &packed, &[]);
        assert_eq!(tested.status.code(), Some(0), "{name}: {tested:?}");
        let text = String::from_utf8_lossy(&tested.stdout).into_owned();
        let place = format!("follows it at byte {}. It was left out.", bytes.len());
        assert_eq!(text.contains(&place), warned, "{name}: {text}");
        let tested = success(cli("test", &packed, &["--json"]));
        let warnings = &tested["data"]["report"]["warnings"];
        assert_eq!(warnings.is_array(), warned, "{tested}");
        let output = fixture.0.join(name);
        success(extract(&packed, &output, &[]));
        assert_eq!(
            fs::read(output.join("notes.txt")).unwrap(),
            b"Some notes.\n"
        );
    }
}

#[test]
fn a_missing_cabinet_is_named_and_the_installer_is_not_called_unreadable() {
    let fixture = Fixture::new();
    let samples = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/fixtures/compound");
    let installer = fixture.0.join("Files.msi");
    fs::copy(samples.join("external.msi"), &installer).unwrap();
    let output = cli("test", &installer, &[]);
    assert_eq!(output.status.code(), Some(11), "{output:?}");
    let text = String::from_utf8(output.stdout).unwrap();
    assert!(text.contains("Missing file\tentry "), "{text}");
    assert!(text.contains("Not verified: "), "{text}");
    assert!(
        !text.contains("nreadable") && !text.contains("amaged"),
        "{text}"
    );
    let hint = String::from_utf8(output.stderr).unwrap();
    assert!(hint.contains("--sidecar notes.cab=PATH"), "{hint}");
    assert_eq!(hint.matches("--sidecar").count(), 1, "{hint}");

    let output = cli("test", &installer, &["--json"]);
    assert_eq!(output.status.code(), Some(11), "{output:?}");
    let value: Value = serde_json::from_slice(&output.stdout).unwrap();
    let entries = value["data"]["report"]["entries"].as_array().unwrap();
    let missing: Vec<_> = entries
        .iter()
        .filter(|entry| entry["result"] == "missing_file")
        .collect();
    assert_eq!(missing.len(), 2, "{value}");
    assert_eq!(missing[0]["file"], "notes.cab");
    assert_eq!(missing[0]["needs"], "cabinet");

    let elsewhere = fixture.0.join("data");
    fs::copy(samples.join("notes.cab"), &elsewhere).unwrap();
    let given = format!("notes.cab={}", elsewhere.display());
    let output = cli("test", &installer, &["--sidecar", &given]);
    // The tables of an installer have no checksums, so all of it is never verified.
    assert_eq!(output.status.code(), Some(11), "{output:?}");
    let text = String::from_utf8(output.stdout).unwrap();
    assert!(!text.contains("Missing file"), "{text}");
    for file in ["Read me.txt", "Guide.txt"] {
        assert!(
            text.lines().any(|line| {
                line.starts_with("Unsupported\t")
                    && line.contains(file)
                    && line.contains("nothing in the archive checks")
            }),
            "{text}"
        );
    }
    assert!(output.stderr.is_empty(), "{:?}", output.stderr);
}
