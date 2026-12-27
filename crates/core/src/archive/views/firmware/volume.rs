//! Volumes and the files in them, as in the Platform Initialization
//! specification, volume 3.
use super::{
    ArchiveError, FormatDetail, From, HEADER, Reader, Region, Span, dword, guid, invalid, qword,
    size24, sum, word,
};
use std::sync::Arc;

const FFS2: [u8; 16] = [
    0x78, 0xe5, 0x8c, 0x8c, 0x3d, 0x8a, 0x1c, 0x4f, 0x99, 0x35, 0x89, 0x61, 0x85, 0xc3, 0x2d, 0xd3,
];
const FFS3: [u8; 16] = [
    0x7a, 0xc0, 0x73, 0x54, 0xcb, 0x3d, 0xca, 0x4d, 0xbd, 0x6f, 0x1e, 0x96, 0x89, 0xe7, 0x34, 0x9a,
];
/// The volume with the settings of the firmware.
const VARIABLES: [u8; 16] = [
    0x8d, 0x2b, 0xf1, 0xff, 0x96, 0x76, 0x8b, 0x4c, 0xa9, 0x85, 0x27, 0x47, 0x07, 0x5b, 0x4f, 0x50,
];
/// What a file header takes, and the one of a file of more than 16 MiB.
const FILE: usize = 24;
const LARGE_FILE: usize = 32;
/// A file that only fills space.
const PAD: u8 = 0xf0;
/// How much a checksum takes at a time.
const PART: usize = 32768;

#[derive(Clone, Copy, PartialEq)]
pub(super) enum Kind {
    /// The third version allows files and sections of more than 16 MiB.
    Files {
        version: u8,
    },
    Variables,
    Other,
}

/// The header of a volume.
pub(super) struct Header {
    pub kind: Kind,
    pub len: usize,
    /// Where the files or variables start.
    pub start: usize,
    /// What a byte without data is.
    erased: u8,
    system: String,
    /// The name of the volume, in its extended header.
    id: Option<String>,
    revision: u8,
    sound: bool,
    pub wrong: Vec<&'static str>,
}

impl Header {
    /// Read the header at the start of `b`, which can be cut behind it.
    pub fn parse(b: &[u8]) -> Result<Self, ArchiveError> {
        let fields = || {
            let marked = b.get(40..44)? == b"_FVH";
            let numbers = (qword(b, 32)?, word(b, 48)?, word(b, 52)?, dword(b, 44)?);
            marked.then_some((b.get(16..32)?, numbers, *b.get(55)?))
        };
        let Some((id, (len, size, extended, attributes), revision)) = fields() else {
            return Err(invalid("no volume header"));
        };
        let kind = match id {
            id if id == FFS2 => Kind::Files { version: 2 },
            id if id == FFS3 => Kind::Files { version: 3 },
            id if id == VARIABLES => Kind::Variables,
            _ => Kind::Other,
        };
        let len = usize::try_from(len).map_err(|_| invalid("volume length"))?;
        if size < HEADER || size % 2 != 0 || size > len || !matches!(revision, 1 | 2) {
            return Err(invalid("volume header length"));
        }
        let mut wrong = Vec::new();
        let mut sound = false;
        if let Some(header) = b.get(..size) {
            let total = header.as_chunks::<2>().0.iter();
            sound = total.fold(0u16, |n, w| n.wrapping_add(u16::from_le_bytes(*w))) == 0;
            if !sound {
                wrong.push("the checksum of the volume header does not match");
            }
            if header.get(56..).and_then(blocks) != Some(len as u64) {
                wrong.push("the block map has another length than the volume");
            }
        }
        let system = guid(id).unwrap_or_default();
        let mut start = size.next_multiple_of(8);
        let mut id = None;
        // The first revision has no extended header.
        let extended = if revision == 2 { extended } else { 0 };
        if extended != 0 {
            match b.get(extended..extended + 20) {
                Some(more) if extended >= size => {
                    id = guid(more);
                    let more = dword(more, 16).unwrap_or(u32::MAX);
                    let end = extended.saturating_add(more as usize);
                    if end <= len {
                        start = end.next_multiple_of(8);
                    } else {
                        wrong.push("the extended header is longer than the volume");
                    }
                }
                Some(_) => wrong.push("the extended header has a wrong place"),
                // The caller has only the first part.
                None => {}
            }
        }
        Ok(Self {
            kind,
            len,
            start,
            erased: if attributes & 0x800 != 0 { 0xff } else { 0 },
            system,
            id,
            revision,
            sound,
            wrong,
        })
    }

