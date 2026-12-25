//! The words and numbers the preview shows: cell text, the summary line
//! and the message for each state. Numbers, sizes, dates, name order and
//! type names come from [`Formats`], which the Windows view implements with
//! the user's locale and the Shell, so the rules here are tested on every
//! platform.

use arcforge_core::archive::support::{PACKAGES, format_record};
use arcforge_core::archive::{
    ArchivePreviewModel, EntryKind, ModifiedTime, PreviewFailure, PreviewLimit, PreviewNode,
    PreviewState,
};

use crate::columns::{Column, DateForm};

/// Locale and Shell services the text needs.
pub trait Formats {
    /// A count with the locale's digit grouping: "1,234".
    fn count(&self, value: u64) -> String;
    /// A size as the status bar shows it: "43 bytes", "1.21 MB".
    fn size(&self, bytes: u64) -> String;
    /// A size as Explorer's Size column shows it: "1 KB".
    fn size_column(&self, bytes: u64) -> String;
    /// The short date and time, or None when the time cannot be shown.
    fn date(&self, time: ModifiedTime) -> Option<String>;
    /// The time `date` shows, as seconds since 1970-01-01 00:00 on the
    /// user's clock, so that the column sorts as it reads.
    fn clock_seconds(&self, time: ModifiedTime) -> Option<i64>;
    /// The short date alone, for a Date modified column too narrow for
    /// the time, or None when the date cannot be shown.
    fn short_date(&self, time: ModifiedTime) -> Option<String>;
    /// A key whose byte order is the order Explorer sorts names in. Keys
    /// compared as bytes are a total order, which sorting requires; an
    /// arbitrary name comparison need not be one.
    fn name_key(&self, name: &str) -> Vec<u8>;
    /// The Shell's type name for the node: "Text Document", "File folder".
    fn type_name(&self, node: &PreviewNode) -> String;
}

/// The packed size as a percentage of the original, truncated, as the
/// desktop's Ratio column shows it. None for an empty or unknown size.
pub fn ratio(original: u64, packed: u64) -> Option<u128> {
    (u128::from(packed) * 100).checked_div(u128::from(original))
}

/// The calendar date and time of `seconds` since 1970-01-01 00:00, read
/// without a time zone: year, month, day, hour, minute, second, for years 1
/// to 9999. An MS-DOS time is stored this way, local to whoever wrote the
/// archive.
pub fn civil(seconds: i64) -> Option<(i64, u32, u32, u32, u32, u32)> {
    let days = seconds.div_euclid(86_400);
    let rest = seconds.rem_euclid(86_400);
    // Howard Hinnant's days_from_civil inverse, for the proleptic
    // Gregorian calendar.
    let shifted = days.checked_add(719_468)?;
    let era = shifted.div_euclid(146_097);
    let day_of_era = shifted.rem_euclid(146_097);
    let year_of_era =
        (day_of_era - day_of_era / 1460 + day_of_era / 36_524 - day_of_era / 146_096) / 365;
    let day_of_year = day_of_era - (365 * year_of_era + year_of_era / 4 - year_of_era / 100);
    let month_index = (5 * day_of_year + 2) / 153;
    let day = day_of_year - (153 * month_index + 2) / 5 + 1;
    let month = if month_index < 10 {
        month_index + 3
    } else {
        month_index - 9
    };
    let year = year_of_era + era * 400 + i64::from(month <= 2);
    if !(1..=9999).contains(&year) {
        return None;
    }
    Some((
        year,
        month as u32,
        day as u32,
        (rest / 3600) as u32,
        (rest % 3600 / 60) as u32,
        (rest % 60) as u32,
    ))
}

