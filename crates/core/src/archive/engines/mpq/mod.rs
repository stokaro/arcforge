//! MPQ, the archive of Blizzard's games: versions 1 to 4. Its tables have
//! hashes of names and no names, so names come from `(listfile)`, a file in
//! the archive. The key of an encrypted file is made from its name. The layout
//! follows StormLib at `d60b7e6` (MIT), read as a description, and two of its
//! decoders are ported; see `docs/reference/stormlib.md`.

mod adpcm;
mod checks;
mod codec;
pub(super) mod crypt;
mod huffman;
mod later;
mod table;

use std::fmt;
use std::io::{self, Read, Seek, SeekFrom};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use super::{
    Archive, BudgetReader, CHUNK, Checked, Kind, List, Member, Opening, STORED, Sums, Work,
    damaged, rename,
};
use crate::archive::installshield::explode_up_to;
use crate::archive::members::fields::Subject;
use crate::archive::registry::OpenedArchive;
use crate::archive::{ArchiveError, FormatDetail, NameResolution};
use crypt::{Cipher, Purpose, hash};
use table::{Block, Header, Names, Row};

pub(super) use table::{MAP, MAP_HEADER, SIGNATURE, recognizes};

const NAME: &str = "MPQ archive";
const SUBJECT: Subject = Subject {
    name: "MPQ",
    kind: "archive",
};

/// What the list of files shows as the compression.
pub(super) const PACKED: &str = "mpq";
pub(super) const PKWARE: &str = "pkware";

/// The names of the files that an archive has for itself.
const LIST: &[u8] = b"(listfile)";
const ATTRIBUTES: &[u8] = b"(attributes)";
const SIGNATURE_FILE: &[u8] = b"(signature)";
const OWN_NAMES: [&[u8]; 3] = [LIST, ATTRIBUTES, SIGNATURE_FILE];
/// The longest name of a list that is looked for.
const MAX_LISTED_NAME: usize = 1024;
/// A compressed file in one unit that is longer than this is not decoded in
/// memory if its method allows that.
const LARGE_UNIT: u32 = 1 << 20;

/// The flags of a block.
const IMPLODED: u32 = 0x100;
const COMPRESSED: u32 = 0x200;
const ENCRYPTED: u32 = 0x1_0000;
/// The key depends on the place and the size of the file as well.
const KEY_WITH_PLACE: u32 = 0x2_0000;
const PATCH: u32 = 0x10_0000;
const SINGLE_UNIT: u32 = 0x100_0000;
const DELETED: u32 = 0x200_0000;
/// A list of checksums follows the last sector.
const SECTOR_CHECKSUMS: u32 = 0x400_0000;
const EXISTS: u32 = 0x8000_0000;

fn invalid(problem: impl fmt::Display) -> ArchiveError {
    super::invalid(NAME, problem)
}

fn unsupported(reason: impl fmt::Display) -> ArchiveError {
    super::unsupported(NAME, reason)
}

/// A file of the archive.
#[derive(Debug)]
pub(super) struct File {
    block: Block,
    /// The place of the block in its table.
    index: u32,
    named: bool,
    language: u16,
    /// Whether another file has the same name in another language, and this
    /// one has to say its own.
    variant: bool,
    key: u32,
    /// The memory for a file in one unit that is decoded while it is read.
    stream: Option<u64>,
    /// Whether every part of the data had a checksum that was compared.
    compared: AtomicBool,
}

impl File {
    /// The key of the cipher, if the file is encrypted.
    fn cipher(&self) -> Option<u32> {
        (self.block.flags & ENCRYPTED != 0).then_some(self.key)
    }
}

/// The file `(attributes)`, which has a CRC-32, a time and an MD5 for each
/// file.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Attributes {
    None,
    Read,
    /// It cannot be read, or it is not of the files that the archive has now.
    Wrong,
}

#[derive(Debug)]
struct Mpq {
    header: Header,
    /// Whether the archive has CRC-32 and MD5 values that fit its files.
    attributes: Attributes,
    /// Whether a file has checksums for its sectors.
    sector_checksums: bool,
    unnamed: usize,
    /// Blocks with data that no name leads to.
    lost: usize,
}

