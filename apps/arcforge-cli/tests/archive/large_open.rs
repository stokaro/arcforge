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