/// The text of `column` for `node`. Folders have no size of their own, as
/// in Explorer; an inferred folder has no date because the archive records
/// none.
pub fn cell(node: &PreviewNode, column: Column, formats: &dyn Formats) -> String {
    let file = node
        .record
        .as_ref()
        .filter(|record| record.kind != EntryKind::Directory);
    match column {
        Column::Name => node.label.clone(),
        Column::Modified => modified(node, DateForm::DateAndTime, formats),
        Column::Type => formats.type_name(node),
        Column::Size => file
            .and_then(|record| record.original_size)
            .map(|size| formats.size_column(size))
            .unwrap_or_default(),
        Column::Packed => file
            .and_then(|record| record.compressed_size)
            .map(|size| formats.size_column(size))
            .unwrap_or_default(),
        Column::Ratio => file
            .and_then(|record| ratio(record.original_size?, record.compressed_size?))
            .map(|percent| format!("{percent}%"))
            .unwrap_or_default(),
    }
}

/// Date modified for `node` in `form`. A time the locale cannot show keeps
/// the archive's own text in either form; an inferred folder has none.
pub fn modified(node: &PreviewNode, form: DateForm, formats: &dyn Formats) -> String {
    node.record
        .as_ref()
        .and_then(|record| {
            match form {
                DateForm::DateAndTime => formats.date(record.modified_time),
                DateForm::Date => formats.short_date(record.modified_time),
            }
            .or_else(|| record.modified.clone())
        })
        .unwrap_or_default()
}

fn items(count: u64, formats: &dyn Formats) -> String {
    if count == 1 {
        "1 item".to_owned()
    } else {
        format!("{} items", formats.count(count))
    }
}

/// How many records of `model` are encrypted, all and visible ones.
pub fn encrypted(model: &ArchivePreviewModel) -> (u64, u64) {
    let mut all = 0;
    let mut visible = 0;
    for node in &model.nodes {
        if node.record.as_ref().is_some_and(|record| record.encrypted) {
            all += 1;
            if !node.hidden {
                visible += 1;
            }
        }
    }
    (all, visible)
}

/// The line under the outline: the items that show and their original
/// size, how many are hidden, and whether the listing is incomplete.
pub fn summary(model: &ArchivePreviewModel, show_hidden: bool, formats: &dyn Formats) -> String {
    let summary = model.summary(show_hidden);
    match model.state {
        PreviewState::Complete | PreviewState::Empty => {
            let visible = summary.visible;
            let mut text = items(visible.items, formats);
            // A gzip or Brotli stream records no size.
            text.push_str(
                &match (visible.unknown_original_sizes, visible.original_bytes) {
                    (0, bytes) => format!(", {}", formats.size(bytes)),
                    (_, 0) => ", size unknown".to_owned(),
                    (_, bytes) => format!(", at least {}", formats.size(bytes)),
                },
            );
            let hidden = summary.loaded.items.saturating_sub(visible.items);
            if !show_hidden && hidden > 0 {
                text.push_str(&format!(", {} hidden", formats.count(hidden)));
            }
            let (all, visible_encrypted) = encrypted(model);
            let encrypted = if show_hidden { all } else { visible_encrypted };
            if encrypted > 0 {
                text.push_str(&format!(", {} encrypted", formats.count(encrypted)));
            }
            text
        }
        PreviewState::Partial(reason) => {
            let listed = summary.loaded.records;
            let scope = match model.snapshot_records {
                Some(total) => format!(
                    "{} of {} entries listed",
                    formats.count(listed),
                    formats.count(total)
                ),
                None => format!("{} listed", items(summary.loaded.items, formats)),
            };
            format!("Incomplete: {scope}, {}", partial_reason(reason))
        }
        PreviewState::Loading | PreviewState::Unavailable(_) => String::new(),
    }
}

fn partial_reason(reason: PreviewFailure) -> &'static str {
    failure_text(reason).partial
}

/// What one failure says: the title when nothing can be listed, the clause
/// after "Incomplete:" when only part of the archive was listed, and the
/// detail under the title. Each failure is one arm here, so a new core
/// failure needs one arm and nothing else.
struct FailureText {
    title: &'static str,
    partial: &'static str,
    detail: Detail,
}

