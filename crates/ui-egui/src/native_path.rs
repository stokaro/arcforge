//! Display native filesystem paths separately from archive member names.
//!
//! These labels are never reopened. Callers retain the original `PathBuf` for
//! filesystem operations, including paths that are not valid Unicode.

use std::path::Path;

use arcforge_core::archive::{ArchiveError, escape_display, escape_message};

/// Escape controls and invalid native units without doubling Windows path
/// separators. Unix backslashes remain escaped because they belong to names.
pub(super) fn display(path: &Path) -> String {
    #[cfg(unix)]
    {
        use std::os::unix::ffi::OsStrExt;
        unix_path(path.as_os_str().as_bytes())
    }
    #[cfg(windows)]
    {
        use std::os::windows::ffi::OsStrExt;
        windows_path(path.as_os_str().encode_wide())
    }
    #[cfg(not(any(unix, windows)))]
    {
        escape_display(&path.to_string_lossy())
    }
}

pub(super) fn bounded(path: &Path) -> String {
    bounded_label(&display(path))
}

/// Native-path fields in core errors are separate from archive member paths
/// and diagnostic text. Format each kind before rendering, without unescaping
/// an arbitrary error string or changing the core's machine-readable error.
pub(super) fn archive_error(error: &ArchiveError) -> String {
    match error {
        ArchiveError::DestinationExists(path) => {
            format!("destination already exists: {}", display(Path::new(path)))
        }
        ArchiveError::DestinationNotWritable { path, reason } => format!(
            "cannot replace {}: {}",
            display(Path::new(path)),
            escape_display(reason),
        ),
        ArchiveError::SaveNotPublished {
            reason,
            recovery_path,
        } => format!(
            "the verified archive was not published ({}); it was kept at {}",
            escape_display(reason),
            display(Path::new(recovery_path)),
        ),
        _ => escape_message(&error.to_string()),
    }
}

/// Bound a label that has already been escaped, without escaping it again.
pub(super) fn bounded_label(value: &str) -> String {
    let mut characters = value.chars();
    let mut result: String = characters.by_ref().take(1024).collect();
    if characters.next().is_some() {
        result.push('…');
    }
    result
}

#[cfg(any(unix, test))]
fn unix_path(bytes: &[u8]) -> String {
    use std::fmt::Write;
    let mut result = String::new();
    for chunk in bytes.utf8_chunks() {
        result.push_str(&escape_display(chunk.valid()));
        for byte in chunk.invalid() {
            let _ = write!(result, "\\x{byte:02x}");
        }
    }
    result
}

#[cfg(any(windows, test))]
fn windows_path(units: impl IntoIterator<Item = u16>) -> String {
    use std::fmt::Write;
    let mut result = String::new();
    let mut valid = String::new();
    for character in char::decode_utf16(units) {
        match character {
            Ok(character) => valid.push(character),
            Err(error) => {
                result.push_str(&windows_text(&valid));
                valid.clear();
                let _ = write!(result, "\\u{{{:x}}}", error.unpaired_surrogate());
            }
        }
    }
    result.push_str(&windows_text(&valid));
    result
}

