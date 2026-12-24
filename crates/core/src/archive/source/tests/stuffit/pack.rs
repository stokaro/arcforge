//! StuffIt archives for the tests. No program that writes them runs on the
//! test systems, so both containers and every method are written here from
//! the description in unretro 0.3.0, apart from the reader under test.
use std::collections::HashMap;

pub(super) fn crc(bytes: &[u8]) -> u16 {
    bytes.iter().fold(0, |mut crc: u16, &byte| {
        crc ^= u16::from(byte);
        for _ in 0..8 {
            crc = (crc >> 1) ^ if crc & 1 != 0 { 0xa001 } else { 0 };
        }
        crc
    })
}

/// One fork as it is in an archive.
#[derive(Clone, Default)]
pub(super) struct Fork {
    pub method: u8,
    pub size: u32,
    pub crc: u16,
    pub packed: Vec<u8>,
}

impl Fork {
    pub fn stored(bytes: &[u8]) -> Self {
        Self::packed(0, bytes, bytes.to_vec())
    }
    pub fn packed(method: u8, bytes: &[u8], packed: Vec<u8>) -> Self {
        Self {
            method,
            size: bytes.len() as u32,
            crc: crc(bytes),
            packed,
        }
    }
    /// `bytes` packed with a method that ArcForge reads.
    pub fn with(method: u8, bytes: &[u8]) -> Self {
        let packed = match method {
            0 => bytes.to_vec(),
            1 => runs(bytes),
            2 => lzw(bytes),
            3 => huffman(bytes),
            13 => lz(bytes),
            14 => miniz_oxide::deflate::compress_to_vec(bytes, 6),
            15 => arsenic(bytes),
            _ => unreachable!(),
        };
        let mut fork = Self::packed(method, bytes, packed);
        if method == 15 {
            // The CRC-32 inside the data replaces this one.
            fork.crc = 0;
        }
        fork
    }
}

/// A file, or a folder with its items.
#[derive(Clone, Default)]
pub(super) struct Item {
    pub name: Vec<u8>,
    pub data: Fork,
    pub resource: Fork,
    pub flags: u16,
    pub comment: Vec<u8>,
    pub folder: Option<Vec<Item>>,
}

pub(super) const DATE: u32 = 0xb851_5fad;

pub(super) fn file(name: &str, data: Fork, resource: Fork) -> Item {
    Item {
        name: name.as_bytes().to_vec(),
        data,
        resource,
        flags: 0x0100,
        ..Item::default()
    }
}

pub(super) fn folder(name: &str, items: Vec<Item>) -> Item {
    Item {
        name: name.as_bytes().to_vec(),
        folder: Some(items),
        ..Item::default()
    }
}

fn put(bytes: &mut [u8], at: usize, value: &[u8]) {
    bytes[at..at + value.len()].copy_from_slice(value);
}

/// Store the checksum of `bytes` in them, with its own two bytes as zero.
pub(super) fn seal(bytes: &mut [u8], at: usize) {
    put(bytes, at, &[0, 0]);
    let sum = crc(bytes);
    put(bytes, at, &sum.to_be_bytes());
}

fn classic_record(methods: [u8; 2], item: &Item) -> Vec<u8> {
    let mut record = vec![0; 112];
    put(&mut record, 0, &methods);
    record[2] = item.name.len() as u8;
    put(&mut record, 3, &item.name);
    let sum = crc(&record[2..34]);
    put(&mut record, 34, &sum.to_be_bytes());
    if item.folder.is_none() {
        put(&mut record, 66, b"TEXTttxt");
    }
    put(&mut record, 74, &item.flags.to_be_bytes());
    put(&mut record, 76, &DATE.to_be_bytes());
    put(&mut record, 80, &DATE.to_be_bytes());
    for (at, fork) in [(0, &item.resource), (1, &item.data)] {
        put(&mut record, 84 + 4 * at, &fork.size.to_be_bytes());
        let packed = fork.packed.len() as u32;
        put(&mut record, 92 + 4 * at, &packed.to_be_bytes());
        put(&mut record, 100 + 2 * at, &fork.crc.to_be_bytes());
    }
    let sum = crc(&record[..110]);
    put(&mut record, 110, &sum.to_be_bytes());
    record
}

