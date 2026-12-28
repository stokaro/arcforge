//! Words the preview shows: state messages, the summary line and columns.
//!
//! Numbers, byte counts and dates go through [`Formats`], which the macOS
//! view implements with Foundation's locale-aware formatters.

use arcforge_core::archive::{
    ArchivePreviewModel, PreviewFailure, PreviewLimit, PreviewNode, PreviewState,
};

use crate::columns::ItemKind;
use crate::outline::{VisibleTree, is_folder};

/// Shown in a column without a value, as Finder does.
pub const NO_VALUE: &str = "--";

/// Locale-dependent formatting supplied by the platform.
pub trait Formats {
    /// A count of items, with grouping separators.
    fn count(&self, value: u64) -> String;
    /// A file size standing alone, as in Finder's Size column, in the
    /// platform's file-size style. Finder writes an empty file's size as
    /// "Zero bytes".
    fn bytes(&self, value: u64) -> String;
    /// A file size inside a sentence, such as the summary line: always a
    /// number, so an empty size reads "0 bytes" in every language.
    fn bytes_in_sentence(&self, value: u64) -> String;
    /// A clock time, given as the seconds since 1970-01-01 00:00 on that
    /// clock.
    fn date(&self, clock: i64) -> String;
    /// The time on the user's clock at `utc_seconds` since 1970-01-01 00:00
    /// UTC, for `date`.
    fn local(&self, utc_seconds: i64) -> i64;
    /// The platform's description of an item kind, such as Finder's Kind.
    fn kind(&self, kind: ItemKind<'_>) -> String;
}

/// A message that replaces the outline.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct StateMessage {
    pub title: &'static str,
    pub detail: &'static str,
    /// Show a progress indicator with the message.
    pub busy: bool,
    /// Offer Open in ArcForge under the message: the application can do
    /// what the preview cannot, such as ask for a password or a volume.
    pub open: bool,
}

/// The message for a model state, or `None` when the outline is shown.
pub fn state_message(state: PreviewState) -> Option<StateMessage> {
    let (title, detail) = match state {
        PreviewState::Complete | PreviewState::Partial(_) => return None,
        PreviewState::Loading => {
            return Some(StateMessage {
                title: "Loading Archive Contents…",
                detail: "",
                busy: true,
                open: false,
            });
        }
        PreviewState::Empty => (
            "Empty Archive",
            "This archive contains no files or folders.",
        ),
        PreviewState::Unavailable(reason) => unavailable(reason),
    };
    Some(StateMessage {
        title,
        detail,
        busy: false,
        open: matches!(
            state,
            PreviewState::Unavailable(
                PreviewFailure::PasswordRequired
                    | PreviewFailure::Limit(_)
                    | PreviewFailure::VolumesUnavailable
            )
        ),
    })
}

fn unavailable(reason: PreviewFailure) -> (&'static str, &'static str) {
    match reason {
        PreviewFailure::ExcludedBySettings => (
            "Archive Preview Is Off for This File Type",
            "This file type is listed under Not Archives in ArcForge Settings.",
        ),
        PreviewFailure::Unsupported => (
            "Can’t Preview This Archive",
            "ArcForge doesn’t support this archive format or layout.",
        ),
        PreviewFailure::PasswordRequired => (
            "Encrypted Archive",
            "The list of files is encrypted. Open the archive in ArcForge to enter its password.",
        ),
        PreviewFailure::Corrupt => (
            "Damaged Archive",
            "The archive is damaged or incomplete, so its contents can’t be listed.",
        ),
        PreviewFailure::SourceChanged => (
            "Archive Changed",
            "The file changed while it was being read. Preview it again to see its current contents.",
        ),
        PreviewFailure::Limit(_) => (
            "Archive Too Large to Preview",
            "The archive exceeds the Quick Look preview limits. Open it in ArcForge to see all of its contents.",
        ),
        PreviewFailure::Cancelled => (
            "Preview Canceled",
            "Loading the archive contents was canceled.",
        ),
        PreviewFailure::Unreadable => ("Can’t Read Archive", "ArcForge couldn’t read this file."),
        PreviewFailure::VolumesUnavailable => (
            "Other Volumes Needed",
            "This archive continues in other volumes, which Quick Look can’t read. Open it in ArcForge to read all of its volumes.",
        ),
    }
}

