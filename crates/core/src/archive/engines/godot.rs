//! The PCK of a game made with Godot, alone or at the end of the program.
//! The layout follows Godot at `a7f39f7` (MIT), whose own reader and writer
//! are in `core/io/file_access_pack.cpp` and `pck_packer.cpp`. A PCK has a
//! header, a list with an MD5 for each file, and the files as they are.

use super::super::program;
use super::{
    Archive, BudgetReader, Checked, Fields, GODOT, Kind, List, MAX_NAME, Member, Opening, STORED,
    Sums, invalid, rename, unsupported,
};
use crate::archive::members::fields::Subject;
use crate::archive::registry::OpenedArchive;
use crate::archive::source::SourceWindow;
use crate::archive::{ArchiveError, FormatDetail, NameResolution};

const NAME: &str = "Godot PCK";
const SUBJECT: Subject = Subject {
    name: "Godot",
    kind: "PCK",
};
const SIGNATURE: &[u8; 4] = b"GDPC";

/// The flags of a PCK.
const DIRECTORY_ENCRYPTED: u32 = 1;
const OFFSETS_FROM_PCK: u32 = 2;
const SPARSE: u32 = 4;
/// The flags of a file.
const ENCRYPTED: u32 = 1;
const REMOVAL: u32 = 2;
const DELTA: u32 = 4;

/// The reserved words of the header.
const RESERVED: u64 = 64;
/// The smallest record of the list: a path without characters.
const RECORD: u64 = 4 + 8 + 8 + 16;

pub(super) fn recognizes(prefix: &[u8]) -> bool {
    prefix.starts_with(SIGNATURE)
}

/// Where the PCK in a program starts and ends. An export writes it at the
/// end of the program, then its length and the signature once more. If the
/// program was signed after that, a signature follows, so the section that
/// the export made for the PCK is used, as Godot does it.
pub(super) fn in_program(reader: &mut BudgetReader) -> Result<Option<(u64, u64)>, ArchiveError> {
    let length = reader.len();
    if length < 12 {
        return Ok(None);
    }
    if let Some(found) = before_trailer(reader, length)? {
        return Ok(Some(found));
    }
    let Some((at, size)) = program::section(reader, b"pck\0\0\0\0\0")? else {
        return Ok(None);
    };
    let Some(end) = at.checked_add(size).filter(|&end| end <= length) else {
        return Ok(None);
    };
    // The section is aligned and the PCK in it need not be.
    let mut head = [0; 12];
    if size < head.len() as u64 {
        return Ok(None);
    }
    reader.read_at(at, &mut head)?;
    let start = (0..8).find(|&skip| head[skip..].starts_with(SIGNATURE));
    Ok(start.map(|skip| (at + skip as u64, end)))
}

/// The PCK whose length and signature are the last 12 bytes before `end`.
fn before_trailer(reader: &mut BudgetReader, end: u64) -> Result<Option<(u64, u64)>, ArchiveError> {
    let mut tail = [0; 12];
    reader.read_at(end - 12, &mut tail)?;
    let [length @ .., _, _, _, _] = tail;
    let start = (end - 12).checked_sub(u64::from_le_bytes(length));
    let Some(start) = start.filter(|&start| start > 0 && tail.ends_with(SIGNATURE)) else {
        return Ok(None);
    };
    let mut head = [0; 4];
    reader.read_at(start, &mut head)?;
    Ok((head == *SIGNATURE).then_some((start, end - 12)))
}

#[derive(Debug)]
struct Pck {
    version: u32,
    engine: [u32; 3],
    sparse: bool,
    /// Where it starts in the file, which is after the program if not 0.
    start: u64,
}

impl Kind for Pck {
    const NAME: &'static str = NAME;
    const FORMAT: &'static str = GODOT;
    const CHECKSUMS: bool = true;
    /// Where the data is, if it lies in the PCK.
    type Body = Option<SourceWindow>;
    type State = ();

    fn utf8(&self, _member: &Member<Self::Body>) -> bool {
        true
    }

    fn decode(
        &self,
        member: &Member<Self::Body>,
        _state: &mut (),
        reader: &mut BudgetReader,
        output: &mut Checked<'_>,
    ) -> Result<(), ArchiveError> {
        let data = member
            .body
            .ok_or_else(|| invalid(NAME, "the data of a file lies outside it"))?;
        output.copy(reader, data.start(), data.len(), &mut |_| {})
    }

    fn path(&self, _member: &Member<Self::Body>, name: &mut NameResolution) {
        // Every path is below the folder of the project. Godot up to 4.3
        // writes its name in front.
        rename(name, |path| {
            path.strip_prefix("res://").unwrap_or(path).to_owned()
        });
    }

    fn window(&self, member: &Member<Self::Body>) -> Option<SourceWindow> {
        member.body.filter(|_| member.sums == Sums::default())
    }