/// An archive as StuffIt 1.5 to 4.5 writes it.
pub(super) fn classic(items: &[Item]) -> Vec<u8> {
    fn add(archive: &mut Vec<u8>, items: &[Item]) {
        for item in items {
            if let Some(items) = &item.folder {
                archive.extend(classic_record([0x20; 2], item));
                add(archive, items);
                archive.extend(classic_record([0x21; 2], item));
            } else {
                let methods = [item.resource.method, item.data.method];
                archive.extend(classic_record(methods, item));
                archive.extend(&item.resource.packed);
                archive.extend(&item.data.packed);
            }
        }
    }
    let mut archive = b"SIT!\0\0\0\0\0\0rLau\x02\0\0\0\0\x16\0\0".to_vec();
    put(&mut archive, 4, &(items.len() as u16).to_be_bytes());
    add(&mut archive, items);
    let length = archive.len() as u32;
    put(&mut archive, 6, &length.to_be_bytes());
    archive
}

/// Write the declared length of a classic archive that was changed, and the
/// checksum of the record at `at`.
pub(super) fn reseal_record(archive: &mut [u8], at: usize) {
    let sum = crc(&archive[at..at + 110]);
    put(archive, at + 110, &sum.to_be_bytes());
}

/// The links of one entry of StuffIt 5: before, after and the folder.
type Links = [u32; 3];

fn five_entry(item: &Item, links: Links, first: u32, count: u16, version: u8) -> Vec<u8> {
    let mut entry = vec![0xa5; 4];
    entry.resize(48, 0);
    entry[4] = version;
    let folder = item.folder.is_some();
    entry[9] = if folder { 0x40 } else { 0 };
    put(&mut entry, 10, &DATE.to_be_bytes());
    put(&mut entry, 14, &DATE.to_be_bytes());
    for (at, link) in links.iter().enumerate() {
        put(&mut entry, 18 + 4 * at, &link.to_be_bytes());
    }
    put(&mut entry, 30, &(item.name.len() as u16).to_be_bytes());
    if folder {
        put(&mut entry, 34, &first.to_be_bytes());
        put(&mut entry, 46, &count.to_be_bytes());
    } else {
        put(&mut entry, 34, &item.data.size.to_be_bytes());
        let packed = item.data.packed.len() as u32;
        put(&mut entry, 38, &packed.to_be_bytes());
        put(&mut entry, 42, &item.data.crc.to_be_bytes());
        entry[46] = item.data.method;
    }
    entry.extend(&item.name);
    if !item.comment.is_empty() {
        entry.extend((item.comment.len() as u16).to_be_bytes());
        entry.extend([0, 0]);
        entry.extend(&item.comment);
    }
    let length = entry.len() as u16;
    put(&mut entry, 6, &length.to_be_bytes());
    seal(&mut entry, 32);

    let mut block = vec![0; if version == 1 { 36 } else { 32 }];
    let has_resource = !folder && item.resource.size > 0;
    block[1] = u8::from(has_resource);
    if !folder && version == 1 {
        put(&mut block, 4, b"TEXTttxt");
    }
    put(&mut block, 12, &item.flags.to_be_bytes());
    if has_resource {
        block.extend(item.resource.size.to_be_bytes());
        block.extend((item.resource.packed.len() as u32).to_be_bytes());
        block.extend(item.resource.crc.to_be_bytes());
        block.extend([0, 0, item.resource.method, 0]);
    }
    seal(&mut block, 2);
    entry.extend(block);
    if !folder {
        entry.extend(&item.resource.packed);
        entry.extend(&item.data.packed);
    }
    entry
}

