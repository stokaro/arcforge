//! File-only Inno Setup data. Only the indexed data and the two checked
//! header blocks belong to this view. The PE and setup engine are opaque.
mod chunks;
mod table;

use sha2::{Digest, Sha256};
use std::io::{self, Write};
use std::path::Path;
use std::sync::Arc;
use std::time::Instant;

use super::super::ArchiveError;
use super::super::source::{PartFile, Parts, SidecarAccess, SidecarKind, SidecarReference};
use super::DecodeBudget;
use super::external::Files;
use super::input::{Part, PartInput, Window, setup_lzma};
use super::installer::u32_at;
use super::model::{Contents, Section};
use super::opening::{Opening, read_sized};

fn bad(why: &str) -> ArchiveError {
    ArchiveError::InvalidArchive(format!("Invalid Inno Setup installer: {why}"))
}

fn unsupported(why: &str) -> ArchiveError {
    ArchiveError::Unsupported(format!("Inno Setup: {why}"))
}

fn range(at: u64, len: u64, end: u64) -> Result<Window, ArchiveError> {
    Window::new(at, len, end).ok_or_else(|| bad("a field extends past its container"))
}

fn poll(opening: &Opening<'_>) -> Result<(), ArchiveError> {
    opening.cancel.check()?;
    if opening
        .budget()
        .deadline
        .is_some_and(|time| Instant::now() >= time)
    {
        return Err(ArchiveError::LimitExceeded("installer header time".into()));
    }
    Ok(())
}

fn checked(bytes: &[u8]) -> Result<&[u8], ArchiveError> {
    if bytes.len() <= 4 || crc32fast::hash(&bytes[4..]) != u32_at(bytes, 0) {
        return Err(bad("incorrect header checksum"));
    }
    Ok(&bytes[4..])
}

/// Header output is retained, unlike a streamed payload. A small
/// dictionary does not bound the decoded size of artwork or messages.
struct HeaderBuffer {
    data: Vec<u8>,
    memory: super::super::DecoderMemory,
    refusal: Option<ArchiveError>,
}

