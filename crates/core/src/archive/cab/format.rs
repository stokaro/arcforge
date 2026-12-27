//! The records of one cabinet file, as MS-CAB describes them: the header,
//! the folders, the files and the data blocks. Every count, length and
//! offset is checked against the cabinet's length before it is used.

use super::super::ArchiveError;
use super::bytes::{Ahead, CabinetFile};

pub(in crate::archive) const SIGNATURE: &[u8; 4] = b"MSCF";
pub(super) const HEADER: usize = 36;
const PREVIOUS: u16 = 0x0001;
const NEXT: u16 = 0x0002;
const RESERVE: u16 = 0x0004;
/// A file whose data starts in the cabinet before: it is in the first
/// folder, which continues one of that cabinet.
pub(in crate::archive) const FROM_PREVIOUS: u16 = 0xfffd;
/// A file whose data goes on in the next cabinet: it is in the last folder.
pub(in crate::archive) const TO_NEXT: u16 = 0xfffe;
/// A file in the one folder of a cabinet that continues both ways.
pub(in crate::archive) const BOTH: u16 = 0xffff;
/// The largest header reserve MS-CAB allows.
const MAX_HEADER_RESERVE: usize = 60_000;
/// The longest name with its terminating NUL, as MS-CAB allows it.
const MAX_NAME: usize = 256;
/// The most a data block decodes to.
pub(in crate::archive) const BLOCK_SIZE: usize = 32_768;
/// The most bytes a data block may store: a block that does not compress
/// grows by at most this much (`CAB_INPUTMAX` in libmspack's notes).
pub(in crate::archive) const MAX_PACKED: usize = BLOCK_SIZE + 6144;

/// Attributes of a file.
pub(in crate::archive) const READ_ONLY: u16 = 0x01;
pub(in crate::archive) const HIDDEN: u16 = 0x02;
pub(in crate::archive) const SYSTEM: u16 = 0x04;
pub(in crate::archive) const ARCHIVE: u16 = 0x20;
pub(in crate::archive) const EXECUTE: u16 = 0x40;
pub(in crate::archive) const NAME_IS_UTF8: u16 = 0x80;

/// How a folder's data blocks are compressed.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(in crate::archive) enum Method {
    Stored,
    Mszip,
    Quantum {
        level: u8,
        window: u8,
    },
    /// `window` is the power of two of the window's size.
    Lzx {
        window: u8,
    },
    Unknown(u16),
}

impl Method {
    pub(in crate::archive) fn from_bits(bits: u16) -> Self {
        match bits & 0x000f {
            0 => Self::Stored,
            1 => Self::Mszip,
            2 => Self::Quantum {
                level: ((bits >> 4) & 0x0f) as u8,
                window: ((bits >> 8) & 0x1f) as u8,
            },
            3 => Self::Lzx {
                window: ((bits >> 8) & 0x1f) as u8,
            },
            _ => Self::Unknown(bits),
        }
    }

    pub(in crate::archive) fn bits(self) -> u16 {
        match self {
            Self::Stored => 0,
            Self::Mszip => 1,
            Self::Quantum { level, window } => 2 | u16::from(level) << 4 | u16::from(window) << 8,
            Self::Lzx { window } => 3 | u16::from(window) << 8,
            Self::Unknown(bits) => bits,
        }
    }

    pub(in crate::archive) fn label(self) -> String {
        match self {
            Self::Stored => "None (stored)".into(),
            Self::Mszip => "MSZIP".into(),
            Self::Quantum { level, window } => {
                format!("Quantum, level {level}, {} window", window_label(window))
            }
            Self::Lzx { window } => format!("LZX, {} window", window_label(window)),
            Self::Unknown(bits) => format!("unknown method 0x{bits:04x}"),
        }
    }

