//! The data of one file: stored, in matches alone (ACE 1), or in blocks of
//! several kinds (ACE 2). Ported from acefile; see
//! `docs/reference/acefile.md`, which also says where ACE 2.0 showed that
//! the original is wrong.

use std::io::Read;

use super::bits::{Bits, Tree};
use super::invalid;
use super::lz77::{Dictionary, Matches};
use super::picture::Picture;
use super::sound::{Layout, Sound};
use crate::archive::ArchiveError;
use crate::archive::members::CHUNK;
use crate::archive::members::window::Sink;

pub(super) const STORED: u8 = 0;
pub(super) const BLOCKED: u8 = 2;

/// Codes of comments are as long as those of files.
const COMMENT_CODE: u32 = 11;
const COMMENT_SYMBOLS: usize = 284;

/// What the bytes of a block are.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum Mode {
    Matches,
    /// Differences between bytes, in planes of every `distance`th byte.
    Delta {
        distance: usize,
        length: usize,
    },
    /// Code of a program, with the targets of its calls made absolute. Those
    /// of `E8` have 32 bits when it is `wide`.
    Program {
        wide: bool,
    },
    Sound(Layout),
    Picture,
}

impl Mode {
    pub fn read(bits: &mut Bits<'_>) -> Result<Self, ArchiveError> {
        Ok(match bits.read(8)? {
            0 => Self::Matches,
            1 => {
                let distance = bits.read(8)? as usize;
                let length = bits.read(17)? as usize;
                if distance == 0 || length == 0 {
                    return Err(invalid("a block in the data of a file has no size"));
                }
                Self::Delta { distance, length }
            }
            2 => Self::Program {
                wide: bits.read(8)? != 0,
            },
            3 => Self::Sound(Layout::One),
            4 => Self::Sound(Layout::Two),
            5 => Self::Sound(Layout::LowFirst),
            6 => Self::Sound(Layout::HighFirst),
            7 => Self::Picture,
            other => {
                return Err(invalid(format_args!(
                    "the data of a file has a block of kind {other}, which is not known"
                )));
            }
        })
    }
}

/// Passes the bytes of a file on, and undoes what ACE did to the calls in
/// programs.
struct Output<'a> {
    sink: Sink<'a>,
    /// What was not passed on yet. It starts at byte `at` of the file.
    bytes: Vec<u8>,
    at: u64,
    size: u64,
}

impl Output<'_> {
    fn left(&self) -> u64 {
        self.size - self.at - self.bytes.len() as u64
    }

    fn send(&mut self, count: usize) -> Result<(), ArchiveError> {
        for piece in self.bytes[..count].chunks(CHUNK) {
            (self.sink)(piece)?;
        }
        self.bytes.drain(..count);
        self.at += count as u64;
        Ok(())
    }

    fn send_all(&mut self) -> Result<(), ArchiveError> {
        self.send(self.bytes.len())
    }

    /// Pass the code of a program on. A call with fewer than four bytes after
    /// it stays for the next block.
    fn send_code(&mut self, wide: bool) -> Result<(), ArchiveError> {
        let mut at = 0;
        while let Some(skip) = self.bytes[at..]
            .iter()
            .position(|byte| matches!(byte, 0xE8 | 0xE9))
        {
            at += skip;
            if at + 4 >= self.bytes.len() {
                return self.send(at);
            }
            let place = (self.at + at as u64) as u32;
            if wide && self.bytes[at] == 0xE8 {
                let target = self.bytes[at + 1..at + 5].iter().rev();
                let target = target.fold(0, |value, &byte| value << 8 | u32::from(byte));
                let target = target.wrapping_sub(place).to_le_bytes();
                self.bytes[at + 1..at + 5].copy_from_slice(&target);
                at += 5;
            } else {
                let target = u16::from_le_bytes([self.bytes[at + 1], self.bytes[at + 2]]);
                let target = target.wrapping_sub(place as u16).to_le_bytes();
                self.bytes[at + 1..at + 3].copy_from_slice(&target);
                at += 3;
            }
        }
        self.send_all()
    }
}

/// Put the planes of a delta block back together. The first planes are one
/// byte longer when they are not equal.
fn join_planes(planes: &[u8], distance: usize, output: &mut Vec<u8>) {
    let (length, longer) = (planes.len() / distance, planes.len() % distance);
    let start = |plane: usize| plane * length + plane.min(longer);
    for at in 0..planes.len().div_ceil(distance) {
        let count = if at < length { distance } else { longer };
        output.extend((0..count).map(|plane| planes[start(plane) + at]));
    }
}

/// Unpack `size` bytes from `input`, and give them to `sink`. What the file
/// has goes into `dictionary`, for the files after it in a solid archive.
pub(super) fn unpack(
    method: u8,
    input: &mut dyn Read,
    size: u64,
    dictionary: &mut Dictionary,
    sink: Sink<'_>,
) -> Result<(), ArchiveError> {
    if size == 0 {
        return Ok(());
    }
    match method {
        STORED => copy(input, size, dictionary, sink),
        _ => unpack_blocks(method == BLOCKED, input, size, dictionary, sink),
    }
}

