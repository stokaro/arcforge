//! Archives that everyday programs write, as a user extracts them. The files
//! are in `everyday-corpus.txt`.

use std::io::Read as _;

use super::*;

const CORPUS: &str = include_str!("../../../../tests/fixtures/everyday-corpus.txt");

/// Write the archive `name` of the corpus into the folder of `fixture`.
fn everyday(fixture: &Fixture, name: &str) -> PathBuf {
    from_corpus(fixture, CORPUS, name)
}

/// Write the file `name` of a corpus, lines of a name and packed data, into the
/// folder of `fixture`.
pub(super) fn from_corpus(fixture: &Fixture, corpus: &str, name: &str) -> PathBuf {
    let hex = corpus
        .lines()
        .find_map(|line| line.strip_prefix(name)?.strip_prefix(' '))
        .unwrap_or_else(|| panic!("{name} is not in the corpus"));
    let mut bytes = Vec::new();
    flate2::read::ZlibDecoder::new(&*fixture_bytes(hex))
        .read_to_end(&mut bytes)
        .unwrap();
    let path = fixture.0.join(name);
    fs::write(&path, bytes).unwrap();
    path
}

/// `afc extract ARGS --output OUT -- ARCHIVE` without `--json`: the exit code
/// and what it says.
fn extract_text(archive: &Path, destination: &Path, args: &[&str]) -> (Option<i32>, String) {
    let output = Command::new(env!("CARGO_BIN_EXE_afc"))
        .arg("extract")
        .args(args)
        .arg("--output")
        .arg(destination)
        .arg("--")
        .arg(archive)
        .output()
        .unwrap();
    let text = [output.stdout, output.stderr].concat();
    (output.status.code(), String::from_utf8(text).unwrap())
}

#[test]
fn a_zip_written_from_a_pipe_extracts_its_file() {
    let fixture = Fixture::new();
    let archive = everyday(&fixture, "zip-pipe.zip");
    let out = fixture.0.join("out");
    let (code, text) = extract_text(&archive, &out, &[]);
    assert_eq!(code, Some(0), "{text}");
    assert_eq!(
        text.lines().last(),
        Some("Extraction completed. Data verified for all extracted files.")
    );
    assert_eq!(fs::read(out.join("-")).unwrap(), b"sql\n");
}

#[test]
fn an_extraction_that_leaves_something_out_ends_with_that_and_with_11() {
    let fixture = Fixture::new();
    let archive = everyday(&fixture, "bsdtar-real-pipe.7z");
    let (code, text) = extract_text(&archive, &fixture.0.join("all"), &[]);
    assert_eq!(code, Some(11), "{text}");
    assert!(text.contains("Completed entries: 1 of 2\n"), "{text}");
    assert!(
        text.contains("Skipped: real-pipe (devices and FIFOs are not created)\n"),
        "{text}"
    );
    assert_eq!(
        text.lines().last(),
        Some("Extraction finished without 1 entry. Each “Skipped” line above says why.")
    );
    // Nothing was written at all.
    let out = fixture.0.join("pipe");
    let (code, text) = extract_text(&archive, &out, &["--entry", "1"]);
    assert_eq!(code, Some(11), "{text}");
    assert!(
        text.lines()
            .last()
            .unwrap()
            .starts_with("Nothing was extracted. "),
        "{text}"
    );
    let report = left_out(extract(
        &archive,
        &fixture.0.join("json"),
        &["--entry", "1"],
    ));
    assert_eq!(report["skipped"][0]["reason"], "special_file");
    // What the user leaves out is no loss.
    let (code, text) = extract_text(
        &archive,
        &fixture.0.join("rest"),
        &["--exclude", "real-pipe"],
    );
    assert_eq!(code, Some(0), "{text}");
}

#[test]
fn a_path_out_of_the_destination_does_not_stop_the_other_files() {
    let fixture = Fixture::new();
    // Written while it is read, and from the opened archive.
    for (folder, args) in [
        ("streamed", &[][..]),
        ("planned", &["--entry", "0", "--entry", "1"]),
    ] {
        let archive = everyday(&fixture, "tar-parent.tar");
        let out = fixture.0.join(folder);
        let (code, text) = extract_text(&archive, &out, args);
        assert_eq!(code, Some(11), "{text}");
        assert!(
            text.contains("Skipped: ../d/b.txt (its path leads out"),
            "{text}"
        );
        assert_eq!(fs::read(out.join("a.txt")).unwrap(), b"hello\n");
        assert!(!fixture.0.join("d").exists());
        let last = text.lines().last().unwrap();
        assert!(
            last.starts_with("Extraction finished without 1 entry."),
            "{text}"
        );
    }
}