impl Mpq {
    /// The sectors of a file, or 1 for a file in one unit.
    fn sectors(&self, block: &Block) -> u64 {
        if block.flags & SINGLE_UNIT != 0 {
            1
        } else {
            u64::from(block.size).div_ceil(self.header.sector.into())
        }
    }
}

impl Block {
    fn packed(&self) -> bool {
        self.flags & (IMPLODED | COMPRESSED) != 0
    }
}

impl Kind for Mpq {
    const NAME: &'static str = NAME;
    const FORMAT: &'static str = super::MPQ;
    const CHECKSUMS: bool = true;
    type Body = File;
    type State = ();

    fn utf8(&self, _member: &Member<File>) -> bool {
        false
    }

    fn work(&self, member: &Member<File>) -> Work {
        let block = &member.body.block;
        let (stored, size) = (u64::from(block.stored), u64::from(block.size));
        let memory = if !block.packed() {
            0
        } else if let Some(memory) = member.body.stream {
            memory
        } else if block.flags & SINGLE_UNIT != 0 {
            codec::DECODER_MEMORY + stored + 2 * size
        } else {
            // The offsets and the checksums, and one sector.
            codec::DECODER_MEMORY
                + (self.sectors(block) + 2) * 12
                + 3 * u64::from(self.header.sector)
        };
        Work { memory, before: 0 }
    }

    fn decode(
        &self,
        member: &Member<File>,
        _state: &mut (),
        reader: &mut BudgetReader,
        output: &mut Checked<'_>,
    ) -> Result<(), ArchiveError> {
        let file = &member.body;
        let (block, key) = (&file.block, file.cipher());
        if block.size == 0 {
            return Ok(());
        }
        let part = u64::from(self.header.raw_part);
        let parts = part > 0 && checks::parts(reader, block.at, block.stored.into(), part)?;
        let sectors = if !block.packed() {
            self.stored(block, key, reader, output)?;
            false
        } else if block.flags & SINGLE_UNIT != 0 {
            self.unit(file, reader, output)?;
            false
        } else {
            self.sectored(block, key, reader, output)?
        };
        file.compared.store(parts || sectors, Ordering::Relaxed);
        Ok(())
    }

    fn checked(&self, member: &Member<File>) -> bool {
        member.sums != Sums::default() || member.body.compared.load(Ordering::Relaxed)
    }

    fn path(&self, member: &Member<File>, name: &mut NameResolution) {
        name.separate_backslashes();
        if member.body.variant {
            let language = language(member.body.language);
            rename(name, |path| {
                let start = path.rfind('/').map_or(0, |at| at + 1);
                let end = path[start..].rfind('.').map_or(path.len(), |at| start + at);
                format!("{} ({language}){}", &path[..end], &path[end..])
            });
        }
    }

    fn details(&self, member: Option<&Member<File>>) -> Vec<FormatDetail> {
        let Some(member) = member else {
            let header = &self.header;
            let mut details = vec![
                FormatDetail::new("MPQ version", header.version.to_string()),
                FormatDetail::new("Sector size", format!("{} bytes", header.sector)),
            ];
            if header.base > 0 {
                details.push(FormatDetail::new(
                    "MPQ starts at",
                    format!("byte {}", header.base),
                ));
            }
            if self.unnamed > 0 {
                details.push(FormatDetail::new(
                    "Files without a name",
                    self.unnamed.to_string(),
                ));
            }
            return details;
        };
        let file = &member.body;
        let mut details = vec![FormatDetail::new("Block", file.index.to_string())];
        if file.language != 0 {
            details.push(FormatDetail::new("Language", language(file.language)));
        }
        if file.block.flags & ENCRYPTED != 0 && file.named {
            details.push(FormatDetail::new(
                "Encryption",
                "With a key that is made from the name of the file".into(),
            ));
        }
        details
    }

    fn checks(&self) -> Vec<String> {
        let mut checks = Vec::new();
        if self.attributes == Attributes::Read {
            checks.push("The CRC-32 and MD5 values in (attributes) are compared.".into());
        }
        if self.header.raw_part > 0 {
            checks.push("The MD5 of each part of the stored data is compared.".into());
        }
        if self.sector_checksums {
            checks.push("The checksums of the sectors are compared.".into());
        }
        if checks.is_empty() {
            checks.push("Only the sizes of the files are compared.".into());
        }
        if self.attributes == Attributes::Wrong {
            checks.push(
                "The checksums in (attributes) do not fit the files of this archive, so they are not used."
                    .into(),
            );
        }
        checks
    }

