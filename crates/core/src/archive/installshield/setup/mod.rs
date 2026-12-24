//! Setup programs of InstallShield (#1017): the files that a program has
//! after its last section. The program is never run.

mod layout;

use std::fs::File;
use std::io::{BufReader, Read, Seek, SeekFrom};
use std::sync::Arc;

use flate2::Decompress;
use sha2::{Digest, Sha256};

use super::{DEFLATE, SETUP, STORED, inflate, invalid};
use crate::archive::derived;
use crate::archive::members::{CHUNK, Costs, Decoded, MemberFormat, MemberSession, entries, hex};
use crate::archive::provider::BudgetReader;
use crate::archive::registry::{ArchiveContents, OpenedArchive};
use crate::archive::source::{ReadMeter, ReadSource, SourceWindow};
use crate::archive::tar::part;
use crate::archive::{
    ArchiveEntry, ArchiveError, ArchiveLimits, CancellationToken, EntryId, FilenamePolicy,
    FormatDetail, OpenPhase, OpenProgress, OpenProgressSink, ProviderMetadataProperties,
};
use layout::{Code, Layout, Member, Name, Payload};

/// The buffers for the packed and the unpacked bytes, and the window and the
/// tables of Deflate.
const MEMORY: u64 = 4 * CHUNK as u64;

/// Where the files that InstallShield put in the program `file` start, if it
/// has any, and how much was read to know it.
pub(super) fn locate(
    file: &File,
    limits: &ArchiveLimits,
    cancel: &CancellationToken,
) -> Result<(Option<u64>, u64), ArchiveError> {
    let window = SourceWindow::whole(file.metadata()?.len());
    let mut reader = BudgetReader::windowed(file.try_clone()?, window, None, limits, cancel);
    let start = layout::start(&mut reader, limits)?;
    Ok((start, reader.bytes_read()))
}

#[derive(Debug)]
struct Setup {
    payload: Payload,
}

impl Setup {
    fn member(&self, id: EntryId) -> Option<&Member> {
        self.payload.members.get(usize::try_from(id).ok()?)
    }

    fn deflated(&self) -> usize {
        let deflated = |member: &&Member| member.deflated;
        self.payload.members.iter().filter(deflated).count()
    }
}

/// The stored bytes of a file without the code.
struct Stored<'a> {
    reader: &'a mut BudgetReader,
    left: u64,
    /// The position in the file, or in its block of 1,024 bytes.
    at: u64,
    code: Option<&'a Code>,
}

impl Read for Stored<'_> {
    fn read(&mut self, buffer: &mut [u8]) -> std::io::Result<usize> {
        let count = buffer
            .len()
            .min(usize::try_from(self.left).unwrap_or(usize::MAX));
        let count = self.reader.read(&mut buffer[..count])?;
        if count == 0 && self.left > 0 && !buffer.is_empty() {
            return Err(std::io::ErrorKind::UnexpectedEof.into());
        }
        self.left -= count as u64;
        if let Some(Code { key, blocks }) = self.code {
            for byte in &mut buffer[..count] {
                let with = key[(self.at % key.len() as u64) as usize];
                *byte = !(with ^ byte.rotate_left(4));
                self.at += 1;
                if *blocks && self.at == 1024 {
                    self.at = 0;
                }
            }
        }
        Ok(count)
    }
}

impl MemberFormat for Setup {
    const NAME: &'static str = "InstallShield setup";
    const CHECKSUMS: bool = false;
    type State = ();

    fn costs(&self, id: EntryId) -> Option<Costs> {
        let member = self.member(id)?;
        Some(Costs {
            // A zlib stream does not say what it decodes to.
            size: (!member.deflated).then_some(member.length),
            packed: member.length,
            memory: MEMORY,
            before: 0,
        })
    }

    fn is_directory(&self, _id: EntryId) -> bool {
        false
    }

    fn refusal(&self, _id: EntryId) -> Option<&str> {
        None
    }