/// The mark that ends a folder.
fn five_end(links: Links) -> Vec<u8> {
    let item = folder("", Vec::new());
    let mut entry = five_entry(&item, links, u32::MAX, 0, 1);
    entry.truncate(48);
    seal(&mut entry, 32);
    entry
}

/// An archive as StuffIt 5 writes it on a Mac, or on Windows with a shorter
/// header and entries of version 3.
pub(super) fn five_for(windows: bool, items: &[Item]) -> Vec<u8> {
    let version = if windows { 3 } else { 1 };
    fn add(archive: &mut Vec<u8>, items: &[Item], parent: u32, version: u8) {
        let mut before = parent;
        for (index, item) in items.iter().enumerate() {
            let at = archive.len() as u32;
            let last = index + 1 == items.len();
            let count = item.folder.as_ref().map_or(0, Vec::len) as u16;
            let mut entry = five_entry(item, [before, 0, parent], 0, count, version);
            let first = at + entry.len() as u32;
            archive.extend(&entry);
            if let Some(items) = &item.folder {
                add(archive, items, at, version);
                archive.extend(five_end([at, 0, at]));
            }
            // Entries inside a folder also lead to the mark at its end.
            let next = if last && parent == 0 {
                0
            } else {
                archive.len() as u32
            };
            entry = five_entry(item, [before, next, parent], first, count, version);
            put(archive, at as usize, &entry);
            before = at;
        }
    }
    let mut archive = b"StuffIt (c)1997-2001 Aladdin Systems, Inc., http://www.aladdinsys.com/StuffIt/\r\n\x1a\0\x05".to_vec();
    archive.push(if windows { 0 } else { 0x10 });
    archive.resize(100, 0);
    if !windows {
        archive.extend(b"\r\xa5\xa5Reserved\xa5\xa5\0");
    }
    let header = archive.len();
    let first = header as u32;
    put(&mut archive, 88, &first.to_be_bytes());
    put(&mut archive, 92, &(items.len() as u16).to_be_bytes());
    put(&mut archive, 94, &first.to_be_bytes());
    add(&mut archive, items, 0, version);
    let length = archive.len() as u32;
    put(&mut archive, 84, &length.to_be_bytes());
    seal(&mut archive[..header], 98);
    archive
}

pub(super) fn five(items: &[Item]) -> Vec<u8> {
    five_for(false, items)
}

// The methods.

struct Bits {
    bytes: Vec<u8>,
    count: usize,
    high_first: bool,
}

impl Bits {
    fn new(high_first: bool) -> Self {
        Self {
            bytes: Vec::new(),
            count: 0,
            high_first,
        }
    }
    fn bit(&mut self, bit: bool) {
        if self.count.is_multiple_of(8) {
            self.bytes.push(0);
        }
        let place = self.count % 8;
        let place = if self.high_first { 7 - place } else { place };
        *self.bytes.last_mut().unwrap() |= u8::from(bit) << place;
        self.count += 1;
    }
    /// `count` bits of `value`, the lowest or the highest one first.
    fn number(&mut self, value: u32, count: u32) {
        for index in 0..count {
            let place = if self.high_first {
                count - 1 - index
            } else {
                index
            };
            self.bit(value >> place & 1 != 0);
        }
    }
    fn word(&mut self, word: &[bool]) {
        word.iter().for_each(|&bit| self.bit(bit));
    }
}

/// How many times the byte at the start of `bytes` is repeated, up to `most`.
fn repeated(bytes: &[u8], most: usize) -> usize {
    bytes
        .iter()
        .take(most)
        .take_while(|&&byte| byte == bytes[0])
        .count()
}