    fn unlisted(&self) -> Option<String> {
        let mut parts = Vec::new();
        if self.header.base > 0 {
            parts.push(format!(
                "the {} bytes before the MPQ are not listed",
                self.header.base
            ));
        }
        if self.lost > 0 {
            parts.push(format!(
                "{} blocks of data that no file name leads to are not listed",
                self.lost
            ));
        }
        (!parts.is_empty()).then(|| parts.join(", and "))
    }
}

impl Mpq {
    /// A compressed file in one unit.
    fn unit(
        &self,
        file: &File,
        reader: &mut BudgetReader,
        output: &mut Checked<'_>,
    ) -> Result<(), ArchiveError> {
        let block = &file.block;
        let mut input = Unit::new(reader, block, file.cipher())?;
        if file.stream.is_none() {
            let mut data = Vec::new();
            input.read_to_end(&mut data)?;
            return output.take(&self.unpack(block, data, block.size as usize, reader)?);
        }
        if block.flags & COMPRESSED != 0 {
            return codec::stream(input, block.size, output);
        }
        explode_up_to(
            &mut input,
            block.stored.into(),
            block.size.into(),
            &mut |bytes| output.take(bytes),
            invalid,
        )
        .map_err(|error| damaged(NAME, error))?;
        Ok(())
    }

    /// A file that is not compressed. Each sector is encrypted on its own.
    fn stored(
        &self,
        block: &Block,
        key: Option<u32>,
        reader: &mut BudgetReader,
        output: &mut Checked<'_>,
    ) -> Result<(), ArchiveError> {
        if block.stored != block.size {
            return Err(invalid("a file that is not compressed has two sizes"));
        }
        let size = u64::from(block.size);
        let Some(key) = key else {
            return output.copy(reader, block.at, size, &mut |_| {});
        };
        let unit = if block.flags & SINGLE_UNIT != 0 {
            size
        } else {
            self.header.sector.into()
        };
        for index in 0..self.sectors(block) {
            let from = index * unit;
            let mut cipher = Cipher::new(key.wrapping_add(index as u32));
            output.copy(
                reader,
                block.at + from,
                unit.min(size - from),
                &mut |bytes| cipher.decrypt(bytes),
            )?;
        }
        Ok(())
    }

    /// A compressed file in sectors. It starts with the offset of each sector
    /// and of the end. Returns whether each sector had a checksum.
    fn sectored(
        &self,
        block: &Block,
        key: Option<u32>,
        reader: &mut BudgetReader,
        output: &mut Checked<'_>,
    ) -> Result<bool, ArchiveError> {
        let (count, unit) = (self.sectors(block), u64::from(self.header.sector));
        let offsets = self.offsets(block, count, key, reader)?;
        if offsets
            .first()
            .is_none_or(|&first| u64::from(first) < (count + 1) * 4)
        {
            return Err(invalid("the list of sectors of a file is damaged"));
        }
        let sums = self.sector_sums(block, count, &offsets, reader)?;
        let mut compared = !sums.is_empty();
        for (index, ends) in offsets.windows(2).take(count as usize).enumerate() {
            let &[from, to] = ends else { continue };
            let size = unit.min(u64::from(block.size) - index as u64 * unit);
            if from > to || to > block.stored || u64::from(to - from) > size {
                return Err(invalid(format_args!(
                    "sector {index} of a file has no possible place"
                )));
            }
            let mut data = read(reader, block.at + u64::from(from), (to - from).into())?;
            if let Some(key) = key {
                Cipher::new(key.wrapping_add(index as u32)).decrypt(&mut data);
            }
            match sums.get(index) {
                Some(&sum) if checks::is_known(sum) => {
                    if checks::of_sector(&data) != sum {
                        return Err(invalid(format_args!(
                            "the checksum of sector {index} of a file does not match"
                        )));
                    }
                }
                _ => compared = false,
            }
            output.take(&self.unpack(block, data, size as usize, reader)?)?;
        }
        Ok(compared)
    }

