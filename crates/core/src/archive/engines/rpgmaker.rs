//! The archives of RPG Maker: version 1 of XP and VX (`.rgssad`, `.rgss2a`)
//! and version 3 of VX Ace (`.rgss3a`). Names, sizes and data are masked with
//! a key that is a constant of the format or is in the header, so nothing
//! secret is needed. There is no checksum.

use super::{
    Archive, BudgetReader, Checked, Fields, Kind, List, MAX_NAME, Member, Opening, RPG_MAKER,
    STORED, Sums, invalid, unsupported,
};
use crate::archive::members::fields::Subject;
use crate::archive::registry::OpenedArchive;
use crate::archive::{ArchiveError, FormatDetail, NameResolution};

const NAME: &str = "RPG Maker archive";
const SUBJECT: Subject = Subject {
    name: "RPG Maker",
    kind: "archive",
};
const SIGNATURE: &[u8; 7] = b"RGSSAD\0";
/// The signature and the version.
const HEAD: u64 = 8;
/// Every archive of version 1 starts with this key.
const FIRST_KEY: u32 = 0xDEAD_CAFE;

pub(super) fn recognizes(prefix: &[u8]) -> bool {
    prefix.starts_with(SIGNATURE)
}

/// A key and what comes after it.
#[derive(Clone, Copy, Debug)]
struct Key(u32);

impl Key {
    fn step(&mut self) -> u32 {
        let now = self.0;
        self.0 = now.wrapping_mul(7).wrapping_add(3);
        now
    }
}

#[derive(Debug)]
struct Rgss {
    version: u8,
    /// Why there can be more files than the list has.
    cut: Option<String>,
}

impl Kind for Rgss {
    const NAME: &'static str = NAME;
    const FORMAT: &'static str = RPG_MAKER;
    const CHECKSUMS: bool = false;
    /// The key at the first byte of the file.
    type Body = Key;
    type State = ();

    fn utf8(&self, _member: &Member<Key>) -> bool {
        // The names are in the code page of the system that packed them.
        false
    }

    fn decode(
        &self,
        member: &Member<Key>,
        _state: &mut (),
        reader: &mut BudgetReader,
        output: &mut Checked<'_>,
    ) -> Result<(), ArchiveError> {
        // The key changes after every 4 bytes, so a file is read from its
        // start.
        let mut key = member.body;
        let mut mask = [0; 4];
        let mut used = 4;
        output.copy(reader, member.at, member.size, &mut |bytes| {
            for byte in bytes {
                if used == 4 {
                    mask = key.step().to_le_bytes();
                    used = 0;
                }
                *byte ^= mask[used];
                used += 1;
            }
        })
    }

    fn path(&self, _member: &Member<Key>, name: &mut NameResolution) {
        name.separate_backslashes();
    }

    fn details(&self, member: Option<&Member<Key>>) -> Vec<FormatDetail> {
        if member.is_some() {
            return Vec::new();
        }
        let engine = if self.version == 1 {
            "1 (RPG Maker XP and VX)"
        } else {
            "3 (RPG Maker VX Ace)"
        };
        vec![FormatDetail::new("Archive version", engine.into())]
    }

    fn damage(&self) -> Option<String> {
        self.cut.clone()
    }

    fn checks(&self) -> Vec<String> {
        vec!["The format has no checksum for the files, so only their lengths are compared.".into()]
    }
}

pub(super) fn open(
    opening: Opening<'_>,
    mut reader: BudgetReader,
) -> Result<OpenedArchive, ArchiveError> {
    let end = reader.len();
    let mut fields = Fields::new(&mut reader, 0, end, SUBJECT)?;
    fields.skip(HEAD - 1)?;
    let version = fields.u8()?;
    let mut list = List::new(opening.limits);
    let mut cut = None;
    match version {
        1 => cut = walk(&opening, &mut fields, &mut list)?,
        3 => table(&opening, &mut fields, &mut list)?,
        _ => {
            return Err(unsupported(
                NAME,
                format_args!(
                    "version {version} is not one of the versions 1 and 3 that ArcForge reads"
                ),
            ));
        }
    }
    drop(fields);
    let read = reader.bytes_read();
    // The keys decide what the files are, so they belong to the revision.
    let facts: Vec<u64> = std::iter::once(version.into())
        .chain(list.members.iter().map(|member| member.body.0.into()))
        .collect();
    opening.finish(
        Archive {
            warnings: cut
                .iter()
                .map(|reason| format!("The archive is damaged: {reason}."))
                .collect(),
            kind: Rgss { version, cut },
            members: list.members,
        },
        &facts,
        read,
    )
}

fn member(name: Vec<u8>, at: u64, size: u32, key: u32) -> Member<Key> {
    Member {
        name,
        size: size.into(),
        packed: size.into(),
        at,
        sums: Sums::default(),
        codec: Some(STORED.into()),
        encrypted: false,
        refusal: None,
        body: Key(key),
    }
}

/// The files of version 1. It has no table: the name and the size of a file
/// are before its data, all masked by one running key, so the archive is
/// walked and the data is skipped. Returns the reason if it ends early.
fn walk(
    opening: &Opening<'_>,
    fields: &mut Fields<'_>,
    list: &mut List<'_, Key>,
) -> Result<Option<String>, ArchiveError> {
    let mut key = Key(FIRST_KEY);
    while fields.at() < fields.end() {
        opening.cancel.check()?;
        if list.members.len().is_multiple_of(256) {
            opening.report_bytes(fields.at(), fields.end());
        }
        let start = fields.at();
        let length = fields.u32()? ^ key.step();
        if length == 0 || length as usize > MAX_NAME {
            return Err(invalid(
                NAME,
                format_args!("the length of the name at byte {start} is not possible"),
            ));
        }
        let mut name = fields.bytes(length.into(), MAX_NAME)?;
        for byte in &mut name {
            *byte ^= key.step().to_le_bytes()[0];
        }
        let size = fields.u32()? ^ key.step();
        list.push(member(name, fields.at(), size, key.0))?;
        if fields.room(size.into()).is_err() {
            // The files before this one are whole. This one is reported as
            // damaged when it is read.
            return Ok(Some(
                "the file ends inside its last entry, so there can be files that are not listed"
                    .into(),
            ));
        }
        fields.skip(size.into())?;
    }
    Ok(None)
}

/// The table of version 3, which is masked with a key from the header. A row
/// with the offset 0 ends it.
fn table(
    opening: &Opening<'_>,
    fields: &mut Fields<'_>,
    list: &mut List<'_, Key>,
) -> Result<(), ArchiveError> {
    let key = fields.u32()?.wrapping_mul(9).wrapping_add(3);
    loop {
        if list.members.len().is_multiple_of(1024) {
            opening.cancel.check()?;
            opening.report_bytes(fields.at(), fields.end());
        }
        let at = fields.u32()? ^ key;
        if at == 0 {
            return Ok(());
        }
        let (size, own, length) = (
            fields.u32()? ^ key,
            fields.u32()? ^ key,
            fields.u32()? ^ key,
        );
        let mut name = fields.bytes(length.into(), MAX_NAME)?;
        for (byte, mask) in name.iter_mut().zip(key.to_le_bytes().iter().cycle()) {
            *byte ^= mask;
        }
        list.push(member(name, at.into(), size, own))?;
    }
}
