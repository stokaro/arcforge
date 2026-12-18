//! The envelopes that carry one classic Mac file: MacBinary I, II and III,
//! BinHex 4.0, AppleSingle and AppleDouble.
//!
//! The layouts are those of the MacBinary II and III standards, RFC 1741
//! (BinHex 4.0) and RFC 1740 (AppleSingle and AppleDouble). Each reader returns both
//! forks and the Finder information, or an error: a fork that cannot be
//! read is never left out.

use std::io;

use crate::sink::Control;

const APPLE_SINGLE: u32 = 0x0005_1600;
const APPLE_DOUBLE: u32 = 0x0005_1607;
const BINHEX_MARKER: &[u8] = b"(This file must be converted with BinHex";
const BINHEX_ALPHABET: &[u8; 64] =
    b"!\"#$%&'()*+,-012345689@ABCDEFGHIJKLMNPQRSTUVXYZ[`abcdefhijklmpqr";
/// How many decoded bytes pass between two looks at the cancellation flag.
const CHECK_EVERY: usize = 64 * 1024;

#[derive(Debug, Default)]
pub struct MacFile {
    pub envelope: &'static str,
    /// The stored name; none for AppleDouble, whose own file name carries it.
    pub name: Option<String>,
    /// Type, creator, flags, location and folder, then the extended part.
    pub finder_info: [u8; 32],
    /// None for AppleDouble: its data fork is the file beside it.
    pub data: Option<Vec<u8>>,
    pub resource: Vec<u8>,
    /// A Finder comment is stored; it has no place in the sidecar.
    pub comment: bool,
}

fn bad(reason: &'static str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, reason)
}

fn field<'a>(bytes: &'a [u8], at: u64, length: u64, control: &Control) -> io::Result<&'a [u8]> {
    let end = at
        .checked_add(length)
        .ok_or_else(|| bad("length overflow"))?;
    if end > bytes.len() as u64 {
        return Err(bad("a fork ends after the file"));
    }
    control.check(length)?;
    Ok(&bytes[at as usize..end as usize])
}

fn be16(bytes: &[u8], at: usize) -> u16 {
    u16::from_be_bytes([bytes[at], bytes[at + 1]])
}

fn be32(bytes: &[u8], at: usize) -> u32 {
    u32::from_be_bytes([bytes[at], bytes[at + 1], bytes[at + 2], bytes[at + 3]])
}

/// CRC-16 with polynomial 0x1021 and a zero start, as MacBinary and BinHex use.
pub fn crc16(bytes: &[u8]) -> u16 {
    bytes.iter().fold(0, |crc: u16, byte| {
        (0..8).fold(crc ^ (u16::from(*byte) << 8), |crc, _| {
            (crc << 1) ^ if crc & 0x8000 != 0 { 0x1021 } else { 0 }
        })
    })
}

/// A stored name as one path component. A slash is an ordinary character on
/// classic Mac OS and is shown as a colon, as the HFS reader does.
fn component(name: String) -> io::Result<String> {
    let name = name.replace('/', ":");
    if name.is_empty() || name == "." || name == ".." || name.contains('\0') {
        return Err(bad("the stored name cannot name a file"));
    }
    Ok(name)
}

fn mac_roman(bytes: &[u8]) -> String {
    const HIGH: &str = "ÄÅÇÉÑÖÜáàâäãåçéèêëíìîïñóòôöõúùûü†°¢£§•¶ß®©™´¨≠ÆØ∞±≤≥¥µ∂∑∏π∫ªºΩæø\
                        ¿¡¬√ƒ≈∆«»…\u{a0}ÀÃÕŒœ–—“”‘’÷◊ÿŸ⁄€‹›ﬁﬂ‡·‚„‰ÂÊÁËÈÍÎÏÌÓÔ\u{f8ff}ÒÚÛÙıˆ˜¯˘˙˚¸˝˛ˇ";
    let high: Vec<char> = HIGH.chars().collect();
    bytes
        .iter()
        .map(|byte| match byte {
            0..0x80 => char::from(*byte),
            _ => high[usize::from(*byte) - 0x80],
        })
        .collect()
}

/// Read `bytes` as whichever envelope they are, or `None` for another file.
pub fn read(bytes: &[u8], control: &Control) -> io::Result<Option<MacFile>> {
    if bytes.len() >= 26 && matches!(be32(bytes, 0), APPLE_SINGLE | APPLE_DOUBLE) {
        return apple(bytes, control).map(Some);
    }
    let head = &bytes[..bytes.len().min(8192)];
    if let Some(at) = head
        .windows(BINHEX_MARKER.len())
        .position(|part| part == BINHEX_MARKER)
    {
        return binhex(&bytes[at..], control).map(Some);
    }
    match macbinary_version(bytes) {
        Some(version) => macbinary(bytes, version, control).map(Some),
        None => Ok(None),
    }
}

