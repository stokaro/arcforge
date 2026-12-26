//! The files that an Inno Setup installer holds.
//!
//! A loader record in the setup program says where the two tables and the
//! data are. The first table has the settings and the file list, the second
//! the place of each file's data. Conditions and scripts are shown or
//! counted, and nothing runs.
mod calls;
mod chunks;
mod cipher;
mod layout;
mod names;
mod protection;
mod records;
mod slices;

pub(super) use calls::Calls;
pub(super) use protection::Protection;

use sha2::{Digest, Sha256};
use std::io::{self, Write};
use std::path::Path;
use std::time::Instant;

use super::super::ArchiveError;
use super::super::ArchivePassword;
use super::super::source::SidecarAccess;
use super::DecodeBudget;
use super::input::{Decrypt, Window, setup_lzma};
use super::installer::u32_at;
use super::model::{Contents, Section};
use super::opening::Opening;
use layout::{ID_BYTES, Layout, PasswordFields};
use protection::Table;
use records::{ENCRYPTION_BYTES, Encrypts};
use slices::{Payload, Slices};

fn bad(why: &str) -> ArchiveError {
    ArchiveError::InvalidArchive(format!("Invalid Inno Setup installer: {why}"))
}

fn unsupported(why: &str) -> ArchiveError {
    ArchiveError::Unsupported(format!("Inno Setup: {why}"))
}

fn range(at: u64, len: u64, end: u64) -> Result<Window, ArchiveError> {
    Window::new(at, len, end).ok_or_else(|| bad("a field extends past its container"))
}