    /// The codec's support record ID, for a method MS-CAB defines.
    pub(in crate::archive) fn codec(self) -> Option<&'static str> {
        match self {
            Self::Stored => Some("stored"),
            Self::Mszip => Some("mszip"),
            Self::Quantum { .. } => Some("quantum"),
            Self::Lzx { .. } => Some("lzx"),
            Self::Unknown(_) => None,
        }
    }

    /// Why ArcForge does not decode the method, when it does not.
    pub(in crate::archive) fn unsupported(self) -> Option<String> {
        match self {
            Self::Stored | Self::Mszip => None,
            Self::Lzx { window: 15..=21 } => None,
            Self::Lzx { window } => Some(format!(
                "the folder is compressed with LZX and a window of 2^{window} bytes, which MS-CAB does not define"
            )),
            Self::Quantum {
                window: arcforge_quantum::MIN_WINDOW_BITS..=arcforge_quantum::MAX_WINDOW_BITS,
                ..
            } => None,
            Self::Quantum { window, .. } => Some(format!(
                "the folder is compressed with Quantum and a window of 2^{window} bytes, which MS-CAB does not define"
            )),
            Self::Unknown(bits) => Some(format!(
                "the folder is compressed with method 0x{bits:04x}, which MS-CAB does not define"
            )),
        }
    }

    /// The memory the decoder takes, besides its buffers of one block.
    pub(in crate::archive) fn window(self) -> u64 {
        match self {
            Self::Mszip => 32 * 1024,
            Self::Lzx { window } if window <= 21 => 1 << window,
            Self::Quantum { window, .. } if window <= arcforge_quantum::MAX_WINDOW_BITS => {
                1 << window
            }
            _ => 0,
        }
    }
}

fn window_label(power: u8) -> String {
    match power {
        0..=9 => format!("2^{power}-byte"),
        10..=19 => format!("{} KiB", 1_u64 << (power - 10)),
        20..=31 => format!("{} MiB", 1_u64 << (power - 20)),
        _ => format!("2^{power}-byte"),
    }
}

/// The name of the cabinet before or after this one, and of its disk.
#[derive(Clone, Debug, Eq, PartialEq)]
pub(in crate::archive) struct Link {
    pub cabinet: Vec<u8>,
    pub disk: Vec<u8>,
}

impl Link {
    pub(in crate::archive) fn name(&self) -> String {
        String::from_utf8_lossy(&self.cabinet).into_owned()
    }
}

#[derive(Clone, Debug)]
pub(in crate::archive) struct Header {
    /// `cbCabinet`: the bytes the cabinet takes in its file.
    pub length: u32,
    /// Minor, then major version.
    pub version: [u8; 2],
    pub set_id: u16,
    /// The cabinet's place in its set, from 0.
    pub index: u16,
    pub reserve: Vec<u8>,
    pub folder_reserve: u8,
    pub data_reserve: u8,
    pub previous: Option<Link>,
    pub next: Option<Link>,
}

#[derive(Clone, Debug)]
pub(in crate::archive) struct FolderRecord {
    pub data_at: u32,
    pub blocks: u16,
    pub method: Method,
    /// The data blocks the walk at the open found, in order. A walk that
    /// stops at damage keeps the blocks before it.
    pub pieces: Vec<Piece>,
    /// The last block decodes to nothing here: its data goes on in the
    /// next cabinet.
    pub split: bool,
    /// Why the blocks after `pieces` cannot be read.
    pub damage: Option<String>,
}

/// One data block as a cabinet stores it, or the part of a block that a
/// cabinet of a set holds.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(in crate::archive) struct Piece {
    /// Where the block's header is.
    pub at: u64,
    pub checksum: u32,
    pub packed: u16,
    /// What the block decodes to; 0 for a part that goes on in the next
    /// cabinet, whose last part has the size of the whole block.
    pub size: u16,
}

#[derive(Clone, Debug)]
pub(in crate::archive) struct FileRecord {
    pub size: u32,
    pub offset: u32,
    pub folder: u16,
    pub date: u16,
    pub time: u16,
    pub attributes: u16,
    pub name: Vec<u8>,
    /// Where the record is in the cabinet.
    pub at: u64,
}

/// An Authenticode signature, which signing tools store after the
/// cabinet and record in the header's reserve.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(in crate::archive) struct Signature {
    pub at: u64,
    pub length: u64,
}

