//! The toy format, made for this research, and its native reader.
//!
//! `AFTOY1\r\n`, then one record for each entry, then `Z` and the number of
//! entries (u32). A record is `F` (file) or `D` (folder), the name's length
//! in UTF-16 units (u16) and the name, an MS-DOS time, the size and the
//! CRC-32 (u32 each), and the data with every byte XOR 0x55. Numbers are
//! little endian.

use crate::message::{Backend, Operation, RawName, Time};
use crate::message::{Class, Entry, Failure, Format, Hello, Identity, Kind, NameEncoding};
use crate::worker::{Provider, Wire};
use crate::{crc32, to_hex};

pub const MAGIC: &[u8; 8] = b"AFTOY1\r\n";
const MASK: u8 = 0x55;

pub struct Record {
    pub directory: bool,
    pub name: Vec<u16>,
    pub time: u32,
    pub size: u32,
    pub crc32: u32,
    /// Where its data starts.
    pub data: u64,
}

impl Record {
    pub fn end(&self) -> u64 {
        self.data + u64::from(self.size)
    }

    pub fn entry(&self, id: u64) -> Entry {
        let name: Vec<u8> = self
            .name
            .iter()
            .flat_map(|unit| unit.to_le_bytes())
            .collect();
        Entry {
            id,
            kind: if self.directory {
                Kind::Directory
            } else {
                Kind::File
            },
            name: RawName {
                encoding: NameEncoding::Utf16le,
                hex: to_hex(&name),
            },
            bytes: Some(self.size.into()),
            packed_bytes: Some(self.size.into()),
            // As WCX: 0 means that there is none.
            crc32: Some(self.crc32).filter(|&crc| crc != 0),
            modified: Some(Time::DosLocal(self.time)),
        }
    }
}

/// The record at `at`, or `None` at the end mark. `read` returns exactly the
/// bytes asked for.
pub fn record(
    at: u64,
    seen: u32,
    read: &mut dyn FnMut(u64, usize) -> Result<Vec<u8>, Failure>,
) -> Result<Option<Record>, Failure> {
    let number = |bytes: &[u8]| u32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]);
    let damaged = |what: &str| Failure::new(Class::InvalidArchive, format!("{what} at byte {at}"));
    let start = read(at, 5)?;
    let directory = match start[0] {
        b'F' => false,
        b'D' => true,
        b'Z' if number(&start[1..]) == seen => return Ok(None),
        b'Z' => return Err(damaged("the end mark counts other entries")),
        _ => return Err(damaged("there is no record")),
    };
    let units = usize::from(u16::from_le_bytes([start[1], start[2]]));
    if units == 0 {
        return Err(damaged("there is a record without a name"));
    }
    let rest = read(at + 3, units * 2 + 12)?;
    let (name, numbers) = rest.split_at(units * 2);
    Ok(Some(Record {
        directory,
        name: name
            .as_chunks()
            .0
            .iter()
            .map(|&unit| u16::from_le_bytes(unit))
            .collect(),
        time: number(numbers),
        size: number(&numbers[4..]),
        crc32: number(&numbers[8..]),
        data: at + 3 + rest.len() as u64,
    }))
}

pub fn unmask(bytes: &mut [u8]) {
    for byte in bytes {
        *byte ^= MASK;
    }
}

/// Builds archives for tests, also wrong ones.
pub struct Writer {
    bytes: Vec<u8>,
    count: u32,
}

impl Default for Writer {
    fn default() -> Self {
        Self {
            bytes: MAGIC.to_vec(),
            count: 0,
        }
    }
}

impl Writer {
    pub fn file(self, name: &str, data: &[u8]) -> Self {
        let name: Vec<u16> = name.encode_utf16().collect();
        self.record(b'F', &name, data, crc32(data))
    }

    pub fn folder(self, name: &str) -> Self {
        let name: Vec<u16> = name.encode_utf16().collect();
        self.record(b'D', &name, b"", 0)
    }

    pub fn record(mut self, tag: u8, name: &[u16], data: &[u8], crc32: u32) -> Self {
        // 2026-12-18 12:30:10.
        const TIME: u32 = 46 << 25 | 12 << 21 | 18 << 16 | 12 << 11 | 30 << 5 | 5;
        self.bytes.push(tag);
        self.bytes.extend((name.len() as u16).to_le_bytes());
        self.bytes
            .extend(name.iter().flat_map(|unit| unit.to_le_bytes()));
        for number in [TIME, data.len() as u32, crc32] {
            self.bytes.extend(number.to_le_bytes());
        }
        self.bytes.extend(data.iter().map(|byte| byte ^ MASK));
        self.count += 1;
        self
    }

    pub fn finish(mut self) -> Vec<u8> {
        self.bytes.push(b'Z');
        self.bytes.extend(self.count.to_le_bytes());
        self.bytes
    }
}

/// The portable replacement for the WCX module: the same format, read from
/// the host's source on every system, with no copy on disk.
#[derive(Default)]
pub struct ToyProvider {
    records: Vec<Record>,
}

pub const PROVIDER_ID: &str = "org.example.toy";
pub const FORMAT_ID: &str = "org.example.toy.archive";

impl Provider for ToyProvider {
    fn hello(&self) -> Result<Hello, Failure> {
        Ok(Hello {
            protocol: 1,
            provider: Identity {
                id: PROVIDER_ID.into(),
                version: "1.0.0".into(),
            },
            backend: Backend::Native,
            formats: vec![Format {
                id: FORMAT_ID.into(),
                operations: vec![Operation::List, Operation::Read],
            }],
            requires: Vec::new(),
        })
    }

    fn open(&mut self, wire: &mut Wire, _extension: Option<&str>) -> Result<(), Failure> {
        if wire.read(0, MAGIC.len())? != MAGIC {
            return Err(Failure::new(
                Class::InvalidArchive,
                "there is no toy archive",
            ));
        }
        let mut at = MAGIC.len() as u64;
        let mut read = |at, length| wire.read(at, length);
        while let Some(record) = record(at, self.records.len() as u32, &mut read)? {
            at = record.end();
            self.records.push(record);
        }
        for (id, record) in self.records.iter().enumerate() {
            wire.entry(record.entry(id as u64))?;
        }
        Ok(())
    }

    fn read(&mut self, wire: &mut Wire, entries: &[u64]) -> Result<(), Failure> {
        for &id in entries {
            let record = &self.records[id as usize];
            wire.begin(id)?;
            let copied = (record.data..record.end())
                .step_by(1 << 16)
                .try_for_each(|at| {
                    let length = (record.end() - at).min(1 << 16) as usize;
                    let mut bytes = wire.read(at, length)?;
                    unmask(&mut bytes);
                    wire.write(&bytes)
                });
            wire.finish(copied)?;
        }
        Ok(())
    }
}
