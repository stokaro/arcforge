//! The preview's columns, in Explorer's details order: Name, Date
//! modified, Type and Size, then the archive's Packed size and Ratio, and
//! how their widths fit the pane.

/// One column of the outline.
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub enum Column {
    Name,
    Modified,
    Type,
    Size,
    Packed,
    Ratio,
}

impl Column {
    /// Every column, in display order.
    pub const ALL: [Column; 6] = [
        Column::Name,
        Column::Modified,
        Column::Type,
        Column::Size,
        Column::Packed,
        Column::Ratio,
    ];

    pub fn title(self) -> &'static str {
        match self {
            Self::Name => "Name",
            Self::Modified => "Date modified",
            Self::Type => "Type",
            Self::Size => "Size",
            Self::Packed => "Packed size",
            Self::Ratio => "Ratio",
        }
    }

    /// Numbers align right, as in Explorer.
    pub fn right_aligned(self) -> bool {
        matches!(self, Self::Size | Self::Packed | Self::Ratio)
    }

    /// The initial width at 96 DPI, in pixels.
    pub fn width(self) -> i32 {
        match self {
            Self::Name => 220,
            Self::Modified => 136,
            Self::Type => 128,
            Self::Size => 72,
            Self::Packed => 84,
            Self::Ratio => 52,
        }
    }

    /// Name always shows; the others can be turned on and off.
    pub fn optional(self) -> bool {
        self != Self::Name
    }

    fn bit(self) -> u8 {
        1 << (self as u8)
    }
}

/// The columns that show.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ColumnSet(u8);

impl Default for ColumnSet {
    fn default() -> Self {
        Self::DEFAULT
    }
}

impl ColumnSet {
    /// Name, Date modified and Size, as the owner's reference preview.
    pub const DEFAULT: Self =
        Self(1 << Column::Name as u8 | 1 << Column::Modified as u8 | 1 << Column::Size as u8);

    pub fn contains(self, column: Column) -> bool {
        self.0 & column.bit() != 0
    }

    /// Show or hide `column`. Name cannot be hidden.
    pub fn toggle(&mut self, column: Column) {
        if column.optional() {
            self.0 ^= column.bit();
        }
    }

    /// The columns that show, in display order.
    pub fn visible(self) -> Vec<Column> {
        Column::ALL
            .into_iter()
            .filter(|column| self.contains(*column))
            .collect()
    }
}

/// Name's narrowest width at 96 DPI. Below it the list scrolls sideways.
pub const NAME_MIN_WIDTH: i32 = 96;

/// Date modified's narrowest width at 96 DPI, enough for a short date
/// and an ellipsis.
pub const DATE_MIN_WIDTH: i32 = 72;

/// The space a cell keeps around its text at 96 DPI: 6 px on each side and
/// the gap Common Controls leaves before the next column.
const CELL_PADDING: i32 = 14;

/// The space a header item keeps around its title at 96 DPI.
const HEADER_PADDING: i32 = 18;

/// `value` pixels at 96 DPI, at `dpi`, rounded to the nearest pixel.
pub fn scaled(value: i32, dpi: u32) -> i32 {
    let dpi = i64::from(dpi.max(96));
    ((i64::from(value) * dpi + 48) / 96) as i32
}

/// A column's widest text in the rows that show and its title, in pixels
/// of the list's font at the list's DPI.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ColumnText {
    pub column: Column,
    pub widest: i32,
    pub title: i32,
}