    /// The checksums of the sectors, or none. They are after the last sector,
    /// and the list of the sectors has one more offset for their end.
    fn sector_sums(
        &self,
        block: &Block,
        count: u64,
        offsets: &[u32],
        reader: &mut BudgetReader,
    ) -> Result<Vec<u32>, ArchiveError> {
        let count = count as usize;
        if block.flags & SECTOR_CHECKSUMS == 0
            || offsets.len() != count + 2
            || offsets[0] as usize != offsets.len() * 4
        {
            return Ok(Vec::new());
        }
        let (from, to) = (offsets[count], offsets[count + 1]);
        // Many writers set the flag and leave the list out.
        let length = to.saturating_sub(from);
        if length < 4 || length > self.header.sector || to > block.stored {
            return Ok(Vec::new());
        }
        let mut bytes = read(reader, block.at + u64::from(from), length.into())?;
        if bytes.len() < count * 4 {
            bytes = codec::unpack(&bytes, count * 4, self.header.version, &mut || {
                reader.check()
            })?;
        }
        Ok(bytes
            .as_chunks::<4>()
            .0
            .iter()
            .map(|word| u32::from_le_bytes(*word))
            .collect())
    }

    /// Unpack a sector, or a file in one unit. One that is as long as its
    /// data is not compressed.
    fn unpack(
        &self,
        block: &Block,
        data: Vec<u8>,
        size: usize,
        reader: &BudgetReader,
    ) -> Result<Vec<u8>, ArchiveError> {
        if data.len() >= size {
            return Ok(data);
        }
        if block.flags & COMPRESSED != 0 {
            codec::unpack(&data, size, self.header.version, &mut || reader.check())
        } else {
            codec::pkware(&data, size, &mut || reader.check())
        }
    }

    /// The memory to decode a file while it is read, if it is one unit that is
    /// large enough for that and its method allows it.
    fn stream(&self, file: &File, reader: &mut BudgetReader) -> Option<u64> {
        let block = &file.block;
        if !block.packed()
            || block.flags & SINGLE_UNIT == 0
            || block.stored >= block.size
            || block.size <= LARGE_UNIT
        {
            return None;
        }
        if block.flags & COMPRESSED == 0 {
            return Some(codec::DECODER_MEMORY);
        }
        // Damage is reported when the file is read.
        let mut head = [0; codec::HEAD];
        Unit::new(reader, block, file.cipher())
            .ok()?
            .read_exact(&mut head)
            .ok()?;
        codec::stream_memory(head, block.size, self.header.version)
    }

    fn offsets(
        &self,
        block: &Block,
        count: u64,
        key: Option<u32>,
        reader: &mut BudgetReader,
    ) -> Result<Vec<u32>, ArchiveError> {
        let checksums = u64::from(block.flags & SECTOR_CHECKSUMS != 0);
        let mut length = (count + 1 + checksums) * 4;
        // A file can have the flag and no checksums. The first sector starts
        // after the offsets, so it says how many there are.
        if length > u64::from(block.stored) {
            length = (count + 1) * 4;
        }
        if length > u64::from(block.stored) {
            return Err(invalid("the list of sectors of a file is cut short"));
        }
        let mut bytes = read(reader, block.at, length)?;
        if let Some(key) = key {
            Cipher::new(key.wrapping_sub(1)).decrypt(&mut bytes);
        }
        Ok(bytes
            .as_chunks::<4>()
            .0
            .iter()
            .map(|word| u32::from_le_bytes(*word))
            .collect())
    }
}

/// `count` bytes at `at`, which must be in the file.
fn read(reader: &mut BudgetReader, at: u64, count: u64) -> Result<Vec<u8>, ArchiveError> {
    if at.checked_add(count).is_none_or(|end| end > reader.len()) {
        return Err(invalid("the data of a file lies outside it"));
    }
    reader.check()?;
    let mut bytes = Vec::new();
    bytes
        .try_reserve_exact(count as usize)
        .map_err(|_| ArchiveError::LimitExceeded("the memory for a file".into()))?;
    bytes.resize(count as usize, 0);
    reader.read_at(at, &mut bytes)?;
    Ok(bytes)
}

/// The bytes of a compressed file in one unit, decrypted as they are read.
struct Unit<'a> {
    reader: &'a mut BudgetReader,
    cipher: Option<Cipher>,
    left: u64,
    held: Vec<u8>,
    used: usize,
}

