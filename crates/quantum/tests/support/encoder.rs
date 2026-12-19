//! A Quantum encoder for tests and fixtures only. ArcForge does not create
//! Quantum data; this writes the streams the decoder is checked with, and
//! every fixture it writes is also read by cabextract, 7-Zip and
//! expand.exe (see docs/cab.md).
//!
//! It mirrors the decoder: the same models and the same 16-bit arithmetic,
//! as an encoder with bit-plus-follow output. The decoder reads 16 bits
//! ahead of the encoder and reads a match's extra bits from the stream
//! directly, so the encoder keeps the arithmetic bits and the extra bits
//! apart and merges them when a frame ends: extra bits read after `n`
//! renormalizing shifts follow the first `16 + n` arithmetic bits.

#![allow(dead_code)]

pub const FRAME_SIZE: usize = 32 * 1024;

/// One step of the decoded data.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Token {
    Literal(u8),
    /// `length` bytes from `offset` bytes back; 3 to 259 bytes.
    Match {
        length: u32,
        offset: u32,
    },
}

#[derive(Clone, Copy, Debug)]
struct Slot {
    base: u32,
    extra: u8,
}

fn position_slots() -> Vec<Slot> {
    let mut slots = Vec::new();
    let mut base = 0;
    for slot in 0..42_u32 {
        let extra = if slot < 4 { 0 } else { (slot / 2 - 1) as u8 };
        slots.push(Slot { base, extra });
        base += 1 << extra;
    }
    slots
}

fn length_slots() -> Vec<Slot> {
    let mut slots = Vec::new();
    let mut base = 0;
    for slot in 0..27_u32 {
        let extra = match slot {
            0..=5 | 26 => 0,
            _ => ((slot - 2) / 4) as u8,
        };
        slots.push(Slot { base, extra });
        base += 1 << extra;
    }
    slots
}

fn slot_of(slots: &[Slot], value: u32) -> usize {
    slots
        .iter()
        .rposition(|slot| slot.base <= value)
        .expect("every value has a slot")
}

/// The number of position slots for a window of 2^`bits` bytes.
pub fn window_slots(bits: u8) -> usize {
    20 + 2 * (usize::from(bits) - 10)
}

#[derive(Clone, Debug)]
struct Model {
    symbols: Vec<u16>,
    cumulative: Vec<u16>,
    halvings: u8,
}

impl Model {
    fn new(first: u16, entries: usize) -> Self {
        Self {
            symbols: (0..entries as u16).map(|index| first + index).collect(),
            cumulative: (0..=entries as u16).rev().collect(),
            halvings: 4,
        }
    }

    fn entries(&self) -> usize {
        self.symbols.len()
    }

    fn index_of(&self, symbol: u16) -> usize {
        self.symbols
            .iter()
            .position(|&own| own == symbol)
            .unwrap_or_else(|| panic!("symbol {symbol} is not in the model"))
    }

    fn update(&mut self, index: usize) {
        for value in &mut self.cumulative[..=index] {
            *value += 8;
        }
        if self.cumulative[0] <= 3800 {
            return;
        }
        let entries = self.entries();
        self.halvings -= 1;
        if self.halvings > 0 {
            for index in (0..entries).rev() {
                let halved = self.cumulative[index] / 2;
                let after = self.cumulative[index + 1];
                self.cumulative[index] = if halved <= after { after + 1 } else { halved };
            }
            return;
        }
        self.halvings = 50;
        // Halved rounding up, then an exchange sort: cabextract and 7-Zip
        // reject cabinets that round down or sort by selection.
        let mut frequencies: Vec<u16> = (0..entries)
            .map(|index| (self.cumulative[index] - self.cumulative[index + 1]).div_ceil(2))
            .collect();
        for index in 0..entries {
            for later in index + 1..entries {
                if frequencies[index] < frequencies[later] {
                    frequencies.swap(index, later);
                    self.symbols.swap(index, later);
                }
            }
        }
        for index in (0..entries).rev() {
            self.cumulative[index] = self.cumulative[index + 1] + frequencies[index];
        }
    }
}

