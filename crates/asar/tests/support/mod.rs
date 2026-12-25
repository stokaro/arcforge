//! Archives that are built here, so that a test can have any list.

#![allow(dead_code, reason = "each test program uses a part of this")]

use std::io::{Cursor, Read as _};

use arcforge_asar::{Archive, Changes, Entry, Error, Result};
use sha2::{Digest as _, Sha256};

/// An archive with this list and this data.
pub fn asar(list: impl AsRef<[u8]>, data: &[u8]) -> Vec<u8> {
    padded(list.as_ref(), data, 0)
}

/// The same with `more` bytes of padding than needed.
pub fn padded(list: &[u8], data: &[u8], more: u32) -> Vec<u8> {
    let json = list.len() as u32;
    let mut bytes = lengths(json, json.next_multiple_of(4) + more);
    bytes.extend(list);
    bytes.resize(16 + (json.next_multiple_of(4) + more) as usize, 0);
    bytes.extend(data);
    bytes
}

/// The lengths of an archive whose JSON takes `space` bytes.
pub fn lengths(json: u32, space: u32) -> Vec<u8> {
    [4, space + 8, space + 4, json]
        .into_iter()
        .flat_map(u32::to_le_bytes)
        .collect()
}

/// An archive with these entries at its top.
pub fn top(entries: &str, data: &[u8]) -> Vec<u8> {
    asar(format!(r#"{{"files":{{{entries}}}}}"#), data)
}

pub fn open(bytes: &[u8]) -> Archive {
    Archive::open(Cursor::new(bytes)).unwrap()
}

pub fn refused(bytes: &[u8]) -> String {
    Archive::open(Cursor::new(bytes)).unwrap_err().to_string()
}

pub fn paths(archive: &Archive) -> Vec<String> {
    (0..archive.entries().len())
        .map(|index| archive.path(index).unwrap())
        .collect()
}

pub fn entry<'a>(archive: &'a Archive, path: &str) -> &'a Entry {
    &archive.entries()[archive.find(path).unwrap()]
}

/// The data of the file at `path`.
pub fn read(bytes: &[u8], path: &str) -> Result<Vec<u8>> {
    let archive = open(bytes);
    read_at(&archive, bytes, archive.find(path).unwrap())
}

pub fn read_at(archive: &Archive, bytes: &[u8], index: usize) -> Result<Vec<u8>> {
    let mut data = Vec::new();
    archive
        .read(index, Cursor::new(bytes))?
        .read_to_end(&mut data)?;
    Ok(data)
}

pub fn sha(bytes: &[u8]) -> String {
    format!("{:x}", Sha256::digest(bytes))
}

/// The `integrity` of a file with blocks of `block` bytes.
pub fn integrity(data: &[u8], block: usize) -> String {
    let blocks: Vec<String> = if data.is_empty() {
        vec![format!("\"{}\"", sha(data))]
    } else {
        data.chunks(block)
            .map(|block| format!("\"{}\"", sha(block)))
            .collect()
    };
    format!(
        r#"{{"algorithm":"SHA256","hash":"{}","blockSize":{block},"blocks":[{}]}}"#,
        sha(data),
        blocks.join(",")
    )
}

/// Changes whose new files are given as their bytes.
pub type Edit = Changes<Vec<u8>>;

/// Make changes, and check the new archive with [`arcforge_asar::Written::verify`].
pub fn changed(bytes: &[u8], edit: impl FnOnce(&Archive, &mut Edit)) -> Result<Vec<u8>> {
    let archive = open(bytes);
    let mut changes = Edit::new();
    edit(&archive, &mut changes);
    let plan = archive.plan(changes, Cursor::new(bytes))?;
    let (length, planned) = (plan.len(), plan.entries().to_vec());
    let mut new = Cursor::new(Vec::new());
    let written = plan.write(&mut new, |data, output| output.write_all(&data))?;
    assert_eq!(written.len(), length);
    assert_eq!(new.position(), length);
    let opened = Archive::open(&mut new)?;
    assert_eq!(written.header_sha256(), opened.header_sha256());
    assert_eq!(planned.len(), opened.entries().len());
    for (planned, entry) in planned.iter().zip(opened.entries()) {
        assert_eq!(planned.name(), entry.name());
        assert_eq!(planned.parent(), entry.parent());
    }
    written.verify(&opened, &mut new)?;
    Ok(new.into_inner())
}

/// The reason why changes are refused.
pub fn refusal(bytes: &[u8], edit: impl FnOnce(&Archive, &mut Edit)) -> Error {
    changed(bytes, edit).unwrap_err()
}

/// The list and the data of an archive.
pub fn stored(bytes: &[u8]) -> (String, &[u8]) {
    let word = |at: usize| u32::from_le_bytes(bytes[at..at + 4].try_into().unwrap()) as usize;
    (
        String::from_utf8(bytes[16..16 + word(12)].to_vec()).unwrap(),
        &bytes[8 + word(4)..],
    )
}