impl<'a> Unit<'a> {
    fn new(
        reader: &'a mut BudgetReader,
        block: &Block,
        key: Option<u32>,
    ) -> Result<Self, ArchiveError> {
        let left = u64::from(block.stored);
        if block
            .at
            .checked_add(left)
            .is_none_or(|end| end > reader.len())
        {
            return Err(invalid("the data of a file lies outside it"));
        }
        reader.seek(SeekFrom::Start(block.at))?;
        Ok(Self {
            reader,
            cipher: key.map(Cipher::new),
            left,
            held: Vec::new(),
            used: 0,
        })
    }
}

impl Read for Unit<'_> {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        if self.used == self.held.len() {
            // Whole words, which the cipher needs, except at the end.
            self.held.resize(self.left.min(CHUNK as u64) as usize, 0);
            self.used = 0;
            self.reader.read_exact(&mut self.held)?;
            self.left -= self.held.len() as u64;
            if let Some(cipher) = &mut self.cipher {
                cipher.decrypt(&mut self.held);
            }
        }
        let held = &self.held[self.used..];
        let count = held.len().min(buffer.len());
        buffer[..count].copy_from_slice(&held[..count]);
        self.used += count;
        Ok(count)
    }
}

/// The names that Blizzard's games use for a language, or its number.
fn language(id: u16) -> String {
    let name = match id {
        0x404 => "zhTW",
        0x405 => "csCZ",
        0x407 => "deDE",
        0x409 => "enUS",
        0x40A => "esES",
        0x40C => "frFR",
        0x410 => "itIT",
        0x411 => "jaJP",
        0x412 => "koKR",
        0x415 => "plPL",
        0x416 => "ptBR",
        0x419 => "ruRU",
        0x804 => "zhCN",
        0x809 => "enGB",
        0x80A => "esMX",
        _ => return format!("language {id:04X}"),
    };
    name.into()
}

/// Why a file is not read.
fn refusal(block: &Block, named: bool) -> Option<&'static str> {
    if block.flags & PATCH != 0 {
        return Some(
            "This is a patch of World of Warcraft. It has only the changes to a file of another archive.",
        );
    }
    (block.flags & ENCRYPTED != 0 && !named && block.size > 0).then_some(
        "The file is encrypted with a key that is made from its name, and the archive does not have the name.",
    )
}