fn runs(bytes: &[u8]) -> Vec<u8> {
    let mut packed = Vec::new();
    let mut rest = bytes;
    while let Some(&byte) = rest.first() {
        packed.push(byte);
        if byte == 0x90 {
            packed.push(0);
        }
        let count = repeated(rest, 255);
        if count > 3 {
            packed.extend([0x90, count as u8]);
        }
        rest = &rest[if count > 3 { count } else { 1 }..];
    }
    packed
}

/// Codes of the lengths that their place says, and a clear when `clear`
/// bytes went in since the last one.
fn lzw(bytes: &[u8]) -> Vec<u8> {
    struct Codes {
        bits: Bits,
        place: u32,
    }
    impl Codes {
        fn width(&self) -> u32 {
            [256, 768, 1792, 3840, 7936]
                .iter()
                .position(|&last| self.place <= last)
                .map_or(14, |index| 9 + index as u32)
        }
        fn add(&mut self, code: u32) {
            self.place += 1;
            let width = self.width();
            self.bits.number(code, width);
        }
        fn clear(&mut self) {
            self.add(256);
            let width = self.width();
            while !self.place.is_multiple_of(8) {
                self.place += 1;
                self.bits.number(0x155, width);
            }
            self.place = 0;
        }
    }
    let mut codes = Codes {
        bits: Bits::new(false),
        place: 0,
    };
    // Long enough for codes of 14 bits and a full table.
    for part in bytes.chunks(150_000) {
        if codes.place > 0 {
            codes.clear();
        }
        let mut table: HashMap<(u32, u8), u32> = HashMap::new();
        let mut current = u32::from(part[0]);
        for &byte in &part[1..] {
            if let Some(&longer) = table.get(&(current, byte)) {
                current = longer;
                continue;
            }
            codes.add(current);
            let next = 257 + table.len() as u32;
            if next < 1 << 14 {
                table.insert((current, byte), next);
            }
            current = byte.into();
        }
        codes.add(current);
    }
    codes.bits.bytes
}

fn huffman(bytes: &[u8]) -> Vec<u8> {
    if bytes.is_empty() {
        return Vec::new();
    }
    enum Tree {
        Leaf(u8),
        Branch(Box<Tree>, Box<Tree>),
    }
    fn describe(tree: &Tree, word: &mut Vec<bool>, bits: &mut Bits, words: &mut [Vec<bool>]) {
        match tree {
            Tree::Leaf(byte) => {
                bits.bit(true);
                bits.number((*byte).into(), 8);
                words[usize::from(*byte)] = word.clone();
            }
            Tree::Branch(first, second) => {
                bits.bit(false);
                for (bit, side) in [(false, first), (true, second)] {
                    word.push(bit);
                    describe(side, word, bits, words);
                    word.pop();
                }
            }
        }
    }
    let mut trees: Vec<(usize, Tree)> = (0..=255)
        .map(|byte| {
            (
                bytes.iter().filter(|&&b| b == byte).count(),
                Tree::Leaf(byte),
            )
        })
        .filter(|(count, _)| *count > 0)
        .collect();
    while trees.len() > 1 {
        trees.sort_by_key(|tree| std::cmp::Reverse(tree.0));
        let (first, second) = (trees.pop().unwrap(), trees.pop().unwrap());
        trees.push((
            first.0 + second.0,
            Tree::Branch(Box::new(first.1), Box::new(second.1)),
        ));
    }
    let mut bits = Bits::new(true);
    let mut words = vec![Vec::new(); 256];
    describe(&trees[0].1, &mut Vec::new(), &mut bits, &mut words);
    for &byte in bytes {
        bits.word(&words[usize::from(byte)]);
    }
    bits.bytes
}

/// The words of a code, in the order of their length and then their symbol.
fn words(lengths: &[u8]) -> Vec<Vec<bool>> {
    let mut words = vec![Vec::new(); lengths.len()];
    let mut next = 0_u64;
    for length in 1..=31 {
        for (symbol, _) in lengths.iter().enumerate().filter(|&(_, &l)| l == length) {
            words[symbol] = (0..length).rev().map(|bit| next >> bit & 1 != 0).collect();
            next += 1;
        }
        next *= 2;
    }
    words
}