/// Shown when the model has rows but the hidden-items choice hides all.
pub const ALL_HIDDEN: StateMessage = StateMessage {
    title: "No Visible Items",
    detail: "This archive contains only hidden items. Select Show Hidden Items to see them.",
    busy: false,
    open: false,
};

/// Why a partial list stopped, completing "The list is incomplete: …".
fn partial_reason(reason: PreviewFailure) -> &'static str {
    match reason {
        PreviewFailure::Limit(PreviewLimit::Time) => "loading took too long",
        PreviewFailure::Limit(_) => "the preview limit was reached",
        PreviewFailure::Cancelled => "loading was canceled",
        PreviewFailure::SourceChanged => "the file changed while it was being read",
        PreviewFailure::Corrupt => "the rest of the archive is damaged",
        PreviewFailure::PasswordRequired => "the rest of the list is encrypted",
        PreviewFailure::Unsupported => "the rest of the archive is not supported",
        PreviewFailure::ExcludedBySettings => "this file type is excluded in Settings",
        PreviewFailure::Unreadable => "the rest of the archive couldn’t be read",
        PreviewFailure::VolumesUnavailable => "the other volumes couldn’t be read",
    }
}

fn plural(count: u64, one: &'static str, many: &'static str) -> &'static str {
    if count == 1 { one } else { many }
}

/// The status line below the outline: visible items and their original
/// size, hidden and encrypted items, and whether the list is incomplete.
pub fn summary(
    model: &ArchivePreviewModel,
    tree: &VisibleTree,
    show_hidden: bool,
    formats: &impl Formats,
) -> String {
    if !matches!(
        model.state,
        PreviewState::Complete | PreviewState::Partial(_) | PreviewState::Empty
    ) {
        return String::new();
    }
    let summary = model.summary(show_hidden);
    let visible = summary.visible;
    let mut text = format!(
        "{} {}",
        formats.count(visible.items),
        plural(visible.items, "item", "items")
    );
    if visible.items > 0 {
        // A gzip, Brotli or similar stream records no trustworthy size.
        match (visible.unknown_original_sizes > 0, visible.original_bytes) {
            (false, bytes) => text.push_str(&format!(", {}", formats.bytes_in_sentence(bytes))),
            (true, 0) => text.push_str(", size unknown"),
            (true, bytes) => {
                text.push_str(&format!(", at least {}", formats.bytes_in_sentence(bytes)))
            }
        }
    }
    let hidden = summary.loaded.items.saturating_sub(visible.items);
    if !show_hidden && hidden > 0 {
        text.push_str(&format!(", {} hidden", formats.count(hidden)));
    }
    if tree.encrypted() > 0 {
        text.push_str(&format!(", {} encrypted", formats.count(tree.encrypted())));
    }
    if let PreviewState::Partial(reason) = model.state {
        let loaded = summary.loaded.records;
        match summary.snapshot_records {
            Some(total) if total > loaded => text.push_str(&format!(
                ". Incomplete: {} of {} entries loaded because {}.",
                formats.count(loaded),
                formats.count(total),
                partial_reason(reason)
            )),
            _ => text.push_str(&format!(". Incomplete because {}.", partial_reason(reason))),
        }
    }
    text
}