/// The version of a MacBinary header. Version I has no signature and no
/// checksum, so its rules only say that a file may be one.
fn macbinary_version(bytes: &[u8]) -> Option<u8> {
    let header = bytes.get(..128)?;
    if header[0] != 0 || header[74] != 0 || !(1..=63).contains(&header[1]) {
        return None;
    }
    if be16(header, 124) == crc16(&header[..124]) && header[122] >= 129 {
        return Some(if &header[102..106] == b"mBIN" { 3 } else { 2 });
    }
    let sizes = u64::from(be32(header, 83)) + u64::from(be32(header, 87));
    let blank = header[99..128].iter().all(|byte| *byte == 0);
    (blank && header[82] == 0 && sizes > 0 && sizes < bytes.len() as u64).then_some(1)
}

fn macbinary(bytes: &[u8], version: u8, control: &Control) -> io::Result<MacFile> {
    // Byte 123 is the oldest version that can read the file; III is 130.
    if version > 1 && bytes[123] > 130 {
        return Err(bad("a MacBinary version after III"));
    }
    let padded = |length: u64| length.div_ceil(128) * 128;
    let data_length = u64::from(be32(bytes, 83));
    let resource_length = u64::from(be32(bytes, 87));
    let data_at = 128 + padded(u64::from(be16(bytes, 120)));
    let mut finder_info = [0; 32];
    finder_info[..8].copy_from_slice(&bytes[65..73]);
    finder_info[8] = bytes[73];
    finder_info[9] = bytes[101];
    finder_info[10..16].copy_from_slice(&bytes[75..81]);
    if version == 3 {
        // The name's script and the extended flags, from the extended part.
        finder_info[24..26].copy_from_slice(&bytes[106..108]);
    }
    Ok(MacFile {
        envelope: ["MacBinary I", "MacBinary II", "MacBinary III"][usize::from(version) - 1],
        name: Some(component(mac_roman(&bytes[2..2 + usize::from(bytes[1])]))?),
        finder_info,
        data: Some(field(bytes, data_at, data_length, control)?.to_vec()),
        resource: field(
            bytes,
            data_at + padded(data_length),
            resource_length,
            control,
        )?
        .to_vec(),
        comment: be16(bytes, 99) != 0,
    })
}

fn apple(bytes: &[u8], control: &Control) -> io::Result<MacFile> {
    let single = be32(bytes, 0) == APPLE_SINGLE;
    if !matches!(be32(bytes, 4), 0x0001_0000 | 0x0002_0000) {
        return Err(bad("unknown AppleSingle version"));
    }
    let count = u64::from(be16(bytes, 24));
    let table = field(bytes, 26, count * 12, control)?;
    let mut file = MacFile {
        envelope: if single { "AppleSingle" } else { "AppleDouble" },
        data: single.then(Vec::new),
        ..MacFile::default()
    };
    let mut spans = vec![(0, 26 + count * 12)];
    let mut seen = Vec::new();
    for entry in table.as_chunks::<12>().0 {
        let (id, at, length) = (be32(entry, 0), u64::from(be32(entry, 4)), be32(entry, 8));
        let length = u64::from(length);
        let value = field(bytes, at, length, control)?;
        if seen.contains(&id) {
            return Err(bad("the same AppleSingle entry twice"));
        }
        seen.push(id);
        if length > 0 {
            spans.push((at, at + length));
        }
        match id {
            1 if single => file.data = Some(value.to_vec()),
            1 => return Err(bad("an AppleDouble header with a data fork")),
            2 => file.resource = value.to_vec(),
            // RFC 1740 asks for the writer's own character set: macOS writes
            // UTF-8, classic Mac OS wrote Mac OS Roman.
            3 => {
                let name =
                    std::str::from_utf8(value).map_or_else(|_| mac_roman(value), str::to_owned);
                file.name = Some(component(name)?);
            }
            4 => file.comment = length > 0,
            9 if length >= 32 => file.finder_info.copy_from_slice(&value[..32]),
            9 => return Err(bad("short Finder information")),
            _ => {}
        }
    }
    spans.sort_unstable();
    if spans.windows(2).any(|pair| pair[0].1 > pair[1].0) {
        return Err(bad("AppleSingle entries overlap"));
    }
    Ok(file)
}