/// Codes of its own for the fork: 8 bits for each literal after a literal, 9
/// for each length, and other lengths after a match.
fn lz(bytes: &[u8]) -> Vec<u8> {
    /// Symbols that take `short` bits, the others one more, so that the code
    /// has no gap.
    fn lengths(count: usize, long_first: bool) -> Vec<u8> {
        let size = usize::BITS - (count - 1).leading_zeros();
        let short = (1 << size) - count;
        (0..count)
            .map(|symbol| {
                let rank = if long_first {
                    count - 1 - symbol
                } else {
                    symbol
                };
                size as u8 - u8::from(rank < short)
            })
            .collect()
    }
    /// Every length is one more than one of the commands says.
    fn describe(bits: &mut Bits, lengths: &[u8]) {
        // Command 3 sets the length 4 with the bits 00000011, and so on.
        const SET: [(u8, &str); 8] = [
            (3, "00000010"),
            (4, "00000011"),
            (5, "00000000"),
            (6, "0001111"),
            (7, "110101"),
            (8, "00101"),
            (9, "00110"),
            (10, "00111"),
        ];
        for length in lengths {
            let (_, word) = SET.iter().find(|(set, _)| set == length).unwrap();
            word.bytes().for_each(|bit| bits.bit(bit == b'1'));
        }
    }
    let [literal, matched] = [lengths(321, false), lengths(321, true)];
    let distance = lengths(17, false);
    let mut bits = Bits::new(false);
    bits.number(7, 8);
    for code in [&literal, &matched, &distance] {
        describe(&mut bits, code);
    }
    let [literal, matched, distance] = [&literal, &matched, &distance].map(|l| words(l));

    let mut seen: HashMap<&[u8], usize> = HashMap::new();
    let mut code = &literal;
    let mut at = 0;
    while at < bytes.len() {
        let key = bytes.get(at..at + 4);
        let found = key
            .and_then(|key| seen.insert(key, at))
            .filter(|from| at - from <= 1 << 16);
        let Some(from) = found else {
            bits.word(&code[usize::from(bytes[at])]);
            code = &literal;
            at += 1;
            continue;
        };
        let length = bytes[at..]
            .iter()
            .zip(&bytes[from..])
            .take(65 + (1 << 15) - 1)
            .take_while(|(a, b)| a == b)
            .count();
        match length {
            ..65 => bits.word(&code[length + 253]),
            65..1089 => {
                bits.word(&code[318]);
                bits.number(length as u32 - 65, 10);
            }
            _ => {
                bits.word(&code[319]);
                bits.number(length as u32 - 65, 15);
            }
        }
        let back = (at - from) as u32 - 1;
        let slot = u32::BITS - back.leading_zeros();
        bits.word(&distance[slot as usize]);
        if slot > 1 {
            bits.number(back - (1 << (slot - 1)), slot - 1);
        }
        code = &matched;
        at += length;
    }
    bits.word(&code[320]);
    bits.bytes
}

/// The symbols of a model with their counts, as the reader keeps them.
struct Model {
    counts: Vec<u32>,
    step: u32,
    limit: u32,
}

impl Model {
    fn new(symbols: usize, step: u32, limit: u32) -> Self {
        Self {
            counts: vec![step; symbols],
            step,
            limit,
        }
    }
}

struct Coder {
    bits: Vec<bool>,
    /// The lowest code that fits, in 26 bits after the ones above.
    low: u64,
    range: u64,
}