/// The body under a failure's title. Only a failure the title does not
/// explain shows the core's diagnostic: a damaged, unsupported or
/// unreadable file. A password, a limit or a file that changed is
/// explained in plain words instead.
enum Detail {
    /// Nothing.
    Nothing,
    /// The core's bounded diagnostic as a sentence, if it gave one.
    Diagnostic,
    /// Fixed advice.
    Advice(&'static str),
    /// The archive's size against the copy limit when that limit is what
    /// stopped it, otherwise the advice.
    Size(&'static str),
}

/// What the preview knows about the file besides the model.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct Source {
    /// The length the host's stream reported, if it reported one.
    pub length: Option<u64>,
    /// The most a preview copies of an archive it cannot read in place.
    pub copy_limit: u64,
    /// The copy limit does not apply to a format that is read in place.
    pub in_place: bool,
}

impl Source {
    /// Whether the core reads a file of this name where it is: ZIP, also in a
    /// package such as an APK, and LHA. It copies RAR, 7z, TAR and compressed
    /// streams first, and the text for a file that is too large says so.
    pub fn read_in_place(name: &str) -> bool {
        let Some((_, extension)) = name.rsplit_once('.') else {
            return false;
        };
        let packages = PACKAGES
            .iter()
            .filter(|package| package.format == "zip")
            .flat_map(|package| package.extensions);
        ["zip", "lha"]
            .into_iter()
            .filter_map(format_record)
            .flat_map(|record| record.extensions)
            .chain(packages)
            .any(|known| known.eq_ignore_ascii_case(extension))
    }

    /// The stream's length when it is over the copy limit and the archive
    /// had to be copied.
    fn over_copy_limit(&self) -> Option<u64> {
        self.length
            .filter(|&length| !self.in_place && length > self.copy_limit)
    }
}

/// How to browse an archive the preview cannot show in full.
const OPEN_IT: &str = "Open it in ArcForge to browse it.";

fn failure_text(failure: PreviewFailure) -> FailureText {
    let text = |title, partial, detail| FailureText {
        title,
        partial,
        detail,
    };
    match failure {
        PreviewFailure::ExcludedBySettings => text(
            "Archive preview is off for this file type",
            "this file type is excluded in Settings",
            Detail::Advice("This file type is listed under Not Archives in ArcForge Settings."),
        ),
        PreviewFailure::Unsupported => text(
            "ArcForge can't preview this file",
            "the rest is not supported",
            Detail::Diagnostic,
        ),
        PreviewFailure::PasswordRequired => text(
            "This archive is protected by a password",
            "the rest needs a password",
            Detail::Advice(
                "The preview doesn't ask for passwords. Open the file in ArcForge to enter one.",
            ),
        ),
        PreviewFailure::Corrupt => text(
            "This archive is damaged and can't be read",
            "the rest is damaged",
            Detail::Diagnostic,
        ),
        PreviewFailure::SourceChanged => text(
            "The file changed while it was being read",
            "the file changed while it was read",
            // The core's words for it, "reopen it before continuing",
            // would only repeat the title in a CLI's terms.
            Detail::Advice("Select it again to see its current contents."),
        ),
        PreviewFailure::Limit(limit) => text(
            "This archive is too large to preview",
            match limit {
                PreviewLimit::Time => "reading took longer than a preview allows",
                _ => "the preview's limit was reached",
            },
            match limit {
                PreviewLimit::Source => Detail::Size(
                    "It has more entries or data than a preview reads. \
                     Open it in ArcForge to browse it.",
                ),
                PreviewLimit::Records | PreviewLimit::Nodes => Detail::Advice(
                    "It has more entries than a preview lists. Open it in ArcForge to browse it.",
                ),
                PreviewLimit::Depth => Detail::Advice(
                    "Its folders are nested deeper than a preview shows. \
                     Open it in ArcForge to browse it.",
                ),
                PreviewLimit::Text => Detail::Advice(
                    "Its names are longer than a preview holds. Open it in ArcForge to browse it.",
                ),
                PreviewLimit::Work => Detail::Advice(
                    "Listing it needs more work than a preview does. \
                     Open it in ArcForge to browse it.",
                ),
                PreviewLimit::Time => Detail::Advice(
                    "Reading it took longer than a preview allows. \
                     Open it in ArcForge to browse it.",
                ),
                PreviewLimit::Totals => Detail::Advice(
                    "Its sizes are too large to add up. Open it in ArcForge to browse it.",
                ),
            },
        ),
        PreviewFailure::Cancelled => text(
            "The preview was canceled",
            "reading was canceled",
            Detail::Nothing,
        ),
        PreviewFailure::Unreadable => text(
            "The archive could not be read",
            "the rest could not be read",
            Detail::Diagnostic,
        ),
        // Explorer lends the handler the selected file only, so the other
        // volumes of a set, or a file it needs beside it, are out of reach.
        PreviewFailure::VolumesUnavailable => text(
            "This archive continues in other volumes",
            "the other volumes could not be read",
            Detail::Advice(
                "The preview reads only the selected file. \
                 Open it in ArcForge to read all of its volumes.",
            ),
        ),
    }
}

/// What the preview says instead of an outline: a title in the
/// semibold face, as Explorer's own empty states, and a plain body.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Message {
    pub title: &'static str,
    pub detail: Option<String>,
}