#[test]
fn absolute_paths_are_extracted_and_counted() {
    let fixture = Fixture::new();
    let archive = everyday(&fixture, "tar-absolute.tar");
    let out = fixture.0.join("out");
    let (code, text) = extract_text(&archive, &out, &[]);
    assert_eq!(code, Some(0), "{text}");
    assert!(
        text.contains("Paths made relative to the destination: 3 "),
        "{text}"
    );
    assert_eq!(fs::read(out.join("d/b.txt")).unwrap(), b"world\n");
    let plan = success(extract(&archive, &fixture.0.join("plan"), &["--dry-run"]));
    assert_eq!(plan["data"]["relative_paths"], 3);
    let (code, _) = extract_text(&archive, &fixture.0.join("strict"), &["--names", "stop"]);
    assert_eq!(code, Some(4));
}

#[test]
fn a_conversion_says_how_many_paths_it_changes() {
    let fixture = Fixture::new();
    let archive = everyday(&fixture, "tar-absolute.tar");
    let convert = |output: &str, args: &[&str]| {
        let output = Command::new(env!("CARGO_BIN_EXE_afc"))
            .args(["convert", "--format", "zip"])
            .args(args)
            .arg("--output")
            .arg(fixture.0.join(output))
            .arg("--")
            .arg(&archive)
            .output()
            .unwrap();
        assert!(output.status.success(), "{output:?}");
        String::from_utf8(output.stdout).unwrap()
    };
    let line = "Paths made relative to the new archive: 3";
    for (output, args) in [("a.zip", &["--dry-run"][..]), ("b.zip", &[])] {
        let text = convert(output, args);
        assert!(text.contains(line), "{text}");
        assert!(!text.contains("keeping their spelling"), "{text}");
    }
    let review: Value = serde_json::from_str(&convert("c.zip", &["--dry-run", "--json"])).unwrap();
    assert_eq!(review["data"]["relative_paths"], 3);
}

#[test]
fn a_zip_with_only_local_times_restores_them_as_the_time_of_this_computer() {
    let fixture = Fixture::new();
    let archive = everyday(&fixture, "zipapp.pyz");
    // Python wrote 2023-11-14 22:13:20 and no time zone.
    for (zone, seconds) in [("UTC", 1_700_000_000), ("America/New_York", 1_700_018_000)] {
        let out = fixture.0.join(zone.replace('/', "-"));
        let run = |more: &[&str]| {
            let output = Command::new(env!("CARGO_BIN_EXE_afc"))
                .env("TZ", zone)
                .args(["extract", "--preserve-metadata"])
                .args(more)
                .arg("--output")
                .arg(&out)
                .arg("--")
                .arg(&archive)
                .output()
                .unwrap();
            assert!(output.status.success(), "{output:?}");
            String::from_utf8(output.stdout).unwrap()
        };
        let planned = run(&["--dry-run"]);
        let text = format!("Unix second {seconds} UTC, if the archive has the local time");
        assert!(planned.contains(&text), "{planned}");
        run(&[]);
        let modified = fs::metadata(out.join("__main__.py")).unwrap().modified();
        let since = modified.unwrap().duration_since(std::time::UNIX_EPOCH);
        assert_eq!(since.unwrap().as_secs(), seconds, "{zone}");
    }
}

#[test]
fn links_from_the_top_of_a_file_system_are_told_and_the_extraction_is_complete() {
    let fixture = Fixture::new();
    let archive = everyday(&fixture, "initrd.img");
    let (code, text) = extract_text(&archive, &fixture.0.join("out"), &[]);
    if cfg!(unix) {
        assert_eq!(code, Some(0), "{text}");
        let line = "Links made relative to the destination: 1 (their targets start at the top of a file system)";
        assert!(text.contains(line), "{text}");
    }
}

