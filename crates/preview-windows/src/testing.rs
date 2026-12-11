//! Fixtures for the portable tests: models read through a lent stream, as
//! Explorer's preview host lends one, and plain formats.

use std::io;

use arcforge_core::archive::{
    ArchivePreviewModel, HostReader, HostStamp, HostStream, ModifiedTime, PreviewLimits,
    PreviewNode, PreviewRequests, PreviewSource, load_preview,
};

use crate::outline::is_folder;
use crate::text::Formats;

/// The bytes of a hex fixture under `tests/fixtures`. In a fixture of
/// several files, where a line naming each precedes its bytes, those of
/// `member`, or of the first when `member` is empty.
pub fn hex_member(name: &str, member: &str) -> Vec<u8> {
    let path = format!("{}/../../tests/fixtures/{name}", env!("CARGO_MANIFEST_DIR"));
    let text = std::fs::read_to_string(&path).unwrap_or_else(|error| panic!("{path}: {error}"));
    let mut current: Option<&str> = None;
    let mut hex = String::new();
    for line in text.lines().map(str::trim).filter(|line| !line.is_empty()) {
        if line.bytes().all(|byte| byte.is_ascii_hexdigit()) {
            if member.is_empty() || current == Some(member) {
                hex.push_str(line);
            }
        } else if !hex.is_empty() {
            break;
        } else {
            current = Some(line);
        }
    }
    assert!(!hex.is_empty(), "{path}: no {member}");
    (0..hex.len())
        .step_by(2)
        .map(|index| u8::from_str_radix(&hex[index..index + 2], 16).unwrap())
        .collect()
}

pub fn hex_fixture(name: &str) -> Vec<u8> {
    hex_member(name, "")
}

/// The shared native-preview scene (`tests/fixtures/native-preview.hex`).
pub fn fixture() -> Vec<u8> {
    hex_fixture("native-preview.hex")
}

/// A stream of `head`, then zeros up to `len` bytes, as a host lends one.
struct Memory {
    head: Vec<u8>,
    len: u64,
}

impl HostReader for Memory {
    fn read_at(&mut self, offset: u64, buffer: &mut [u8]) -> io::Result<usize> {
        let count = usize::try_from(self.len.saturating_sub(offset))
            .unwrap_or(usize::MAX)
            .min(buffer.len());
        for (index, byte) in buffer[..count].iter_mut().enumerate() {
            *byte = usize::try_from(offset)
                .ok()
                .and_then(|offset| self.head.get(offset + index))
                .copied()
                .unwrap_or(0);
        }
        Ok(count)
    }

    fn stamp(&mut self) -> io::Result<HostStamp> {
        Ok(HostStamp {
            len: self.len,
            modified: Some(1),
        })
    }
}

/// The model of a lent stream of `head` and then zeros up to `len`.
pub fn model_of_stream(
    head: Vec<u8>,
    len: u64,
    limits: &PreviewLimits,
) -> (ArchivePreviewModel, Option<String>) {
    model_of_named("fixture", head, len, limits)
}

/// [`model_of_stream`] for a file that Explorer calls `name`.
pub fn model_of_named(
    name: &str,
    head: Vec<u8>,
    len: u64,
    limits: &PreviewLimits,
) -> (ArchivePreviewModel, Option<String>) {
    let requests = PreviewRequests::new();
    let ticket = requests.begin();
    let stream = HostStream::new(Box::new(Memory { head, len }), name).unwrap();
    let outcome = load_preview(PreviewSource::Lent(stream), &ticket, limits);
    (outcome.model, outcome.diagnostic)
}

/// The model of `bytes`, as a lent stream.
pub fn model_with(bytes: Vec<u8>, limits: &PreviewLimits) -> (ArchivePreviewModel, Option<String>) {
    let len = bytes.len() as u64;
    model_of_stream(bytes, len, limits)
}

pub fn model(bytes: Vec<u8>) -> ArchivePreviewModel {
    model_with(bytes, &PreviewLimits::default()).0
}

/// One stored entry of [`zip`].
pub struct Entry<'a> {
    pub name: &'a str,
    pub data: &'a [u8],
    pub encrypted: bool,
}

impl<'a> Entry<'a> {
    pub fn file(name: &'a str, data: &'a [u8]) -> Self {
        Self {
            name,
            data,
            encrypted: false,
        }
    }
}