fn copy(
    input: &mut dyn Read,
    size: u64,
    dictionary: &mut Dictionary,
    sink: Sink<'_>,
) -> Result<(), ArchiveError> {
    let mut chunk = vec![0; CHUNK];
    let mut left = size;
    while left > 0 {
        let count = usize::try_from(left).map_or(CHUNK, |left| left.min(CHUNK));
        input.read_exact(&mut chunk[..count]).map_err(|error| {
            if error.kind() == std::io::ErrorKind::UnexpectedEof {
                invalid("the data of a file is cut short")
            } else {
                error.into()
            }
        })?;
        dictionary.extend(&chunk[..count]);
        sink(&chunk[..count])?;
        left -= count as u64;
    }
    Ok(())
}

fn unpack_blocks(
    kinds: bool,
    input: &mut dyn Read,
    size: u64,
    dictionary: &mut Dictionary,
    sink: Sink<'_>,
) -> Result<(), ArchiveError> {
    let mut bits = Bits::new(input);
    let bits = &mut bits;
    let mut matches = Matches::default();
    let mut output = Output {
        sink,
        bytes: Vec::with_capacity(CHUNK),
        at: 0,
        size,
    };
    let mut mode = Mode::Matches;
    let mut sound = None;
    let mut picture = None;
    let mut samples = 0;
    let mut last = 0_u8;
    let mut planes = Vec::new();
    while output.left() > 0 {
        let left = output.left();
        if !matches!(mode, Mode::Program { .. }) {
            output.send_all()?;
        }
        let start = output.bytes.len();
        let next = match mode {
            Mode::Matches | Mode::Program { .. } => {
                matches.read(bits, dictionary, left, &mut output.bytes)?
            }
            Mode::Delta { distance, length } => {
                planes.clear();
                let mut next = None;
                while planes.len() < length {
                    let more = (length - planes.len()) as u64;
                    let found = matches.read(bits, dictionary, more, &mut planes)?;
                    if found.is_some() && next.is_some() {
                        return Err(invalid("a block in the data of a file has two ends"));
                    }
                    next = next.or(found);
                    if planes.is_empty() && next.is_some() {
                        break;
                    }
                    // The rest of the file can be shorter than the block
                    // before when another kind follows.
                    if length as u64 > left {
                        return Err(invalid("the data of a file is longer than its size"));
                    }
                }
                for byte in &mut planes {
                    last = last.wrapping_add(*byte);
                    *byte = last;
                }
                join_planes(&planes, distance, &mut output.bytes);
                next
            }
            Mode::Sound(layout) => {
                let sound = sound.get_or_insert_with(|| Sound::new(layout));
                let next = sound.read(bits, &mut samples, left, &mut output.bytes)?;
                dictionary.extend(&output.bytes[start..]);
                next
            }
            Mode::Picture => {
                let picture = match &mut picture {
                    Some(picture) => picture,
                    none => none.insert(Picture::new(bits)?),
                };
                let next = picture.read(bits, left, &mut output.bytes)?;
                dictionary.extend(&output.bytes[start..]);
                next
            }
        };
        match mode {
            Mode::Program { wide } => output.send_code(wide)?,
            _ => output.send_all()?,
        }
        let Some(next) = next else { continue };
        if !kinds {
            return Err(invalid("the data of an ACE 1 file has a block of ACE 2"));
        }
        // A block of the same kind goes on with what was learned.
        if std::mem::discriminant(&next) != std::mem::discriminant(&mode) || {
            matches!((next, mode), (Mode::Sound(next), Mode::Sound(mode)) if next != mode)
        } {
            sound = None;
            picture = None;
        }
        samples = 0;
        mode = next;
    }
    output.send_all()
}

/// Unpack a comment, whose matches repeat what followed the last place with
/// the same sum of two bytes.
pub(super) fn comment(mut packed: &[u8]) -> Result<Vec<u8>, ArchiveError> {
    let mut bits = Bits::new(&mut packed);
    let size = bits.read(15)? as usize;
    let tree = Tree::read(&mut bits, COMMENT_CODE, COMMENT_SYMBOLS)?;
    let mut comment: Vec<u8> = Vec::with_capacity(size);
    let mut places = [0; 511];
    while comment.len() < size {
        let mut from = 0;
        if let [.., one, two] = comment[..] {
            let place = &mut places[usize::from(one) + usize::from(two)];
            from = std::mem::replace(place, comment.len());
        }
        let symbol = usize::from(tree.symbol(&mut bits)?);
        if let Ok(byte) = u8::try_from(symbol) {
            comment.push(byte);
            continue;
        }
        for at in from..from + symbol - 254 {
            let Some(&byte) = comment.get(at) else {
                return Err(invalid("a comment refers to bytes that it does not have"));
            };
            comment.push(byte);
        }
    }
    comment.truncate(size);
    Ok(comment)
}