    fn details(&self, member: Option<&Member<Self::Body>>) -> Vec<FormatDetail> {
        if member.is_some() {
            return Vec::new();
        }
        let [major, minor, patch] = self.engine;
        let mut details = vec![
            FormatDetail::new("PCK version", self.version.to_string()),
            FormatDetail::new("Godot version", format!("{major}.{minor}.{patch}")),
        ];
        if self.start > 0 {
            details.push(FormatDetail::new(
                "PCK starts at",
                format!("byte {}", self.start),
            ));
        }
        if self.sparse {
            details.push(FormatDetail::new(
                "Files",
                "Beside the PCK, which only lists them".into(),
            ));
        }
        details
    }

    fn checks(&self) -> Vec<String> {
        vec!["A file has an MD5, which is compared when the file is read. An MD5 of zeros means that the writer made none.".into()]
    }

    fn unlisted(&self) -> Option<String> {
        (self.start > 0).then(|| "the program before the PCK is not listed".into())
    }
}

/// Why a file is not read, from its flags.
fn refusal(flags: u32, sparse: bool) -> Option<String> {
    Some(match flags {
        _ if flags & REMOVAL != 0 => {
            "This entry of a Godot patch has no data. It removes the file from the PCK that the patch is for.".into()
        }
        _ if flags & ENCRYPTED != 0 => {
            "The file is encrypted. The key is not in the PCK, and ArcForge cannot take the key of a game yet.".into()
        }
        _ if flags & DELTA != 0 => {
            "This entry of a Godot patch has only the changes to a file of another PCK.".into()
        }
        0 if sparse => {
            "The file is not in the PCK. A sparse PCK only lists files that are beside it.".into()
        }
        0 => return None,
        _ => format!("The file has flags that ArcForge does not know ({flags:#x})."),
    })
}

pub(super) fn open(
    opening: Opening<'_>,
    mut reader: BudgetReader,
    start: u64,
    end: u64,
) -> Result<OpenedArchive, ArchiveError> {
    let mut fields = Fields::new(&mut reader, start, end, SUBJECT)?;
    fields.skip(4)?;
    let version = fields.u32()?;
    if !(1..=4).contains(&version) {
        return Err(unsupported(
            NAME,
            format_args!("version {version} is not one of the versions 1 to 4 that ArcForge reads"),
        ));
    }
    let engine = [fields.u32()?, fields.u32()?, fields.u32()?];
    let (mut flags, mut base) = (0, 0);
    if version > 1 {
        flags = fields.u32()?;
        base = fields.u64()?;
    }
    let from_start = |offset: u64, what: &str| {
        offset
            .checked_add(start)
            .ok_or_else(|| invalid(NAME, format_args!("{what} lies outside the file")))
    };
    if version > 2 || flags & OFFSETS_FROM_PCK != 0 {
        base = from_start(base, "the data")?;
    }
    if flags & DIRECTORY_ENCRYPTED != 0 {
        return Err(unsupported(
            NAME,
            "its list of files is encrypted. The key is not in the PCK, and ArcForge cannot take the key of a game yet",
        ));
    }
    let sparse = flags & SPARSE != 0;
    if version > 2 {
        let list = from_start(fields.u64()?, "the list of files")?;
        drop(fields);
        fields = Fields::new(&mut reader, list, end, SUBJECT)?;
    } else {
        fields.skip(RESERVED)?;
    }

    let count = u64::from(fields.u32()?);
    let record = if version > 1 { RECORD + 4 } else { RECORD };
    // A list that cannot fit is refused before it is read.
    fields.room(count * record)?;
    let mut list = List::new(opening.limits);
    for index in 0..count {
        if index % 1024 == 0 {
            opening.report(index, count);
        }
        let length = fields.u32()?;
        let mut name = fields.bytes(length.into(), MAX_NAME)?;
        // The writer fills a path up to a multiple of 4.
        name.truncate(
            name.iter()
                .rposition(|&byte| byte != 0)
                .map_or(0, |at| at + 1),
        );
        let (at, size) = (fields.u64()?, fields.u64()?);
        let md5: [u8; 16] = fields.array()?;
        let flags = if version > 1 { fields.u32()? } else { 0 };
        let at = base
            .checked_add(at)
            .ok_or_else(|| invalid(NAME, "the data of a file lies outside it"))?;
        list.push(Member {
            name,
            size,
            packed: if sparse { 0 } else { size },
            at,
            sums: Sums {
                crc32: None,
                md5: (md5 != [0; 16]).then_some(md5),
            },
            codec: Some(STORED.into()),
            encrypted: flags & ENCRYPTED != 0,
            refusal: refusal(flags, sparse),
            body: at
                .checked_add(size)
                .filter(|&last| last <= end)
                .and_then(|_| SourceWindow::new(at, size).ok()),
        })?;
    }
    drop(fields);
    let facts = [start, end, version.into(), flags.into()];
    let read = reader.bytes_read();
    opening.finish(
        Archive {
            kind: Pck {
                version,
                engine,
                sparse,
                start,
            },
            members: list.members,
            warnings: Vec::new(),
        },
        &facts,
        read,
    )
}