struct Models {
    selector: Model,
    literals: Vec<Model>,
    short3: Model,
    short4: Model,
    long_position: Model,
    long_length: Model,
}

impl Models {
    fn new(window_bits: u8) -> Self {
        let slots = window_slots(window_bits);
        Self {
            selector: Model::new(0, 7),
            literals: (0..4).map(|model| Model::new(model * 64, 64)).collect(),
            short3: Model::new(0, slots.min(24)),
            short4: Model::new(0, slots.min(36)),
            long_position: Model::new(0, slots),
            long_length: Model::new(0, 27),
        }
    }
}

/// The arithmetic encoder of one frame.
struct Frame {
    low: u32,
    high: u32,
    follow: u32,
    /// The arithmetic bits, in order.
    arithmetic: Vec<bool>,
    /// Renormalizing shifts so far: the arithmetic bits the decoder has
    /// read are 16 more.
    shifts: usize,
    /// Extra bits, each after the first `at` arithmetic bits.
    extra: Vec<(usize, bool)>,
}

impl Frame {
    fn new() -> Self {
        Self {
            low: 0,
            high: 0xffff,
            follow: 0,
            arithmetic: Vec::new(),
            shifts: 0,
            extra: Vec::new(),
        }
    }

    fn emit(&mut self, bit: bool) {
        self.arithmetic.push(bit);
        for _ in 0..self.follow {
            self.arithmetic.push(!bit);
        }
        self.follow = 0;
    }

    fn encode(&mut self, model: &mut Model, symbol: u16) {
        let index = model.index_of(symbol);
        let total = u32::from(model.cumulative[0]);
        let range = self.high - self.low + 1;
        let upper = u32::from(model.cumulative[index]);
        let lower = u32::from(model.cumulative[index + 1]);
        self.high = self.low + upper * range / total - 1;
        self.low += lower * range / total;
        loop {
            if (self.low ^ self.high) & 0x8000 == 0 {
                self.emit(self.low & 0x8000 != 0);
            } else if self.low & 0x4000 != 0 && self.high & 0x4000 == 0 {
                self.follow += 1;
                self.low &= 0x3fff;
                self.high |= 0x4000;
            } else {
                break;
            }
            self.low = (self.low << 1) & 0xffff;
            self.high = ((self.high << 1) | 1) & 0xffff;
            self.shifts += 1;
        }
        model.update(index);
    }

    fn raw(&mut self, value: u32, count: u8) {
        for bit in (0..count).rev() {
            self.extra.push((16 + self.shifts, value >> bit & 1 != 0));
        }
    }

    /// End the frame: a code inside the final range, then the bits in
    /// order, padded with zeros to a whole byte.
    fn finish(mut self) -> Vec<u8> {
        // The ends straddle the middle, so the middle itself is in the
        // range: a 1, any underflow bits as 0s, and zeros after it.
        self.emit(true);
        // The decoder has read 16 bits past the last shift, and the frame
        // holds them, as zeros. cabextract reads the next frame from the
        // byte after them, and 7-Zip reads two bits more and refuses a frame
        // that goes on past the byte holding them.
        let needed = 16 + self.shifts + 2;
        while self.arithmetic.len() < needed {
            self.arithmetic.push(false);
        }
        let mut stream = Vec::with_capacity(self.arithmetic.len() + self.extra.len());
        let mut extra = self.extra.iter().peekable();
        for (index, &bit) in self.arithmetic.iter().enumerate() {
            while let Some(&&(at, value)) = extra.peek() {
                if at != index {
                    break;
                }
                stream.push(value);
                extra.next();
            }
            stream.push(bit);
        }
        stream.extend(extra.map(|&(_, value)| value));
        let mut bytes = vec![0_u8; stream.len().div_ceil(8)];
        for (index, bit) in stream.into_iter().enumerate() {
            if bit {
                bytes[index / 8] |= 0x80 >> (index % 8);
            }
        }
        bytes
    }
}