#[cfg(any(windows, test))]
fn windows_text(value: &str) -> String {
    // A backslash separates Windows components; only the component text
    // needs the archive-name escaping rules, so separators are not doubled.
    // The escapes also start with a backslash, so `\n` or `\u{d800}` after a
    // separator can also be a component named `n` or `u{d800}`. Windows
    // forbids control characters in names, which leaves only that rare name
    // and an unpaired surrogate to tell apart; the label is never parsed.
    let mut result = String::new();
    for (index, component) in value.split('\\').enumerate() {
        if index != 0 {
            result.push('\\');
        }
        result.push_str(&escape_display(component));
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn windows_drive_unc_and_device_paths_keep_their_separators() {
        for path in [
            r"D:\Users\name\Downloads\Projects",
            r"\\server\share\café\資料.zip",
            r"\\?\C:\Downloads\Projects",
        ] {
            assert_eq!(windows_path(path.encode_utf16()), path);
        }
    }

    #[test]
    fn controls_and_direction_overrides_remain_escaped_on_each_platform() {
        let input = "folder/line\nbreak\t\r\0\u{202e}\u{2066}.zip";
        let expected = r"folder/line\nbreak\t\r\u{0}\u{202e}\u{2066}.zip";
        assert_eq!(unix_path(input.as_bytes()), expected);
        assert_eq!(windows_path(input.encode_utf16()), expected);
        assert_eq!(
            windows_path("C:\\line\nbreak\\file.zip".encode_utf16()),
            r"C:\line\nbreak\file.zip"
        );
    }

    #[test]
    fn unix_literal_backslashes_and_invalid_bytes_stay_distinct() {
        assert_eq!(
            unix_path(b"/tmp/literal\\n-\xff\xc3-\xc3\xa9.zip"),
            r"/tmp/literal\\n-\xff\xc3-é.zip"
        );
        assert_eq!(
            unix_path(b"/tmp/literal\\xff.zip"),
            r"/tmp/literal\\xff.zip"
        );
    }

    #[test]
    fn windows_unpaired_surrogates_are_not_replaced() {
        let mut path: Vec<u16> = r"C:\bad-".encode_utf16().collect();
        path.extend([0xd800, 0x61, 0xdc00, 0xd83d, 0xde80]);
        assert_eq!(windows_path(path), "C:\\bad-\\u{d800}a\\u{dc00}🚀");
    }

    #[test]
    fn archive_member_names_keep_the_existing_escape_rules() {
        assert_eq!(
            escape_display("folder\\notes\n.txt"),
            r"folder\\notes\n.txt"
        );
        assert_eq!(unix_path(b"/tmp/archive.zip"), "/tmp/archive.zip");
    }

    #[test]
    fn typed_native_errors_escape_the_path_and_reason_separately() {
        let path = if cfg!(windows) {
            r"C:\folder\file.zip"
        } else {
            r"/tmp/folder\name.zip"
        };
        let shown = display(Path::new(path));
        assert_eq!(
            archive_error(&ArchiveError::DestinationExists(path.into())),
            format!("destination already exists: {shown}")
        );
        assert_eq!(
            archive_error(&ArchiveError::DestinationNotWritable {
                path: path.into(),
                reason: "locked\nnow".into(),
            }),
            format!("cannot replace {shown}: locked\\nnow")
        );
        assert_eq!(
            archive_error(&ArchiveError::SaveNotPublished {
                reason: "busy\u{202e}".into(),
                recovery_path: path.into(),
            }),
            format!(
                "the verified archive was not published (busy\\u{{202e}}); it was kept at {shown}"
            )
        );
        let archive_error_value = ArchiveError::PathCollision {
            path: "member\\name\n.txt".into(),
            entries: vec![0, 1],
        };
        assert_eq!(
            archive_error(&archive_error_value),
            if cfg!(windows) {
                r#"2 archive entries map to the same output path "member\name\n.txt""#
            } else {
                r#"2 archive entries map to the same output path "member\\name\n.txt""#
            }
        );
    }

    #[test]
    fn bounded_labels_do_not_escape_twice_or_split_unicode() {
        assert_eq!(bounded_label(r"C:\folder\file.zip"), r"C:\folder\file.zip");
        assert_eq!(
            bounded_label(&"é".repeat(1025)),
            format!("{}…", "é".repeat(1024))
        );
    }

    #[cfg(unix)]
    #[test]
    fn native_unix_paths_keep_invalid_filename_bytes_visible() {
        use std::ffi::OsStr;
        use std::os::unix::ffi::OsStrExt;
        let path = Path::new(OsStr::from_bytes(b"/tmp/bad-\xff\n.zip"));
        assert_eq!(display(path), r"/tmp/bad-\xff\n.zip");
        assert_eq!(bounded(path), r"/tmp/bad-\xff\n.zip");
    }

    #[cfg(windows)]
    #[test]
    fn native_windows_paths_keep_unpaired_surrogates_visible() {
        use std::ffi::OsString;
        use std::os::windows::ffi::OsStringExt;
        let mut units: Vec<u16> = r"C:\bad-".encode_utf16().collect();
        units.push(0xd800);
        let native = OsString::from_wide(&units);
        assert_eq!(display(Path::new(&native)), r"C:\bad-\u{d800}");
    }
}
