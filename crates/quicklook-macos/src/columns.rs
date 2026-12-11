//! Outline columns and the preview settings read from user defaults.

use arcforge_core::archive::{EntryKind, PreviewNode};

use crate::outline::is_folder;
use crate::text::{Formats, NO_VALUE};

/// Columns of the outline. Name is always shown; the others can be chosen
/// from the header's context menu, as in Finder.
#[derive(Clone, Copy, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub enum Column {
    Name,
    Modified,
    Size,
    Packed,
    Ratio,
    Kind,
}

impl Column {
    pub const ALL: [Self; 6] = [
        Self::Name,
        Self::Modified,
        Self::Size,
        Self::Packed,
        Self::Ratio,
        Self::Kind,
    ];
    /// The columns of the owner's reference preview.
    pub const DEFAULT: [Self; 3] = [Self::Name, Self::Modified, Self::Size];

    /// The column's identifier in the view and in the `Columns` default.
    pub fn key(self) -> &'static str {
        match self {
            Self::Name => "name",
            Self::Modified => "modified",
            Self::Size => "size",
            Self::Packed => "packed",
            Self::Ratio => "ratio",
            Self::Kind => "kind",
        }
    }

    pub fn from_key(key: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|column| column.key() == key)
    }

    pub fn title(self) -> &'static str {
        match self {
            Self::Name => "Name",
            Self::Modified => "Date Modified",
            Self::Size => "Size",
            Self::Packed => "Packed Size",
            Self::Ratio => "Ratio",
            Self::Kind => "Kind",
        }
    }

    pub fn right_aligned(self) -> bool {
        matches!(self, Self::Size | Self::Packed | Self::Ratio)
    }

    /// Initial and minimum widths in points.
    pub fn widths(self) -> (f64, f64) {
        match self {
            // With every column shown, the default 760-point panel leaves
            // Name about 150 points and Kind room for "Plain Text Document";
            // Name gives way first, and a longer kind truncates.
            Self::Name => (300.0, 120.0),
            // Room for the widest medium-style date in US English, "May 28,
            // 2026 at 10:58 PM" (162 points as a label), inside the cell's
            // 2-point insets, with a little to spare for other macOS fonts.
            Self::Modified => (170.0, 90.0),
            Self::Size | Self::Packed => (72.0, 50.0),
            Self::Ratio => (50.0, 40.0),
            Self::Kind => (150.0, 60.0),
        }
    }

    /// The text of this column for a row. The Name column is drawn by the
    /// view from the node's label and icon.
    pub fn text(self, node: &PreviewNode, formats: &impl Formats) -> String {
        match self {
            Self::Name => node.label.clone(),
            Self::Modified => crate::text::date(node, formats),
            Self::Size => crate::text::size(node, formats),
            Self::Packed => packed(node, formats),
            Self::Ratio => ratio(node),
            Self::Kind => formats.kind(item_kind(node)),
        }
    }
}

fn packed(node: &PreviewNode, formats: &impl Formats) -> String {
    if is_folder(node) {
        return NO_VALUE.to_owned();
    }
    node.record
        .as_ref()
        .and_then(|record| record.compressed_size)
        .map_or_else(|| NO_VALUE.to_owned(), |bytes| formats.bytes(bytes))
}

/// Packed size as a percentage of the original, truncated, as in the
/// ArcForge outline. Folders and empty files have no ratio.
fn ratio(node: &PreviewNode) -> String {
    if is_folder(node) {
        return NO_VALUE.to_owned();
    }
    node.record
        .as_ref()
        .and_then(|record| {
            let size = record.original_size.filter(|&size| size != 0)?;
            let packed = record.compressed_size?;
            Some(u128::from(packed) * 100 / u128::from(size))
        })
        .map_or_else(|| NO_VALUE.to_owned(), |percent| format!("{percent}%"))
}

/// Name's width that makes the shown columns end exactly at the right edge
/// of the visible area, given where they end now, down to Name's minimum;
/// past that the outline scrolls sideways. AppKit gives a divider drag's
/// difference to the last column only while the columns fill the width.
pub fn name_width_to_fill(name: f64, minimum: f64, visible: f64, columns_end: f64) -> f64 {
    (name + visible - columns_end).max(minimum)
}

/// What a row is, for its icon and Kind text.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ItemKind<'a> {
    Folder,
    /// A file, with the extension of its name when it has one.
    File(Option<&'a str>),
    Symlink,
    Special,
}

pub fn item_kind(node: &PreviewNode) -> ItemKind<'_> {
    if is_folder(node) {
        return ItemKind::Folder;
    }
    match node.record.as_ref().map(|record| record.kind) {
        Some(EntryKind::Symlink) => ItemKind::Symlink,
        Some(EntryKind::Special) => ItemKind::Special,
        _ => ItemKind::File(extension(&node.label)),
    }
}

/// The extension of the last component of a label, if it has one. A name
/// that starts with its only dot, such as `.profile`, has none.
pub fn extension(label: &str) -> Option<&str> {
    let name = label.rsplit('/').next().unwrap_or(label);
    let (stem, extension) = name.rsplit_once('.')?;
    (!stem.is_empty() && !extension.is_empty() && !extension.contains(' ')).then_some(extension)
}

/// Defaults the preview reads at start. See README.md for the keys.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Settings {
    /// Shown columns in display order, always starting with Name.
    pub columns: Vec<Column>,
    pub show_hidden: bool,
    pub expand_folders: bool,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            columns: Column::DEFAULT.to_vec(),
            show_hidden: false,
            expand_folders: false,
        }
    }
}

