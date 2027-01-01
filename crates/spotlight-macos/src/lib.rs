//! ArcForge's Spotlight importer: the names inside an archive, so that a
//! Spotlight search for a file finds the archive that holds it (#104).
//!
//! macOS loads the importer into its own indexing process, `mdworker`, for
//! each archive of a type the importer declares, and stores the text it
//! returns as the archive's `kMDItemTextContent`. The portable part here
//! decides that text and builds and tests on every platform; the private
//! `macos` module is the CFPlugIn that macOS loads. See README.md.
//!
//! The text is the list of entry paths, one per line, read through the same
//! bounded preview listing as Quick Look: nothing is written or extracted,
//! and only a compressed TAR is read through to list it, within the
//! listing's bounds. An archive that needs a password for any entry,
//! or whose names are encrypted, gives no text: an index must not learn
//! more than the archive shows without its password, and no password is
//! ever asked for.

use std::path::Path;

use arcforge_core::archive::{
    PreviewFailure, PreviewLimits, PreviewOutcome, PreviewRequests, PreviewSource, PreviewState,
    load_preview,
};

#[cfg(target_os = "macos")]
#[allow(unsafe_code)]
mod macos;

/// The most text one archive gives: names past it are left out. Spotlight
/// keeps a bounded part of a long text anyway.
pub const MAX_TEXT_BYTES: usize = 1024 * 1024;

/// What the importer gives Spotlight for one archive.
#[derive(Debug, PartialEq, Eq)]
pub enum Indexed {
    /// The entry paths, one per line.
    Names(String),
    /// Nothing beyond the attributes macOS reads itself, and why.
    Nothing(Skipped),
}

#[derive(Debug, PartialEq, Eq)]
pub enum Skipped {
    /// The archive has no entries.
    Empty,
    /// An entry needs a password, or the list of names is encrypted.
    Protected,
    /// A file in the system's temporary folders or an ArcForge session copy.
    Temporary,
    /// The archive could not be listed: damaged, unsupported, too large for
    /// the bounds, or unreadable.
    Unreadable,
}

/// The text Spotlight indexes for the archive at `path`.
pub fn index(path: &Path) -> Indexed {
    if in_temporary_folder(path) {
        return Indexed::Nothing(Skipped::Temporary);
    }
    let requests = PreviewRequests::new();
    let ticket = requests.begin();
    let outcome = load_preview(
        PreviewSource::Path(path.to_path_buf()),
        &ticket,
        &PreviewLimits {
            level: arcforge_core::level::of_the_app(),
            ..PreviewLimits::default()
        },
    );
    names(&outcome)
}

/// The text of a listing.
fn names(outcome: &PreviewOutcome) -> Indexed {
    match &outcome.model.state {
        PreviewState::Complete | PreviewState::Partial(PreviewFailure::Limit(_)) => {}
        PreviewState::Empty => return Indexed::Nothing(Skipped::Empty),
        PreviewState::Partial(PreviewFailure::PasswordRequired)
        | PreviewState::Unavailable(PreviewFailure::PasswordRequired) => {
            return Indexed::Nothing(Skipped::Protected);
        }
        _ => return Indexed::Nothing(Skipped::Unreadable),
    }
    let records = outcome
        .model
        .nodes
        .iter()
        .filter_map(|node| node.record.as_ref());
    let mut text = String::new();
    for record in records {
        if record.encrypted {
            return Indexed::Nothing(Skipped::Protected);
        }
        let name = record.name.display.trim_end_matches('/');
        if name.is_empty() || text.len() + name.len() + 1 > MAX_TEXT_BYTES {
            continue;
        }
        text.push_str(name);
        text.push('\n');
    }
    if text.is_empty() {
        Indexed::Nothing(Skipped::Empty)
    } else {
        Indexed::Names(text)
    }
}