#[test]
fn a_wim_extracts_with_the_one_that_it_is_based_on() {
    let fixture = Fixture::new();
    let archive = everyday(&fixture, "delta.wim");
    let base = everyday(&fixture, "base.wim");
    let choice = |path: &Path| format!("base.wim={}", path.display());
    let tested = cli("test", &archive, &["--json"]);
    assert_eq!(tested.status.code(), Some(11));
    let value: serde_json::Value = serde_json::from_slice(&tested.stdout).unwrap();
    let missing: Vec<_> = value["data"]["report"]["entries"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|entry| entry["result"] == "missing_file")
        .collect();
    assert_eq!(missing.len(), 2);
    assert!(missing.iter().all(|entry| entry["needs"] == "base WIM"));
    let listed = cli("list", &archive, &[]);
    assert_eq!(listed.status.code(), Some(0), "{listed:?}");
    let notes = String::from_utf8(listed.stderr).unwrap();
    assert!(
        notes.contains("The data of 2 files is not in this file."),
        "{notes}"
    );
    assert!(notes.contains("with --sidecar base.wim="), "{notes}");
    let listed = cli("list", &archive, &["--sidecar", &choice(&base)]);
    assert!(listed.stderr.is_empty(), "{listed:?}");
    let (code, text) = extract_text(&archive, &fixture.0.join("alone"), &[]);
    assert_eq!(code, Some(11), "{text}");
    assert!(text.contains("with --sidecar base.wim="), "{text}");
    // The names of the bases begin with the first.
    let other = format!("base2.wim={}", base.display());
    let (code, text) = extract_text(&archive, &fixture.0.join("second"), &["--sidecar", &other]);
    assert_eq!(code, Some(11), "{text}");
    assert!(text.contains("--sidecar base2.wim was not used"), "{text}");
    assert!(text.contains("with --sidecar base.wim="), "{text}");
    let out = fixture.0.join("out");
    let (code, text) = extract_text(&archive, &out, &["--sidecar", &choice(&base)]);
    assert_eq!(code, Some(0), "{text}");
    assert_eq!(fs::read(out.join("new.txt")).unwrap(), b"new\n");
    assert_eq!(
        fs::read(out.join("kept.txt")).unwrap(),
        b"kept\n".repeat(40)
    );
    assert_eq!(fs::read(out.join("sub/also.txt")).unwrap(), b"also kept\n");
    let wrong = everyday(&fixture, "zip-pipe.zip");
    let refused = extract_text(
        &archive,
        &fixture.0.join("no"),
        &["--sidecar", &choice(&wrong)],
    );
    assert_eq!(refused.0, Some(18), "{}", refused.1);
    // The header is there, and the list of the data is not.
    let cut = fixture.0.join("cut.wim");
    let bytes = fs::read(&base).unwrap();
    let list = u64::from_le_bytes(bytes[56..64].try_into().unwrap());
    fs::write(&cut, &bytes[..list as usize + 9]).unwrap();
    let refused = extract_text(
        &archive,
        &fixture.0.join("no"),
        &["--sidecar", &choice(&cut)],
    );
    assert_eq!(refused.0, Some(18), "{}", refused.1);
    assert!(refused.1.contains("cut.wim” is damaged"), "{}", refused.1);
    // A WIM of something else.
    let refused = extract_text(
        &archive,
        &fixture.0.join("no"),
        &["--sidecar", &choice(&archive_without_the_data(&fixture))],
    );
    assert_eq!(refused.0, Some(18), "{}", refused.1);
    assert!(refused.1.contains("has none of the data"), "{}", refused.1);
}

/// A WIM that has nothing in common with those of the corpus.
fn archive_without_the_data(fixture: &Fixture) -> std::path::PathBuf {
    let text = fixture.0.join("other.txt");
    let archive = fixture.0.join("other.wim");
    fs::write(&text, "other\n").unwrap();
    let made = Command::new(env!("CARGO_BIN_EXE_afc"))
        .args(["create", "--format", "wim"])
        .args([&archive, &text])
        .output()
        .unwrap();
    assert!(made.status.success(), "{made:?}");
    archive
}

/// A clock that is set forward never shows the times between.
#[test]
fn a_local_time_that_no_clock_showed_is_restored_as_well() {
    let fixture = Fixture::new();
    let archive = everyday(&fixture, "zipapp.pyz");
    let mut bytes = fs::read(&archive).unwrap();
    // 2026-03-08 02:30, in both records of the file.
    let time: u32 = (46 << 9 | 3 << 5 | 8) << 16 | (2 << 11 | 30 << 5);
    for (signature, offset) in [(b"PK\x03\x04", 10), (b"PK\x01\x02", 12)] {
        let at = bytes
            .windows(4)
            .position(|found| found == signature)
            .unwrap()
            + offset;
        bytes[at..at + 4].copy_from_slice(&time.to_le_bytes());
    }
    fs::write(&archive, bytes).unwrap();
    let out = fixture.0.join("out");
    let output = Command::new(env!("CARGO_BIN_EXE_afc"))
        .env("TZ", "America/New_York")
        .args(["extract", "--preserve-metadata", "--output"])
        .args([&out, &archive])
        .output()
        .unwrap();
    assert!(output.status.success(), "{output:?}");
    let modified = fs::metadata(out.join("__main__.py")).unwrap().modified();
    let since = modified.unwrap().duration_since(std::time::UNIX_EPOCH);
    // An hour later, as if the clock had gone on.
    assert_eq!(since.unwrap().as_secs(), 1_772_955_000);
}
