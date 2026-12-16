//! Interpret only the stock NSIS 3 Unicode layout. Names come from the
//! string table, never from executing an instruction. Require every file
//! reference to resolve to a block boundary checked in the data pass.
use super::super::installer::u32_at;
use super::super::model::{Item, Kind};
use super::super::opening::Opening;
use super::{ArchiveError, bad, unsupported};

pub(super) struct File {
    pub block: u64,
    pub item: Item,
}

fn literal(strings: &[u8], address: u32, folder: bool) -> Result<String, ArchiveError> {
    let start = (address as usize)
        .checked_mul(2)
        .ok_or_else(|| bad("string offset"))?;
    let raw = strings
        .get(start..)
        .ok_or_else(|| bad("string offset outside the table"))?;
    // Standard builds store at most NSIS_MAX_STRLEN units, including NUL.
    let mut units = raw
        .as_chunks::<2>()
        .0
        .iter()
        .map(|p| u16::from_le_bytes([p[0], p[1]]))
        .take(1024);
    let mut words = Vec::new();
    loop {
        match units.next() {
            Some(0) => break,
            Some(word) => words.push(word),
            None => return Err(bad("unterminated or oversized string")),
        }
    }
    let mut text = String::from_utf16(&words).map_err(|_| bad("invalid UTF-16LE name"))?;
    if folder {
        text = text
            .strip_prefix("\u{3}\u{8095}")
            .ok_or_else(|| unsupported("only directories under $INSTDIR are supported"))?
            .into();
        if text.is_empty() {
            return Ok(text);
        }
        text = text
            .strip_prefix('\\')
            .ok_or_else(|| bad("invalid $INSTDIR suffix"))?
            .into();
    }
    if text.chars().any(char::is_control) {
        return Err(unsupported("computed names or variable substitutions"));
    }
    if text.contains([':', '/']) || text.split('\\').any(|p| matches!(p, "" | "." | "..")) {
        return Err(bad("expected a relative file name"));
    }
    Ok(text.replace('\\', "/"))
}

pub(super) fn files(opening: &Opening<'_>, header: &[u8]) -> Result<Vec<File>, ArchiveError> {
    if header.len() < 68 {
        return Err(bad("incomplete block directory"));
    }
    // Offsets and record counts, not host pointers. 64-byte pages,
    // a 24-byte section prefix with 1024 WCHARs and 7 words per instruction.
    let word = |i: usize| u32_at(header, i * 4) as usize;
    let [pages, sections, code, strings, languages, tail] =
        [word(1), word(3), word(5), word(7), word(9), word(11)];
    if pages != 300
        || sections < pages
        || code < sections
        || strings < code
        || languages < strings
        || tail < languages
        || tail > header.len()
        || word(13) != 0
        || word(15) != 0
        || word(2).checked_mul(64) != Some(sections - pages)
        || word(4).checked_mul(2072) != Some(code - sections)
        || word(6).checked_mul(28) != Some(strings - code)
        || !(languages - strings).is_multiple_of(2)
    {
        return Err(bad("inconsistent layout of the NSIS 3 Unicode header"));
    }
    let table = &header[strings..languages];
    if !table.starts_with(&[0, 0]) || !table.ends_with(&[0, 0]) {
        return Err(unsupported("only the Unicode string table is supported"));
    }
    // A branch or a callback could change the current directory. Never
    // assign names from such a program as if its operations were linear.
    let mut out = Vec::new();
    let mut folder = None;
    let mut returned = false;
    for (n, record) in header[code..strings].as_chunks::<28>().0.iter().enumerate() {
        opening.cancel.check()?;
        let operand = |i: usize| u32_at(record, 4 * (i + 1));
        match u32_at(record, 0) {
            1 => {
                folder = None;
                returned = true;
                continue;
            }
            11 if operand(1) == 1 => folder = Some(literal(table, operand(0), true)?),
            20 => {
                let root = folder
                    .as_ref()
                    .ok_or_else(|| unsupported("file with no static output directory"))?;
                let leaf = literal(table, operand(1), false)?;
                let path = if root.is_empty() {
                    leaf
                } else {
                    format!("{root}/{leaf}")
                };
                opening.member()?;
                opening.charge(path.len() as u64)?;
                let mut item = Item::new(path.into_bytes(), Kind::File);
                item.utf8 = true;
                item.offset = (code + n * 28) as u64;
                item.facts.push((
                    "Instruction",
                    format!("File at byte {} in Header.bin", item.offset),
                ));
                item.facts
                    .push(("Output path", "Reconstructed under $INSTDIR".into()));
                item.facts.push((
                    "Data block",
                    format!("Byte {} in the data area", operand(2)),
                ));
                out.push(File {
                    block: operand(2).into(),
                    item,
                });
            }
            id => {
                return Err(unsupported(&format!(
                    "instruction {id} at byte {}",
                    code + n * 28
                )));
            }
        }
        returned = false;
    }
    if !returned || out.is_empty() {
        return Err(bad("missing file records or final return"));
    }
    Ok(out)
}
