//! lzop files that no program writes any more, or never wrote. What lzop
//! writes is in the corpus.
use super::super::super::super::{StreamFailure, StreamFormat};
use super::*;
use crate::archive::stream::{DecodeBudget, Decoded, decode as decode_stream};
use crate::archive::{CancellationToken, DecoderMemory};

/// Files with stored blocks, which need no encoder.
pub(in crate::archive) struct Writer {
    pub block: usize,
    pub flags: u32,
    pub filter: Option<u32>,
    pub method: u8,
    pub version: u16,
}

impl Default for Writer {
    fn default() -> Self {
        Self {
            block: 256 << 10,
            flags: LzopHeader::DATA_ADLER32,
            filter: None,
            method: 1,
            version: 0x1040,
        }
    }
}

impl Writer {
    pub fn file(&self, data: &[u8]) -> Vec<u8> {
        let flags = self.flags | self.filter.map_or(0, |_| LzopHeader::FILTER);
        let mut header = Vec::new();
        header.extend(self.version.to_be_bytes());
        header.extend([0x20, 0xa0, 0x09, 0x40, self.method, 5]);
        header.extend(flags.to_be_bytes());
        header.extend(self.filter.into_iter().flat_map(u32::to_be_bytes));
        header.extend([0; 12]);
        header.extend(b"\x05a.txt");
        let sum = check(flags & LzopHeader::HEADER_CRC32 != 0, &header);
        let mut file = [&LZOP_MAGIC[..], &header, &sum.to_be_bytes()].concat();
        let distance = self.filter.unwrap_or(0) as usize;
        for block in data.chunks(self.block) {
            file.extend((block.len() as u32).to_be_bytes());
            file.extend((block.len() as u32).to_be_bytes());
            if flags & LzopHeader::DATA_ADLER32 != 0 {
                file.extend(check(false, block).to_be_bytes());
            }
            if flags & LzopHeader::DATA_CRC32 != 0 {
                file.extend(check(true, block).to_be_bytes());
            }
            file.extend(block.iter().enumerate().map(|(at, byte)| {
                match at.checked_sub(distance).filter(|_| distance > 0) {
                    Some(before) => byte.wrapping_sub(block[before]),
                    None => *byte,
                }
            }));
        }
        file.extend([0; 4]);
        file
    }
}

fn unpack(packed: &[u8]) -> Result<(Vec<u8>, Decoded), StreamFailure> {
    let cancel = CancellationToken::new();
    let mut out = Vec::new();
    let budget = DecodeBudget {
        max_output: 1 << 24,
        output_limit: "output",
        max_input: 1 << 24,
        input_limit: "input",
        deadline: None,
        time_limit: "time",
        cancel: &cancel,
        memory: DecoderMemory::Available,
        recorded_size: None,
    };
    let decoded = decode_stream(
        StreamFormat::Lzop,
        &mut &packed[..],
        &mut out,
        &budget,
        &mut |_| {},
    )?;
    Ok((out, decoded))
}

#[test]
fn filters_and_checksums_of_every_kind_are_read() {
    let data: Vec<u8> = (0..70_000u32)
        .map(|n| (n.wrapping_mul(n) >> 7) as u8)
        .collect();
    let (adler, crc) = (LzopHeader::DATA_ADLER32, LzopHeader::DATA_CRC32);
    for flags in [0, adler, crc, adler | crc, adler | LzopHeader::HEADER_CRC32] {
        for filter in [None, Some(1), Some(16)] {
            let writer = Writer {
                block: 30_000,
                flags,
                filter,
                ..Writer::default()
            };
            let (out, decoded) = unpack(&writer.file(&data)).unwrap();
            assert!(out == data);
            assert_eq!(decoded.checked, flags & (adler | crc) != 0);
        }
    }
}

#[test]
fn what_is_not_read_has_its_name() {
    for (writer, reason) in [
        (
            Writer {
                method: 128,
                ..Writer::default()
            },
            "method 128",
        ),
        (
            Writer {
                filter: Some(17),
                ..Writer::default()
            },
            "filter 17",
        ),
        (
            Writer {
                flags: LzopHeader::EXTRA,
                ..Writer::default()
            },
            "extra field",
        ),
        (
            Writer {
                version: 0x0900,
                ..Writer::default()
            },
            "before 0.94",
        ),
    ] {
        let failure = unpack(&writer.file(b"data")).unwrap_err();
        assert!(
            matches!(&failure, StreamFailure::Unsupported { detail } if detail.contains(reason)),
            "{failure:?}"
        );
    }
}

#[test]
fn cut_and_changed_files_fail_without_a_panic() {
    let data = b"0123456789".repeat(20);
    let whole = Writer {
        block: 90,
        ..Writer::default()
    }
    .file(&data);
    for cut in 1..whole.len() {
        assert_eq!(
            unpack(&whole[..cut]).unwrap_err(),
            StreamFailure::Truncated,
            "{cut}"
        );
    }
    for at in 0..whole.len() {
        for value in [0, 1, 0x7f, 0xff] {
            let mut changed = whole.clone();
            if changed[at] == value {
                continue;
            }
            changed[at] = value;
            assert!(unpack(&changed).is_err(), "{at} {value:#x}");
        }
    }
    // A block of 4 GiB takes no memory.
    let header = whole.len() - (4 + data.len() + 3 * 12);
    let mut large = whole[..header].to_vec();
    large.extend([0xff; 12]);
    assert!(matches!(unpack(&large), Err(StreamFailure::Damaged { .. })));
}
