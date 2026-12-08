//! The preview's columns, in Explorer's details order: Name, Date
//! modified, Type and Size, then the archive's Packed size and Ratio.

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
}
