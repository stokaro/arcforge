//! Blocks with samples of sound, each of which is stored as the difference
//! from what the ones before it suggest. Ported from acefile; see
//! `docs/reference/acefile.md`.

use super::bits::{Bits, Tree};
use super::blocks::Mode;
use super::invalid;
use crate::archive::ArchiveError;
use crate::archive::members::CHUNK;

const LONGEST_CODE: u32 = 10;
/// The first codes are runs of samples that are what was expected.
const RUNS: u16 = 32;
/// The kind of the next block follows.
const MODE: u16 = 256 + RUNS;
const SYMBOLS: usize = MODE as usize + 1;
/// The trees of one channel: two for samples, and one for the sample after a
/// run.
const TREES: usize = 3;

/// How the samples are divided into channels.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum Layout {
    One,
    Two,
    /// Bytes of 16 bits in two channels, where the lower ones, which are
    /// noise, have one channel together.
    LowFirst,
    HighFirst,
}

impl Layout {
    fn channels(self) -> (usize, [usize; 4]) {
        match self {
            Self::One => (1, [0, 0, 0, 0]),
            Self::Two => (2, [0, 1, 0, 1]),
            Self::LowFirst => (3, [0, 1, 0, 2]),
            Self::HighFirst => (3, [1, 0, 2, 0]),
        }
    }
}

/// The number of bits of a difference without its sign.
fn weight(difference: i32) -> i32 {
    8 - (difference as i8).unsigned_abs().leading_zeros() as i32
}

/// What the next symbol of a channel is.
#[derive(Clone, Copy, Debug, Default)]
enum Expect {
    #[default]
    Sample,
    AfterRun,
    /// This many more samples are what was expected, and then one is not.
    Run(u16),
}

#[derive(Default)]
struct Channel {
    expect: Expect,
    /// Whether the differences are large, for which there is a tree.
    average: u32,
    large: bool,
    /// How well the last sample and the prediction did.
    misses: [i32; 2],
    misses_before: [i32; 2],
    factors: [i32; 4],
    deltas: [i32; 4],
    /// What the misses would be with one factor changed: down, then up. The
    /// last is without a change.
    changed: [i32; 9],
    samples: u32,
    last: i32,
}

impl Channel {
    /// The next difference, or `None` when a code says that the block ends.
    fn difference(
        &mut self,
        bits: &mut Bits<'_>,
        trees: &[Tree],
    ) -> Result<Option<u8>, ArchiveError> {
        let value = match self.expect {
            Expect::Run(left) => {
                self.run(left);
                0
            }
            Expect::Sample => {
                let code = trees[usize::from(self.large)].symbol(bits)?;
                match code {
                    0..RUNS => {
                        self.run(code);
                        0
                    }
                    RUNS..MODE => {
                        let value = u32::from(code - RUNS);
                        self.average = ((self.average * 7) >> 3) + value;
                        self.large = self.average > 40;
                        value
                    }
                    _ => return Ok(None),
                }
            }
            Expect::AfterRun => {
                let code = trees[2].symbol(bits)?;
                if code >= MODE {
                    return Ok(None);
                }
                self.expect = Expect::Sample;
                u32::from(code)
            }
        };
        let half = (value >> 1) as u8;
        Ok(Some(if value & 1 == 1 { !half } else { half }))
    }

    /// One sample of a run, after which `left` more follow.
    fn run(&mut self, left: u16) {
        self.expect = match left.checked_sub(1) {
            Some(left) => Expect::Run(left),
            None => Expect::AfterRun,
        };
    }

    fn predicted(&self) -> i32 {
        let sum: i32 = self
            .factors
            .iter()
            .zip(self.deltas)
            .map(|(factor, delta)| factor * delta)
            .sum();
        i32::from(((8 * self.last + sum) >> 3) as u8)
    }

    fn expected(&self) -> i32 {
        if self.misses[0] > self.misses[1] {
            self.last
        } else {
            self.predicted()
        }
    }

    fn learn(&mut self, sample: u8) {
        let sample = i32::from(sample as i8);
        self.samples = self.samples.wrapping_add(1);
        let miss = i32::from((self.predicted() - sample) as i8);
        let pairs = self.changed.as_chunks_mut::<2>().0;
        for (changed, delta) in pairs.iter_mut().zip(self.deltas) {
            changed[0] += (miss * 8 - delta).abs();
            changed[1] += (miss * 8 + delta).abs();
        }
        self.changed[8] += (miss * 8).abs();
        let delta = i32::from((sample - self.last) as i8);
        self.misses[0] += weight(miss);
        self.misses[1] += weight(self.last - sample);
        self.last = sample;
        if self.samples.is_multiple_of(32) {
            // The first of equal ones, so no change comes last.
            let best = (0..9).min_by_key(|&at| self.changed[at]).unwrap_or(8);
            self.changed = [0; 9];
            if let Some(factor) = self.factors.get_mut(best / 2) {
                if best % 2 == 0 {
                    if *factor >= -16 {
                        *factor -= 1;
                    }
                } else if *factor <= 16 {
                    *factor += 1;
                }
            }
            if self.samples.is_multiple_of(256) {
                for (misses, before) in self.misses.iter_mut().zip(&mut self.misses_before) {
                    *misses -= *before;
                    *before = *misses;
                }
            }
        }
        self.deltas = [
            delta,
            delta - self.deltas[0],
            self.deltas[1],
            self.deltas[2],
        ];
    }
}

pub(super) struct Sound {
    layout: Layout,
    channels: Vec<Channel>,
    trees: Vec<Tree>,
    symbols: u32,
}

impl Sound {
    pub fn new(layout: Layout) -> Self {
        let (channels, _) = layout.channels();
        Self {
            layout,
            channels: (0..channels).map(|_| Channel::default()).collect(),
            trees: Vec::new(),
            symbols: 0,
        }
    }

    /// Decode samples into `output` until there are `left` more or a good
    /// piece of them, or until the kind of the block changes. `at` counts the
    /// samples since the block started.
    pub fn read(
        &mut self,
        bits: &mut Bits<'_>,
        at: &mut usize,
        left: u64,
        output: &mut Vec<u8>,
    ) -> Result<Option<Mode>, ArchiveError> {
        let (count, order) = self.layout.channels();
        for _ in 0..left.min(CHUNK as u64) {
            let number = order[*at % 4];
            let channel = &mut self.channels[number];
            if !matches!(channel.expect, Expect::Run(_)) {
                if self.symbols == 0 {
                    self.trees = (0..count * TREES)
                        .map(|_| Tree::read(bits, LONGEST_CODE, SYMBOLS))
                        .collect::<Result<_, _>>()?;
                    self.symbols = bits.read(15)?;
                    if self.symbols == 0 {
                        return Err(invalid("a block in the data of a file is empty"));
                    }
                }
                self.symbols -= 1;
            }
            let trees = &self.trees[number * TREES..][..TREES];
            let Some(difference) = channel.difference(bits, trees)? else {
                return Mode::read(bits).map(Some);
            };
            let sample = difference.wrapping_add(channel.expected() as u8);
            channel.learn(sample);
            output.push(sample);
            *at += 1;
        }
        Ok(None)
    }
}