/// The widths, in `texts` order, that fit the columns into a list
/// `available` pixels wide at `dpi`.
///
/// Every column but Name is as wide as its widest text or its title, with
/// the cell's or the header's padding. Name takes the rest, but never less
/// than its minimum; its own text never takes width from the others. When
/// the rest is below Name's minimum, Date modified gives up the difference
/// and shows an ellipsis, down to its own minimum. Past that the widths
/// add up to more than `available` and the list scrolls sideways.
pub fn fit_widths(available: i32, texts: &[ColumnText], dpi: u32) -> Vec<i32> {
    let mut widths: Vec<i32> = texts
        .iter()
        .map(|text| match text.column {
            Column::Name => 0,
            _ => (text.widest + scaled(CELL_PADDING, dpi))
                .max(text.title + scaled(HEADER_PADDING, dpi)),
        })
        .collect();
    let Some(name) = texts.iter().position(|text| text.column == Column::Name) else {
        return widths;
    };
    let name_min = scaled(NAME_MIN_WIDTH, dpi);
    let short = name_min - (available - widths.iter().sum::<i32>());
    if short > 0
        && let Some(date) = texts
            .iter()
            .position(|text| text.column == Column::Modified)
    {
        let floor = scaled(DATE_MIN_WIDTH, dpi).min(widths[date]);
        widths[date] -= short.min(widths[date] - floor);
    }
    widths[name] = (available - widths.iter().sum::<i32>()).max(name_min);
    widths
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn defaults_follow_the_reference_preview_and_name_stays() {
        let mut columns = ColumnSet::default();
        assert_eq!(
            columns.visible(),
            [Column::Name, Column::Modified, Column::Size]
        );
        columns.toggle(Column::Name);
        assert!(columns.contains(Column::Name));
        columns.toggle(Column::Ratio);
        columns.toggle(Column::Type);
        assert_eq!(
            columns.visible(),
            [
                Column::Name,
                Column::Modified,
                Column::Type,
                Column::Size,
                Column::Ratio
            ]
        );
        columns.toggle(Column::Modified);
        assert!(!columns.contains(Column::Modified));
    }

    #[test]
    fn numbers_align_right() {
        let right: Vec<_> = Column::ALL
            .into_iter()
            .filter(|column| column.right_aligned())
            .collect();
        assert_eq!(right, [Column::Size, Column::Packed, Column::Ratio]);
    }

    /// Text widths of the default columns in Segoe UI 9 pt at 96 DPI:
    /// "1/2/2024 3:04 AM", "1 KB" and the titles.
    fn defaults(name: i32, date: i32, size: i32) -> [ColumnText; 3] {
        [
            ColumnText {
                column: Column::Name,
                widest: name,
                title: 31,
            },
            ColumnText {
                column: Column::Modified,
                widest: date,
                title: 75,
            },
            ColumnText {
                column: Column::Size,
                widest: size,
                title: 24,
            },
        ]
    }

    #[test]
    fn scaling_rounds_to_the_nearest_pixel() {
        assert_eq!(scaled(96, 96), 96);
        assert_eq!(scaled(96, 120), 120);
        assert_eq!(scaled(6, 120), 8);
        assert_eq!(scaled(7, 120), 9);
        assert_eq!(scaled(14, 144), 21);
        assert_eq!(scaled(14, 72), 14, "never below 96 DPI");
    }

    #[test]
    fn a_wide_pane_gives_name_the_rest() {
        // Date 95 + 14, Size: the title, 24 + 18, beats "1 KB", 27 + 14.
        assert_eq!(fit_widths(600, &defaults(80, 95, 27), 96), [449, 109, 42]);
    }

    #[test]
    fn dates_and_sizes_keep_their_text_in_a_narrow_pane() {
        let widths = fit_widths(274, &defaults(80, 95, 27), 96);
        assert_eq!(widths, [123, 109, 42]);
        assert_eq!(widths.iter().sum::<i32>(), 274);
    }

    #[test]
    fn the_date_gives_way_only_for_name_s_minimum() {
        // The rest would be 79; the date gives 17 so Name keeps 96.
        let widths = fit_widths(230, &defaults(80, 95, 27), 96);
        assert_eq!(widths, [96, 92, 42]);
        assert_eq!(widths.iter().sum::<i32>(), 230);
    }

    #[test]
    fn past_both_minimums_the_list_scrolls_sideways() {
        let widths = fit_widths(150, &defaults(80, 95, 27), 96);
        assert_eq!(widths, [96, 72, 42]);
        assert!(widths.iter().sum::<i32>() > 150);
    }

    #[test]
    fn long_names_never_take_the_date_s_width() {
        assert_eq!(fit_widths(274, &defaults(900, 95, 27), 96), [123, 109, 42]);
        assert_eq!(fit_widths(230, &defaults(900, 95, 27), 96), [96, 92, 42]);
    }

    #[test]
    fn a_long_date_keeps_its_width_while_name_has_room() {
        // "Wednesday, December 30, 2026 10:58 PM" in a long date format.
        assert_eq!(fit_widths(600, &defaults(80, 220, 27), 96), [324, 234, 42]);
        assert_eq!(fit_widths(274, &defaults(80, 220, 27), 96), [96, 136, 42]);
    }

    #[test]
    fn sizes_take_their_widest_value_when_it_beats_the_title() {
        // "1,048,576 KB" is wider than "Size".
        assert_eq!(fit_widths(400, &defaults(80, 95, 70), 96), [207, 109, 84]);
    }

    #[test]
    fn widths_and_minimums_scale_at_125_percent() {
        // Texts at 120 DPI: padding 18 and 23, Name at least 120 and Date
        // at least 90. Size's title, 30 + 23, beats "1 KB", 34 + 18.
        let texts = defaults(100, 119, 34).map(|text| ColumnText {
            title: scaled(text.title, 120),
            ..text
        });
        assert_eq!(fit_widths(342, &texts, 120), [152, 137, 53]);
        let narrow = fit_widths(250, &texts, 120);
        assert_eq!(narrow, [120, 90, 53]);
        assert!(narrow.iter().sum::<i32>() > 250);
    }

    #[test]
    fn without_a_date_name_keeps_its_minimum_and_the_list_scrolls() {
        let texts = [defaults(80, 95, 27)[0], defaults(80, 95, 27)[2]];
        assert_eq!(fit_widths(120, &texts, 96), [96, 42]);
    }

    #[test]
    fn other_columns_keep_their_text_and_only_the_date_gives_way() {
        let mut texts = defaults(80, 95, 27).to_vec();
        texts.insert(
            2,
            ColumnText {
                column: Column::Type,
                widest: 112,
                title: 26,
            },
        );
        assert_eq!(fit_widths(340, &texts, 96), [96, 76, 126, 42]);
    }
}