/// One encoded frame: its data and the size it decodes to.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Encoded {
    pub data: Vec<u8>,
    pub size: usize,
}

/// Encode `tokens` as the frames of one folder with a window of
/// 2^`window_bits` bytes. No token may cross a 32 KiB boundary of the
/// output; [`tokenize`] and [`random_tokens`] give such tokens.
pub fn encode(window_bits: u8, tokens: &[Token]) -> Vec<Encoded> {
    let positions = position_slots();
    let lengths = length_slots();
    let mut models = Models::new(window_bits);
    let mut frames = Vec::new();
    let mut frame = Frame::new();
    let mut size = 0;
    for token in tokens {
        match *token {
            Token::Literal(byte) => {
                let model = usize::from(byte / 64);
                frame.encode(&mut models.selector, model as u16);
                frame.encode(&mut models.literals[model], u16::from(byte));
                size += 1;
            }
            Token::Match { length, offset } => {
                let position = slot_of(&positions, offset - 1);
                let model = match length {
                    3 => {
                        frame.encode(&mut models.selector, 4);
                        &mut models.short3
                    }
                    4 => {
                        frame.encode(&mut models.selector, 5);
                        &mut models.short4
                    }
                    _ => {
                        frame.encode(&mut models.selector, 6);
                        let slot = slot_of(&lengths, length - 5);
                        frame.encode(&mut models.long_length, slot as u16);
                        frame.raw(length - 5 - lengths[slot].base, lengths[slot].extra);
                        &mut models.long_position
                    }
                };
                assert!(
                    position < model.entries(),
                    "offset {offset} for length {length}"
                );
                frame.encode(model, position as u16);
                frame.raw(
                    offset - 1 - positions[position].base,
                    positions[position].extra,
                );
                size += length as usize;
            }
        }
        assert!(size <= FRAME_SIZE, "a token crosses a frame");
        if size == FRAME_SIZE {
            frames.push(Encoded {
                data: std::mem::replace(&mut frame, Frame::new()).finish(),
                size,
            });
            size = 0;
        }
    }
    if size > 0 {
        frames.push(Encoded {
            data: frame.finish(),
            size,
        });
    }
    frames
}

/// The largest offset a match of `length` bytes can take in a window of
/// 2^`window_bits` bytes.
pub fn max_offset(window_bits: u8, length: u32) -> u32 {
    let slots = match length {
        3 => window_slots(window_bits).min(24),
        4 => window_slots(window_bits).min(36),
        _ => window_slots(window_bits),
    };
    let last = position_slots()[slots - 1];
    last.base + (1 << last.extra)
}

/// Greedy matches over `data`, the decoded data of one folder, in a window
/// of 2^`window_bits` bytes: the longest of a few earlier places with the
/// same next three bytes.
pub fn tokenize(data: &[u8], window_bits: u8) -> Vec<Token> {
    const CHAIN: usize = 48;
    let mut heads = std::collections::HashMap::<[u8; 3], Vec<usize>>::new();
    let mut tokens = Vec::new();
    let mut at = 0;
    while at < data.len() {
        let frame_left = FRAME_SIZE - at % FRAME_SIZE;
        let mut best = (0_u32, 0_u32);
        if at + 3 <= data.len() && frame_left >= 3 {
            let key = [data[at], data[at + 1], data[at + 2]];
            if let Some(places) = heads.get(&key) {
                for &place in places.iter().rev().take(CHAIN) {
                    let offset = (at - place) as u32;
                    let longest = (data.len() - at).min(frame_left).min(259);
                    let mut length = 0;
                    while length < longest && data[place + length] == data[at + length] {
                        length += 1;
                    }
                    let length = length as u32;
                    // Matches of 3 and 4 bytes reach less far than longer ones.
                    if length >= 3
                        && offset <= max_offset(window_bits, length.min(5))
                        && length > best.0
                    {
                        best = (length, offset);
                    }
                }
            }
        }
        let step = if best.0 >= 3 {
            tokens.push(Token::Match {
                length: best.0,
                offset: best.1,
            });
            best.0 as usize
        } else {
            tokens.push(Token::Literal(data[at]));
            1
        };
        for index in at..at + step {
            if index + 3 <= data.len() {
                let places = heads
                    .entry([data[index], data[index + 1], data[index + 2]])
                    .or_default();
                places.push(index);
                if places.len() > 4 * CHAIN {
                    places.drain(..places.len() - CHAIN);
                }
            }
        }
        at += step;
    }
    tokens
}

