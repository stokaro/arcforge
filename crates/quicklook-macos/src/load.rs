//! The one data route of the extension: a file Quick Look names, read
//! through the shared preview host helper of the core.

use std::path::PathBuf;

use arcforge_core::archive::{
    FilenameChoice, FilenameEncoding, FilenamePolicy, PreviewLimits, PreviewOutcome, PreviewSource,
    PreviewTicket, load_preview_with_filename_policy,
};

/// Longest provider diagnostic shown under a state message, in bytes.
const SHOWN_DIAGNOSTIC_BYTES: usize = 300;

/// Open the archive Quick Look handed over and build its bounded outline.
///
/// Run it on a worker thread. Quick Look's sandbox grants read access to
/// this file only. The core uses the short background budget and drops the
/// open file before returning, as Quick Look asks: the outline needs no
/// file access afterward.
pub fn load(path: PathBuf, ticket: &PreviewTicket) -> PreviewOutcome {
    load_with_encoding(path, ticket, None)
}

/// Apply a fallback only to ZIP filenames whose headers supply no usable encoding.
pub fn load_with_encoding(
    path: PathBuf,
    ticket: &PreviewTicket,
    encoding: Option<FilenameEncoding>,
) -> PreviewOutcome {
    let policy = FilenamePolicy {
        archive: FilenameChoice {
            encoding,
            ..FilenameChoice::default()
        },
        ..FilenamePolicy::default()
    };
    load_preview_with_filename_policy(
        PreviewSource::Path(path),
        ticket,
        &PreviewLimits::default(),
        &policy,
    )
}

/// A provider diagnostic cut for display under a state message.
pub fn shown_diagnostic(text: &str) -> String {
    let text = text.trim();
    if text.len() <= SHOWN_DIAGNOSTIC_BYTES {
        return text.to_owned();
    }
    let mut end = SHOWN_DIAGNOSTIC_BYTES;
    while !text.is_char_boundary(end) {
        end -= 1;
    }
    format!("{}…", text[..end].trim_end())
}

#[cfg(test)]
mod tests {
    use std::io::Write;

    use arcforge_core::archive::{PreviewFailure, PreviewRequests, PreviewState};

    use super::*;
    use crate::test_fixture::fixture_bytes;

    fn archive(bytes: &[u8]) -> tempfile::NamedTempFile {
        let mut file = tempfile::Builder::new().suffix(".zip").tempfile().unwrap();
        file.write_all(bytes).unwrap();
        file.flush().unwrap();
        file
    }

    #[test]
    fn the_original_fixture_loads_completely_without_changing_the_file() {
        let file = archive(&fixture_bytes());
        let requests = PreviewRequests::new();
        let ticket = requests.begin();
        let outcome = load(file.path().to_owned(), &ticket);
        assert_eq!(outcome.model.state, PreviewState::Complete);
        assert_eq!(outcome.model.nodes.len(), 11);
        assert_eq!(outcome.diagnostic, None);
        assert!(ticket.accept(outcome).is_some());
        assert_eq!(std::fs::read(file.path()).unwrap(), fixture_bytes());
    }

    #[test]
    fn preview_switches_legacy_names_without_reinterpreting_declared_utf8() {
        let mut bytes = fixture_bytes();
        let replace = b"Readme.txt";
        let offsets = bytes
            .windows(replace.len())
            .enumerate()
            .filter_map(|(offset, name)| (name == replace).then_some(offset))
            .collect::<Vec<_>>();
        assert_eq!(offsets.len(), 2);
        for offset in offsets {
            bytes[offset..offset + replace.len()].copy_from_slice(b"\x8f\xe0\xa8\xa2\xa5\xe2.txt");
        }
        let file = archive(&bytes);
        let requests = PreviewRequests::new();
        let automatic = load(file.path().to_owned(), &requests.begin());
        let explicit = load_with_encoding(
            file.path().to_owned(),
            &requests.begin(),
            Some(FilenameEncoding::Cp866),
        );
        assert_eq!(automatic.model.state, PreviewState::Complete);
        assert_eq!(explicit.model.state, PreviewState::Complete);
        assert!(
            !automatic
                .model
                .nodes
                .iter()
                .any(|node| node.label == "Привет.txt")
        );
        assert!(
            explicit
                .model
                .nodes
                .iter()
                .any(|node| node.label == "Привет.txt")
        );
        for preview in [automatic, explicit] {
            assert!(
                preview
                    .model
                    .nodes
                    .iter()
                    .any(|node| node.label == "café.txt")
            );
        }
        assert_eq!(std::fs::read(file.path()).unwrap(), bytes);
    }

    #[test]
    fn a_replaced_or_closed_request_drops_its_late_result() {
        let file = archive(&fixture_bytes());
        let requests = PreviewRequests::new();
        let first = requests.begin();
        let second = requests.begin();
        assert!(first.cancellation().is_cancelled());
        let late = load(file.path().to_owned(), &first);
        assert!(first.accept(late).is_none());
        let current = load(file.path().to_owned(), &second);
        assert_eq!(current.model.state, PreviewState::Complete);
        requests.close();
        assert!(second.accept(current).is_none(), "closed while traveling");
        drop(requests);
        assert!(!second.is_current());
    }

    #[test]
    fn a_truncated_archive_is_unavailable_with_a_reason() {
        let bytes = fixture_bytes();
        let file = archive(&bytes[..bytes.len() - 30]);
        let outcome = load(file.path().to_owned(), &PreviewRequests::new().begin());
        assert!(
            matches!(
                outcome.model.state,
                PreviewState::Unavailable(PreviewFailure::Corrupt | PreviewFailure::Unsupported)
            ),
            "{:?}",
            outcome.model.state
        );
        assert!(outcome.diagnostic.is_some());
    }

    #[test]
    fn a_missing_file_is_unreadable() {
        let directory = tempfile::tempdir().unwrap();
        let outcome = load(
            directory.path().join("absent.zip"),
            &PreviewRequests::new().begin(),
        );
        assert_eq!(
            outcome.model.state,
            PreviewState::Unavailable(PreviewFailure::Unreadable)
        );
    }

    #[test]
    fn shown_diagnostics_are_trimmed_and_cut_on_a_character_boundary() {
        assert_eq!(shown_diagnostic("  short \n"), "short");
        let shown = shown_diagnostic(&"é".repeat(400));
        assert!(shown.ends_with('…'));
        assert!(shown.len() <= SHOWN_DIAGNOSTIC_BYTES + '…'.len_utf8());
    }
}