impl Message {
    /// The title, then the detail after a blank line.
    pub fn text(&self) -> String {
        match &self.detail {
            Some(detail) => format!("{}\n\n{detail}", self.title),
            None => self.title.to_owned(),
        }
    }
}

/// The message when the preview itself failed: a panic in the handler,
/// caught before it reached the host. `detail` is where and why, bounded.
pub fn internal_error(detail: &str) -> Message {
    const MAX: usize = 600;
    let detail = detail.trim();
    let detail = match detail.char_indices().nth(MAX) {
        Some((end, _)) => format!("{}\u{2026}", &detail[..end]),
        None => detail.to_owned(),
    };
    Message {
        title: "The preview stopped on an internal error",
        detail: (!detail.is_empty()).then_some(detail),
    }
}

/// The message when every item of a loaded archive is hidden.
pub fn all_hidden() -> Message {
    Message {
        title: "Every item in this archive is hidden",
        detail: Some("Select Show hidden items to see them.".to_owned()),
    }
}

/// The message for `state`, or None when the outline shows. `diagnostic`
/// is the bounded reason the archive did not open, `source` what is known
/// about the file.
pub fn message(
    state: PreviewState,
    diagnostic: Option<&str>,
    source: &Source,
    formats: &dyn Formats,
) -> Option<Message> {
    let with = |title, detail: Option<String>| {
        Some(Message {
            title,
            detail: detail.filter(|detail| !detail.is_empty()),
        })
    };
    let diagnostic = diagnostic.map(str::to_owned);
    let failure = match state {
        PreviewState::Loading => return with("Reading the archive\u{2026}", None),
        PreviewState::Empty => return with("This archive is empty", None),
        PreviewState::Complete | PreviewState::Partial(_) => return None,
        PreviewState::Unavailable(failure) => failure,
    };
    let text = failure_text(failure);
    let detail = match text.detail {
        Detail::Nothing => None,
        Detail::Diagnostic => Some(join(diagnostic, "")),
        Detail::Advice(advice) => Some(advice.to_owned()),
        Detail::Size(advice) => Some(match source.over_copy_limit() {
            Some(length) => format!(
                "Explorer previews RAR, 7z and TAR archives up to {}. \
                 This one is {} ({} bytes). {OPEN_IT}",
                formats.size(source.copy_limit),
                formats.size(length),
                formats.count(length),
            ),
            None => advice.to_owned(),
        }),
    };
    with(text.title, detail)
}

/// The diagnostic as a sentence, with a capital and an end, then `advice`.
fn join(diagnostic: Option<String>, advice: &str) -> String {
    let diagnostic = diagnostic.unwrap_or_default();
    let diagnostic = diagnostic.trim();
    let mut characters = diagnostic.chars();
    let mut text: String = characters
        .next()
        .map(|first| first.to_uppercase().chain(characters).collect())
        .unwrap_or_default();
    if !text.is_empty() && !text.ends_with(['.', '!', '?', '\u{2026}']) {
        text.push('.');
    }
    if !text.is_empty() && !advice.is_empty() {
        text.push(' ');
    }
    text.push_str(advice);
    text
}

#[cfg(test)]
pub(crate) mod tests;
