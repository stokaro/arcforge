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

/// Date modified's narrowest width at 96 DPI, enough for part of a short
/// date and an ellipsis.
pub const DATE_MIN_WIDTH: i32 = 72;

/// The space a cell's text needs at 96 DPI for Common Controls to draw it
/// whole: 6 px on each side. With less, the text ends in an ellipsis.
const CELL_MARGIN: i32 = 12;

/// The space a cell keeps around its text at 96 DPI: the margin and the
/// gap Common Controls leaves before the next column.
const CELL_PADDING: i32 = 14;

/// The space a header item keeps around its title at 96 DPI.
const HEADER_PADDING: i32 = 18;

/// `value` pixels at 96 DPI, at `dpi`, rounded to the nearest pixel.
pub fn scaled(value: i32, dpi: u32) -> i32 {
    let dpi = i64::from(dpi.max(96));
    ((i64::from(value) * dpi + 48) / 96) as i32
}

/// How Date modified shows its values. Every row of the column uses the
/// same form, as Explorer's and Finder's columns do.
#[derive(Clone, Copy, Debug, Default, Eq, Hash, PartialEq)]
pub enum DateForm {
    /// The short date and the short time: "1/2/2024 3:04 AM".
    #[default]
    DateAndTime,
    /// The short date alone, "1/2/2024", when the column cannot hold the
    /// time as well. A date cut short would no longer be a date.
    Date,
}

/// A column's widest text in the rows that show and its title, in pixels
/// of the list's font at the list's DPI.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ColumnText {
    pub column: Column,
    pub widest: i32,
    /// Date modified's widest short date alone; for another column, the
    /// same as `widest`.
    pub widest_date: i32,
    pub title: i32,
}

/// The column widths, in the order of the texts they were fit from, and
/// the form Date modified takes in its width.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Fit {
    pub widths: Vec<i32>,
    pub date_form: DateForm,
}

/// The width a column but Name takes from its text at `dpi`: its widest
/// text or its title, with the cell's or the header's padding.
pub fn natural_width(text: &ColumnText, dpi: u32) -> i32 {
    (text.widest + scaled(CELL_PADDING, dpi)).max(text.title + scaled(HEADER_PADDING, dpi))
}

/// The form Date modified takes in a column `width` pixels wide at `dpi`:
/// the date and time when its widest value draws whole, otherwise the date
/// alone. A column whose short dates are no narrower, such as one that
/// shows the archive's own date text, keeps the date and time and ends
/// them in an ellipsis.
pub fn date_form(width: i32, date: &ColumnText, dpi: u32) -> DateForm {
    if width >= date.widest + scaled(CELL_MARGIN, dpi) || date.widest_date >= date.widest {
        DateForm::DateAndTime
    } else {
        DateForm::Date
    }
}

