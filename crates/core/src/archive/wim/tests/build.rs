//! Builds WIM files byte by byte, so a test can damage any field. It shares
//! no code with the writer.

use sha1::{Digest, Sha1};

/// A file or folder of an image.
pub(super) enum Item<'a> {
    File(&'a str, &'a [u8]),
    Folder(&'a str, Vec<Item<'a>>),
}

pub(super) const FIXED: usize = 0x66;

pub(super) fn sha1(data: &[u8]) -> [u8; 20] {
    Sha1::digest(data).into()
}

/// One directory entry with no short name and no extra streams, padded.
pub(super) fn dentry(name: &[u16], attributes: u32, hash: [u8; 20], children: u64) -> Vec<u8> {
    let mut entry = vec![0; FIXED];
    entry[8..12].copy_from_slice(&attributes.to_le_bytes());
    entry[12..16].copy_from_slice(&u32::MAX.to_le_bytes());
    entry[16..24].copy_from_slice(&children.to_le_bytes());
    entry[0x40..0x54].copy_from_slice(&hash);
    entry[0x64..0x66].copy_from_slice(&(2 * name.len() as u16).to_le_bytes());
    if !name.is_empty() {
        entry.extend(name.iter().flat_map(|unit| unit.to_le_bytes()));
        entry.extend([0, 0]);
    }
    let length = entry.len() as u64;
    entry[..8].copy_from_slice(&length.to_le_bytes());
    entry.resize(entry.len().next_multiple_of(8), 0);
    entry
}

fn size(item: &Item<'_>) -> usize {
    let name = match item {
        Item::File(name, _) | Item::Folder(name, _) => name,
    };
    (FIXED + 2 * name.encode_utf16().count() + 2).next_multiple_of(8)
}

/// Append the list of `items` to `metadata`, then the lists of its folders.
fn list(metadata: &mut Vec<u8>, items: &[Item<'_>]) {
    let start = metadata.len();
    let end = start + items.iter().map(size).sum::<usize>() + 8;
    metadata.resize(end, 0);
    let mut at = start;
    for item in items {
        let entry = match item {
            Item::File(name, data) => dentry(
                &name.encode_utf16().collect::<Vec<_>>(),
                0x20,
                if data.is_empty() { [0; 20] } else { sha1(data) },
                0,
            ),
            Item::Folder(name, items) => {
                let children = metadata.len() as u64;
                list(metadata, items);
                dentry(
                    &name.encode_utf16().collect::<Vec<_>>(),
                    0x10,
                    [0; 20],
                    children,
                )
            }
        };
        metadata[at..at + entry.len()].copy_from_slice(&entry);
        at += entry.len();
    }
}

/// The metadata of an image of `items`.
pub(super) fn metadata(items: &[Item<'_>]) -> Vec<u8> {
    let mut metadata = vec![0; 8];
    metadata[0] = 8;
    let root = dentry(&[], 0x10, [0; 20], 8 + 104 + 8);
    metadata.extend(root);
    metadata.extend([0; 8]);
    list(&mut metadata, items);
    metadata
}

fn resource(stored: u64, flags: u8, offset: u64, original: u64) -> [u8; 24] {
    let mut bytes = [0; 24];
    bytes[..8].copy_from_slice(&(stored | u64::from(flags) << 56).to_le_bytes());
    bytes[8..16].copy_from_slice(&offset.to_le_bytes());
    bytes[16..].copy_from_slice(&original.to_le_bytes());
    bytes
}

pub(super) fn blob(
    (stored, flags, offset, original): (u64, u8, u64, u64),
    hash: [u8; 20],
) -> Vec<u8> {
    let mut entry = resource(stored, flags, offset, original).to_vec();
    entry.extend(1_u16.to_le_bytes());
    entry.extend(1_u32.to_le_bytes());
    entry.extend(hash);
    entry
}

/// An uncompressed WIM: the images' metadata, the data of files, and XML.
pub(super) fn wim(images: &[Vec<u8>], data: &[&[u8]], xml: &str) -> Vec<u8> {
    let mut file = vec![0; 208];
    let mut table = Vec::new();
    for (bytes, flags) in data
        .iter()
        .map(|data| (*data, 0))
        .chain(images.iter().map(|image| (image.as_slice(), 2)))
    {
        table.extend(blob(
            (
                bytes.len() as u64,
                flags,
                file.len() as u64,
                bytes.len() as u64,
            ),
            sha1(bytes),
        ));
        file.extend_from_slice(bytes);
    }
    finish(file, &table, xml, images.len() as u32)
}

/// Add the blob table and the XML to `file`, and write its header.
pub(super) fn finish(mut file: Vec<u8>, table: &[u8], xml: &str, images: u32) -> Vec<u8> {
    let table_at = file.len() as u64;
    file.extend_from_slice(table);
    let xml_at = file.len() as u64;
    let xml: Vec<u8> = std::iter::once(0xfeff)
        .chain(xml.encode_utf16())
        .flat_map(u16::to_le_bytes)
        .collect();
    file.extend_from_slice(&xml);
    file[..8].copy_from_slice(b"MSWIM\0\0\0");
    file[8..12].copy_from_slice(&208_u32.to_le_bytes());
    file[12..16].copy_from_slice(&0x10d00_u32.to_le_bytes());
    file[24..40].copy_from_slice(&[7; 16]);
    file[40..42].copy_from_slice(&1_u16.to_le_bytes());
    file[42..44].copy_from_slice(&1_u16.to_le_bytes());
    file[44..48].copy_from_slice(&images.to_le_bytes());
    let length = table.len() as u64;
    file[48..72].copy_from_slice(&resource(length, 2, table_at, length));
    let length = xml.len() as u64;
    file[72..96].copy_from_slice(&resource(length, 2, xml_at, length));
    file
}

/// A WIM of one image without a name.
pub(super) fn one_image(items: &[Item<'_>]) -> Vec<u8> {
    fn data<'a>(items: &[Item<'a>], all: &mut Vec<&'a [u8]>) {
        for item in items {
            match item {
                Item::File(_, bytes) if !bytes.is_empty() && !all.contains(bytes) => {
                    all.push(bytes);
                }
                Item::File(..) => {}
                Item::Folder(_, items) => data(items, all),
            }
        }
    }
    let mut all = Vec::new();
    data(items, &mut all);
    wim(
        &[metadata(items)],
        &all,
        "<WIM><IMAGE INDEX=\"1\"></IMAGE></WIM>",
    )
}
