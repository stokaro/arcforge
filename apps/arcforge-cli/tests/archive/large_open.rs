//! `list` opens an archive with more entries and a larger central directory
//! than the background budget allows, and a script can still set a limit
//! on opening (#454).

use super::*;

#[path = "../../../../tests/support/many_entries.rs"]
mod many_entries;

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

#[test]
fn a_read_limit_is_one_budget_for_the_open_and_the_extraction() {
    let fixture = Fixture::new();
    let path = fixture.0.join("many.zip");
    write_many_entries(&path, 5_000, 0).unwrap();
    // The fewest bytes an open alone needs: `list` does nothing after it.
    let opens = |bytes: u64| {
        cli("list", &path, &["--max-read-bytes", &bytes.to_string()])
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
    let open_bytes = low;
    assert!(!opens(open_bytes - 1));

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
