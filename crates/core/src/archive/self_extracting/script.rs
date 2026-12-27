//! Installers of makeself (#1119): a shell script, and an archive behind its
//! last line. The script holds the number of its lines, for `head` and `tail`.
//! Nothing is run.

use std::collections::BTreeSet;

use super::super::ArchiveError;
use super::super::source::{ReadSource, TraversalBudget};

/// The most of a file that is taken for its script. A license can be in it.
const MOST: u64 = 16 << 20;
const CHUNK: usize = 64 * 1024;
/// How many of the numbers in a script are followed.
const MOST_STARTS: usize = 16;

/// The number of lines that `line` of the script gives: as `skip="717"` since
/// version 2.4, and before as the count of the `head` that measures the offset.
fn lines(line: &[u8]) -> Option<u64> {
    let line = std::str::from_utf8(line).ok()?.trim();
    let number = |text: &str| {
        let text = text.trim_start_matches(['"', '\'']);
        let end = text
            .find(|character: char| !character.is_ascii_digit())
            .unwrap_or(text.len());
        text[..end].parse().ok().filter(|count| *count > 1)
    };
    for name in ["skip=", "SKIP="] {
        if let Some(value) = line.strip_prefix(name) {
            return number(value);
        }
    }
    let (_, head) = line.strip_prefix("offset=")?.split_once("head ")?;
    let head = head.trim_start().trim_start_matches("-n").trim_start();
    number(head.trim_start_matches('-'))
}

/// Where the archive behind the script of makeself can start. A license in the
/// script can have a line like the one with the number.
pub(in crate::archive) fn archive_starts(
    prefix: &[u8],
    source: &dyn ReadSource,
    budget: &TraversalBudget,
) -> Result<Vec<u64>, ArchiveError> {
    let mut starts = Vec::new();
    if !prefix.starts_with(b"#!") || !prefix.windows(8).any(|text| text == b"Makeself") {
        return Ok(starts);
    }
    let mut wanted = BTreeSet::new();
    let (mut at, mut passed) = (0, 0);
    let mut line = Vec::new();
    let mut chunk = vec![0; CHUNK];
    while at < source.len().min(MOST) {
        budget.check()?;
        let count = source.read_at(at, &mut chunk)?;
        if count == 0 {
            break;
        }
        budget.charge_read(count as u64)?;
        for (place, byte) in (at..).zip(&chunk[..count]) {
            // The script is text, and the archive is not.
            if *byte == 0 || starts.len() == MOST_STARTS {
                return Ok(starts);
            }
            if *byte != b'\n' {
                if line.len() < 256 {
                    line.push(*byte);
                }
                continue;
            }
            passed += 1;
            wanted.extend(lines(&line).filter(|count| *count >= passed));
            line.clear();
            if wanted.remove(&passed) {
                starts.push(place + 1);
            }
        }
        at += count as u64;
    }
    Ok(starts)
}

#[cfg(test)]
mod tests {
    use super::lines;

    #[test]
    fn the_script_gives_the_number_of_its_lines() {
        for (line, wanted) in [
            (r#"skip="717""#, Some(717)),
            ("skip=1249", Some(1249)),
            ("SKIP='82'", Some(82)),
            (
                r#"	offset=`head -n 402 "$0" | wc -c | tr -d " "`"#,
                Some(402),
            ),
            (r#"offset=`head -372 "$0" | wc -c`"#, Some(372)),
            (r#"offset=`head -n "$skip" "$0" | wc -c`"#, None),
            ("skip=\"$1\"", None),
            ("skip=0", None),
            ("skipped=5", None),
        ] {
            assert_eq!(lines(line.as_bytes()), wanted, "{line}");
        }
    }
}