impl Settings {
    /// Settings from raw default values; absent or invalid values keep
    /// their defaults and unknown column keys are ignored.
    pub fn from_values(
        columns: Option<Vec<String>>,
        show_hidden: Option<bool>,
        expand_folders: Option<bool>,
    ) -> Self {
        let defaults = Self::default();
        Self {
            columns: columns.map_or(defaults.columns, |keys| column_list(&keys)),
            show_hidden: show_hidden.unwrap_or(defaults.show_hidden),
            expand_folders: expand_folders.unwrap_or(defaults.expand_folders),
        }
    }

    /// Show or hide an optional column, keeping the canonical order.
    pub fn toggle(&mut self, column: Column) {
        if column == Column::Name {
            return;
        }
        if let Some(position) = self.columns.iter().position(|&shown| shown == column) {
            self.columns.remove(position);
        } else {
            self.columns.push(column);
            self.columns.sort();
        }
    }

    pub fn column_keys(&self) -> Vec<&'static str> {
        self.columns.iter().map(|column| column.key()).collect()
    }
}

fn column_list(keys: &[String]) -> Vec<Column> {
    let mut columns = vec![Column::Name];
    for column in keys.iter().filter_map(|key| Column::from_key(key)) {
        if !columns.contains(&column) {
            columns.push(column);
        }
    }
    columns.sort();
    columns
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
            format!("{value} B")
        }
        fn bytes_in_sentence(&self, value: u64) -> String {
            format!("{value} B")
        }
        fn date(&self, clock: i64) -> String {
            clock.to_string()
        }
        fn local(&self, utc_seconds: i64) -> i64 {
            utc_seconds
        }
        fn kind(&self, kind: ItemKind<'_>) -> String {
            format!("{kind:?}")
        }
    }

    #[test]
    fn optional_columns_show_packed_size_ratio_and_kind() {
        let mut model = preview_fixture();
        let index = model
            .nodes
            .iter()
            .position(|node| node.label == "café.txt")
            .unwrap();
        let record = model.nodes[index].record.as_mut().unwrap();
        record.original_size = Some(300);
        record.compressed_size = Some(100);
        let cafe = &model.nodes[index];
        assert_eq!(Column::Packed.text(cafe, &Plain), "100 B");
        assert_eq!(Column::Ratio.text(cafe, &Plain), "33%");
        assert_eq!(Column::Kind.text(cafe, &Plain), "File(Some(\"txt\"))");
        assert_eq!(Column::Name.text(cafe, &Plain), "café.txt");
        let beach = model
            .nodes
            .iter()
            .find(|node| node.label == "Beach")
            .unwrap();
        assert_eq!(Column::Packed.text(beach, &Plain), NO_VALUE);
        assert_eq!(Column::Ratio.text(beach, &Plain), NO_VALUE);
        assert_eq!(Column::Kind.text(beach, &Plain), "Folder");
        let mut empty = cafe.clone();
        empty.record.as_mut().unwrap().original_size = Some(0);
        assert_eq!(Column::Ratio.text(&empty, &Plain), NO_VALUE);
    }

    #[test]
    fn extensions_come_from_the_last_component_only() {
        assert_eq!(extension("photo.JPG"), Some("JPG"));
        assert_eq!(extension("archive.tar.gz"), Some("gz"));
        assert_eq!(extension(".profile"), None);
        assert_eq!(extension("README"), None);
        assert_eq!(extension("dir.d/README"), None);
        assert_eq!(extension("name."), None);
    }

    #[test]
    fn settings_keep_name_first_ignore_unknown_keys_and_toggle_in_order() {
        assert_eq!(Settings::from_values(None, None, None), Settings::default());
        let settings = Settings::from_values(
            Some(vec![
                "kind".into(),
                "bogus".into(),
                "size".into(),
                "kind".into(),
            ]),
            Some(true),
            Some(true),
        );
        assert_eq!(settings.columns, [Column::Name, Column::Size, Column::Kind]);
        assert!(settings.show_hidden && settings.expand_folders);
        let mut settings = Settings::default();
        settings.toggle(Column::Ratio);
        settings.toggle(Column::Name);
        assert_eq!(
            settings.column_keys(),
            ["name", "modified", "size", "ratio"]
        );
        settings.toggle(Column::Modified);
        assert_eq!(settings.column_keys(), ["name", "size", "ratio"]);
        assert_eq!(
            Settings::from_values(Some(Vec::new()), None, None).columns,
            [Column::Name]
        );
    }

    #[test]
    fn name_takes_up_or_gives_back_the_width_down_to_its_minimum() {
        // Columns that end 60 points short of the edge: Name grows by 60.
        assert_eq!(name_width_to_fill(400.0, 120.0, 760.0, 700.0), 460.0);
        // Columns that already fill the width stay as they are.
        assert_eq!(name_width_to_fill(400.0, 120.0, 760.0, 760.0), 400.0);
        // Columns past the edge: Name narrows, but not below its minimum.
        assert_eq!(name_width_to_fill(400.0, 120.0, 760.0, 900.0), 260.0);
        assert_eq!(name_width_to_fill(400.0, 120.0, 360.0, 900.0), 120.0);
        // Before the first layout the visible width is zero.
        assert_eq!(name_width_to_fill(300.0, 120.0, 0.0, 593.0), 120.0);
    }
}
