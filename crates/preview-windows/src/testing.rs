//! Fixtures for the portable tests: models read through a lent stream, as
//! Explorer's preview host lends one, and plain formats.

use std::cmp::Ordering;
use std::io;

use arcforge_core::archive::{
    ArchivePreviewModel, HostReader, HostStamp, HostStream, ModifiedTime, PreviewLimits,
    PreviewNode, PreviewRequests, PreviewSource, load_preview,
};

use crate::outline::is_folder;
use crate::text::Formats;

/// The shared native-preview scene (`tests/fixtures/native-preview.hex`).
pub fn fixture() -> Vec<u8> {
    let hex: String = include_str!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../tests/fixtures/native-preview.hex"
    ))
    .split_whitespace()
    .collect();
    (0..hex.len())
        .step_by(2)
        .map(|index| u8::from_str_radix(&hex[index..index + 2], 16).unwrap())
        .collect()
}

struct Memory(Vec<u8>);

impl HostReader for Memory {
    fn read_at(&mut self, offset: u64, buffer: &mut [u8]) -> io::Result<usize> {
        let start = usize::try_from(offset)
            .unwrap_or(usize::MAX)
            .min(self.0.len());
        let count = buffer.len().min(self.0.len() - start);
        buffer[..count].copy_from_slice(&self.0[start..start + count]);
        Ok(count)
    }

    fn stamp(&mut self) -> io::Result<HostStamp> {
        Ok(HostStamp {
            len: self.0.len() as u64,
            modified: Some(1),
        })
    }
}

/// The model of `bytes`, read in place as a lent stream.
pub fn model_with(bytes: Vec<u8>, limits: &PreviewLimits) -> (ArchivePreviewModel, Option<String>) {
    let requests = PreviewRequests::new();
    let ticket = requests.begin();
    let stream = HostStream::new(Box::new(Memory(bytes)), "fixture.zip").unwrap();
    let outcome = load_preview(PreviewSource::Lent(stream), &ticket, limits);
    (outcome.model, outcome.diagnostic)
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

    fn compare_names(&self, a: &str, b: &str) -> Ordering {
        a.to_lowercase()
            .cmp(&b.to_lowercase())
            .then_with(|| a.cmp(b))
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