/// A small deterministic generator (SplitMix64).
pub struct Random(pub u64);

impl Random {
    pub fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut value = self.0;
        value = (value ^ (value >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        value = (value ^ (value >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        value ^ (value >> 31)
    }

    pub fn below(&mut self, limit: u64) -> u64 {
        self.next() % limit
    }
}

/// Tokens chosen at random to reach every selector, every slot the window
/// allows and every length, with the data they decode to. `size` bytes in
/// all; `literals` of every hundred tokens are literals.
pub fn random_tokens(
    random: &mut Random,
    window_bits: u8,
    size: usize,
    literals: u64,
) -> (Vec<Token>, Vec<u8>) {
    let positions = position_slots();
    let mut tokens = Vec::new();
    let mut data: Vec<u8> = Vec::with_capacity(size);
    while data.len() < size {
        let frame_left = (FRAME_SIZE - data.len() % FRAME_SIZE).min(size - data.len());
        if data.is_empty() || frame_left < 3 || random.below(100) < literals {
            // Bytes from all four literal models, more of the low ones.
            let byte = match random.below(4) {
                0 => random.below(256) as u8,
                1 => random.below(64) as u8,
                _ => b'a' + random.below(8) as u8,
            };
            tokens.push(Token::Literal(byte));
            data.push(byte);
            continue;
        }
        // Short matches only reach so far: a fifth of each, so that long
        // matches make most of the data.
        let length = match random.below(5) {
            0 => 3,
            1 => 4,
            _ => 5 + random.below(255) as u32,
        }
        .min(frame_left as u32);
        let reach = (data.len() as u32).min(max_offset(window_bits, length));
        let slots = slot_of(&positions, reach - 1) + 1;
        let slot = positions[random.below(slots as u64) as usize];
        let span = (1_u64 << slot.extra).min(u64::from(reach - slot.base));
        let offset = slot.base + random.below(span) as u32 + 1;
        tokens.push(Token::Match { length, offset });
        let from = data.len() - offset as usize;
        for index in 0..length as usize {
            let byte = data[from + index];
            data.push(byte);
        }
    }
    (tokens, data)
}

/// The slots `tokens` use: the position slots of matches of 3, 4 and more
/// bytes, and the length slots of the longer ones.
pub fn slots_used(tokens: &[Token]) -> [std::collections::BTreeSet<usize>; 4] {
    let positions = position_slots();
    let lengths = length_slots();
    let mut used: [std::collections::BTreeSet<usize>; 4] = Default::default();
    for token in tokens {
        if let Token::Match { length, offset } = *token {
            let position = slot_of(&positions, offset - 1);
            match length {
                3 => used[0].insert(position),
                4 => used[1].insert(position),
                _ => {
                    used[3].insert(slot_of(&lengths, length - 5));
                    used[2].insert(position)
                }
            };
        }
    }
    used
}

/// The data `tokens` decode to.
pub fn decode_tokens(tokens: &[Token]) -> Vec<u8> {
    let mut data = Vec::new();
    for token in tokens {
        match *token {
            Token::Literal(byte) => data.push(byte),
            Token::Match { length, offset } => {
                let from = data.len() - offset as usize;
                for index in 0..length as usize {
                    data.push(data[from + index]);
                }
            }
        }
    }
    data
}