/// One cabinet file, its records read and checked.
#[derive(Clone, Debug)]
pub(in crate::archive) struct Cabinet {
    pub file: CabinetFile,
    pub header: Header,
    pub folders: Vec<FolderRecord>,
    pub files: Vec<FileRecord>,
    pub signature: Option<Signature>,
    /// Damage that keeps some of the data from being read.
    pub damage: Vec<String>,
    /// Bytes after the cabinet that are no part of it.
    pub after: Option<(u64, u64)>,
}

fn u16_at(bytes: &[u8], at: usize) -> u16 {
    u16::from_le_bytes([bytes[at], bytes[at + 1]])
}

fn u32_at(bytes: &[u8], at: usize) -> u32 {
    u32::from_le_bytes([bytes[at], bytes[at + 1], bytes[at + 2], bytes[at + 3]])
}

/// Whether a file starting with `prefix` is a cabinet.
pub(in crate::archive) fn is_cabinet(prefix: &[u8]) -> bool {
    prefix.len() >= 8 && &prefix[..4] == SIGNATURE && prefix[4..8] == [0; 4]
}

/// The length of the cabinet that starts with `bytes`, which are behind a
/// program, when its header holds together in the `room` that is there.
pub(in crate::archive) fn length_behind_program(bytes: &[u8], room: u64) -> Option<u64> {
    if bytes.len() < HEADER || !is_cabinet(bytes) || bytes[24..26] != [3, 1] {
        return None;
    }
    let length = u32_at(bytes, 8);
    let files_at = u32_at(bytes, 16);
    let has_files = u16_at(bytes, 26) != 0 && u16_at(bytes, 28) != 0;
    (has_files && (HEADER as u32..length).contains(&files_at) && u64::from(length) <= room)
        .then_some(length.into())
}

