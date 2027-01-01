//! Archive table columns. Display cells and worker sorting read the same values.

use std::{
    borrow::Cow,
    cmp::Ordering,
    collections::{BTreeMap, BTreeSet},
};

use arcforge_core::archive::{
    ArchiveEntry, ArchiveError, CancellationToken, ModifiedTime, NameProvenance, NameState,
    entry_properties, local_zone,
};
use arcforge_core::settings::{MAX_ARCHIVE_COLUMN_WIDTH, MIN_ARCHIVE_COLUMN_WIDTH};
use jiff::tz::TimeZone;

use super::jobs::{PreparedDocument, ViewRow, check_cancel};
use super::row_menu::{MenuCommand, MenuEntry};

pub(super) const AUTO_SIZE_SAMPLE_ROWS: usize = 64;
const VARIABLE_METADATA: [Column; 3] = [Column::Size, Column::Kind, Column::Ratio];

/// Cache distinct display values for the default columns that lack a fixed
/// width template. An exhausted budget leaves that column at its normal width.
#[derive(Default)]
pub(super) struct MetadataSamples([Option<BTreeSet<String>>; VARIABLE_METADATA.len()]);

impl MetadataSamples {
    pub(super) fn for_rows(
        document: &PreparedDocument,
        rows: &[ViewRow],
        cancel: &CancellationToken,
    ) -> Result<Self, ArchiveError> {
        let mut values = VARIABLE_METADATA.map(|_| Some(BTreeSet::new()));
        for &row in rows {
            check_cancel(cancel)?;
            for (column, slot) in VARIABLE_METADATA.into_iter().zip(&mut values) {
                if let Some(samples) = slot {
                    samples.insert(cell(document, row, column));
                    if samples.len() > AUTO_SIZE_SAMPLE_ROWS {
                        *slot = None;
                    }
                }
            }
            if values.iter().all(Option::is_none) {
                break;
            }
        }
        Ok(Self(values))
    }

    pub(super) fn values(&self, column: Column) -> Option<&BTreeSet<String>> {
        let index = VARIABLE_METADATA.iter().position(|&item| item == column)?;
        self.0[index].as_ref()
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Column {
    Name,
    Modified,
    Size,
    Kind,
    Packed,
    Ratio,
    Attributes,
    Path,
    Crc32,
    Comment,
    Index,
    Status,
    TotalSize,
    Method,
}

impl Column {
    /// Every column in its default order. The macOS shell lists their
    /// titles in View > Sort By and View > Columns in this order.
    pub const ALL: [Self; 14] = [
        Self::Name,
        Self::Modified,
        Self::Size,
        Self::Kind,
        Self::Packed,
        Self::Ratio,
        Self::Attributes,
        Self::Path,
        Self::Crc32,
        Self::Comment,
        Self::Index,
        Self::Status,
        Self::TotalSize,
        Self::Method,
    ];
    pub(super) const DEFAULT_MASK: u16 = Self::Name.bit()
        | Self::Modified.bit()
        | Self::Size.bit()
        | Self::Kind.bit()
        | Self::Ratio.bit();

    pub(super) const WINDOWS_MASK: u16 =
        Self::Name.bit() | Self::Size.bit() | Self::Packed.bit() | Self::Modified.bit();
    pub(super) const fn initial_mask() -> u16 {
        if cfg!(windows) {
            Self::WINDOWS_MASK
        } else {
            Self::DEFAULT_MASK
        }
    }

    pub(super) const fn bit(self) -> u16 {
        1 << (self as u16)
    }

    pub fn title(self) -> &'static str {
        match self {
            Self::Name => "Name",
            Self::Modified => "Modified",
            Self::Size => "Size",
            Self::Kind => "Kind",
            Self::Packed => "Packed",
            Self::Ratio => "Ratio",
            Self::Attributes => "Attributes",
            Self::Path => "Path",
            Self::Crc32 => "CRC-32",
            Self::Comment => "Comment",
            Self::Index => "Index",
            Self::Status => "Status",
            Self::TotalSize => "Total Size",
            Self::Method => "Method",
        }
    }

    pub(super) fn right_aligned(self) -> bool {
        matches!(
            self,
            Self::Size | Self::Packed | Self::Ratio | Self::Index | Self::TotalSize
        )
    }

    pub(super) fn width(self) -> f32 {
        match self {
            Self::Name => 160.0,
            Self::Modified => 178.0,
            Self::Size | Self::Packed => 74.0,
            Self::Kind | Self::Attributes | Self::Status => 100.0,
            Self::Ratio | Self::Index => 56.0,
            Self::Crc32 | Self::TotalSize | Self::Method => 82.0,
            Self::Path | Self::Comment => 220.0,
        }
    }
}

/// The columns from left to right, hidden ones included. Name is always the
/// first, because the outline hangs on it.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) struct ColumnOrder([Column; Column::ALL.len()]);

impl Default for ColumnOrder {
    fn default() -> Self {
        if cfg!(windows) {
            Self::windows()
        } else {
            Self(Column::ALL)
        }
    }
}

impl ColumnOrder {
    pub(super) fn windows() -> Self {
        Self::from_saved(&[
            Column::Size as u8,
            Column::Packed as u8,
            Column::Modified as u8,
        ])
    }

