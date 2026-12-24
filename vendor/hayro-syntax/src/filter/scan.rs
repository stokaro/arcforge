//! ArcForge: scans with one bit for each pixel that are over the size limit of images.
//!
//! An image gets one byte for each pixel when it is decoded. A page with 600 dots per inch has too
//! many pixels for that, but its bits need little memory. So squares of its pixels become one gray
//! pixel each, while the rows are decoded.

use crate::limits::{MAX_SCAN_PIXELS, size_fits};
use crate::object::stream::{FilterResult, ImageColorSpace, ImageData};
use alloc::borrow::Cow;
use alloc::vec;
use alloc::vec::Vec;

/// The reduced copy of a scan.
pub(crate) struct ReducedScan {
    /// The pixels along the side of a square.
    side: usize,
    columns: usize,
    width: usize,
    /// The black pixels in each square of the current row of squares.
    counts: Vec<u16>,
    rows: usize,
    white: u8,
    gray: Vec<u8>,
}

impl ReducedScan {
    /// Starts a white scan, or returns `None` for one that is too large.
    pub(crate) fn new(columns: u32, rows: u32, white: u8) -> Option<Self> {
        let side = side(columns, rows)?;
        let (width, height) = (columns.div_ceil(side), rows.div_ceil(side));
        Some(Self {
            side: side as usize,
            columns: columns as usize,
            width: width as usize,
            counts: vec![0; width as usize],
            rows: 0,
            white,
            gray: vec![white; width as usize * height as usize],
        })
    }

    /// Adds black pixels to the current row.
    pub(crate) fn black(&mut self, start: usize, end: usize) {
        let end = end.min(self.columns);
        let mut at = start;
        while at < end {
            let square = at / self.side;
            let next = end.min((square + 1) * self.side);
            self.counts[square] += (next - at) as u16;
            at = next;
        }
    }

    /// Adds a row where the highest bit is the first pixel, and one is black.
    pub(crate) fn bits(&mut self, row: &[u32]) {
        for (index, word) in row.iter().enumerate() {
            let (mut word, mut at) = (*word, index * 32);
            while word != 0 {
                let start = at + word.leading_zeros() as usize;
                word <<= word.leading_zeros();
                let length = word.leading_ones();
                word = word.checked_shl(length).unwrap_or(0);
                at = start + length as usize;
                self.black(start, at);
            }
        }
        self.end_row();
    }

    pub(crate) fn end_row(&mut self) {
        self.rows += 1;
        if self.rows.is_multiple_of(self.side) {
            self.end_squares();
        }
    }

    fn end_squares(&mut self) {
        let start = (self.rows - 1) / self.side * self.width;
        let area = self.side * self.side;
        let Some(gray) = self.gray.get_mut(start..start + self.width) else {
            return;
        };
        for (gray, count) in gray.iter_mut().zip(&mut self.counts) {
            let black = (usize::from(core::mem::take(count)) * 255 / area) as u8;
            *gray = self.white.abs_diff(black);
        }
    }

    pub(crate) fn finish(mut self) -> FilterResult<'static> {
        if !self.rows.is_multiple_of(self.side) {
            self.end_squares();
        }
        FilterResult {
            image_data: Some(ImageData {
                alpha: None,
                color_space: Some(ImageColorSpace::Gray),
                bits_per_component: 8,
                width: self.width as u32,
                height: (self.gray.len() / self.width) as u32,
            }),
            data: Cow::Owned(self.gray),
        }
    }
}

/// The smallest squares that make an image within the size limit.
fn side(columns: u32, rows: u32) -> Option<u32> {
    if u64::from(columns) * u64::from(rows) > MAX_SCAN_PIXELS {
        return None;
    }
    (2..=3).find(|side| size_fits(columns.div_ceil(*side), rows.div_ceil(*side), 1))
}

#[cfg(test)]
mod tests {
    use super::{ReducedScan, side};

    #[test]
    fn sizes() {
        // 600 dots per inch: A4, Letter and A3.
        assert_eq!(side(4960, 7016), Some(2));
        assert_eq!(side(5100, 6600), Some(2));
        assert_eq!(side(7016, 9921), Some(3));

        assert_eq!(side(16_384, 8192), Some(3));
        assert_eq!(side(16_384, 8193), None);
        assert_eq!(side(1 << 27, 1), None);
        assert_eq!(side(u32::MAX, u32::MAX), None);
    }

    #[test]
    fn squares() {
        let gray = |white| {
            let mut scan = ReducedScan {
                side: 2,
                columns: 5,
                width: 3,
                counts: vec![0; 3],
                rows: 0,
                white,
                gray: vec![white; 9],
            };
            // The bits after the fifth are not part of the row.
            scan.bits(&[0b1101_1111 << 24]);
            scan.black(0, 3);
            scan.end_row();
            scan.black(4, 5);
            scan.end_row();
            let image = scan.finish();
            let size = image.image_data.unwrap();
            assert_eq!((size.width, size.height), (3, 3));
            image.data
        };

        assert_eq!(*gray(255), [0, 128, 192, 255, 255, 192, 255, 255, 255]);
        assert_eq!(*gray(0), [255, 127, 63, 0, 0, 63, 0, 0, 0]);
    }
}