/// A ZIP of stored entries dated 2024-01-02 03:04:06, as the shared
/// fixture is. An encrypted entry has the encryption flag and its bytes
/// as they are; the listing never reads them.
pub fn zip(entries: &[Entry<'_>]) -> Vec<u8> {
    const TIME: u16 = (3 << 11) | (4 << 5) | 3;
    const DATE: u16 = ((2024 - 1980) << 9) | (1 << 5) | 2;
    let mut out = Vec::new();
    let mut central = Vec::new();
    for entry in entries {
        let offset = out.len() as u32;
        let flags: u16 = if entry.encrypted { 1 } else { 0 } | 0x0800;
        let crc = crc32(entry.data);
        let size = entry.data.len() as u32;
        let name = entry.name.as_bytes();
        let mut fields = Vec::new();
        fields.extend_from_slice(&20_u16.to_le_bytes());
        fields.extend_from_slice(&flags.to_le_bytes());
        fields.extend_from_slice(&0_u16.to_le_bytes());
        fields.extend_from_slice(&TIME.to_le_bytes());
        fields.extend_from_slice(&DATE.to_le_bytes());
        fields.extend_from_slice(&crc.to_le_bytes());
        fields.extend_from_slice(&size.to_le_bytes());
        fields.extend_from_slice(&size.to_le_bytes());
        fields.extend_from_slice(&(name.len() as u16).to_le_bytes());
        fields.extend_from_slice(&0_u16.to_le_bytes());
        out.extend_from_slice(b"PK\x03\x04");
        out.extend_from_slice(&fields);
        out.extend_from_slice(name);
        out.extend_from_slice(entry.data);
        central.extend_from_slice(b"PK\x01\x02");
        central.extend_from_slice(&0x031e_u16.to_le_bytes());
        central.extend_from_slice(&fields);
        central.extend_from_slice(&0_u16.to_le_bytes());
        central.extend_from_slice(&0_u16.to_le_bytes());
        central.extend_from_slice(&0_u16.to_le_bytes());
        let mode: u32 = if entry.name.ends_with('/') {
            (0o40755 << 16) | 0x10
        } else {
            0o100644 << 16
        };
        central.extend_from_slice(&mode.to_le_bytes());
        central.extend_from_slice(&offset.to_le_bytes());
        central.extend_from_slice(name);
    }
    let start = out.len() as u32;
    let length = central.len() as u32;
    out.extend_from_slice(&central);
    out.extend_from_slice(b"PK\x05\x06");
    out.extend_from_slice(&[0; 4]);
    out.extend_from_slice(&(entries.len() as u16).to_le_bytes());
    out.extend_from_slice(&(entries.len() as u16).to_le_bytes());
    out.extend_from_slice(&length.to_le_bytes());
    out.extend_from_slice(&start.to_le_bytes());
    out.extend_from_slice(&0_u16.to_le_bytes());
    out
}

fn crc32(data: &[u8]) -> u32 {
    let mut crc = !0_u32;
    for byte in data {
        crc ^= u32::from(*byte);
        for _ in 0..8 {
            crc = if crc & 1 == 1 {
                (crc >> 1) ^ 0xedb8_8320
            } else {
                crc >> 1
            };
        }
    }
    !crc
}

/// Plain formats with no locale.
pub struct Plain;

impl Formats for Plain {
    fn count(&self, value: u64) -> String {
        let digits = value.to_string();
        let mut grouped = String::new();
        for (index, digit) in digits.chars().enumerate() {
            if index > 0 && (digits.len() - index).is_multiple_of(3) {
                grouped.push(',');
            }
            grouped.push(digit);
        }
        grouped
    }

    fn size(&self, bytes: u64) -> String {
        format!("{} bytes", self.count(bytes))
    }

    fn size_column(&self, bytes: u64) -> String {
        format!("{} KB", self.count(bytes.div_ceil(1024)))
    }

    fn date(&self, time: ModifiedTime) -> Option<String> {
        time.utc_seconds
            .or(time.dos_seconds)
            .map(|seconds| format!("@{seconds}"))
    }

    /// The user's clock is two hours ahead of UTC.
    fn clock_seconds(&self, time: ModifiedTime) -> Option<i64> {
        time.utc_seconds
            .map(|seconds| seconds + 7_200)
            .or(time.dos_seconds)
    }

    /// The day the time falls on, counted from 1970-01-01.
    fn short_date(&self, time: ModifiedTime) -> Option<String> {
        time.utc_seconds
            .or(time.dos_seconds)
            .map(|seconds| format!("day {}", seconds.div_euclid(86_400)))
    }

    /// Case-insensitive, then by case: the lowercase bytes, a NUL that
    /// sorts before any of them, then the name's own bytes.
    fn name_key(&self, name: &str) -> Vec<u8> {
        let mut key = name.to_lowercase().into_bytes();
        key.push(0);
        key.extend_from_slice(name.as_bytes());
        key
    }

    fn type_name(&self, node: &PreviewNode) -> String {
        if is_folder(node) {
            return "File folder".to_owned();
        }
        match node.label.rsplit_once('.') {
            Some((_, extension)) if !extension.is_empty() => {
                format!("{} File", extension.to_uppercase())
            }
            _ => "File".to_owned(),
        }
    }
}