    /// A column the settings do not name, such as one of a newer version's
    /// default order, follows those they do.
    pub fn from_saved(saved: &[u8]) -> Self {
        if saved.is_empty() {
            return Self::default();
        }
        let mut order = vec![Column::Name];
        let saved = saved
            .iter()
            .filter_map(|index| Column::ALL.get(usize::from(*index)).copied());
        for column in saved.chain(Column::ALL) {
            if !order.contains(&column) {
                order.push(column);
            }
        }
        Self(order.try_into().unwrap_or(Column::ALL))
    }

    /// Empty for the default order, so that it can change in a new version.
    pub fn saved(self) -> Vec<u8> {
        if self == Self::default() {
            return Vec::new();
        }
        self.0.iter().map(|column| *column as u8).collect()
    }

    pub fn all(self) -> [Column; Column::ALL.len()] {
        self.0
    }

    pub fn shown(self, mask: u16) -> impl Iterator<Item = Column> {
        self.0
            .into_iter()
            .filter(move |column| mask & column.bit() != 0)
    }

    /// Put `column` in front of `before`, or after every column. Returns
    /// whether the order changed.
    pub fn move_before(&mut self, column: Column, before: Option<Column>) -> bool {
        if column == Column::Name || before == Some(Column::Name) || before == Some(column) {
            return false;
        }
        let mut order: Vec<_> = self.0.into_iter().filter(|item| *item != column).collect();
        let index = before
            .and_then(|before| order.iter().position(|item| *item == before))
            .unwrap_or(order.len());
        order.insert(index, column);
        let moved = Self(order.try_into().unwrap_or(self.0));
        let changed = moved != *self;
        *self = moved;
        changed
    }