/// The bytes of a table between two looks at the limits.
const PIECE: usize = 1 << 20;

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
/// packet. Strip the framing in place, and decrypt what is left, before
/// decoding the header stream.
fn block(
    opening: &Opening<'_>,
    layout: Layout,
    (at, end): (&mut u64, u64),
    decrypt: Option<Decrypt>,
) -> Result<Vec<u8>, ArchiveError> {
    let width = if layout.wide_blocks() { 13 } else { 9 };
    let header = opening.read(range(*at, width, end)?)?;
    let fields = checked(&header)?;
    let mut length = u64::from(u32_at(fields, 0));
    if layout.wide_blocks() {
        length |= u64::from(u32_at(fields, 4)) << 32;
    }
    let window = range(*at + width, length, end)?;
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
    if let Some(mut decrypt) = decrypt {
        for piece in data.chunks_mut(PIECE) {
            poll(opening)?;
            decrypt(piece);
        }
    }
    match fields[fields.len() - 1] {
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

/// Where the loader record says the tables and the data are.
struct Offsets {
    total: u64,
    setup: u64,
    /// Zero when the data is in files of its own.
    data: u64,
    record: Vec<u8>,
}

fn offsets(opening: &Opening<'_>, loader: u64, start: u64) -> Result<Offsets, ArchiveError> {
    let mut record = opening.read(range(loader, 44, start)?)?;
    if &record[..12] != b"rDlPtS\xcd\xe6\xd7{\x0b*" {
        return Err(unsupported("unknown loader layout"));
    }
    let small = |record: &[u8], at| u64::from(u32_at(record, at));
    let wide = |record: &[u8], at| small(record, at) | small(record, at + 4) << 32;
    let (total, setup, data) = match u32_at(&record, 12) {
        1 => (small(&record, 16), small(&record, 32), small(&record, 36)),
        2 => {
            record.extend(opening.read(range(loader + 44, 20, start)?)?);
            (wide(&record, 16), wide(&record, 40), wide(&record, 48))
        }
        version => {
            return Err(unsupported(&format!("unknown loader version {version}")));
        }
    };
    let sum = record.len() - 4;
    if crc32fast::hash(&record[..sum]) != u32_at(&record, sum) {
        return Err(bad("incorrect loader checksum"));
    }
    if total > opening.length {
        return Err(bad("incorrect installer length"));
    }
    if setup < start || (data != 0 && data < start) || data > total {
        return Err(bad("inconsistent table and payload offsets"));
    }
    Ok(Offsets {
        total,
        setup,
        data,
        record,
    })
}

fn count(number: u64, one: &str, more: &str) -> String {
    format!("{number} {}", if number == 1 { one } else { more })
}

pub(super) fn open(
    opening: &Opening<'_>,
    path: &Path,
    (sidecars, password): (Option<&SidecarAccess>, Option<&ArchivePassword>),
    start: u64,
    loader: u64,
) -> Result<Contents, ArchiveError> {
    let offsets = offsets(opening, loader, start)?;
    let end = offsets.total;
    let signed = super::installer::signature(opening, end, bad)?;
    let id = opening.read(range(offsets.setup, ID_BYTES, end)?)?;
    let layout = Layout::of(&id)?;
    let deadline = opening.budget().deadline;
    let mut index = Sha256::new();
    index.update(&offsets.record);
    index.update(&id);
    let mut at = offsets.setup + ID_BYTES;
    let outer = if layout.password() == PasswordFields::Separate {
        let record = opening.read(range(at, 4 + ENCRYPTION_BYTES, end)?)?;
        at += 4 + ENCRYPTION_BYTES;
        Some(records::encryption(checked(&record)?)?)
    } else {
        None
    };
    let mut protection = outer
        .filter(|outer| outer.encrypts == Encrypts::Everything)
        .map(|outer| Protection::new(outer.check, true, password));
    let mut table = |which: Table| {
        let decrypt = match &protection {
            Some(protection) => protection.table(which, opening.cancel, deadline)?,
            None => None,
        };
        let bytes = block(opening, layout, (&mut at, end), decrypt)?;
        index.update((bytes.len() as u64).to_le_bytes());
        for piece in bytes.chunks(PIECE) {
            poll(opening)?;
            index.update(piece);
        }
        Ok::<_, ArchiveError>(bytes)
    };
    let header = table(Table::Header)?;
    let setup = records::parse(opening, layout, outer, &header)?;
    drop(header);
    let bytes = table(Table::Locations)?;
    let locations = chunks::Locations::read(opening, layout, &bytes, setup.locations)?;
    drop(bytes);

    let mut payload = if offsets.data == 0 {
        Payload::Slices(Box::new(Slices::new(
            opening,
            path,
            sidecars,
            layout,
            setup.slices_per_disk,
        )?))
    } else {
        Payload::Inside {
            base: offsets.data,
            end,
        }
    };
    let mut contents = Contents {
        index_digest: Some(index.finalize().into()),
        ..Contents::default()
    };
    let locks = locations.parts(opening, layout, setup.codec, &mut payload, &mut contents)?;
    if locations.encrypted() {
        let protection = protection
            .get_or_insert_with(|| Protection::new(setup.encryption.check, false, password));
        protection.set_locks(locks);
        protection.check_given(opening.cancel, deadline)?;
    }

    let mut items = locations.items(&contents.parts, setup.files);
    let in_app = setup.in_app;
    for item in &mut items {
        if in_app {
            item.name.drain(..names::APP.len() + 1);
        } else if item.name.is_empty() {
            item.name = b"unnamed".to_vec();
        }
    }

    contents.fact("Format", layout.label());
    contents.fact("Application", setup.app);
    contents.fact("Version", setup.version);
    contents.fact(
        "File paths",
        if in_app {
            "Relative to the installation folder, {app}. No setup actions run."
        } else {
            "The first folder is the constant that setup replaces, such as {app} for the installation folder. No setup actions run."
        },
    );
    contents.fact(
        "Layout",
        if contents.parts.iter().any(|p| p.solid) {
            "Solid chunks"
        } else {
            "Independent chunks"
        },
    );
    if let Payload::Slices(slices) = payload {
        let volumes = slices.count();
        contents.fact("Media", count(volumes.into(), "data file", "data files"));
        if let Some(files) = &mut contents.external {
            files.volumes = volumes;
            files.parts = slices.into_parts();
        }
    }
    match &protection {
        Some(protection) => contents.fact(
            "Encryption",
            if protection.headers() {
                format!("{}, with the file list", protection.cipher())
            } else {
                protection.cipher().to_owned()
            },
        ),
        None if setup.asks_password => contents.fact(
            "Password",
            "Setup asks for one, but the files are not encrypted and open without it",
        ),
        None => {}
    }
    if setup.absent > 0 {
        contents.fact(
            "Not in the installer",
            format!(
                "{} that setup makes, downloads or takes from another place",
                count(setup.absent, "file entry", "file entries")
            ),
        );
    }
    if setup.script {
        contents.fact("Script", "Compiled code, which does not run here");
    }
    if !setup.actions.is_empty() {
        let actions: Vec<String> = setup
            .actions
            .iter()
            .map(|(label, number)| format!("{label}: {number}"))
            .collect();
        contents.fact("Other setup actions", actions.join(", "));
    }
    if setup.uneven {
        contents.warnings.push(
            "The settings after the file list do not have the form that this version of Inno Setup writes. The files are not affected.".into(),
        );
    }
    contents.protection = protection.map(Box::new);
    contents.sections.push(Section::Items(items));
    super::installer::describe_signature(&mut contents, signed);
    contents.unlisted =
        Some("The setup program and its installation settings are outside this file list.".into());
    Ok(contents)
}

/// What the tests need to make an installer.
#[cfg(test)]
pub(in crate::archive) mod tools {
    pub(in crate::archive) use super::calls::tests::encode as encode_calls;
    pub(in crate::archive) use super::cipher::{Arc4, XChaCha20, pbkdf2};

    /// How many keys this thread derived from a password.
    pub(in crate::archive) fn derived() -> usize {
        super::cipher::DERIVED.with(std::cell::Cell::get)
    }
}