/// The widths, in `texts` order, that fit the columns into a list
/// `available` pixels wide at `dpi`, and the form Date modified takes.
///
/// Every column but Name is as wide as its widest text or its title, with
/// the cell's or the header's padding. Name takes the rest, but never less
/// than its minimum; its own text never takes width from the others. When
/// the rest is below Name's minimum, Date modified gives up width:
///
/// - while its widest date and time still draw whole, down to that width,
///   and its title gives way;
/// - then to the short date alone, as wide as the widest date or the
///   title, or what is left beside Name's minimum;
/// - when not even the date alone fits, down to its own minimum, and the
///   dates end in an ellipsis.
///
/// Past that the widths add up to more than `available` and the list
/// scrolls sideways.
pub fn fit_widths(available: i32, texts: &[ColumnText], dpi: u32) -> Fit {
    let header = scaled(HEADER_PADDING, dpi);
    let mut widths: Vec<i32> = texts
        .iter()
        .map(|text| match text.column {
            Column::Name => 0,
            _ => natural_width(text, dpi),
        })
        .collect();
    let mut form = DateForm::DateAndTime;
    let Some(name) = texts.iter().position(|text| text.column == Column::Name) else {
        return Fit {
            widths,
            date_form: form,
        };
    };
    let name_min = scaled(NAME_MIN_WIDTH, dpi);
    if let Some(date) = texts
        .iter()
        .position(|text| text.column == Column::Modified)
    {
        let text = &texts[date];
        // What Date modified may have while Name keeps its minimum.
        let room = available - name_min - (widths.iter().sum::<i32>() - widths[date]);
        if room < widths[date] {
            // Short of room, a cell keeps only the margin its text needs.
            let margin = scaled(CELL_MARGIN, dpi);
            let whole = text.widest + margin;
            let alone = text.widest_date + margin;
            widths[date] = if room >= whole {
                room
            } else if alone < whole && room >= alone {
                (text.title + header).max(alone).min(room)
            } else {
                room.max(scaled(DATE_MIN_WIDTH, dpi).min(widths[date]))
            };
            form = date_form(widths[date], text, dpi);
        }
    }
    widths[name] = (available - widths.iter().sum::<i32>()).max(name_min);
    Fit {
        widths,
        date_form: form,
    }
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

    /// Text widths of the default columns in Segoe UI 9 pt at 96 DPI, as
    /// the native check measured them: "1/2/2024 3:04 AM" 92 px, the date
    /// alone about 49 px, "1 KB" 27 px, and the titles.
    fn defaults(name: i32, date: i32, date_alone: i32, size: i32) -> [ColumnText; 3] {
        [
            ColumnText {
                column: Column::Name,
                widest: name,
                widest_date: name,
                title: 31,
            },
            ColumnText {
                column: Column::Modified,
                widest: date,
                widest_date: date_alone,
                title: 75,
            },
            ColumnText {
                column: Column::Size,
                widest: size,
                widest_date: size,
                title: 24,
            },
        ]
    }

    fn fit(available: i32, texts: &[ColumnText], dpi: u32) -> (Vec<i32>, DateForm) {
        let fit = fit_widths(available, texts, dpi);
        (fit.widths, fit.date_form)
    }

    /// The same texts at 120 DPI: "1/2/2024 3:04 AM" 118 px, the date
    /// alone about 61 px, "10,240 KB" 65 px, and the titles scaled.
    fn at_125(name: i32, date: i32, date_alone: i32, size: i32) -> [ColumnText; 3] {
        defaults(name, date, date_alone, size).map(|text| ColumnText {
            title: scaled(text.title, 120),
            ..text
        })
    }

    use DateForm::{Date, DateAndTime};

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
        // Date 92 + 14, Size: the title, 24 + 18, beats "1 KB", 27 + 14.
        assert_eq!(
            fit(600, &defaults(80, 92, 49, 27), 96),
            (vec![452, 106, 42], DateAndTime)
        );
    }

    #[test]
    fn dates_and_sizes_keep_their_text_in_a_narrow_pane() {
        let (widths, form) = fit(274, &defaults(80, 92, 49, 27), 96);
        assert_eq!((widths.clone(), form), (vec![126, 106, 42], DateAndTime));
        assert_eq!(widths.iter().sum::<i32>(), 274);
    }

    #[test]
    fn the_date_and_time_keep_their_width_before_the_title() {
        // Name's minimum leaves the date 104 px: the time still draws
        // whole, and "Date modified" (93 px with its padding) gives way.
        assert_eq!(
            fit(242, &defaults(80, 92, 49, 27), 96),
            (vec![96, 104, 42], DateAndTime)
        );
    }

    #[test]
    fn the_date_alone_shows_when_the_time_no_longer_fits() {
        // 92 px beside Name's minimum: too narrow for "1/2/2024 3:04 AM"
        // with its margin, wide enough for the date alone.
        let (widths, form) = fit(230, &defaults(80, 92, 49, 27), 96);
        assert_eq!((widths.clone(), form), (vec![96, 92, 42], Date));
        assert_eq!(widths.iter().sum::<i32>(), 230);
        // The date alone takes no more than its title asks, and Name the
        // rest.
        assert_eq!(
            fit(236, &defaults(80, 105, 49, 27), 96),
            (vec![101, 93, 42], Date)
        );
        // In the narrowest list it holds, the date alone keeps its text.
        assert_eq!(
            fit(201, &defaults(80, 92, 49, 27), 96),
            (vec![96, 63, 42], Date)
        );
    }

    #[test]
    fn past_the_date_alone_the_dates_end_in_an_ellipsis() {
        let (widths, form) = fit(190, &defaults(80, 92, 49, 27), 96);
        assert_eq!((widths, form), (vec![96, 72, 42], Date));
        let (widths, _) = fit(150, &defaults(80, 92, 49, 27), 96);
        assert_eq!(widths, [96, 72, 42]);
        assert!(
            widths.iter().sum::<i32>() > 150,
            "the list scrolls sideways"
        );
    }

    #[test]
    fn long_names_never_take_the_date_s_width() {
        assert_eq!(
            fit(274, &defaults(900, 92, 49, 27), 96),
            (vec![126, 106, 42], DateAndTime)
        );
        assert_eq!(
            fit(230, &defaults(900, 92, 49, 27), 96),
            (vec![96, 92, 42], Date)
        );
    }

    #[test]
    fn a_long_date_keeps_its_width_while_name_has_room() {
        // "Wednesday, December 30, 2026 10:58 PM" in a long short-date
        // format, and "Wednesday, December 30, 2026" alone.
        assert_eq!(
            fit(600, &defaults(80, 220, 160, 27), 96),
            (vec![324, 234, 42], DateAndTime)
        );
        assert_eq!(
            fit(310, &defaults(80, 220, 160, 27), 96),
            (vec![96, 172, 42], Date)
        );
        // Not even the date alone fits: it is cut.
        assert_eq!(
            fit(274, &defaults(80, 220, 160, 27), 96),
            (vec![96, 136, 42], Date)
        );
    }

    #[test]
    fn dates_with_no_shorter_form_end_in_an_ellipsis() {
        // The archive's own text where the locale cannot show the time:
        // the same in both forms, so the column keeps it and cuts it.
        assert_eq!(
            fit(230, &defaults(80, 92, 92, 27), 96),
            (vec![96, 92, 42], DateAndTime)
        );
    }

    #[test]
    fn sizes_take_their_widest_value_when_it_beats_the_title() {
        // "1,048,576 KB" is wider than "Size".
        assert_eq!(
            fit(400, &defaults(80, 92, 49, 70), 96),
            (vec![210, 106, 84], DateAndTime)
        );
    }

    #[test]
    fn at_125_percent_the_date_and_time_show_in_the_pane() {
        // Padding 18 and 23, Name at least 120. "10,240 KB" 65 + 18; the
        // date and time 118 + 18. The 342 px pane holds them all.
        assert_eq!(
            fit(342, &at_125(100, 118, 61, 65), 120),
            (vec![123, 136, 83], DateAndTime)
        );
    }

    #[test]
    fn at_125_percent_a_scroll_bar_leaves_the_date_alone() {
        // A vertical scroll bar leaves the list 321 px: 118 px beside
        // Name's minimum, too narrow for the date and time, so the date
        // shows alone, as wide as its title, 94 + 23.
        assert_eq!(
            fit(321, &at_125(100, 118, 61, 65), 120),
            (vec![121, 117, 83], Date)
        );
        // Narrower, the title gives way before the date alone does.
        assert_eq!(
            fit(290, &at_125(100, 118, 61, 65), 120),
            (vec![120, 87, 83], Date)
        );
        // And past the date alone, the dates are cut down to 90 px.
        let (widths, form) = fit(250, &at_125(100, 118, 61, 65), 120);
        assert_eq!((widths.clone(), form), (vec![120, 90, 83], Date));
        assert!(widths.iter().sum::<i32>() > 250);
    }

    #[test]
    fn the_form_follows_the_column_s_width() {
        let date = defaults(80, 92, 49, 27)[1];
        // The date and time draw whole from 92 + 12 px.
        assert_eq!(date_form(104, &date, 96), DateAndTime);
        assert_eq!(date_form(103, &date, 96), Date);
        assert_eq!(date_form(40, &date, 96), Date);
        // At 120 DPI from 118 + 15 px.
        let date = at_125(100, 118, 61, 65)[1];
        assert_eq!(date_form(133, &date, 120), DateAndTime);
        assert_eq!(date_form(132, &date, 120), Date);
        // Text with no shorter form keeps it.
        let same = defaults(80, 92, 92, 27)[1];
        assert_eq!(date_form(60, &same, 96), DateAndTime);
    }

    #[test]
    fn without_a_date_name_keeps_its_minimum_and_the_list_scrolls() {
        let texts = [defaults(80, 92, 49, 27)[0], defaults(80, 92, 49, 27)[2]];
        assert_eq!(fit(120, &texts, 96), (vec![96, 42], DateAndTime));
    }

    #[test]
    fn other_columns_keep_their_text_and_only_the_date_gives_way() {
        let mut texts = defaults(80, 92, 49, 27).to_vec();
        texts.insert(
            2,
            ColumnText {
                column: Column::Type,
                widest: 112,
                widest_date: 112,
                title: 26,
            },
        );
        assert_eq!(fit(340, &texts, 96), (vec![96, 76, 126, 42], Date));
    }
}