/// Skip the per-user temporary folders of macOS as well as ArcForge's
/// temporary and recovery copies, which may contain decrypted files.
fn in_temporary_folder(path: &Path) -> bool {
    if in_session_copy(path) {
        return true;
    }
    // macOS 27 hands the importer /.resolve/<number>/private/... paths.
    // Classify the components without opening the file or changing the
    // original path that the reader receives.
    let Ok(relative) = path.strip_prefix("/") else {
        return false;
    };
    let relative = if let Ok(resolved) = relative.strip_prefix(".resolve") {
        let mut parts = resolved.iter();
        if !parts
            .next()
            .is_some_and(|id| id.as_encoded_bytes().iter().all(u8::is_ascii_digit))
        {
            return false;
        }
        parts.as_path()
    } else {
        relative.strip_prefix(".nofollow").unwrap_or(relative)
    };
    let relative = relative
        .strip_prefix("System/Volumes/Data")
        .unwrap_or(relative);
    let relative = relative.strip_prefix("private").unwrap_or(relative);
    relative.starts_with("tmp") || relative.starts_with("var/folders")
}

/// A custom TMPDIR need not match mdworker's. Recognize the complete
/// recovery directory sequence without opening a session or its marker.
fn in_session_copy(path: &Path) -> bool {
    let numbered = |name: &str, prefix: &str| {
        name.strip_prefix(prefix)
            .is_some_and(|n| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()))
    };
    let mut root = false;
    let mut session = false;
    for part in path.iter() {
        let name = part.to_str().unwrap_or_default();
        if session && (numbered(name, "copy-") || numbered(name, "work-")) {
            return true;
        }
        session = root
            && name
                .strip_prefix("session-")
                .is_some_and(|id| id.len() == 32 && id.bytes().all(|b| b.is_ascii_hexdigit()));
        root = numbered(name, "arcforge-");
    }
    false
}

#[cfg(test)]
mod tests {
    use std::io::Write;

    use super::*;

    fn zip(entries: &[(&str, &[u8])], encrypted: bool) -> Vec<u8> {
        let mut out = Vec::new();
        let mut central = Vec::new();
        for (name, data) in entries {
            let offset = out.len() as u32;
            let crc = crc32(data);
            let flags: u16 = if encrypted { 1 } else { 0 };
            let header = |signature: u32, central: bool| {
                let mut bytes = Vec::new();
                bytes.extend_from_slice(&signature.to_le_bytes());
                if central {
                    bytes.extend_from_slice(&20u16.to_le_bytes());
                }
                bytes.extend_from_slice(&20u16.to_le_bytes());
                bytes.extend_from_slice(&flags.to_le_bytes());
                bytes.extend_from_slice(&0u16.to_le_bytes());
                bytes.extend_from_slice(&0u32.to_le_bytes());
                bytes.extend_from_slice(&crc.to_le_bytes());
                bytes.extend_from_slice(&(data.len() as u32).to_le_bytes());
                bytes.extend_from_slice(&(data.len() as u32).to_le_bytes());
                bytes.extend_from_slice(&(name.len() as u16).to_le_bytes());
                bytes.extend_from_slice(&0u16.to_le_bytes());
                if central {
                    // Comment length, disk, internal and external attributes.
                    bytes.extend_from_slice(&[0; 10]);
                    bytes.extend_from_slice(&offset.to_le_bytes());
                }
                bytes.extend_from_slice(name.as_bytes());
                bytes
            };
            out.extend(header(0x0403_4b50, false));
            out.extend_from_slice(data);
            central.extend(header(0x0201_4b50, true));
        }
        let start = out.len() as u32;
        out.extend_from_slice(&central);
        out.extend_from_slice(&0x0605_4b50u32.to_le_bytes());
        out.extend_from_slice(&[0; 4]);
        out.extend_from_slice(&(entries.len() as u16).to_le_bytes());
        out.extend_from_slice(&(entries.len() as u16).to_le_bytes());
        out.extend_from_slice(&(central.len() as u32).to_le_bytes());
        out.extend_from_slice(&start.to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes());
        out
    }

    fn crc32(data: &[u8]) -> u32 {
        let mut crc = !0u32;
        for byte in data {
            crc ^= u32::from(*byte);
            for _ in 0..8 {
                crc = if crc & 1 != 0 {
                    (crc >> 1) ^ 0xEDB8_8320
                } else {
                    crc >> 1
                };
            }
        }
        !crc
    }

