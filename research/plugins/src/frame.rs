//! Frames: how control messages and bytes share a worker's pipes.
//!
//! Each direction starts with [`PREAMBLE`], which fixes the framing. Then
//! frames follow: a length (u32, little endian) that counts what comes after
//! it, a kind byte, and the body. A control frame's body is one JSON object.
//! A data frame's body is a stream number and an offset (u64 each, little
//! endian) and at least one byte.

/// The first bytes of each direction. A program that is not a worker and
/// prints something else fails here.
pub const PREAMBLE: &[u8; 8] = b"AFPROV1\n";
/// The longest JSON text of a control frame.
pub const MAX_CONTROL: usize = 256 * 1024;
/// The most bytes one data frame carries.
pub const MAX_DATA: usize = 256 * 1024;

const CONTROL: u8 = 1;
const DATA: u8 = 2;
const DATA_HEADER: usize = 16;

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum Frame {
    Control(Vec<u8>),
    Data {
        stream: u64,
        offset: u64,
        bytes: Vec<u8>,
    },
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum FrameError {
    /// The first bytes are not the preamble.
    NotAWorker(Vec<u8>),
    UnknownKind(u8),
    Empty,
    TooLong {
        length: usize,
        limit: usize,
    },
    /// The output ended inside a frame, or before the preamble.
    Truncated {
        missing: usize,
    },
}

impl std::fmt::Display for FrameError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::NotAWorker(start) => write!(
                f,
                "its output starts with \"{}\" and not with the protocol's first bytes",
                start.escape_ascii()
            ),
            Self::UnknownKind(kind) => write!(f, "a frame has the unknown kind {kind}"),
            Self::Empty => f.write_str("a frame is empty"),
            Self::TooLong { length, limit } => {
                write!(
                    f,
                    "a frame has {length} bytes, more than the {limit} allowed"
                )
            }
            Self::Truncated { missing } => {
                write!(
                    f,
                    "its output ended {missing} bytes before the end of a frame"
                )
            }
        }
    }
}

/// Takes a direction apart, however its bytes arrive. A length is checked
/// before anything is kept for it, so the buffer stays under one frame and
/// one read.
#[derive(Default)]
pub struct Decoder {
    buffer: Vec<u8>,
    used: usize,
    greeted: bool,
}

impl Decoder {
    pub fn push(&mut self, bytes: &[u8]) {
        self.buffer.drain(..self.used);
        self.used = 0;
        self.buffer.extend_from_slice(bytes);
    }

    /// The next whole frame, or `None` until more bytes come.
    pub fn frame(&mut self) -> Result<Option<Frame>, FrameError> {
        if !self.greeted {
            let waiting = &self.buffer[self.used..];
            let seen = waiting.len().min(PREAMBLE.len());
            if waiting[..seen] != PREAMBLE[..seen] {
                let shown = waiting.len().min(40);
                return Err(FrameError::NotAWorker(waiting[..shown].to_vec()));
            }
            if seen < PREAMBLE.len() {
                return Ok(None);
            }
            self.used += seen;
            self.greeted = true;
        }
        let waiting = &self.buffer[self.used..];
        let Some((header, rest)) = waiting.split_at_checked(5) else {
            return Ok(None);
        };
        let length = u32::from_le_bytes([header[0], header[1], header[2], header[3]]) as usize;
        let body = length.checked_sub(1).ok_or(FrameError::Empty)?;
        let (least, limit) = match header[4] {
            CONTROL => (1, MAX_CONTROL),
            DATA => (DATA_HEADER + 1, DATA_HEADER + MAX_DATA),
            kind => return Err(FrameError::UnknownKind(kind)),
        };
        if body < least {
            return Err(FrameError::Empty);
        }
        if body > limit {
            return Err(FrameError::TooLong {
                length: body,
                limit,
            });
        }
        let Some(body) = rest.get(..body) else {
            return Ok(None);
        };
        let frame = if header[4] == CONTROL {
            Frame::Control(body.to_vec())
        } else {
            let number = |at: usize| {
                let mut bytes = [0; 8];
                bytes.copy_from_slice(&body[at..at + 8]);
                u64::from_le_bytes(bytes)
            };
            Frame::Data {
                stream: number(0),
                offset: number(8),
                bytes: body[DATA_HEADER..].to_vec(),
            }
        };
        self.used += 5 + body.len();
        Ok(Some(frame))
    }

    /// Check that the output ended between two frames.
    pub fn finish(&self) -> Result<(), FrameError> {
        let waiting = &self.buffer[self.used..];
        if !self.greeted {
            return Err(FrameError::Truncated {
                missing: PREAMBLE.len() - waiting.len().min(PREAMBLE.len()),
            });
        }
        if waiting.is_empty() {
            return Ok(());
        }
        let missing = match waiting.split_at_checked(4) {
            Some((length, rest)) => {
                let length = u32::from_le_bytes([length[0], length[1], length[2], length[3]]);
                (length as usize).saturating_sub(rest.len())
            }
            None => 5 - waiting.len(),
        };
        Err(FrameError::Truncated { missing })
    }
}

pub fn control(json: &[u8]) -> Vec<u8> {
    let mut frame = Vec::with_capacity(json.len() + 5);
    frame.extend_from_slice(&(json.len() as u32 + 1).to_le_bytes());
    frame.push(CONTROL);
    frame.extend_from_slice(json);
    frame
}

pub fn data(stream: u64, offset: u64, bytes: &[u8]) -> Vec<u8> {
    let mut frame = Vec::with_capacity(bytes.len() + 5 + DATA_HEADER);
    frame.extend_from_slice(&((DATA_HEADER + bytes.len()) as u32 + 1).to_le_bytes());
    frame.push(DATA);
    frame.extend_from_slice(&stream.to_le_bytes());
    frame.extend_from_slice(&offset.to_le_bytes());
    frame.extend_from_slice(bytes);
    frame
}