    /// The shown column that `column` would stand before after one step, or
    /// None when there is no step in that direction.
    pub fn step(self, column: Column, left: bool, mask: u16) -> Option<Option<Column>> {
        let shown: Vec<_> = self.shown(mask).collect();
        let index = shown.iter().position(|item| *item == column)?;
        if column == Column::Name {
            None
        } else if left {
            (index > 1).then(|| Some(shown[index - 1]))
        } else {
            (index + 1 < shown.len()).then(|| shown.get(index + 2).copied())
        }
    }
}

pub(super) fn manual_width(column: Column, width: f32) -> u16 {
    let minimum = if column == Column::Name {
        84
    } else {
        MIN_ARCHIVE_COLUMN_WIDTH
    };
    width
        .round()
        .clamp(f32::from(minimum), f32::from(MAX_ARCHIVE_COLUMN_WIDTH)) as u16
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) struct Sort {
    pub column: Column,
    pub descending: bool,
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub(super) struct Order {
    pub sort: Option<Sort>,
    pub folders_first: bool,
    #[cfg(target_os = "macos")]
    pub show_hidden: bool,
}

impl Order {
    pub fn active(self) -> bool {
        self.sort.is_some() || self.folders_first
    }

    pub fn filter(self, changed_only: bool) -> RowFilter {
        RowFilter {
            changed_only,
            #[cfg(target_os = "macos")]
            show_hidden: self.show_hidden,
        }
    }
}

/// Scope for building a view, separate from the archive and its totals.
#[derive(Clone, Copy)]
pub(super) struct RowFilter {
    pub changed_only: bool,
    #[cfg(target_os = "macos")]
    show_hidden: bool,
}

impl RowFilter {
    /// Opening a standalone AppleDouble file explicitly requests its
    /// only record. The provider synthesizes the ._ name for extraction.
    #[cfg(target_os = "macos")]
    pub fn for_document(mut self, document: &PreparedDocument) -> Self {
        if !self.show_hidden && document.snapshot.capabilities().format.id == "appledouble" {
            self.show_hidden = true;
        }
        self
    }

    #[cfg(target_os = "macos")]
    pub fn includes(self, path: &str) -> bool {
        self.show_hidden || !arcforge_core::archive::is_hidden_archive_path(path)
    }

    #[cfg(not(target_os = "macos"))]
    pub fn includes(self, _path: &str) -> bool {
        true
    }
}

#[derive(Clone, Debug, Eq, Ord, PartialEq, PartialOrd)]
enum Value<'a> {
    /// The time that sorts, and whether it is a moment in UTC. An MS-DOS
    /// time has only the text the archive's creator wrote.
    Date(i64, bool, Option<&'a str>),
    Bytes(u64),
    Number(u64),
    Hex(u32),
    Ratio(u128),
    Mode(u32, String),
    /// The ZIP method number sorts; the codec name shows.
    Method(u16, Cow<'a, str>),
    Text(Cow<'a, str>),
}

impl Value<'_> {
    fn display(self) -> String {
        match self {
            Self::Date(seconds, utc, recorded) => {
                let time = ModifiedTime {
                    utc_seconds: utc.then_some(seconds),
                    dos_seconds: None,
                };
                let zone = local_zone();
                // An MS-DOS time is of an unknown zone, so it has no day
                // that could be called today. The Inspector always shows
                // the exact time.
                utc.then(|| super::display::relative_time(seconds, &zone))
                    .flatten()
                    .unwrap_or_else(|| shown_time(time, recorded, &zone))
            }
            Self::Bytes(value) => super::format_bytes(value),
            Self::Number(value) => value.to_string(),
            Self::Hex(value) => format!("{value:08X}"),
            Self::Ratio(value) => format!("{value}%"),
            Self::Mode(_, label) => label,
            Self::Method(_, label) => label.into_owned(),
            Self::Text(value) => super::bounded_display(&value),
        }
    }
}

/// A modification time as the window shows it. A recorded moment shows on the
/// clock of `zone`, as the system's file manager shows a file's. An MS-DOS
/// time shows as `recorded`: the archive does not say in which zone it is.
fn shown_time(time: ModifiedTime, recorded: Option<&str>, zone: &TimeZone) -> String {
    time.in_zone(zone)
        .unwrap_or_else(|| recorded.unwrap_or("Unknown").to_owned())
}

/// Seconds since 1970-01-01 00:00 on the clock of `zone`, as an MS-DOS time
/// is stored: the column sorts as it reads.
fn clock_seconds(utc_seconds: i64, zone: &TimeZone) -> i64 {
    jiff::Timestamp::from_second(utc_seconds).map_or(utc_seconds, |moment| {
        utc_seconds + i64::from(zone.to_offset(moment).seconds())
    })
}

/// The Inspector's Modified value.
pub(super) fn modified(entry: &ArchiveEntry) -> String {
    shown_time(
        entry.modified_time,
        entry.modified.as_deref(),
        &local_zone(),
    )
}

pub(super) fn path(document: &PreparedDocument, row: ViewRow) -> &str {
    row.folder.map_or_else(
        || {
            row.entry
                .map_or("", |index| &document.row_entry(index).name.display)
        },
        |folder| &document.folders[folder],
    )
}

fn value(document: &PreparedDocument, row: ViewRow, column: Column) -> Option<Value<'_>> {
    let entry = row.entry.map(|index| document.row_entry(index));
    let folder = row.folder.map(|index| document.folder_totals[index]);
    let replacement = entry.and_then(|entry| document.edits.files().replaced.get(&entry.id));
    let staged_file = row
        .entry
        .and_then(|index| document.staged_path(index))
        .is_some_and(|path| document.edits.files().added.contains_key(path));
    // Unknown values stay empty; they are never shown as zero.
    let packed = match folder {
        Some(totals) => totals.known_packed(),
        None => entry.and_then(ArchiveEntry::recorded_packed_size),
    };
    let size = match folder {
        Some(totals) => totals.known_size(),
        None => replacement
            .map(|input| input.size)
            .or_else(|| entry.and_then(ArchiveEntry::recorded_size)),
    };
    let pending = replacement.is_some()
        || staged_file
        || folder.is_some_and(|totals| totals.pending_compression);
    let text = |text| Some(Value::Text(Cow::Borrowed(text)));
    match column {
        Column::Name => text(
            path(document, row)
                .trim_end_matches('/')
                .rsplit('/')
                .next()?,
        ),
        Column::Modified => {
            let entry = entry?;
            let time = entry.modified_time;
            Some(Value::Date(
                time.utc_seconds.or(time.dos_seconds)?,
                time.utc_seconds.is_some(),
                entry.modified.as_deref(),
            ))
        }
        Column::Size => size.map(Value::Bytes),
        Column::TotalSize => {
            let path = path(document, row);
            let companion = if row.folder.is_some() && !path.starts_with("__MACOSX/") {
                let mirror = format!("__MACOSX/{path}");
                document
                    .folders
                    .binary_search(&mirror)
                    .ok()
                    .map_or(0, |index| document.folder_totals[index].size)
            } else {
                document.apple_double_size(path)
            };
            Some(Value::Bytes(size?.checked_add(companion)?))
        }
        Column::Kind if row.folder.is_some() => text("Folder"),
        Column::Kind => {
            let entry = entry?;
            // A staged copy is not in the archive yet; an AppleDouble file
            // in it is named by what its bytes hold (#554).
            let stored = row
                .entry
                .is_some_and(|index| document.staged_path(index).is_none());
            Some(Value::Text(
                match stored
                    .then(|| super::apple_double_view::kind(document, entry))
                    .flatten()
                {
                    Some(kind) => Cow::Borrowed(kind),
                    None => Cow::Owned(super::entry_kind(entry)),
                },
            ))
        }
        Column::Packed => (!pending).then_some(Value::Bytes(packed?)),
        Column::Ratio
            if !pending
                && size? != 0
                && !entry.is_some_and(|entry| entry.is_directory && folder.is_none()) =>
        {
            super::packed_percentage(size?, packed?).map(Value::Ratio)
        }
        Column::Ratio => None,
        Column::Attributes => Some(Value::Mode(
            entry?.unix_mode?,
            super::unix_permissions(entry?),
        )),
        Column::Path => text(path(document, row)),
        Column::Crc32
            if !pending
                && row
                    .entry
                    .is_some_and(|index| document.staged_path(index).is_none()) =>
        {
            Some(Value::Hex(entry?.recorded_crc32()?))
        }
        Column::Comment
            if row
                .entry
                .is_some_and(|index| document.staged_path(index).is_none())
                && !entry?.raw_comment_hex.is_empty() =>
        {
            let properties = entry_properties(&document.snapshot, entry?);
            properties
                .comment
                .text
                .map(|text| Value::Text(Cow::Owned(super::bounded_display(&text))))
        }
        Column::Index
            if row
                .entry
                .is_some_and(|index| document.staged_path(index).is_none()) =>
        {
            Some(Value::Number(entry?.id))
        }
        Column::Status => {
            if row.folder.is_some_and(|index| {
                let path = &document.folders[index];
                document.changes.folders.contains_key(path)
                    || document.edits.new_folders().contains(path)
            }) || row.entry.is_some_and(|index| document.row_changed(index))
            {
                return text("Staged");
            }
            let entry = entry?;
            if entry.encrypted {
                return text("Encrypted");
            }
            match entry.name.state {
                NameState::Invalid => text("Invalid name"),
                NameState::Conflict => text("Name conflict"),
                NameState::Provisional => text("Provisional name"),
                NameState::Resolved if !entry.warnings.is_empty() => text("Warning"),
                NameState::Resolved => None,
            }
        }
        Column::Method
            if !pending
                && row.entry.is_some_and(|index| {
                    document.row_entry(index).name.provenance != NameProvenance::StagedDiskInput
                }) =>
        {
            let entry = entry?;
            Some(Value::Method(
                entry.compression_method,
                super::method_label(entry),
            ))
        }
        _ => None,
    }
}

pub(super) fn has_modified_time(document: &PreparedDocument, row: ViewRow) -> bool {
    value(document, row, Column::Modified).is_some()
}

pub(super) fn cell(document: &PreparedDocument, row: ViewRow, column: Column) -> String {
    value(document, row, column).map_or_else(|| "—".into(), Value::display)
}

/// A menu item with a check mark, or a radio mark when `radio`. Windows
/// writes the menu in sentence case (#502).
fn marked(
    title: &str,
    enabled: bool,
    checked: bool,
    radio: bool,
    command: super::WorkspaceCommand,
) -> MenuEntry {
    MenuEntry::Item {
        title: super::new_archive::platform_case(title),
        enabled,
        checked: Some(checked),
        radio,
        shortcut: None,
        command: MenuCommand::Workspace(command),
    }
}

/// The menu of a column's heading, or of the space beside the headings.
/// Moving a column by a step is there for those who cannot drag a heading.
pub(super) fn menu(
    heading: Option<Column>,
    order: ColumnOrder,
    mask: u16,
    auto_size: bool,
    folders_first: bool,
    can_sort: bool,
) -> Vec<MenuEntry> {
    let mut entries = vec![
        marked(
            "Folders First",
            can_sort,
            folders_first,
            false,
            super::WorkspaceCommand::ToggleFoldersFirst,
        ),
        MenuEntry::Separator,
    ];
    if let Some(column) = heading.filter(|column| *column != Column::Name) {
        for (title, left) in [("Move Left", true), ("Move Right", false)] {
            entries.push(MenuEntry::Item {
                title: super::new_archive::platform_case(title),
                enabled: order.step(column, left, mask).is_some(),
                checked: None,
                radio: false,
                shortcut: None,
                command: MenuCommand::Workspace(super::WorkspaceCommand::MoveColumn {
                    column,
                    left,
                }),
            });
        }
        entries.push(MenuEntry::Separator);
    }
    entries.extend(visibility_menu(mask, auto_size));
    entries
}

/// View > Columns and the lower part of the column header menu.
pub(super) fn visibility_menu(mask: u16, auto_size: bool) -> Vec<MenuEntry> {
    use super::WorkspaceCommand::{ToggleAutoSizeColumns, ToggleColumn};

    let mut entries = vec![
        marked(
            "Auto Size Columns",
            true,
            auto_size,
            false,
            ToggleAutoSizeColumns,
        ),
        MenuEntry::Separator,
    ];
    entries.extend(Column::ALL.map(|column| {
        marked(
            column.title(),
            column != Column::Name,
            mask & column.bit() != 0,
            false,
            ToggleColumn(column),
        )
    }));
    entries
}

/// View > Sort By: the archive's own order, each shown column, and the
/// direction. The column headers sort with the pointer but are not Tab
/// stops, so this is the keyboard's way to sort (#703).
pub(super) fn sort_menu(sort: Option<(Column, bool)>, mask: u16, can_sort: bool) -> Vec<MenuEntry> {
    use super::WorkspaceCommand::{SortBy, SortDescending};

    let mut entries = vec![
        marked(
            "Archive Order",
            can_sort,
            sort.is_none(),
            true,
            SortBy(None),
        ),
        MenuEntry::Separator,
    ];
    entries.extend(
        Column::ALL
            .into_iter()
            .filter(|column| {
                cfg!(windows)
                    || mask & column.bit() != 0
                    || sort.is_some_and(|(sorted, _)| sorted == *column)
            })
            .map(|column| {
                marked(
                    column.title(),
                    can_sort,
                    sort.is_some_and(|(sorted, _)| sorted == column),
                    true,
                    SortBy(Some(column)),
                )
            }),
    );
    entries.push(MenuEntry::Separator);
    for (title, descending) in [("Ascending", false), ("Descending", true)] {
        entries.push(marked(
            title,
            can_sort && sort.is_some(),
            sort.is_some_and(|(_, sorted)| sorted == descending),
            true,
            SortDescending(descending),
        ));
    }
    entries
}

/// In an outline, rows are in preorder and each visible folder's children
/// follow it. Sort siblings independently, then walk the new order iteratively.
pub(super) fn sort_rows(
    document: &PreparedDocument,
    rows: &mut Vec<ViewRow>,
    order: Order,
    cancel: &CancellationToken,
) {
    let root = rows.len();
    let mut parents: Vec<(usize, usize, &str)> = Vec::new();
    let mut groups = BTreeMap::<usize, Vec<usize>>::new();
    let mut keys = Vec::with_capacity(rows.len());
    let mut directories = Vec::with_capacity(rows.len());
    for (index, row) in rows.iter().copied().enumerate() {
        if cancel.is_cancelled() {
            return;
        }
        keys.push(
            order
                .sort
                .and_then(|sort| option_sort_key(document, row, sort.column)),
        );
        directories.push(
            order.folders_first
                && (row.folder.is_some()
                    || row
                        .entry
                        .is_some_and(|entry| document.row_entry(entry).is_directory)),
        );
        if let Some(column) = row.column {
            groups.entry(root + column).or_default().push(index);
            continue;
        }
        let name = path(document, row);
        while parents
            .last()
            .is_some_and(|&(_, depth, path)| row.depth <= depth || !name.starts_with(path))
        {
            parents.pop();
        }
        groups
            .entry(parents.last().map_or(root, |(parent, _, _)| *parent))
            .or_default()
            .push(index);
        if row.folder.is_some() {
            parents.push((index, row.depth, name));
        }
    }
    for siblings in groups.values_mut() {
        if cancel.is_cancelled() {
            return;
        }
        siblings.sort_unstable_by(|&left, &right| {
            let folder_order = directories[right].cmp(&directories[left]);
            if folder_order != Ordering::Equal {
                return folder_order;
            }
            let key_order = match (&keys[left], &keys[right]) {
                (Some(a), Some(b)) if order.sort.is_some_and(|sort| sort.descending) => b.cmp(a),
                (Some(a), Some(b)) => a.cmp(b),
                (Some(_), None) => Ordering::Less,
                (None, Some(_)) => Ordering::Greater,
                (None, None) => Ordering::Equal,
            };
            key_order.then_with(|| left.cmp(&right))
        });
    }
    let mut order: Vec<_> = groups
        .split_off(&root)
        .into_values()
        .rev()
        .flat_map(|rows| rows.into_iter().rev())
        .collect();
    let mut sorted = Vec::with_capacity(rows.len());
    while let Some(index) = order.pop() {
        if cancel.is_cancelled() {
            return;
        }
        sorted.push(rows[index]);
        order.extend(groups.remove(&index).into_iter().flatten().rev());
    }
    *rows = sorted;
}

fn option_sort_key(document: &PreparedDocument, row: ViewRow, column: Column) -> Option<Value<'_>> {
    match value(document, row, column)? {
        Value::Text(text) => Some(Value::Text(Cow::Owned(text.to_lowercase()))),
        Value::Date(seconds, true, recorded) => Some(Value::Date(
            clock_seconds(seconds, &local_zone()),
            true,
            recorded,
        )),
        value => Some(value),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_saved_column_order_keeps_name_first_and_every_column_once() {
        let order = |saved: &[u8]| ColumnOrder::from_saved(saved);
        assert_eq!(order(&[]), ColumnOrder::default());
        assert!(ColumnOrder::default().saved().is_empty());

        // Size before Name, Size twice, and a column this version lacks.
        let size = Column::Size as u8;
        let read = order(&[size, Column::Name as u8, size, 15]);
        assert_eq!(
            read.shown(Column::DEFAULT_MASK).collect::<Vec<_>>(),
            [
                Column::Name,
                Column::Size,
                Column::Modified,
                Column::Kind,
                Column::Ratio
            ]
        );
        assert_eq!(read.saved().len(), Column::ALL.len());
        assert_eq!(order(&read.saved()), read);
    }

    #[test]
    fn a_column_moves_past_the_shown_ones_and_never_before_name() {
        let mask = Column::DEFAULT_MASK;
        let mut order = ColumnOrder(Column::ALL);
        let shown = |order: ColumnOrder| order.shown(mask).collect::<Vec<_>>();
        assert!(!order.move_before(Column::Name, Some(Column::Kind)));
        assert!(!order.move_before(Column::Size, Some(Column::Name)));
        assert_eq!(order.step(Column::Modified, true, mask), None);
        assert_eq!(order.step(Column::Ratio, false, mask), None);
        assert_eq!(order.step(Column::Name, false, mask), None);

        // Packed is hidden between Kind and Ratio. One step passes it.
        let before = order.step(Column::Ratio, true, mask).unwrap();
        assert!(order.move_before(Column::Ratio, before));
        assert_eq!(
            shown(order),
            [
                Column::Name,
                Column::Modified,
                Column::Size,
                Column::Ratio,
                Column::Kind
            ]
        );
        let before = order.step(Column::Ratio, false, mask).unwrap();
        assert!(order.move_before(Column::Ratio, before));
        assert_eq!(shown(order), shown(ColumnOrder(Column::ALL)));
    }

    #[test]
    fn a_recorded_moment_shows_on_the_users_clock_and_a_dos_time_as_recorded() {
        let prague = TimeZone::posix("CET-1CEST,M3.5.0,M10.5.0/3").unwrap();
        let time = |utc_seconds, dos_seconds| ModifiedTime {
            utc_seconds,
            dos_seconds,
        };
        let recorded = Some("2024-07-01 09:00:00");
        // 2024-07-01 12:00 and 2024-01-02 03:04:06 UTC, in summer and winter.
        for (seconds, shown) in [
            (1_719_835_200, "2024-07-01 14:00:00"),
            (1_704_164_646, "2024-01-02 04:04:06"),
        ] {
            let moment = time(Some(seconds), Some(0));
            assert_eq!(shown_time(moment, recorded, &prague), shown);
        }
        let dos = time(None, Some(1_719_824_400));
        assert_eq!(shown_time(dos, recorded, &prague), "2024-07-01 09:00:00");
        assert_eq!(shown_time(time(None, None), None, &prague), "Unknown");
    }

    /// 12:00 UTC shows as 14:00 in Prague, after an MS-DOS time of 13:00.
    #[test]
    fn a_moment_and_a_dos_time_sort_as_they_read() {
        let prague = TimeZone::posix("CET-1CEST,M3.5.0,M10.5.0/3").unwrap();
        let noon = 1_719_835_200;
        assert_eq!(clock_seconds(noon, &prague), noon + 2 * 3_600);
        assert!(clock_seconds(noon, &prague) > noon + 3_600);
        assert_eq!(clock_seconds(1_704_164_646, &prague), 1_704_168_246);
        assert_eq!(clock_seconds(i64::MAX, &prague), i64::MAX);
    }
}
