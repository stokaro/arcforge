//! Blocks with rows of a picture, whose bytes are stored as the difference
//! from what the ones around them suggest. Ported from acefile; see
//! `docs/reference/acefile.md`.

use super::bits::Bits;
use super::blocks::Mode;
use super::invalid;
use crate::archive::ArchiveError;
use crate::archive::members::CHUNK;

/// The longest row that is read, of 262,144 pixels with four colors. Two
/// rows are held.
pub(super) const LONGEST_ROW: u32 = 1 << 20;
/// More than any difference between two bytes.
const LARGEST_DIFFERENCE: u32 = 1 << 12;
const CONTEXTS: usize = 81 * 4 + 9 * 4 + 4 + 1;

/// What was learned at places whose bytes around them are alike.
#[derive(Clone, Copy)]
struct Context {
    seen: u32,
    /// The sum of the last differences, for the length of the next code.
    differences: u32,
    /// How well each prediction did.
    misses: [u32; 4],
    best: usize,
}

impl Default for Context {
    fn default() -> Self {
        Self {
            seen: 0,
            differences: 4,
            misses: [0; 4],
            best: 0,
        }
    }
}

/// How strong an edge is, from -4 to 4.
fn edge(difference: i32) -> i32 {
    let strength = match difference.abs() {
        0 => 0,
        1..=2 => 1,
        3..=6 => 2,
        7..=20 => 3,
        _ => 4,
    };
    strength * difference.signum()
}

/// The number of bits of twice a difference, with its sign as the lowest.
fn weight(difference: i32) -> u32 {
    let difference = i32::from(difference as i8);
    let value = if difference < 0 {
        -2 * difference - 1
    } else {
        2 * difference
    };
    32 - value.leading_zeros()
}

/// How the bytes of one color are changed with those of the one before it.
#[derive(Clone, Copy)]
enum Relative {
    No,
    Difference,
    /// The difference from 11/16 of the other.
    Part,
}

impl Relative {
    fn base(self, other: u8) -> i32 {
        match self {
            Self::No => 0,
            Self::Difference => i32::from(other) - 128,
            Self::Part => ((i32::from(other) * 11) >> 4) - 128,
        }
    }
}

/// The bytes around the next one: `corner`, `above` and `next_above` in the
/// row above, and `before` in its own row.
#[derive(Clone, Copy)]
struct Around {
    corner: i32,
    above: i32,
    next_above: i32,
    before: i32,
}

impl Around {
    fn context(self) -> usize {
        let context = 81 * edge(self.next_above - self.above)
            + 9 * edge(self.above - self.corner)
            + edge(self.corner - self.before);
        context.unsigned_abs() as usize
    }

    fn predictions(self) -> [i32; 4] {
        [
            self.above,
            self.before,
            (self.above + self.before) >> 1,
            i32::from((self.above + self.before - self.corner) as u8),
        ]
    }
}

impl Context {
    /// Decode the next byte.
    fn next(&mut self, bits: &mut Bits<'_>, around: Around) -> Result<u8, ArchiveError> {
        self.seen += 1;
        let mean = self.differences / self.seen;
        let value = bits.golomb_rice(32 - mean.leading_zeros(), LARGEST_DIFFERENCE)? as i32;
        let difference = if value & 1 == 1 {
            -(value >> 1) - 1
        } else {
            value >> 1
        };
        let predictions = around.predictions();
        let byte = (predictions[self.best] + difference) as u8;
        self.differences += difference.unsigned_abs();
        if self.seen == 128 {
            self.seen /= 2;
            self.differences /= 2;
        }
        for (misses, prediction) in self.misses.iter_mut().zip(predictions) {
            *misses += weight(i32::from(byte) - prediction);
        }
        self.best = (0..4).min_by_key(|&at| self.misses[at]).unwrap_or(0);
        if self.misses.iter().any(|&misses| misses > 127) {
            self.misses = self.misses.map(|misses| misses / 2);
        }
        Ok(byte)
    }
}

pub(super) struct Picture {
    width: usize,
    colors: usize,
    /// For the first color, and for the others.
    contexts: Box<[[Context; CONTEXTS]; 2]>,
    /// The row above and this one, with a place for one more pixel.
    above: Vec<u8>,
    row: Vec<u8>,
}

impl Picture {
    pub fn new(bits: &mut Bits<'_>) -> Result<Self, ArchiveError> {
        let width = bits.golomb_rice(12, LONGEST_ROW)?;
        let colors = bits.golomb_rice(2, LONGEST_ROW)?;
        if width == 0 || colors == 0 || colors > width {
            return Err(invalid("a picture in the data of a file has no size"));
        }
        let (width, colors) = (width as usize, colors as usize);
        Ok(Self {
            width,
            colors,
            contexts: Box::new([[Context::default(); CONTEXTS]; 2]),
            above: vec![0; width + colors],
            row: vec![0; width + colors],
        })
    }

    fn read_row(&mut self, bits: &mut Bits<'_>) -> Result<(), ArchiveError> {
        std::mem::swap(&mut self.above, &mut self.row);
        for color in 0..self.colors {
            let relative = match color {
                0 => Relative::No,
                _ => match bits.read(2)? {
                    0 => Relative::No,
                    1 => Relative::Difference,
                    2 => Relative::Part,
                    _ => return Err(invalid("a color in the data of a file has no meaning")),
                },
            };
            let contexts = &mut self.contexts[usize::from(color > 0)];
            let (above, row) = (&self.above, &mut self.row);
            // The byte of the color before this one, which the first has not.
            let other = |row: &[u8], at: usize| at.checked_sub(1).map_or(0, |at| row[at]);
            let shown = |at: usize| {
                i32::from((i32::from(above[at]) - relative.base(other(above, at))) as u8)
            };
            let start = match relative {
                Relative::No => 0,
                _ => 128,
            };
            let mut around = Around {
                corner: start,
                above: start,
                next_above: shown(color),
                before: start,
            };
            for at in (color..self.width).step_by(self.colors) {
                around.corner = around.above;
                around.above = around.next_above;
                around.next_above = shown(at + self.colors);
                let byte = contexts[around.context()].next(bits, around)?;
                around.before = i32::from(byte);
                row[at] = (i32::from(byte) + relative.base(other(row, at))) as u8;
            }
        }
        Ok(())
    }

    /// Decode rows into `output` until there are `left` more bytes or a good
    /// piece of them, or until the kind of the block changes.
    pub fn read(
        &mut self,
        bits: &mut Bits<'_>,
        left: u64,
        output: &mut Vec<u8>,
    ) -> Result<Option<Mode>, ArchiveError> {
        let start = output.len();
        let left = usize::try_from(left).unwrap_or(usize::MAX);
        while output.len() - start < left.min(CHUNK) {
            if bits.read(1)? == 0 {
                return Mode::read(bits).map(Some);
            }
            self.read_row(bits)?;
            // The last row of a file can be cut off.
            let count = self.width.min(left - (output.len() - start));
            output.extend_from_slice(&self.row[..count]);
        }
        Ok(None)
    }
}