    /// A file outside the temporary folders, which the importer skips.
    fn archive(bytes: &[u8], suffix: &str) -> (tempfile::TempDir, std::path::PathBuf) {
        let home = std::env::var_os("HOME").map(std::path::PathBuf::from);
        let folder = tempfile::Builder::new()
            .prefix("arcforge-spotlight-test")
            .tempdir_in(home.unwrap_or_else(std::env::temp_dir))
            .unwrap();
        let path = folder.path().join(format!("sample{suffix}"));
        let mut file = std::fs::File::create(&path).unwrap();
        file.write_all(bytes).unwrap();
        (folder, path)
    }

    #[test]
    fn an_archive_gives_the_paths_of_its_entries_one_per_line() {
        let (_folder, path) = archive(
            &zip(
                &[("Invoices/invoice-2026.pdf", b"pdf"), ("notes.txt", b"hi")],
                false,
            ),
            ".zip",
        );
        let before = std::fs::read(&path).unwrap();
        assert_eq!(
            index(&path),
            Indexed::Names("Invoices/invoice-2026.pdf\nnotes.txt\n".into())
        );
        assert_eq!(
            std::fs::read(&path).unwrap(),
            before,
            "the archive is only read"
        );
    }

    #[test]
    fn temporary_copies_stay_private_with_macos_path_prefixes() {
        for root in [
            "/tmp",
            "/private/tmp",
            "/var/folders",
            "/private/var/folders",
        ] {
            for prefix in [
                "",
                "/.nofollow",
                "/.resolve/2345678",
                "/.resolve/1/System/Volumes/Data",
                "/System/Volumes/Data",
                "/.nofollow/System/Volumes/Data",
            ] {
                let path = format!("{prefix}{root}/xy/T/arcforge-501/copy/a.tar.xz");
                assert_eq!(
                    index(Path::new(&path)),
                    Indexed::Nothing(Skipped::Temporary),
                    "{path}"
                );
            }
        }
        for normal in [
            "/.nofollow/Users/Example/tmp/data.tar.xz",
            "/.nofollow-other/private/tmp/data.tar.xz",
            "/.resolve/private/tmp/data.tar.xz",
            "/.resolve/book/private/tmp/data.tar.xz",
            "/.resolve/17/Users/Example/private/tmp/data.tar.xz",
            "/System/Volumes/Data/Users/Example/private/tmp/data.tar.xz",
            "/.nofollow/private/var/folders-old/data.tar.xz",
        ] {
            assert!(!in_temporary_folder(Path::new(normal)), "{normal}");
        }
    }

    #[test]
    fn sessions_under_a_custom_temporary_root_are_skipped_even_by_a_different_worker() {
        let session = "session-0123456789abcdef0123456789abcdef";
        let (_folder, original) = archive(&zip(&[("Itinerary.txt", b"private")], false), ".zip");
        for folder in ["copy-1/entry", "work-2/items"] {
            let copy = format!("Projects/Scratch/arcforge-501/{session}/{folder}/Itinerary.zip");
            let path = original.parent().unwrap().join(copy);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::copy(&original, &path).unwrap();
            assert_eq!(
                index(&path),
                Indexed::Nothing(Skipped::Temporary),
                "{folder}"
            );
        }
        for ordinary in [
            format!("/Users/Example/arcforge-shared/{session}/copy-1/notes.zip"),
            "/Users/Example/arcforge-501/session-notes/copy-1/notes.zip".to_owned(),
            format!("/Users/Example/arcforge-501/{session}/copy-of-a-letter.zip"),
            format!("/Users/Example/arcforge-501/{session}/work-notes/items/notes.zip"),
        ] {
            assert!(!in_temporary_folder(Path::new(&ordinary)), "{ordinary}");
        }
    }

    #[test]
    fn a_protected_damaged_or_temporary_archive_gives_nothing() {
        let (_folder, path) = archive(&zip(&[("secret.txt", b"xx")], true), ".zip");
        assert_eq!(index(&path), Indexed::Nothing(Skipped::Protected));

        let (_folder, path) = archive(b"PK\x03\x04 not really", ".zip");
        assert_eq!(index(&path), Indexed::Nothing(Skipped::Unreadable));

        let (_folder, path) = archive(&zip(&[], false), ".zip");
        assert_eq!(index(&path), Indexed::Nothing(Skipped::Empty));

        assert_eq!(
            index(Path::new(
                "/private/var/folders/xy/T/arcforge-501/copy/a.zip"
            )),
            Indexed::Nothing(Skipped::Temporary)
        );
    }
}