/// The detail line of a state: its explanation, and the core's reason
/// where it adds something a person can act on. A password or a limit is
/// already explained; a damaged or unreadable file is not.
pub fn state_detail(state: PreviewState, detail: &str, diagnostic: Option<&str>) -> String {
    let explains = matches!(
        state,
        PreviewState::Unavailable(
            PreviewFailure::Corrupt
                | PreviewFailure::Unsupported
                | PreviewFailure::Unreadable
                | PreviewFailure::SourceChanged
        )
    );
    let reason = diagnostic.filter(|reason| explains && !reason.trim().is_empty());
    match reason {
        Some(reason) if detail.is_empty() => sentence(reason),
        Some(reason) => format!("{detail}\n{}", sentence(reason)),
        None => detail.to_owned(),
    }
}

/// `text` as a sentence, as Finder and macOS alerts write their messages:
/// a capital first letter and a closing period. The core's reasons are
/// error fragments such as "the end of the ZIP archive is missing".
pub fn sentence(text: &str) -> String {
    let text = text.trim().trim_end_matches([',', ';', ':']).trim_end();
    let mut characters = text.chars();
    let mut sentence: String = characters
        .next()
        .map(|first| first.to_uppercase().chain(characters).collect())
        .unwrap_or_default();
    if !sentence.is_empty() && !sentence.ends_with(['.', '!', '?', '…']) {
        sentence.push('.');
    }
    sentence
}

/// The date styles of the Date Modified column, longest first. Finder's
/// list view steps down through them as the column narrows: "December 8,
/// 2026 at 12:14 PM", "Dec 8, 2026 at 12:14 PM", "12/8/26, 12:14 PM" in US
/// English, and the user's own locale elsewhere.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum DateStyle {
    Long,
    Medium,
    Short,
}

impl DateStyle {
    pub const ALL: [Self; 3] = [Self::Long, Self::Medium, Self::Short];
}

/// The longest style whose widest date fits in `available` points, given
/// the widest date of each style in [`DateStyle::ALL`] order. Below the
/// short style's width the short style stays, and the cell truncates.
pub fn date_style_for_width(available: f64, widest: [f64; 3]) -> DateStyle {
    DateStyle::ALL
        .into_iter()
        .zip(widest)
        .find(|&(_, width)| width <= available)
        .map_or(DateStyle::Short, |(style, _)| style)
}

/// The Size column: a file's original size, or `--` for folders and for
/// sizes the archive does not record.
pub fn size(node: &PreviewNode, formats: &impl Formats) -> String {
    if is_folder(node) {
        return NO_VALUE.to_owned();
    }
    node.record
        .as_ref()
        .and_then(|record| record.original_size)
        .map_or_else(|| NO_VALUE.to_owned(), |bytes| formats.bytes(bytes))
}

/// The Date Modified column. A moment in UTC shows on the user's clock, as
/// in Finder. A ZIP MS-DOS time shows as recorded: it is the clock of
/// whoever made the archive, in a zone the archive does not name. Inferred
/// folders and records without a time show `--`.
pub fn date(node: &PreviewNode, formats: &impl Formats) -> String {
    let Some(record) = &node.record else {
        return NO_VALUE.to_owned();
    };
    let time = record.modified_time;
    time.utc_seconds
        .map(|seconds| formats.local(seconds))
        .or(time.dos_seconds)
        .map_or_else(|| NO_VALUE.to_owned(), |clock| formats.date(clock))
}

