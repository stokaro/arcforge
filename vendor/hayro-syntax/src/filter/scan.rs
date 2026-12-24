//! ArcForge: scans with one bit for each pixel that are over the size limit of images.
//!
//! An image gets one byte for each pixel when it is decoded. A page with 600 dots per inch has too
//! many pixels for that, but its bits need little memory. So squares of its pixels become one
//! pixel each, before they are more than bits.

use crate::limits::{MAX_SCAN_PIXELS, size_fits};
use crate::object::stream::{FilterResult, ImageColorSpace, ImageData, ImageDecodeParams};
use alloc::borrow::Cow;
use alloc::vec;
use alloc::vec::Vec;

/// After this many equal squares, those before them do not count for the next one.
const FAR: usize = 8;

/// The reduced copy of a scan.
pub(crate) struct ReducedScan {
    /// The pixels along the side of a square.
    side: usize,
    columns: usize,
    width: usize,
    height: usize,
    /// The ones in each square of the current row of squares.
    counts: Vec<u16>,
    rows: usize,
    /// The gray of a zero, which is black or white. A one is the other.
    zero: u8,
    /// Whether the scan has numbers of colors. There is nothing between two of them, so its
    /// copy has one bit for each pixel as well.
    is_indexed: bool,
    pixels: Vec<u8>,
}

/// Reduces rows of bits, or returns `None` if there are too many or none.
pub(crate) fn reduce(data: &[u8], params: &ImageDecodeParams) -> Option<FilterResult<'static>> {
    if data.is_empty() {
        return None;
    }
    let mut scan = ReducedScan::new(params.width, params.height, 0, params)?;
    let rows = data.chunks(params.width.div_ceil(8) as usize);
    for row in rows.take(params.height as usize) {
        scan.bits(row.chunks(4).map(|bytes| {
            let mut word = [0; 4];
            word[..bytes.len()].copy_from_slice(bytes);
            u32::from_be_bytes(word)
        }));
    }
    Some(scan.finish())
}

impl ReducedScan {
    /// Starts an empty copy, or returns `None` for a scan that is too large.
    pub(crate) fn new(
        columns: u32,
        rows: u32,
        zero: u8,
        params: &ImageDecodeParams,
    ) -> Option<Self> {
        let side = side(columns, rows)?;
        let (width, height) = (columns.div_ceil(side), rows.div_ceil(side));
        Some(Self {
            side: side as usize,
            columns: columns as usize,
            width: width as usize,
            height: height as usize,
            counts: vec![0; width as usize],
            rows: 0,
            zero,
            is_indexed: params.is_indexed,
            pixels: Vec::with_capacity(width as usize * height as usize),
        })
    }

    /// Adds ones to the current row.
    pub(crate) fn ones(&mut self, start: usize, end: usize) {
        let end = end.min(self.columns);
        let mut at = start;
        while at < end {
            let square = at / self.side;
            let next = end.min((square + 1) * self.side);
            self.counts[square] += (next - at) as u16;
            at = next;
        }
    }