pub(super) fn open(
    opening: Opening<'_>,
    mut reader: BudgetReader,
) -> Result<OpenedArchive, ArchiveError> {
    let header = Header::read(&mut reader)?;
    let (hashes, rows, blocks) = table::load(&opening, &mut reader, &header)?;
    let mut mpq = Mpq {
        header,
        attributes: Attributes::None,
        sector_checksums: false,
        unnamed: 0,
        lost: 0,
    };
    let mut warnings = Vec::new();
    let names = names(
        &opening,
        &mpq,
        &mut reader,
        hashes,
        &rows,
        &blocks,
        &mut warnings,
    )?;
    let sums = sums(&opening, &mut mpq, &mut reader, &names, &rows, &blocks)?;

    // A name that several files have, one for each language.
    let mut order: Vec<usize> = (0..rows.len()).collect();
    order.sort_by_key(|&at| (rows[at].hashes, rows[at].language, at));
    let mut variants = vec![false; rows.len()];
    for pair in order.windows(2) {
        let (first, second) = (&rows[pair[0]], &rows[pair[1]]);
        variants[pair[1]] = first.hashes == second.hashes && second.language != 0;
    }

    let mut reached = vec![false; blocks.len()];
    let mut list = List::new(opening.limits);
    let total = rows.len() as u64;
    for (at, row) in rows.iter().enumerate() {
        if at.is_multiple_of(1024) {
            opening.cancel.check()?;
            opening.report(at as u64, total);
        }
        let block = blocks[row.block as usize];
        reached[row.block as usize] = true;
        let name = names[at].as_deref();
        mpq.unnamed += usize::from(name.is_none());
        let refusal = refusal(&block, name.is_some());
        mpq.sector_checksums |= block.flags & SECTOR_CHECKSUMS != 0;
        let codec = if block.flags & COMPRESSED != 0 {
            PACKED
        } else if block.flags & IMPLODED != 0 {
            PKWARE
        } else {
            STORED
        };
        let mut file = File {
            block,
            index: row.block,
            named: name.is_some(),
            language: row.language,
            variant: variants[at],
            key: name.map_or(0, |name| block.key(name, mpq.header.base)),
            stream: None,
            compared: AtomicBool::new(false),
        };
        if refusal.is_none() {
            file.stream = mpq.stream(&file, &mut reader);
        }
        list.push(Member {
            name: name.map_or_else(
                || format!("File{:08}", row.block).into_bytes(),
                <[u8]>::to_vec,
            ),
            size: block.size.into(),
            packed: block.stored.into(),
            at: block.at,
            // The file with the values and a signature cannot have their own.
            sums: match name {
                Some(ATTRIBUTES | SIGNATURE_FILE) => Sums::default(),
                _ => sums.get(row.block as usize).copied().unwrap_or_default(),
            },
            codec: Some(codec.into()),
            encrypted: block.flags & ENCRYPTED != 0 && name.is_none(),
            refusal: refusal.map(Into::into),
            body: file,
        })?;
    }
    mpq.lost = blocks
        .iter()
        .zip(&reached)
        .filter(|(block, reached)| !**reached && block.exists() && block.stored > 0)
        .count();
    if mpq.unnamed > 0 {
        warnings.push(format!(
            "The names of {} of the {total} files are not in the archive. These files are listed as File and a number.",
            mpq.unnamed
        ));
    }
    let facts = [
        mpq.header.base,
        mpq.header.version.into(),
        mpq.header.sector.into(),
        mpq.unnamed as u64,
    ];
    let read = reader.bytes_read();
    opening.finish(
        Archive {
            kind: mpq,
            members: list.members,
            warnings,
        },
        &facts,
        read,
    )
}

impl Block {
    fn exists(&self) -> bool {
        self.flags & EXISTS != 0 && self.flags & DELETED == 0
    }

    /// The key of the file, from its name without the folders.
    fn key(&self, name: &[u8], base: u64) -> u32 {
        let start = name
            .iter()
            .rposition(|byte| matches!(byte, b'\\' | b'/'))
            .map_or(0, |at| at + 1);
        let key = hash(&name[start..], Purpose::Key);
        if self.flags & KEY_WITH_PLACE == 0 {
            return key;
        }
        key.wrapping_add(self.at.wrapping_sub(base) as u32) ^ self.size
    }
}

/// The name of each row, from the lists in the archive. A list that cannot be
/// read is a warning, because the files can be read without it.
fn names(
    opening: &Opening<'_>,
    mpq: &Mpq,
    reader: &mut BudgetReader,
    hashes: Names,
    rows: &[Row],
    blocks: &[Block],
    warnings: &mut Vec<String>,
) -> Result<Vec<Option<Arc<[u8]>>>, ArchiveError> {
    let mut order: Vec<usize> = (0..rows.len()).collect();
    order.sort_by_key(|&at| rows[at].hashes);
    let mut names: Vec<Option<Arc<[u8]>>> = vec![None; rows.len()];
    let find = |name: &[u8]| {
        let hashes = hashes.hashes(name);
        let first = order.partition_point(|&at| rows[at].hashes < hashes);
        order[first..]
            .iter()
            .copied()
            .take_while(move |&at| rows[at].hashes == hashes)
    };
    for name in OWN_NAMES {
        let shared: Arc<[u8]> = name.into();
        find(name).for_each(|at| names[at] = Some(Arc::clone(&shared)));
    }
    let lists: Vec<usize> = find(LIST).collect();
    let mut warned = false;
    // There can be one for each language. Their sizes count together.
    let mut size = 0_u64;
    for at in lists {
        let block = blocks[rows[at].block as usize];
        size = size.saturating_add(block.size.into());
        let text = opening
            .metadata(size)
            .and_then(|()| text(opening, mpq, reader, &block, LIST));
        let text = match text {
            Ok(text) => text,
            Err(
                error @ (ArchiveError::InvalidArchive(_)
                | ArchiveError::Unsupported(_)
                | ArchiveError::LimitExceeded(_)),
            ) => {
                if !warned {
                    warnings.push(format!(
                        "The (listfile) with the names cannot be read: {error}"
                    ));
                }
                warned = true;
                continue;
            }
            Err(error) => return Err(error),
        };
        for (at, name) in text
            .split(|byte| matches!(byte, b'\r' | b'\n'))
            .flat_map(names_in)
            .enumerate()
        {
            if at.is_multiple_of(4096) {
                opening.cancel.check()?;
            }
            if name.is_empty() || name.len() > MAX_LISTED_NAME {
                continue;
            }
            let mut shared: Option<Arc<[u8]>> = None;
            for at in find(name) {
                if names[at].is_none() {
                    names[at] = Some(Arc::clone(shared.get_or_insert_with(|| name.into())));
                }
            }
        }
    }
    Ok(names)
}