    /// A zlib stream ends with an Adler-32 of what it decodes to.
    fn checked(&self, id: EntryId) -> bool {
        self.member(id).is_some_and(|member| member.deflated)
    }

    fn window(&self, id: EntryId) -> Option<SourceWindow> {
        let member = self.member(id)?;
        let plain = member.code.is_none() && !member.deflated;
        SourceWindow::new(member.at, member.length)
            .ok()
            .filter(|_| plain)
    }

    fn decode(
        &self,
        id: EntryId,
        (): &mut (),
        reader: &mut BudgetReader,
        output: &mut dyn Decoded,
    ) -> Result<(), ArchiveError> {
        let member = self.member(id).ok_or(ArchiveError::EntryNotFound(id))?;
        reader.check()?;
        reader.seek(SeekFrom::Start(member.at))?;
        let mut stored = Stored {
            reader,
            left: member.length,
            at: 0,
            code: member.code.as_ref(),
        };
        let mut packed = vec![0; CHUNK];
        if !member.deflated {
            while stored.left > 0 {
                let count = stored.read(&mut packed)?;
                output.take(&packed[..count])?;
            }
            return Ok(());
        }
        let mut stored = BufReader::with_capacity(CHUNK, stored);
        let mut chunk = vec![0; CHUNK];
        let mut decoder = Decompress::new(true);
        loop {
            let count = stored.read(&mut packed)?;
            if count == 0 {
                return Err(invalid("the compressed data of a file is cut short"));
            }
            let ended = inflate(&mut decoder, &packed[..count], &mut chunk, &mut |bytes| {
                output.take(bytes)
            })?;
            if ended {
                return Ok(());
            }
        }
    }

    fn properties(&self, entry: Option<EntryId>) -> ProviderMetadataProperties {
        let mut details = Vec::new();
        let mut detail = |label, value: String| details.push(FormatDetail::new(label, value));
        match entry {
            None => {
                detail("Layout", self.payload.layout.label().into());
                detail(
                    "Setup files start at",
                    format!("byte {}", self.payload.start),
                );
                match self.payload.layout {
                    Layout::Coded => detail(
                        "Names",
                        "The names of the files are in a code that is not known, so each file has a number.".into(),
                    ),
                    Layout::Web => detail(
                        "Settings",
                        "The settings before the cabinet are in a code that is not known, and are not read.".into(),
                    ),
                    _ => {}
                }
                detail("Checks", self.checks().join(" "));
            }
            Some(id) => {
                if let Some(member) = self.member(id) {
                    if self.payload.layout == Layout::Coded {
                        detail(
                            "Name",
                            "Not known. The setup program has it in a code that is not known."
                                .into(),
                        );
                    }
                    if member.code.is_some() {
                        detail(
                            "Coding",
                            "The data is coded with the name of the file.".into(),
                        );
                    }
                }
            }
        }
        ProviderMetadataProperties {
            header_encrypted: entry.is_none().then_some(false),
            volume_count: None,
            decoded_comment: None,
            comment_encoding: None,
            format_details: details,
        }
    }

    fn checks(&self) -> Vec<String> {
        let (deflated, all) = (self.deflated(), self.payload.members.len());
        vec![if deflated == 0 {
            "The setup program has no checksums for its files. Only their lengths are known.".into()
        } else if deflated == all {
            "Each file is a zlib stream with an Adler-32, which is compared when the file is read."
                .into()
        } else {
            format!(
                "{deflated} of the {all} files are zlib streams with an Adler-32, which is compared when a file is read. The others have no checksum."
            )
        }]
    }

    fn count(&self) -> usize {
        self.payload.members.len()
    }