    /// Adds a row where the highest bit is the first pixel.
    pub(crate) fn bits(&mut self, row: impl Iterator<Item = u32>) {
        for (index, mut word) in row.enumerate() {
            let mut at = index * 32;
            while word != 0 {
                let start = at + word.leading_zeros() as usize;
                word <<= word.leading_zeros();
                let length = word.leading_ones();
                word = word.checked_shl(length).unwrap_or(0);
                at = start + length as usize;
                self.ones(start, at);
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
        let full = self.side * self.side;
        // The last squares can have fewer rows and columns than the others.
        let rows = (self.rows - 1) % self.side + 1;
        // For an indexed scan, the next square gets what this one has too much or too little, so
        // that a pattern of dots keeps its mean color. Each row starts with another rest, or the
        // pixels of such a pattern would stand in columns.
        let row = (self.rows - 1) / self.side;
        let start = (row * (self.side + 1) % full) as isize - (full / 2) as isize;
        let (mut rest, mut equal) = (start, 0);
        for (index, count) in self.counts.iter_mut().enumerate() {
            let columns = self.side.min(self.columns - index * self.side);
            let mut ones = usize::from(core::mem::take(count)) * full / (rows * columns);
            if self.is_indexed {
                equal = if ones.is_multiple_of(full) {
                    equal + 1
                } else {
                    0
                };
                if equal > FAR {
                    rest = start;
                }
                rest += ones as isize;
                ones = if 2 * rest >= full as isize { full } else { 0 };
                rest -= ones as isize;
            }
            self.pixels
                .push(self.zero.abs_diff((ones * 255 / full) as u8));
        }
    }

    /// The copy. Rows that were not added are missing in its data.
    pub(crate) fn finish(mut self) -> FilterResult<'static> {
        if !self.rows.is_multiple_of(self.side) {
            self.end_squares();
        }
        if self.is_indexed {
            let rows = self.pixels.chunks(self.width);
            self.pixels = rows.flat_map(|row| row.chunks(8).map(pack)).collect();
        }
        FilterResult {
            image_data: Some(ImageData {
                alpha: None,
                color_space: Some(ImageColorSpace::Gray),
                bits_per_component: if self.is_indexed { 1 } else { 8 },
                width: self.width as u32,
                height: self.height as u32,
            }),
            data: Cow::Owned(self.pixels),
        }
    }
}

/// Makes a byte of up to eight black or white pixels.
fn pack(pixels: &[u8]) -> u8 {
    let bits = pixels.iter().fold(0, |bits, pixel| bits << 1 | pixel & 1);
    bits << (8 - pixels.len())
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
    use crate::object::stream::{FilterResult, ImageDecodeParams};
    use alloc::vec::Vec;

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

    /// Reduces `rows` with squares of two pixels.
    fn reduced(columns: u32, zero: u8, is_indexed: bool, rows: &[u32]) -> FilterResult<'static> {
        let params = ImageDecodeParams {
            is_indexed,
            ..Default::default()
        };
        let mut scan = ReducedScan::new(16_384, 1025, zero, &params).unwrap();
        assert_eq!(scan.side, 2);
        scan.columns = columns as usize;
        scan.width = columns.div_ceil(2) as usize;
        scan.height = rows.len().div_ceil(2);
        scan.counts.truncate(scan.width);
        for row in rows {
            scan.bits([*row].into_iter());
        }
        scan.finish()
    }

    #[test]
    fn squares() {
        // The bits after the fifth are not part of the row.
        let rows = [0b11011111 << 24, 0b11100000 << 24, 0b00001000 << 24];
        let gray = |zero| reduced(5, zero, false, &rows);

        let scan = gray(255);
        assert_eq!(*scan.data, [0, 128, 128, 255, 255, 0]);
        let size = scan.image_data.unwrap();
        assert_eq!((size.width, size.height), (3, 2));
        assert_eq!(*gray(0).data, [255, 127, 127, 0, 0, 255]);
    }

    #[test]
    fn colors_with_numbers() {
        let bits = |zero, rows: &[u32]| {
            let scan = reduced(32, zero, true, rows);
            assert_eq!(scan.image_data.unwrap().bits_per_component, 1);
            let words = scan.data.as_chunks::<2>().0.iter();
            words
                .map(|word| u16::from_be_bytes(*word))
                .collect::<Vec<_>>()
        };

        // One pixel of four is one square of four, and not in the same columns in each row.
        let quarter = bits(0, &[0x5555_5555, 0, 0x5555_5555, 0]);
        assert_eq!(quarter, [0b0001_0001_0001_0001, 0b1000_1000_1000_1000]);
        // Equal colors stay as they are, also the other way around.
        assert_eq!(bits(0, &[0xFFFF_0000; 8]), [0xFF00; 4]);
        assert_eq!(bits(255, &[0xFFFF_0000; 8]), [0x00FF; 4]);
        // Lines of one pixel have half of the squares, also one after the other.
        let lines = bits(0, &[0x4000_0002; 8]);
        assert_eq!(lines.iter().filter(|row| **row & 0x8000 != 0).count(), 2);
        assert_eq!(lines.iter().filter(|row| **row & 0x0001 != 0).count(), 2);
    }
}