impl Cabinet {
    /// Read the records of the cabinet in `file`. A cabinet whose records do
    /// not fit is refused; data that cannot be read is noted as damage and
    /// the files before it stay readable.
    pub(in crate::archive) fn read(
        file: CabinetFile,
        cancel: &dyn Fn() -> Result<(), ArchiveError>,
    ) -> Result<Self, ArchiveError> {
        let invalid = |problem: String| ArchiveError::InvalidArchive(problem);
        let file_length = file.len();
        let mut fixed = [0; HEADER];
        file.read_exact_at(0, &mut fixed)
            .map_err(|error| match error {
                ArchiveError::InvalidArchive(_) => {
                    invalid("the file is shorter than a cabinet header".into())
                }
                error => error,
            })?;
        if !is_cabinet(&fixed) {
            return Err(invalid(
                "the file does not start with a cabinet signature".into(),
            ));
        }
        let length = u32_at(&fixed, 8);
        let files_at = u32_at(&fixed, 16);
        let version = [fixed[24], fixed[25]];
        let folder_count = u16_at(&fixed, 26);
        let file_count = u16_at(&fixed, 28);
        let flags = u16_at(&fixed, 30);
        let set_id = u16_at(&fixed, 32);
        let index = u16_at(&fixed, 34);
        let mut damage = Vec::new();
        if (length as usize) < HEADER {
            return Err(invalid(format!(
                "the header declares a cabinet of {length} bytes, less than the header itself"
            )));
        }
        let end = u64::from(length);
        if end > file_length {
            damage.push(format!(
                "the cabinet declares {end} bytes and its file has {file_length}: it is cut short"
            ));
        }
        // What the records may take: the cabinet, as far as the file has it.
        let limit = end.min(file_length);
        let mut ahead = Ahead::new(&file, HEADER as u64, limit);
        let (reserve, folder_reserve, data_reserve) = if flags & RESERVE != 0 {
            let sizes = ahead.take(4)?;
            let header_reserve = usize::from(u16_at(sizes, 0));
            let folder_reserve = sizes[2];
            let data_reserve = sizes[3];
            if header_reserve > MAX_HEADER_RESERVE {
                return Err(invalid(format!(
                    "the header reserve declares {header_reserve} bytes, more than the {MAX_HEADER_RESERVE} MS-CAB allows"
                )));
            }
            (
                ahead.take(header_reserve)?.to_vec(),
                folder_reserve,
                data_reserve,
            )
        } else {
            (Vec::new(), 0, 0)
        };
        let mut link = |present: bool| -> Result<Option<Link>, ArchiveError> {
            if !present {
                return Ok(None);
            }
            let cabinet = ahead.name("a cabinet name")?;
            let disk = ahead.name("a disk name")?;
            Ok(Some(Link { cabinet, disk }))
        };
        let previous = link(flags & PREVIOUS != 0)?;
        let next = link(flags & NEXT != 0)?;
        let mut folders = Vec::with_capacity(usize::from(folder_count));
        for _ in 0..folder_count {
            let record = ahead.take(8 + usize::from(folder_reserve))?;
            folders.push(FolderRecord {
                data_at: u32_at(record, 0),
                blocks: u16_at(record, 4),
                method: Method::from_bits(u16_at(record, 6)),
                pieces: Vec::new(),
                split: false,
                damage: None,
            });
        }
        let folders_end = ahead.position();
        let files_start = u64::from(files_at);
        if files_start < folders_end || files_start > limit {
            return Err(invalid(format!(
                "the file records are said to start at {files_start}, outside the cabinet's records"
            )));
        }
        let mut ahead = Ahead::new(&file, files_start, limit);
        let mut files = Vec::with_capacity(usize::from(file_count));
        for count in 0..file_count {
            if count % 1024 == 0 {
                cancel()?;
            }
            let at = ahead.position();
            let record = ahead.take(16)?;
            let size = u32_at(record, 0);
            let offset = u32_at(record, 4);
            let folder = u16_at(record, 8);
            let date = u16_at(record, 10);
            let time = u16_at(record, 12);
            let attributes = u16_at(record, 14);
            let name = ahead.name("a file name")?;
            match folder {
                FROM_PREVIOUS if previous.is_none() => {
                    return Err(invalid(format!(
                        "the file record at {at} continues from a previous cabinet, and the header names none"
                    )));
                }
                TO_NEXT if next.is_none() => {
                    return Err(invalid(format!(
                        "the file record at {at} continues in a next cabinet, and the header names none"
                    )));
                }
                BOTH if previous.is_none() || next.is_none() => {
                    return Err(invalid(format!(
                        "the file record at {at} continues both ways, and the header does not name both cabinets"
                    )));
                }
                FROM_PREVIOUS | TO_NEXT | BOTH if folder_count == 0 => {
                    return Err(invalid(format!(
                        "the file record at {at} is in a folder, and the cabinet has none"
                    )));
                }
                FROM_PREVIOUS | TO_NEXT | BOTH => {}
                index if index >= folder_count => {
                    return Err(invalid(format!(
                        "the file record at {at} is in folder {index}, and the cabinet has {folder_count}"
                    )));
                }
                _ => {}
            }
            files.push(FileRecord {
                size,
                offset,
                folder,
                date,
                time,
                attributes,
                name,
                at,
            });
        }
        let records_end = ahead.position();
        let signature = signature(&reserve, end, file_length);
        let after = match signature {
            Some(_) => None,
            None => (file_length > end).then(|| (end, file_length - end)),
        };
        let mut cabinet = Self {
            file,
            header: Header {
                length,
                version,
                set_id,
                index,
                reserve,
                folder_reserve,
                data_reserve,
                previous,
                next,
            },
            folders,
            files,
            signature,
            damage,
            after,
        };
        cabinet.walk(
            [(0, folders_end), (files_start, records_end)],
            limit,
            cancel,
        )?;
        Ok(cabinet)
    }