/// The bytes inside the colons, with the six-bit code and the runs undone.
struct BinHex<'a> {
    text: std::slice::Iter<'a, u8>,
    bits: u32,
    held: u32,
    last: u8,
    repeat: u8,
    control: &'a Control,
}

impl BinHex<'_> {
    fn raw(&mut self) -> io::Result<u8> {
        while self.held < 8 {
            let letter = self
                .text
                .next()
                .ok_or_else(|| bad("the BinHex text stops early"))?;
            if matches!(letter, b'\r' | b'\n' | b'\t' | b' ') {
                continue;
            }
            let value = BINHEX_ALPHABET.iter().position(|known| known == letter);
            let value = value.ok_or_else(|| bad("a character outside the BinHex alphabet"))?;
            self.bits = (self.bits << 6) | value as u32;
            self.held += 6;
        }
        self.held -= 8;
        Ok((self.bits >> self.held) as u8)
    }

    fn byte(&mut self) -> io::Result<u8> {
        if self.repeat > 0 {
            self.repeat -= 1;
            return Ok(self.last);
        }
        let byte = self.raw()?;
        if byte == 0x90 {
            match self.raw()? {
                0 => self.last = 0x90,
                1 => return Err(bad("a BinHex run of one")),
                // The byte itself is already out once, and this call returns one.
                count => self.repeat = count - 2,
            }
        } else {
            self.last = byte;
        }
        Ok(self.last)
    }

    /// `length` bytes and the CRC behind them. The vector grows with the
    /// text, so a false length costs no memory.
    fn part(&mut self, length: u64) -> io::Result<Vec<u8>> {
        self.control.check(length)?;
        let mut bytes = Vec::new();
        for index in 0..length as usize {
            if index % CHECK_EVERY == 0 {
                self.control.check(length)?;
            }
            bytes.push(self.byte()?);
        }
        let stored = u16::from_be_bytes([self.byte()?, self.byte()?]);
        if stored != crc16(&bytes) {
            return Err(bad("a BinHex part does not match its CRC"));
        }
        Ok(bytes)
    }
}

fn binhex(bytes: &[u8], control: &Control) -> io::Result<MacFile> {
    let open = bytes
        .iter()
        .position(|byte| *byte == b':')
        .ok_or_else(|| bad("no BinHex text"))?;
    let text = &bytes[open + 1..];
    let close = text
        .iter()
        .position(|byte| *byte == b':')
        .ok_or_else(|| bad("no closing colon"))?;
    let mut stream = BinHex {
        text: text[..close].iter(),
        bits: 0,
        held: 0,
        last: 0,
        repeat: 0,
        control,
    };
    let length = stream.byte()?;
    if !(1..=63).contains(&length) {
        return Err(bad("BinHex name length"));
    }
    let mut header = vec![length];
    for _ in 0..usize::from(length) + 19 {
        header.push(stream.byte()?);
    }
    let stored = u16::from_be_bytes([stream.byte()?, stream.byte()?]);
    if stored != crc16(&header) {
        return Err(bad("the BinHex header does not match its CRC"));
    }
    let name = component(mac_roman(&header[1..=usize::from(length)]))?;
    let fields = &header[usize::from(length) + 2..];
    let mut finder_info = [0; 32];
    finder_info[..10].copy_from_slice(&fields[..10]);
    Ok(MacFile {
        envelope: "BinHex 4.0",
        name: Some(name),
        finder_info,
        data: Some(stream.part(u64::from(be32(fields, 10)))?),
        resource: stream.part(u64::from(be32(fields, 14)))?,
        comment: false,
    })
}

/// The `._name` file that keeps the resource fork and the Finder information
/// beside the data fork, or `None` when there is nothing to keep.
pub fn apple_double(file: &MacFile) -> Option<Vec<u8>> {
    if file.resource.is_empty() && file.finder_info == [0; 32] {
        return None;
    }
    let mut bytes = Vec::new();
    for word in [APPLE_DOUBLE, 0x0002_0000] {
        bytes.extend(word.to_be_bytes());
    }
    bytes.extend(b"Mac OS X        ");
    bytes.extend(2_u16.to_be_bytes());
    for word in [9, 50, 32, 2, 82, file.resource.len() as u32] {
        bytes.extend(word.to_be_bytes());
    }
    bytes.extend(file.finder_info);
    bytes.extend(&file.resource);
    Some(bytes)
}