impl Coder {
    fn add(&mut self, model: &mut Model, symbol: usize) {
        let unit = self.range / model.counts.iter().sum::<u32>() as u64;
        let below = unit * model.counts[..symbol].iter().sum::<u32>() as u64;
        self.range = if symbol + 1 == model.counts.len() {
            self.range - below
        } else {
            unit * u64::from(model.counts[symbol])
        };
        self.low += below;
        if self.low >> 26 != 0 {
            self.low &= (1 << 26) - 1;
            for bit in self.bits.iter_mut().rev() {
                *bit = !*bit;
                if *bit {
                    break;
                }
            }
        }
        while self.range <= 1 << 24 {
            self.bits.push(self.low >> 25 != 0);
            self.low = self.low << 1 & ((1 << 26) - 1);
            self.range *= 2;
        }
        model.counts[symbol] += model.step;
        if model.counts.iter().sum::<u32>() > model.limit {
            model.counts.iter_mut().for_each(|c| *c = c.div_ceil(2));
        }
    }
    fn number(&mut self, model: &mut Model, value: u32, bits: u32) {
        for bit in 0..bits {
            self.add(model, (value >> bit & 1) as usize);
        }
    }
}

/// Blocks of up to 64 KiB, the size that the header names.
fn arsenic(bytes: &[u8]) -> Vec<u8> {
    const PLACE_BITS: u32 = 16;
    let mut coder = Coder {
        bits: Vec::new(),
        low: 0,
        range: 1 << 25,
    };
    let mut primary = Model::new(2, 1, 256);
    coder.number(&mut primary, b'A'.into(), 8);
    coder.number(&mut primary, b's'.into(), 8);
    coder.number(&mut primary, PLACE_BITS - 9, 4);
    // Four equal bytes add one more byte, so blocks may not start full.
    for part in bytes.chunks(50_000) {
        let mut block = Vec::new();
        let mut rest = part;
        while let Some(&byte) = rest.first() {
            let count = repeated(rest, 4 + 255);
            block.extend(vec![byte; count.min(4)]);
            if count >= 4 {
                block.push((count - 4) as u8);
            }
            rest = &rest[count..];
        }
        let doubled = [&block[..], &block[..]].concat();
        let mut order: Vec<usize> = (0..block.len()).collect();
        order.sort_by_key(|&at| &doubled[at..at + block.len()]);
        let origin = order.iter().position(|&at| at == 0).unwrap();
        coder.number(&mut primary, 0, 2);
        coder.number(&mut primary, origin as u32, PLACE_BITS);

        let mut class = Model::new(11, 8, 1024);
        let mut ranks: Vec<Model> = [(8, 1), (4, 2), (4, 3), (4, 4), (2, 5), (2, 6), (1, 7)]
            .map(|(step, bits)| Model::new(1 << bits, step, 1024))
            .into();
        let mut recent: Vec<u8> = (0..=255).collect();
        let mut zeros = 0;
        let flush = |zeros: &mut u32, class: &mut Model, coder: &mut Coder| {
            while *zeros > 0 {
                let digit = (*zeros + 1) % 2;
                coder.add(class, digit as usize);
                *zeros = (*zeros - 1 - digit) / 2;
            }
        };
        for &at in &order {
            let byte = doubled[at + block.len() - 1];
            let rank = recent.iter().position(|&b| b == byte).unwrap();
            if rank == 0 {
                zeros += 1;
                continue;
            }
            flush(&mut zeros, &mut class, &mut coder);
            recent.remove(rank);
            recent.insert(0, byte);
            let size = rank.ilog2() as usize;
            coder.add(&mut class, size + 2);
            if size > 0 {
                coder.add(&mut ranks[size - 1], rank - (1 << size));
            }
        }
        flush(&mut zeros, &mut class, &mut coder);
        coder.add(&mut class, 10);
    }
    coder.number(&mut primary, 1, 1);
    coder.number(&mut primary, crc32fast::hash(bytes), 32);
    let mut bits = Bits::new(true);
    bits.word(&coder.bits);
    bits.number(coder.low as u32, 26);
    bits.bytes
}