    /// Walk the data blocks of every folder. A folder whose blocks leave
    /// the cabinet, overlap its records or another folder's blocks, or
    /// declare more than a block holds, is damaged from there on; the
    /// blocks before stay readable.
    fn walk(
        &mut self,
        records: [(u64, u64); 2],
        limit: u64,
        cancel: &dyn Fn() -> Result<(), ArchiveError>,
    ) -> Result<(), ArchiveError> {
        let mut order: Vec<usize> = (0..self.folders.len()).collect();
        order.sort_by_key(|&index| self.folders[index].data_at);
        let mut taken: Vec<(u64, u64)> = records
            .into_iter()
            .filter(|(start, end)| start < end)
            .collect();
        let last = self.folders.len().checked_sub(1);
        let continues = self.header.next.is_some();
        let reserve = u64::from(self.header.data_reserve);
        let mut header = [0; 8];
        for index in order {
            let folder = &self.folders[index];
            let start = u64::from(folder.data_at);
            let mut at = start;
            let mut pieces = Vec::with_capacity(usize::from(folder.blocks).min(4096));
            let mut split = false;
            let mut problem = None;
            for block in 0..folder.blocks {
                if block % 4096 == 0 {
                    cancel()?;
                }
                let data_at = at + 8 + reserve;
                let there = data_at <= limit
                    && match self.file.read_exact_at(at, &mut header) {
                        Ok(()) => true,
                        Err(ArchiveError::InvalidArchive(_)) => false,
                        Err(error) => return Err(error),
                    };
                if !there {
                    problem = Some(format!(
                        "block {block} of folder {index} starts at {at}, past the end of the cabinet"
                    ));
                    break;
                }
                let checksum = u32_at(&header, 0);
                let packed = u16_at(&header, 4);
                let size = u16_at(&header, 6);
                let end = data_at + u64::from(packed);
                if end > limit {
                    problem = Some(format!(
                        "block {block} of folder {index} ends at {end}, past the end of the cabinet"
                    ));
                    break;
                }
                if let Some((from, to)) = taken.iter().find(|(from, to)| at < *to && *from < end) {
                    problem = Some(format!(
                        "block {block} of folder {index}, at {at} to {end}, overlaps the bytes at {from} to {to}, which the cabinet uses otherwise"
                    ));
                    break;
                }
                if usize::from(size) > BLOCK_SIZE || usize::from(packed) > MAX_PACKED {
                    problem = Some(format!(
                        "block {block} of folder {index} declares {packed} bytes that decode to {size}, more than a block holds"
                    ));
                    break;
                }
                if size == 0 {
                    // Only the last block of a cabinet's last folder may go
                    // on in the next cabinet.
                    if !(block + 1 == folder.blocks && continues && Some(index) == last) {
                        problem = Some(format!(
                            "block {block} of folder {index} decodes to nothing and does not go on in a next cabinet"
                        ));
                        break;
                    }
                    split = true;
                }
                pieces.push(Piece {
                    at,
                    checksum,
                    packed,
                    size,
                });
                at = end;
            }
            if at > start {
                taken.push((start, at));
            }
            let folder = &mut self.folders[index];
            folder.pieces = pieces;
            folder.split = split;
            if let Some(problem) = problem {
                folder.damage = Some(problem.clone());
                self.damage.push(problem);
            }
        }
        Ok(())
    }

    /// The cabinet's file name, for messages.
    pub(in crate::archive) fn name(&self) -> &str {
        self.file.name()
    }
}

/// The signature the header's reserve records, when it records one: 20
/// bytes, the first four `00 00 10 00`, then the signature's offset and
/// length. Signing tools put the signature right after the cabinet.
fn signature(reserve: &[u8], end: u64, file_length: u64) -> Option<Signature> {
    if reserve.len() != 20 || reserve[..4] != [0, 0, 0x10, 0] {
        return None;
    }
    let at = u64::from(u32_at(reserve, 4));
    let length = u64::from(u32_at(reserve, 8));
    (at == end && length > 0 && at.checked_add(length)? == file_length)
        .then_some(Signature { at, length })
}

/// The attributes as words.
pub(in crate::archive) fn attribute_names(attributes: u16) -> String {
    let names: Vec<&str> = [
        (READ_ONLY, "read-only"),
        (HIDDEN, "hidden"),
        (SYSTEM, "system"),
        (ARCHIVE, "archive"),
        (EXECUTE, "run after extraction"),
    ]
    .into_iter()
    .filter(|(bit, _)| attributes & bit != 0)
    .map(|(_, name)| name)
    .collect();
    if names.is_empty() {
        "none".into()
    } else {
        names.join(", ")
    }
}

/// A name at most [`MAX_NAME`] bytes long with its NUL.
pub(in crate::archive) fn take_name(bytes: &[u8]) -> Option<(Vec<u8>, usize)> {
    let end = bytes.iter().take(MAX_NAME).position(|&byte| byte == 0)?;
    Some((bytes[..end].to_vec(), end + 1))
}