    /// The marker alone can be a part of other data.
    pub fn is_likely(&self) -> bool {
        self.sound || self.kind != Kind::Other
    }

    pub fn name(&self) -> &'static str {
        match self.kind {
            Kind::Variables => "Variable storage",
            _ => "Volume",
        }
    }

    pub fn system(&self) -> &'static str {
        match self.kind {
            Kind::Files { version: 3 } => "FFS3",
            Kind::Files { .. } => "FFS2",
            Kind::Variables => "Variable storage",
            Kind::Other => "Unknown",
        }
    }

    pub fn details(&self) -> Vec<FormatDetail> {
        let mut details = vec![
            FormatDetail::new("File system", self.system().into()),
            FormatDetail::new("File system GUID", self.system.clone()),
        ];
        if let Some(id) = &self.id {
            details.push(FormatDetail::new("Volume GUID", id.clone()));
        }
        details.push(FormatDetail::new(
            "Volume revision",
            self.revision.to_string(),
        ));
        details.push(FormatDetail::new("Volume length", self.len.to_string()));
        details
    }
}

/// How long the volume is by the map of its blocks, if the map has an end.
fn blocks(map: &[u8]) -> Option<u64> {
    let mut total = 0u64;
    for pair in map.as_chunks::<8>().0 {
        match (dword(pair, 0)?, dword(pair, 4)?) {
            (0, 0) => return Some(total),
            (count, len) => total = total.checked_add(u64::from(count) * u64::from(len))?,
        }
    }
    None
}

/// A file has no magic number. So a complete header with its checksum is
/// needed to recognize one by itself.
pub(super) fn is_file(prefix: &[u8]) -> bool {
    let Some(header) = prefix.first_chunk::<FILE>() else {
        return false;
    };
    matches!(header[23], 7 | 0xf8)
        && header[19] & 0x81 == 0
        && matches!(header[18], 1..=0xf)
        && size24(header, 20).is_some_and(|len| len >= FILE)
        && header_matches(header)
        && (header[19] & 0x40 != 0 || header[17] == 0xaa)
}

/// The checksum of a header leaves the one of the data and the state out.
fn header_matches(b: &[u8]) -> bool {
    match (b.get(17), b.get(23)) {
        (Some(data), Some(state)) => sum(b) == data.wrapping_add(*state),
        _ => false,
    }
}

/// The size of the file at the start of `b` and of its header.
fn size(b: &[u8]) -> Option<(usize, usize)> {
    let header = b.first_chunk::<FILE>()?;
    let (head, len) = match qword(b, 24) {
        Some(len) if header[19] & 1 != 0 => (LARGE_FILE, usize::try_from(len).ok()?),
        _ => (FILE, size24(header, 20)?),
    };
    (head..=b.len()).contains(&len).then_some((len, head))
}

/// What a file is for.
fn purpose(kind: u8) -> &'static str {
    match kind {
        0x01 => "raw data",
        0x02 => "sections",
        0x03 => "security core",
        0x04 => "PEI core",
        0x05 => "DXE core",
        0x06 => "PEI module",
        0x07 => "DXE driver",
        0x08 => "PEI module and DXE driver",
        0x09 => "application",
        0x0a => "MM module",
        0x0b => "volume image",
        0x0c => "MM module and DXE driver",
        0x0d => "MM core",
        0x0e => "standalone MM module",
        0x0f => "standalone MM core",
        PAD => "fills space",
        _ => "not known",
    }
}

impl Reader<'_, '_> {
    /// A file by itself, without a volume.
    pub(super) fn standalone(&mut self, whole: Span) -> Result<(), ArchiveError> {
        self.ix.retain(whole.len)?;
        let bytes = Arc::new(self.ix.read(whole)?);
        let area = Region::whole(&bytes, From::Input(whole.at));
        let Some((len, head)) = size(area.bytes()) else {
            return Err(invalid("the file ends before its length"));
        };
        self.file(area.part(0, len)?, head, "Files/001", 0)?;
        if len < area.len {
            let rest = area.rest(len);
            let id = self.publish(rest, "Rest.bin".into(), Vec::new())?;
            self.ix
                .row_mut(id)
                .warnings
                .push("These bytes are behind the end of the file.".into());
        }
        Ok(())
    }

