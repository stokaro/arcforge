//! The warnings of an archive, such as a missing volume, in the text and CSV
//! output of `info`, `list` and `test`. They go to standard error after the
//! result, so that the result can be processed. The JSON output has them as
//! data.

use std::collections::HashSet;
use std::io::{self, Write};

use arcforge_core::ArchiveOperation;
use arcforge_core::archive::{ArchiveError, ArchiveSnapshot, SidecarPolicy};

use crate::options::ArchiveOptions;
use crate::{Output, integrity, sidecar_argument, warning_lines};

/// How many warnings are written. The rest are counted.
const SHOWN: usize = 10;

/// What `operation` writes about `snapshot` after its result: nothing for
/// JSON and for the other commands.
pub(crate) fn of(
    operation: ArchiveOperation,
    options: &ArchiveOptions,
    snapshot: &ArchiveSnapshot,
) -> String {
    let mut text = match operation {
        _ if options.json || options.container => return String::new(),
        ArchiveOperation::Info | ArchiveOperation::List | ArchiveOperation::Test => {
            lines(snapshot.own_warnings())
        }
        // Only how to get the files that it could not write.
        ArchiveOperation::Extract => String::new(),
        _ => return String::new(),
    };
    if let Some(missing) = snapshot.missing_source()
        && let ArchiveError::MissingSidecar {
            reference, native, ..
        } = &missing.error
    {
        let argument = sidecar_argument(native, reference);
        text.push_str(&format!(
            "Give the file that has the rest with --sidecar {argument}.\n"
        ));
    }
    text
}

fn lines<'a>(warnings: impl Iterator<Item = &'a str>) -> String {
    let mut seen = HashSet::new();
    let mut first = Vec::new();
    for warning in warnings {
        if seen.insert(warning) && first.len() < SHOWN {
            first.push(warning.to_owned());
        }
    }
    let rest = seen.len() - first.len();
    let count = match rest {
        0 => return warning_lines(&first),
        1 => "1 more warning is".to_owned(),
        _ => format!("{rest} more warnings are"),
    };
    first.push(format!("{count} not shown. 'afc info --json' lists all."));
    warning_lines(&first)
}

/// Write the result of a command, then `warnings`. The status stays.
pub(crate) fn after(output: Output, warnings: &str, stdout: &mut dyn Write) -> Output {
    let has_result = matches!(
        output.code,
        0 | integrity::DAMAGED | integrity::UNVERIFIED | integrity::INCOMPLETE
    );
    if warnings.is_empty() || !has_result {
        return output;
    }
    let output = if output.code == 0 {
        integrity::emit(stdout, &output.text, 0, String::new())
    } else {
        output
    };
    // A result in a file and the warnings on a terminal can be in any order.
    let _ = stdout.flush();
    let _ = io::stderr().lock().write_all(warnings.as_bytes());
    output
}

/// The files of `--sidecar`, when `operation` reads every entry and so knows in the end
/// which of them the archive needs. A file can be needed for one entry only.
pub(crate) fn given_files(
    operation: ArchiveOperation,
    options: &ArchiveOptions,
) -> Option<SidecarPolicy> {
    let reads_all = matches!(
        operation,
        ArchiveOperation::Test | ArchiveOperation::Extract
    ) && options.entries.is_empty()
        && !options.dry_run;
    (reads_all && !options.sidecars.is_empty()).then(|| options.beside().clone())
}

/// Name those that the archive did not ask for. They had no effect.
pub(crate) fn unused_files(given: Option<SidecarPolicy>) {
    let unused = given.map(|policy| policy.unused()).unwrap_or_default();
    let lines: Vec<_> = unused
        .iter()
        .map(|name| {
            format!(
                "--sidecar {} was not used: the archive asks for no file with this name.",
                name.to_string_lossy()
            )
        })
        .collect();
    let _ = io::stderr()
        .lock()
        .write_all(warning_lines(&lines).as_bytes());
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_warning_is_written_once_and_many_are_counted() {
        assert_eq!(lines([].into_iter()), "");
        assert_eq!(lines(["a gap", "a gap"].into_iter()), "Warning: a gap\n");

        let many: Vec<String> = (0..13).map(|n| format!("problem {n}")).collect();
        let lines = |count| lines(many[..count].iter().map(String::as_str));
        let text = lines(13);
        assert_eq!(text.lines().count(), 11);
        assert!(text.starts_with("Warning: problem 0\n"), "{text}");
        assert!(
            text.ends_with(
                "Warning: problem 9\n\
                 Warning: 3 more warnings are not shown. 'afc info --json' lists all.\n"
            ),
            "{text}"
        );
        assert!(lines(10).ends_with("Warning: problem 9\n"));
        assert!(lines(11).contains("1 more warning is not shown."));
    }

    #[test]
    fn a_warning_stays_on_one_line() {
        assert_eq!(
            lines(["a\nb\u{1b}[31m"].into_iter()).matches('\n').count(),
            1
        );
    }
}