impl Write for HeaderBuffer {
    fn write(&mut self, chunk: &[u8]) -> io::Result<usize> {
        let need = self.data.len().saturating_add(chunk.len());
        if let Err(error) = self.memory.check(need as u64) {
            self.refusal = Some(error);
            return Err(io::Error::other("installer header memory"));
        }
        if self.data.capacity() < need {
            let doubled = self.data.capacity().saturating_mul(2).max(need);
            let capacity = if self.memory.limit_for(doubled as u64).is_none() {
                doubled
            } else {
                need
            };
            self.data
                .try_reserve_exact(capacity - self.data.len())
                .map_err(io::Error::other)?;
        }
        self.data.extend_from_slice(chunk);
        Ok(chunk.len())
    }
    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

/// Each block has a checked length/encoding pair and one CRC per 4 KiB
/// packet. Strip the framing in place before decoding the header stream.
fn block(opening: &Opening<'_>, at: &mut u64, end: u64) -> Result<Vec<u8>, ArchiveError> {
    let header = opening.read(range(*at, 9, end)?)?;
    let fields = checked(&header)?;
    let window = range(*at + 9, u64::from(u32_at(fields, 0)), end)?;
    let memory = opening.limits.decoder_memory;
    memory.check(window.length)?;
    let mut data = opening.read(window)?;
    *at = window.end();
    let mut filled = 0;
    for start in (0..data.len()).step_by(4100) {
        poll(opening)?;
        let stop = (start + 4100).min(data.len());
        let size = checked(&data[start..stop])?.len();
        data.copy_within(start + 4..stop, filled);
        filled += size;
    }
    data.truncate(filled);
    match fields[4] {
        0 => Ok(data),
        1 => {
            let mut decoded = HeaderBuffer {
                data: Vec::new(),
                memory,
                refusal: None,
            };
            let size = data.len() as u64;
            let report = setup_lzma(
                &mut data.as_slice(),
                &mut decoded,
                &DecodeBudget {
                    max_input: size,
                    input_limit: "installer table input bytes",
                    max_output: opening.metadata_left(),
                    output_limit: "package metadata bytes",
                    deadline: opening.budget().deadline,
                    time_limit: "installer header time",
                    cancel: opening.cancel,
                    memory: opening.limits.decoder_memory,
                    recorded_size: None,
                },
            );
            if let Some(error) = decoded.refusal {
                return Err(error);
            }
            let report = report?;
            if report.input_bytes != size {
                return Err(bad("trailing table data"));
            }
            opening.charge(report.bytes)?;
            Ok(decoded.data)
        }
        _ => Err(unsupported("unknown table compression")),
    }
}

/// Use the same read accounting and access checks for a volume header
/// as for a file inside it.
pub(super) fn read_volume(
    opening: &Opening<'_>,
    file: &Arc<PartFile>,
    window: Window,
) -> Result<Vec<u8>, ArchiveError> {
    opening.charge(window.length)?;
    let mut input = PartInput::sidecar(file, &Part::stored(window), &opening.budget(), false)?;
    read_sized(input.input(), window.length)
}

struct Payload {
    base: u64,
    end: u64,
    volume: Option<(Arc<Parts>, Arc<PartFile>)>,
}

impl Payload {
    fn read(&self, opening: &Opening<'_>, window: Window) -> Result<Vec<u8>, ArchiveError> {
        match &self.volume {
            Some((_, file)) => read_volume(opening, file, window),
            None => opening.read(window),
        }
    }
    fn external(
        opening: &Opening<'_>,
        path: &Path,
        sidecars: Option<&SidecarAccess>,
    ) -> Result<Self, ArchiveError> {
        let mut name = path
            .file_stem()
            .ok_or_else(|| bad("no installer stem"))?
            .to_os_string();
        name.push("-1.bin");
        let reference = SidecarReference::Derived(name);
        let kind = SidecarKind::Volume { index: 0 };
        let Some(access) = sidecars else {
            return Err(ArchiveError::MissingSidecar {
                kind: kind.label(),
                reference: reference.display(),
                searched: Vec::new(),
                native: Box::new(reference.native()),
            });
        };
        let parts = Parts::new(
            Arc::clone(&access.resolver),
            opening.meter.counter(),
            &access.budget,
        );
        let file = parts.resolve(kind, reference, &[access.selected], &access.budget)?;
        let end = file.len();
        let slice = read_volume(opening, &file, range(0, 12, end)?)?;
        if &slice[..8] != b"idska32\x1a" || u64::from(u32_at(&slice, 8)) != end {
            return Err(bad("wrong volume signature or length"));
        }
        Ok(Self {
            base: 0,
            end,
            volume: Some((parts, file)),
        })
    }
}

pub(super) fn open(
    opening: &Opening<'_>,
    path: &Path,
    sidecars: Option<&SidecarAccess>,
    start: u64,
    loader: u64,
) -> Result<Contents, ArchiveError> {
    let record = opening.read(range(loader, 44, start)?)?;
    if &record[..12] != b"rDlPtS\xcd\xe6\xd7{\x0b*" || u32_at(&record, 12) != 1 {
        return Err(unsupported("unknown loader layout"));
    }
    if crc32fast::hash(&record[..40]) != u32_at(&record, 40) {
        return Err(bad("incorrect loader checksum"));
    }
    let total = u64::from(u32_at(&record, 16));
    if total != opening.length {
        if total < opening.length && super::installer::certificate_trailer(opening, total)? {
            return Err(unsupported("a trailing PE certificate table"));
        }
        return Err(bad("incorrect installer length"));
    }
    let end = u64::from(u32_at(&record, 20));
    let setup = u64::from(u32_at(&record, 32));
    let data = u64::from(u32_at(&record, 36));
    if end > total || setup < start || (data == 0 && setup != start) || (data != 0 && data != start)
    {
        return Err(bad("inconsistent table and payload offsets"));
    }
    let signature = opening.read(range(setup, 64, end)?)?;
    let unicode = b"Inno Setup Setup Data (6.0.0) (u)";
    if !signature.starts_with(b"Inno Setup Setup Data ") {
        return Err(bad("missing setup signature"));
    }
    if !signature.starts_with(unicode) || signature[unicode.len()..].iter().any(|b| *b != 0) {
        return Err(unsupported(
            "only the Unicode 6.0.0 data layout is supported",
        ));
    }
    let mut pos = setup + 64;
    let mut index = Sha256::new();
    index.update(&record);
    let header = block(opening, &mut pos, end)?;
    index.update((header.len() as u64).to_le_bytes());
    index.update(&header);
    let table = table::parse(opening, &header)?;
    drop(header);
    let locations = block(opening, &mut pos, end)?;
    index.update(&locations);
    if pos != end {
        return Err(bad("unexpected data after the file tables"));
    }
    chunks::validate(opening, &locations, table.locations)?;
    let payload = if data == 0 {
        Payload::external(opening, path, sidecars)?
    } else {
        Payload {
            base: data,
            end: setup,
            volume: None,
        }
    };
    let mut contents = Contents {
        index_digest: Some(index.finalize().into()),
        ..Contents::default()
    };
    contents.fact("Format", "Inno Setup 6.0.0 Unicode");
    contents.fact("Application", table.app);
    contents.fact("Version", table.version);
    contents.fact(
        "File paths",
        "Relative to the installation folder. No setup actions run.",
    );
    let files = chunks::map(
        opening,
        &payload,
        &locations,
        table.codec,
        table.files,
        &mut contents.parts,
    )?;
    contents.fact(
        "Layout",
        if contents.parts.iter().any(|p| p.solid) {
            "Solid chunks"
        } else {
            "Independent chunks"
        },
    );
    if let Some((parts, file)) = payload.volume {
        contents.fact("Media", "One external volume");
        contents.external = Some(Box::new(Files {
            parts: Some(parts),
            members: vec![Ok(file); contents.parts.len()],
        }));
    }
    contents.sections.push(Section::Items(files));
    contents.unlisted =
        Some("The setup program and its installation settings are outside this file list.".into());
    Ok(contents)
}