/// `seconds` since 1970-01-01 00:00 as `YYYY-MM-DD HH:MM:SS`, for tests.
#[cfg(test)]
pub fn plain_date(seconds: i64) -> String {
    let (days, time) = (seconds.div_euclid(86_400), seconds.rem_euclid(86_400));
    // Howard Hinnant's civil-from-days algorithm.
    let shifted = days + 719_468;
    let (era, day_of_era) = (shifted.div_euclid(146_097), shifted.rem_euclid(146_097));
    let year_of_era =
        (day_of_era - day_of_era / 1460 + day_of_era / 36_524 - day_of_era / 146_096) / 365;
    let day_of_year = day_of_era - (365 * year_of_era + year_of_era / 4 - year_of_era / 100);
    let month_index = (5 * day_of_year + 2) / 153;
    let month = (month_index + 2) % 12 + 1;
    format!(
        "{:04}-{month:02}-{:02} {:02}:{:02}:{:02}",
        year_of_era + era * 400 + i64::from(month <= 2),
        day_of_year - (153 * month_index + 2) / 5 + 1,
        time / 3_600,
        time / 60 % 60,
        time % 60
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_fixture::preview_fixture;

    struct Plain;

    impl Formats for Plain {
        fn count(&self, value: u64) -> String {
            value.to_string()
        }
        fn bytes(&self, value: u64) -> String {
            if value == 0 {
                "Zero B".to_owned()
            } else {
                format!("{value} B")
            }
        }
        fn bytes_in_sentence(&self, value: u64) -> String {
            format!("{value} B")
        }
        fn date(&self, clock: i64) -> String {
            plain_date(clock)
        }
        fn local(&self, utc_seconds: i64) -> i64 {
            utc_seconds + 2 * 3_600
        }
        fn kind(&self, kind: ItemKind<'_>) -> String {
            format!("{kind:?}")
        }
    }

    fn node(model: &ArchivePreviewModel, label: &str) -> PreviewNode {
        model
            .nodes
            .iter()
            .find(|node| node.label == label)
            .unwrap()
            .clone()
    }

    #[test]
    fn summary_counts_visible_items_and_names_hidden_ones() {
        let model = preview_fixture();
        let hidden = VisibleTree::new(&model, false);
        let shown = VisibleTree::new(&model, true);
        assert_eq!(
            summary(&model, &hidden, false, &Plain),
            "7 items, 26 B, 4 hidden"
        );
        assert_eq!(summary(&model, &shown, true, &Plain), "11 items, 43 B");
    }

    #[test]
    fn summary_marks_partial_results_incomplete_and_unknown_sizes_as_bounds() {
        let mut model = preview_fixture();
        model.state = PreviewState::Partial(PreviewFailure::Limit(PreviewLimit::Nodes));
        model.snapshot_records = Some(120_000);
        let tree = VisibleTree::new(&model, true);
        assert_eq!(
            summary(&model, &tree, true, &Plain),
            "11 items, 43 B. Incomplete: 8 of 120000 entries loaded because the preview limit was reached."
        );
        model.state = PreviewState::Partial(PreviewFailure::Cancelled);
        model.snapshot_records = Some(8);
        assert_eq!(
            summary(&model, &tree, true, &Plain),
            "11 items, 43 B. Incomplete because loading was canceled."
        );
        assert_eq!(
            summary(&ArchivePreviewModel::loading(), &tree, true, &Plain),
            ""
        );
    }

    #[test]
    fn the_core_reason_is_added_only_where_it_explains_more() {
        let damaged = PreviewState::Unavailable(PreviewFailure::Corrupt);
        assert_eq!(
            state_detail(
                damaged,
                "Damaged.",
                Some("the central directory ends early")
            ),
            "Damaged.\nThe central directory ends early."
        );
        assert_eq!(state_detail(damaged, "Damaged.", None), "Damaged.");
        let encrypted = PreviewState::Unavailable(PreviewFailure::PasswordRequired);
        assert_eq!(
            state_detail(encrypted, "Encrypted.", Some("the headers are encrypted")),
            "Encrypted."
        );
        let limit = PreviewState::Unavailable(PreviewFailure::Limit(PreviewLimit::Source));
        assert_eq!(
            state_detail(limit, "Too large.", Some("archive limit")),
            "Too large."
        );
        // The core names the missing file, which may sit in another folder;
        // the message says what to do instead.
        let volumes = PreviewState::Unavailable(PreviewFailure::VolumesUnavailable);
        assert_eq!(
            state_detail(volumes, "Open it.", Some("Field.z02 is missing")),
            "Open it."
        );
    }

    #[test]
    fn every_message_and_reason_is_a_full_sentence() {
        let mut states = vec![PreviewState::Empty];
        states.extend(
            [
                PreviewFailure::Unsupported,
                PreviewFailure::PasswordRequired,
                PreviewFailure::Corrupt,
                PreviewFailure::SourceChanged,
                PreviewFailure::Limit(PreviewLimit::Source),
                PreviewFailure::Cancelled,
                PreviewFailure::Unreadable,
                PreviewFailure::VolumesUnavailable,
            ]
            .map(PreviewState::Unavailable),
        );
        let mut details: Vec<&str> = states
            .into_iter()
            .map(|state| state_message(state).expect("a message").detail)
            .collect();
        details.push(ALL_HIDDEN.detail);
        for detail in details {
            assert!(detail.starts_with(char::is_uppercase), "{detail}");
            assert!(detail.ends_with('.'), "{detail}");
        }
        // A core reason the extension passes through becomes one too.
        let corrupt = PreviewState::Unavailable(PreviewFailure::Corrupt);
        assert_eq!(
            state_detail(corrupt, "", Some("the end of the ZIP archive is missing")),
            "The end of the ZIP archive is missing."
        );
        assert_eq!(sentence("  done.  "), "Done.");
        assert_eq!(sentence("stopped at entry 3:"), "Stopped at entry 3.");
        assert_eq!(
            sentence("a long reason that was cut…"),
            "A long reason that was cut…"
        );
        assert_eq!(sentence("Is it there?"), "Is it there?");
        assert_eq!(sentence(" "), "");
    }

    #[test]
    fn the_date_column_steps_down_from_long_to_short_as_it_narrows() {
        // Widest long, medium and short dates, as measured in US English.
        let widest = [204.0, 162.0, 121.0];
        assert_eq!(date_style_for_width(250.0, widest), DateStyle::Long);
        assert_eq!(date_style_for_width(204.0, widest), DateStyle::Long);
        assert_eq!(date_style_for_width(203.5, widest), DateStyle::Medium);
        assert_eq!(date_style_for_width(162.0, widest), DateStyle::Medium);
        assert_eq!(date_style_for_width(161.0, widest), DateStyle::Short);
        assert_eq!(date_style_for_width(121.0, widest), DateStyle::Short);
        // Narrower than any style: the short one, truncated by the cell.
        assert_eq!(date_style_for_width(40.0, widest), DateStyle::Short);
        // A locale whose medium style is as wide as its short one.
        assert_eq!(
            date_style_for_width(120.0, [144.0, 116.0, 116.0]),
            DateStyle::Medium
        );
    }

    /// CRC-32 (IEEE), for the gzip trailer below.
    fn crc32(data: &[u8]) -> u32 {
        let mut crc = !0u32;
        for &byte in data {
            crc ^= u32::from(byte);
            for _ in 0..8 {
                crc = if crc & 1 == 1 {
                    (crc >> 1) ^ 0xEDB8_8320
                } else {
                    crc >> 1
                };
            }
        }
        !crc
    }

    /// A gzip stream of `data` in stored deflate blocks.
    fn gzip_stored(data: &[u8]) -> Vec<u8> {
        let mut out = vec![0x1f, 0x8b, 8, 0, 0, 0, 0, 0, 0, 0xff];
        let chunks: Vec<&[u8]> = data.chunks(0xffff).collect();
        for (index, chunk) in chunks.iter().enumerate() {
            out.push(u8::from(index + 1 == chunks.len()));
            let length = u16::try_from(chunk.len()).unwrap();
            out.extend_from_slice(&length.to_le_bytes());
            out.extend_from_slice(&(!length).to_le_bytes());
            out.extend_from_slice(chunk);
        }
        out.extend_from_slice(&crc32(data).to_le_bytes());
        out.extend_from_slice(&u32::try_from(data.len()).unwrap().to_le_bytes());
        out
    }

    /// A USTAR archive with one file.
    fn tar_with(name: &str, content: &[u8]) -> Vec<u8> {
        let mut header = [0u8; 512];
        let field = |header: &mut [u8; 512], at: usize, text: &str| {
            header[at..at + text.len()].copy_from_slice(text.as_bytes());
        };
        field(&mut header, 0, name);
        field(&mut header, 100, "0000644\0");
        field(&mut header, 108, "0000000\0");
        field(&mut header, 116, "0000000\0");
        field(&mut header, 124, &format!("{:011o}\0", content.len()));
        field(&mut header, 136, "14533463000\0");
        field(&mut header, 148, "        ");
        header[156] = b'0';
        field(&mut header, 257, "ustar\0");
        field(&mut header, 263, "00");
        let sum: u32 = header.iter().map(|&byte| u32::from(byte)).sum();
        field(&mut header, 148, &format!("{sum:06o}\0 "));
        let mut out = header.to_vec();
        out.extend_from_slice(content);
        out.resize(out.len().next_multiple_of(512) + 1024, 0);
        out
    }

    #[test]
    fn a_compressed_tar_records_exact_sizes_without_packed_ones() -> std::io::Result<()> {
        let folder = tempfile::tempdir()?;
        let path = folder.path().join("notes.tar.gz");
        std::fs::write(&path, gzip_stored(&tar_with("notes.txt", b"hello")))?;
        let outcome = crate::load::load(
            path,
            &arcforge_core::archive::PreviewRequests::new().begin(),
        );
        assert_eq!(
            outcome.model.state,
            PreviewState::Complete,
            "{:?}",
            outcome.diagnostic
        );
        let counts = outcome.model.summary(false).visible;
        assert_eq!(
            counts.unknown_packed_sizes, 1,
            "TAR inside gzip has no packed size"
        );
        let tree = VisibleTree::new(&outcome.model, false);
        assert_eq!(summary(&outcome.model, &tree, false, &Plain), "1 item, 5 B");
        Ok(())
    }

    #[test]
    fn an_empty_size_is_a_number_in_the_summary_and_a_word_in_its_column() -> std::io::Result<()> {
        let folder = tempfile::tempdir()?;
        let path = folder.path().join("empty.tar");
        std::fs::write(&path, tar_with("empty.txt", b""))?;
        let outcome = crate::load::load(
            path,
            &arcforge_core::archive::PreviewRequests::new().begin(),
        );
        assert_eq!(
            outcome.model.state,
            PreviewState::Complete,
            "{:?}",
            outcome.diagnostic
        );
        let tree = VisibleTree::new(&outcome.model, false);
        assert_eq!(summary(&outcome.model, &tree, false, &Plain), "1 item, 0 B");
        assert_eq!(size(&node(&outcome.model, "empty.txt"), &Plain), "Zero B");
        Ok(())
    }

    #[test]
    fn a_stream_without_a_recorded_size_says_so() -> std::io::Result<()> {
        use std::io::Write;
        // gzip of "hello\n": the trailer's size is modulo 4 GiB, so the
        // stream provider does not take it as the original size.
        let gzip = [
            0x1f, 0x8b, 0x08, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x03, 0xcb, 0x48, 0xcd, 0xc9,
            0xc9, 0xe7, 0x02, 0x00, 0x20, 0x30, 0x3a, 0x36, 0x06, 0x00, 0x00, 0x00,
        ];
        // A temporary file's own name starts with a dot, which would make
        // the entry named after it hidden.
        let folder = tempfile::tempdir()?;
        let path = folder.path().join("hello.txt.gz");
        std::fs::File::create(&path)?.write_all(&gzip)?;
        let requests = arcforge_core::archive::PreviewRequests::new();
        let preview = |level| crate::load::at_level(path.clone(), &requests.begin(), level, &[]);
        let free = preview(arcforge_core::Level::Free);
        assert_eq!(
            free.model.state,
            PreviewState::Unavailable(PreviewFailure::Unsupported)
        );
        assert!(free.model.nodes.is_empty());
        let outcome = preview(arcforge_core::Level::Pro);
        assert_eq!(outcome.model.state, PreviewState::Complete);
        let tree = VisibleTree::new(&outcome.model, false);
        assert_eq!(
            summary(&outcome.model, &tree, false, &Plain),
            "1 item, size unknown"
        );
        Ok(())
    }

    #[test]
    fn empty_and_unavailable_states_have_truthful_messages() {
        assert!(state_message(PreviewState::Complete).is_none());
        assert!(
            state_message(PreviewState::Partial(PreviewFailure::Cancelled)).is_none(),
            "a partial list is shown and marked incomplete in the summary"
        );
        assert!(state_message(PreviewState::Loading).unwrap().busy);
        assert_eq!(
            state_message(PreviewState::Empty).unwrap().title,
            "Empty Archive"
        );
        let cases = [
            (PreviewFailure::Unsupported, "Can’t Preview This Archive"),
            (PreviewFailure::PasswordRequired, "Encrypted Archive"),
            (PreviewFailure::Corrupt, "Damaged Archive"),
            (PreviewFailure::SourceChanged, "Archive Changed"),
            (
                PreviewFailure::Limit(PreviewLimit::Records),
                "Archive Too Large to Preview",
            ),
            (PreviewFailure::Cancelled, "Preview Canceled"),
            (PreviewFailure::Unreadable, "Can’t Read Archive"),
            (PreviewFailure::VolumesUnavailable, "Other Volumes Needed"),
        ];
        for (reason, title) in cases {
            let message = state_message(PreviewState::Unavailable(reason)).unwrap();
            assert_eq!(message.title, title);
            assert!(!message.busy);
            assert!(!message.detail.is_empty());
            // Open in ArcForge is offered where the application can go on.
            let offered = matches!(
                reason,
                PreviewFailure::PasswordRequired
                    | PreviewFailure::Limit(_)
                    | PreviewFailure::VolumesUnavailable
            );
            assert_eq!(message.open, offered, "{reason:?}");
            if offered {
                assert!(message.detail.contains("in ArcForge"), "{reason:?}");
            }
        }
    }

    #[test]
    fn columns_show_file_sizes_and_recorded_times_and_dashes_for_folders() {
        let model = preview_fixture();
        let cafe = node(&model, "café.txt");
        assert_eq!(size(&cafe, &Plain), "6 B");
        assert_eq!(date(&cafe, &Plain), "2024-01-02 03:04:06");
        let beach = node(&model, "Beach");
        assert_eq!(size(&beach, &Plain), NO_VALUE);
        assert_eq!(
            date(&beach, &Plain),
            NO_VALUE,
            "inferred folders have no time"
        );
        let trip = node(&model, "Trip Photos");
        assert_eq!(size(&trip, &Plain), NO_VALUE);
        assert_eq!(date(&trip, &Plain), "2024-01-02 03:04:06");
        let mut odd = cafe.clone();
        let record = odd.record.as_mut().unwrap();
        // A recorded moment goes to the user's clock, two hours ahead here.
        record.modified_time.utc_seconds = Some(1_704_164_646);
        record.original_size = None;
        assert_eq!(date(&odd, &Plain), "2024-01-02 05:04:06");
        assert_eq!(size(&odd, &Plain), NO_VALUE);
        odd.record.as_mut().unwrap().modified_time = Default::default();
        assert_eq!(date(&odd, &Plain), NO_VALUE);
    }

    #[test]
    fn counts_are_singular_for_one_item() {
        let mut model = ArchivePreviewModel::loading();
        model.state = PreviewState::Empty;
        let tree = VisibleTree::new(&model, false);
        assert_eq!(summary(&model, &tree, false, &Plain), "0 items");
        assert_eq!(plural(1, "item", "items"), "item");
    }
}