    /// The files of a volume, up to its free space.
    pub(super) fn files(
        &mut self,
        area: Region<'_>,
        header: &Header,
        root: &str,
        depth: u32,
    ) -> Result<(), ArchiveError> {
        let erased = |bytes: &[u8]| bytes.iter().all(|byte| *byte == header.erased);
        let mut at = header.start;
        let mut number = 0;
        while at < area.len {
            self.ix.check()?;
            let rest = area.rest(at);
            let bytes = rest.bytes();
            if erased(&bytes[..bytes.len().min(FILE)]) {
                let used = bytes
                    .chunks(FILE)
                    .position(|part| !erased(part))
                    .map(|part| part * FILE / 8 * 8);
                if let Some(used) = used {
                    let path = format!("{root}Data after the free space.bin");
                    self.publish(rest.rest(used), path, Vec::new())?;
                }
                return Ok(());
            }
            // A bit of the state that is set later stands for more.
            let state = bytes.get(23).map_or(0, |state| state ^ header.erased);
            if bytes.len() >= FILE && (state & 0x20 != 0 || state & 2 == 0 && state & 1 != 0) {
                // The header was never finished, so only its own size counts.
                self.unused += 1;
                at += FILE;
                continue;
            }
            let known = size(bytes).filter(|(len, head)| {
                header_matches(&bytes[..*head]) || {
                    // A damaged header in front of a sound one.
                    let next = rest.rest(len.next_multiple_of(8)).bytes();
                    next.is_empty()
                        || erased(&next[..next.len().min(FILE)])
                        || size(next).is_some_and(|(_, head)| header_matches(&next[..head]))
                }
            });
            let Some((len, head)) = known else {
                let path = format!("{root}Rest.bin");
                let id = self.publish(rest, path.clone(), Vec::new())?;
                self.damage(Some(id), &path, "a file header in the volume is wrong");
                return Ok(());
            };
            if state & 0x10 != 0 || state & 4 == 0 {
                self.unused += 1;
            } else {
                number += 1;
                let folder = format!("{root}Files/{number:03}");
                self.file(rest.part(0, len)?, head, &folder, depth)?;
            }
            at += len.next_multiple_of(8);
        }
        Ok(())
    }

    /// List one file under `folder`, which gets the name that the file has.
    fn file(
        &mut self,
        record: Region<'_>,
        head: usize,
        folder: &str,
        depth: u32,
    ) -> Result<(), ArchiveError> {
        self.files += 1;
        let bytes = record.bytes();
        let Some(&header) = bytes.first_chunk::<FILE>() else {
            return Err(invalid("the file ends in its header"));
        };
        let (kind, data) = (header[18], record.rest(head));
        let with_sections = matches!(kind, 2..=0xf);
        let title = if with_sections {
            super::sections::title(data.bytes())
        } else {
            (kind == PAD).then(|| "Padding".to_owned())
        };
        let folder = match title {
            Some(title) => format!("{folder} {title}"),
            None => folder.to_owned(),
        };
        let mut wrong = Vec::new();
        if !header_matches(&bytes[..head]) {
            wrong.push("the checksum of the file header does not match");
        }
        let checksum = if header[19] & 0x40 == 0 {
            "Omitted"
        } else {
            let mut check = header[17];
            for part in data.bytes().chunks(PART) {
                self.ix.check()?;
                check = check.wrapping_add(sum(part));
            }
            if check == 0 {
                "Matches"
            } else {
                wrong.push("the checksum of the file does not match");
                "Does not match"
            }
        };
        let path = format!("{folder}/File.ffs");
        let id = self.publish(
            record,
            path.clone(),
            vec![
                FormatDetail::new("File GUID", guid(bytes).unwrap_or_default()),
                FormatDetail::new("File type", format!("0x{kind:02X} ({})", purpose(kind))),
                FormatDetail::new("File checksum", checksum.into()),
            ],
        )?;
        for reason in wrong {
            self.damage(Some(id), &path, reason);
        }
        match kind {
            1 => self
                .publish(data, format!("{folder}/Data.bin"), Vec::new())
                .map(drop),
            _ if with_sections => self.sections(data, &format!("{folder}/Sections"), depth, true),
            PAD => Ok(()),
            _ => {
                self.count_unknown(format!("file of type 0x{kind:02X}"));
                Ok(())
            }
        }
    }
}
