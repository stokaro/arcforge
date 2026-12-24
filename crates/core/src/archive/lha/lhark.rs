//! LHARK's compression. LHARK writes `-lh7-` in its headers, but its codes
//! are not those of the method that LHA calls `-lh7-`: a copy length and a
//! distance have a class and low bits, as in Deflate, and the block's tables
//! are larger.
//!
//! Ported from the LHARK parts of lhasa's `lib/lk7_decoder.c` and
//! `lib/lh_new_decoder.c`; see `docs/reference/lhasa.md` and
//! `licenses/lhasa-ISC.txt`.
//! Copyright (c) 2011, 2012, Simon Howard. ISC license.

use std::io::{self, Read};

use delharc::LhaError;
use delharc::bitstream::{BitRead, BitStream};
use delharc::error::DecompressionError;
use delharc::statictree::HuffTree;

type Result<T> = std::result::Result<T, LhaError<io::Error>>;

pub(super) const WINDOW: usize = 64 * 1024;

/// Literals, 32 classes of copy lengths and the longest copy.
const COMMANDS: usize = 289;
/// The code that stands for the longest copy.
const LONGEST: u16 = 288;
/// Code lengths of the table that packs the command table.
const TEMP_CODES: usize = 31;
/// The classes whose distances stay inside the window.
const DISTANCES: u16 = 32;
const DISTANCE_BITS: u32 = 6;

pub(super) struct Lhark<R> {
    bits: BitStream<R>,
    commands: HuffTree,
    distances: HuffTree,
    /// Commands left before the next block's tables.
    left: u16,
    window: Box<[u8]>,
    /// Where the next byte goes in the window.
    at: usize,
    /// A copy that did not fit the caller's buffer: where the next byte
    /// comes from in the window, and how many are left.
    copy: (usize, usize),
}

impl<R: Read> Lhark<R> {
    pub fn new(input: R) -> Self {
        Self {
            bits: BitStream::new(input),
            commands: HuffTree::new(),
            distances: HuffTree::new(),
            left: 0,
            window: vec![b' '; WINDOW].into_boxed_slice(),
            at: 0,
            copy: (0, 0),
        }
    }

    pub fn get_ref(&self) -> &R {
        self.bits.get_ref()
    }

    /// Decode exactly `out.len()` bytes.
    pub fn fill_buffer(&mut self, out: &mut [u8]) -> Result<()> {
        let mut done = 0;
        while done < out.len() {
            let (from, count) = self.copy;
            if count > 0 {
                let part = count.min(out.len() - done);
                for (step, byte) in out[done..done + part].iter_mut().enumerate() {
                    *byte = self.window[(from + step) % WINDOW];
                    self.push(*byte);
                }
                self.copy = ((from + part) % WINDOW, count - part);
                done += part;
                continue;
            }
            while self.left == 0 {
                self.begin_block()?;
            }
            self.left -= 1;
            let command = self.commands.read_entry(&mut self.bits)?;
            if let Ok(literal) = u8::try_from(command) {
                out[done] = literal;
                self.push(literal);
                done += 1;
            } else {
                let count = self.copy_length(command)?;
                let distance = self.distance()?;
                self.copy = ((self.at + WINDOW - 1 - distance) % WINDOW, count);
            }
        }
        Ok(())
    }

    fn push(&mut self, byte: u8) {
        self.window[self.at] = byte;
        self.at = (self.at + 1) % WINDOW;
    }

    fn copy_length(&mut self, command: u16) -> Result<usize> {
        Ok(match command {
            ..264 => usize::from(command) - 256 + 3,
            264..LONGEST => {
                let low = u32::from(command - 260) / 4;
                let class = usize::from(4 + command % 4);
                (class << low) + self.bits.read_bits::<usize>(low)? + 3
            }
            _ => 514,
        })
    }

    /// How many bytes lie between the end of the window and the start of the
    /// copy.
    fn distance(&mut self) -> Result<usize> {
        let class = self.distances.read_entry(&mut self.bits)?;
        if class < 4 {
            return Ok(usize::from(class));
        }
        if class >= DISTANCES {
            return Err(DecompressionError::OffsetOverflow.into());
        }
        let low = u32::from(class - 2) / 2;
        Ok((usize::from(2 + class % 2) << low) + self.bits.read_bits::<usize>(low)?)
    }

    fn begin_block(&mut self) -> Result<()> {
        let commands = self.bits.read_bits(16)?;
        self.read_temp_table()?;
        self.read_command_table()?;
        self.read_distance_table()?;
        self.left = commands;
        Ok(())
    }

    /// Three bits, and one more for each 1 that follows a 7.
    fn read_length(&mut self) -> Result<u8> {
        let mut length: u8 = self.bits.read_bits(3)?;
        if length == 7 {
            while self.bits.read_bit()? {
                length = length
                    .checked_add(1)
                    .ok_or(DecompressionError::CodeLengthOverflow)?;
            }
        }
        Ok(length)
    }

    /// The table that packs the command table. It takes the place of the
    /// distance table until that one is read.
    fn read_temp_table(&mut self) -> Result<()> {
        let count: usize = self.bits.read_bits(5)?;
        if count == 0 {
            let only = self.bits.read_bits(5)?;
            self.distances.set_single(only);
            return Ok(());
        }
        let mut lengths = [0; TEMP_CODES];
        let mut at = 0;
        while at < count {
            lengths[at] = self.read_length()?;
            at += 1;
            if at == 3 {
                at += self.bits.read_bits::<usize>(2)?;
            }
        }
        self.distances.build_tree(&lengths[..count])?;
        Ok(())
    }

    fn read_command_table(&mut self) -> Result<()> {
        let count: usize = self.bits.read_bits(9)?;
        if count == 0 {
            let only: u16 = self.bits.read_bits(9)?;
            if usize::from(only) >= COMMANDS {
                return Err(DecompressionError::CommandOverflow.into());
            }
            self.commands.set_single(only);
            return Ok(());
        }
        if count > COMMANDS {
            return Err(DecompressionError::CommandCodeTableOverflow.into());
        }
        let mut lengths = [0; COMMANDS];
        let mut at = 0;
        while at < count {
            match self.distances.read_entry(&mut self.bits)? {
                0 => at += 1,
                1 => at += 3 + self.bits.read_bits::<usize>(4)?,
                2 => at += 20 + self.bits.read_bits::<usize>(9)?,
                code => {
                    lengths[at] = (code - 2) as u8;
                    at += 1;
                }
            }
        }
        self.commands.build_tree(&lengths[..count])?;
        Ok(())
    }

    fn read_distance_table(&mut self) -> Result<()> {
        let count: usize = self.bits.read_bits(DISTANCE_BITS)?;
        if count == 0 {
            let only = self.bits.read_bits(DISTANCE_BITS)?;
            self.distances.set_single(only);
            return Ok(());
        }
        let mut lengths = [0; (1 << DISTANCE_BITS) - 1];
        for length in &mut lengths[..count] {
            *length = self.read_length()?;
        }
        self.distances.build_tree(&lengths[..count])?;
        Ok(())
    }
}