    fn entry(&self, id: EntryId, policy: &FilenamePolicy) -> Option<ArchiveEntry> {
        let member = self.member(id)?;
        let raw = match &member.name {
            Name::Utf8(name) | Name::Bytes(name) => hex(name),
            Name::Made(_) => String::new(),
        };
        let path = match &member.name {
            Name::Made(name) => name.clone(),
            _ => String::new(),
        };
        let mut entry = derived::entry(id, path, raw, member.length, false, member.at);
        if let Name::Utf8(name) | Name::Bytes(name) = &member.name {
            let utf8 = matches!(member.name, Name::Utf8(_));
            entry.name = part::resolve(name, utf8, policy.choice_for(id));
            entry.name.separate_backslashes();
        }
        if member.deflated {
            entry.size = 0;
            entry.container.size = None;
            entry.container.codec = Some(DEFLATE.into());
        } else {
            entry.container.codec = Some(STORED.into());
        }
        if member.unknown != 0 {
            entry.warnings.push(format!(
                "The record has the flags {:#x}, which ArcForge does not know. The contents can be coded in a way that it does not show.",
                member.unknown
            ));
        }
        Some(entry)
    }

    fn damage(&self) -> Option<String> {
        self.payload.damage.clone()
    }

    fn unlisted(&self) -> Option<String> {
        Some("the program and its settings are not listed".into())
    }
}

/// Open the files that the program at `source` has from `expected` on.
pub(super) fn open(
    source: Arc<dyn ReadSource>,
    expected: Option<u64>,
    meter: &ReadMeter,
    policy: &FilenamePolicy,
    limits: &ArchiveLimits,
    cancel: &CancellationToken,
    progress: &OpenProgressSink,
) -> Result<Option<OpenedArchive>, ArchiveError> {
    cancel.check()?;
    source.check_unchanged()?;
    progress.report(OpenProgress::bytes(OpenPhase::Reading, 0, None));
    let mut reader =
        BudgetReader::over_source(Arc::clone(&source), Some(meter.clone()), limits, cancel);
    let found = layout::find(&mut reader, limits)?;
    let opened_read = reader.bytes_read();
    let Some(payload) = found.filter(|found| expected.is_none_or(|at| at == found.start)) else {
        return match expected {
            Some(_) => Err(ArchiveError::SourceChanged),
            None => Ok(None),
        };
    };
    if let (true, Some(damage)) = (payload.members.is_empty(), &payload.damage) {
        return Err(invalid(damage.as_str()));
    }
    let mut hash = Sha256::new();
    hash.update(b"ArcForge InstallShield setup v1");
    hash.update(source.len().to_le_bytes());
    hash.update(payload.start.to_le_bytes());
    for member in &payload.members {
        let name = match &member.name {
            Name::Utf8(name) | Name::Bytes(name) => name.as_slice(),
            Name::Made(name) => name.as_bytes(),
        };
        for word in [name.len() as u64, member.at, member.length] {
            hash.update(word.to_le_bytes());
        }
        hash.update(name);
        let coded = member
            .code
            .as_ref()
            .map_or(0, |code| 1 + u8::from(code.blocks));
        hash.update([coded, u8::from(member.deflated)]);
    }
    let mut warnings = Vec::new();
    if let Some(damage) = &payload.damage {
        warnings.push(format!("The setup data is damaged: {damage}."));
    } else if payload.rest > 0 {
        warnings.push(format!(
            "The program has {} bytes after the last file, which are not read.",
            payload.rest
        ));
    }
    let setup = Setup { payload };
    let entries = entries(&setup, policy, cancel, progress)?;
    source.check_unchanged()?;
    let uncompressed_size = entries
        .iter()
        .fold(0_u64, |sum, entry| sum.saturating_add(entry.size));
    Ok(Some(OpenedArchive {
        format: SETUP.into(),
        metadata_revision: format!("{:x}", hash.finalize()),
        contents: ArchiveContents {
            entries,
            compressed_size: source.len(),
            uncompressed_size,
            comment_hex: String::new(),
            warnings,
        },
        disabled: Vec::new(),
        session: Arc::new(MemberSession {
            source,
            opened_read,
            format: setup,
        }),
    }))
}