/// The names in a line of a list. It has one name, but some old lists have
/// semicolons between them.
fn names_in(line: &[u8]) -> impl Iterator<Item = &[u8]> {
    let parts = line
        .contains(&b';')
        .then(|| line.split(|&byte| byte == b';'));
    std::iter::once(line).chain(parts.into_iter().flatten())
}

/// The checksums of the file of each block, from `(attributes)`. They are left
/// out if that file cannot be used, because the files can be read without it.
fn sums(
    opening: &Opening<'_>,
    mpq: &mut Mpq,
    reader: &mut BudgetReader,
    names: &[Option<Arc<[u8]>>],
    rows: &[Row],
    blocks: &[Block],
) -> Result<Vec<Sums>, ArchiveError> {
    let Some(at) = names
        .iter()
        .position(|name| name.as_deref() == Some(ATTRIBUTES))
    else {
        return Ok(Vec::new());
    };
    let block = blocks[rows[at].block as usize];
    // Some archives have an empty one.
    if block.size == 0 {
        return Ok(Vec::new());
    }
    let text = match text(opening, mpq, reader, &block, ATTRIBUTES) {
        Ok(text) => text,
        Err(
            ArchiveError::InvalidArchive(_)
            | ArchiveError::Unsupported(_)
            | ArchiveError::LimitExceeded(_),
        ) => Vec::new(),
        Err(error) => return Err(error),
    };
    let sums = checks::attributes(&text, blocks.len());
    mpq.attributes = match &sums {
        None => Attributes::Wrong,
        Some(sums) if sums.iter().all(|sums| *sums == Sums::default()) => Attributes::None,
        Some(_) => Attributes::Read,
    };
    Ok(sums.unwrap_or_default())
}

/// Collects a file that the archive has for itself.
struct Collect<'a> {
    bytes: Vec<u8>,
    opening: &'a Opening<'a>,
}

impl super::Decoded for Collect<'_> {
    fn pass(&mut self, _count: u64) -> Result<(), ArchiveError> {
        self.opening.cancel.check()
    }

    fn take(&mut self, bytes: &[u8]) -> Result<(), ArchiveError> {
        self.opening.cancel.check()?;
        self.bytes.extend_from_slice(bytes);
        Ok(())
    }
}

fn text(
    opening: &Opening<'_>,
    mpq: &Mpq,
    reader: &mut BudgetReader,
    block: &Block,
    name: &[u8],
) -> Result<Vec<u8>, ArchiveError> {
    if let Some(reason) = refusal(block, true) {
        return Err(unsupported(reason));
    }
    opening.metadata(block.size.into())?;
    let member = Member {
        name: name.to_vec(),
        size: block.size.into(),
        packed: block.stored.into(),
        at: block.at,
        sums: Sums::default(),
        codec: None,
        encrypted: false,
        refusal: None,
        body: File {
            block: *block,
            index: 0,
            named: true,
            language: 0,
            variant: false,
            key: block.key(name, mpq.header.base),
            stream: None,
            compared: AtomicBool::new(false),
        },
    };
    opening
        .limits
        .decoder_memory
        .check(mpq.work(&member).memory + CHUNK as u64)?;
    let mut collect = Collect {
        bytes: Vec::new(),
        opening,
    };
    let mut output = Checked::new(&mut collect, member.size, member.sums, NAME);
    mpq.decode(&member, &mut (), reader, &mut output)?;
    output.finish(member.sums)?;
    Ok(collect.bytes)
}
