//! Cabinets made here, with stored data and whatever headers a test needs.

use super::super::checksum::checksum;

/// A file of a cabinet made here.
#[derive(Clone)]
pub(super) struct FileSpec {
    pub name: Vec<u8>,
    pub data: Vec<u8>,
    pub attributes: u16,
    /// The folder field, when the file is not in folder 0.
    pub folder: Option<u16>,
    /// The offset field, when it is not where the data is.
    pub offset: Option<u32>,
    /// The size field, when it is not the data's length.
    pub size: Option<u32>,
}

pub(super) fn file(name: &str, data: &[u8]) -> FileSpec {
    FileSpec {
        name: name.as_bytes().to_vec(),
        data: data.to_vec(),
        attributes: 0x20,
        folder: None,
        offset: None,
        size: None,
    }
}

/// A cabinet with one folder whose blocks store the files' data.
#[derive(Clone)]
pub(super) struct Spec {
    pub files: Vec<FileSpec>,
    /// The folder's method field; the data is stored whatever it says.
    pub method: u16,
    pub checksums: bool,
    pub set_id: u16,
    pub index: u16,
    pub previous: Option<&'static str>,
    pub next: Option<&'static str>,
    /// The data blocks, each with the size it declares, when they are not
    /// the files' data in blocks of 32 KiB.
    pub blocks: Option<Vec<(Vec<u8>, u16)>>,
}

pub(super) fn spec(files: Vec<FileSpec>) -> Spec {
    Spec {
        files,
        method: 0,
        checksums: true,
        set_id: 7,
        index: 0,
        previous: None,
        next: None,
        blocks: None,
    }
}

/// A cabinet with a folder of its own for each file, whose data is stored
/// whatever the method of the folder is.
pub(super) fn build_folders(files: &[(FileSpec, u16)]) -> Vec<u8> {
    let files_at = 36 + 8 * files.len();
    let mut records = Vec::new();
    for (index, (file, _)) in files.iter().enumerate() {
        records.extend_from_slice(&(file.data.len() as u32).to_le_bytes());
        records.extend_from_slice(&[0; 4]);
        records.extend_from_slice(&(index as u16).to_le_bytes());
        records.extend_from_slice(&[0x8b, 0x5d, 0x45, 0x9e, 0x20, 0]);
        records.extend_from_slice(&file.name);
        records.push(0);
    }
    let (mut folders, mut blocks) = (Vec::new(), Vec::new());
    for (file, method) in files {
        let start = files_at + records.len() + blocks.len();
        folders.extend_from_slice(&(start as u32).to_le_bytes());
        folders.extend_from_slice(&1_u16.to_le_bytes());
        folders.extend_from_slice(&method.to_le_bytes());
        let size = (file.data.len() as u16).to_le_bytes();
        let sizes = [size, size].concat();
        blocks.extend_from_slice(&checksum(&sizes, checksum(&file.data, 0)).to_le_bytes());
        blocks.extend_from_slice(&sizes);
        blocks.extend_from_slice(&file.data);
    }
    let length = (files_at + records.len() + blocks.len()) as u32;
    let count = (files.len() as u16).to_le_bytes();
    let mut out = b"MSCF\0\0\0\0".to_vec();
    out.extend_from_slice(&length.to_le_bytes());
    out.extend_from_slice(&[0; 4]);
    out.extend_from_slice(&(files_at as u32).to_le_bytes());
    out.extend_from_slice(&[0, 0, 0, 0, 3, 1]);
    out.extend_from_slice(&[count, count].concat());
    out.extend_from_slice(&[0; 6]);
    [out, folders, records, blocks].concat()
}

fn name_field(name: Option<&str>, out: &mut Vec<u8>) {
    if let Some(name) = name {
        out.extend_from_slice(name.as_bytes());
        out.push(0);
        out.extend_from_slice(b"disk\0");
    }
}

pub(super) fn build(spec: &Spec) -> Vec<u8> {
    let data: Vec<u8> = spec
        .files
        .iter()
        .flat_map(|file| file.data.clone())
        .collect();
    let mut header = Vec::new();
    let mut flags = 0_u16;
    if spec.previous.is_some() {
        flags |= 1;
    }
    if spec.next.is_some() {
        flags |= 2;
    }
    name_field(spec.previous, &mut header);
    name_field(spec.next, &mut header);
    let mut files = Vec::new();
    let mut offset = 0_u32;
    for file in &spec.files {
        files.extend_from_slice(&file.size.unwrap_or(file.data.len() as u32).to_le_bytes());
        files.extend_from_slice(&file.offset.unwrap_or(offset).to_le_bytes());
        files.extend_from_slice(&file.folder.unwrap_or(0).to_le_bytes());
        files.extend_from_slice(&0x5d8b_u16.to_le_bytes());
        files.extend_from_slice(&0x9e45_u16.to_le_bytes());
        files.extend_from_slice(&file.attributes.to_le_bytes());
        files.extend_from_slice(&file.name);
        files.push(0);
        offset += file.data.len() as u32;
    }
    let chunks: Vec<(&[u8], u16)> = match &spec.blocks {
        Some(blocks) => blocks
            .iter()
            .map(|(data, size)| (data.as_slice(), *size))
            .collect(),
        None => data
            .chunks(32 * 1024)
            .map(|chunk| (chunk, chunk.len() as u16))
            .collect(),
    };
    let files_at = 36 + header.len() + 8;
    let data_at = files_at + files.len();
    let mut blocks = Vec::new();
    for (chunk, size) in &chunks {
        let (chunk, size) = (*chunk, *size);
        let mut sizes = [0; 4];
        sizes[..2].copy_from_slice(&(chunk.len() as u16).to_le_bytes());
        sizes[2..].copy_from_slice(&size.to_le_bytes());
        let sum = if spec.checksums {
            checksum(&sizes, checksum(chunk, 0))
        } else {
            0
        };
        blocks.extend_from_slice(&sum.to_le_bytes());
        blocks.extend_from_slice(&sizes);
        blocks.extend_from_slice(chunk);
    }
    let length = data_at + blocks.len();
    let mut out = Vec::with_capacity(length);
    out.extend_from_slice(b"MSCF\0\0\0\0");
    out.extend_from_slice(&(length as u32).to_le_bytes());
    out.extend_from_slice(&[0; 4]);
    out.extend_from_slice(&(files_at as u32).to_le_bytes());
    out.extend_from_slice(&[0; 4]);
    out.extend_from_slice(&[3, 1]);
    out.extend_from_slice(&1_u16.to_le_bytes());
    out.extend_from_slice(&(spec.files.len() as u16).to_le_bytes());
    out.extend_from_slice(&flags.to_le_bytes());
    out.extend_from_slice(&spec.set_id.to_le_bytes());
    out.extend_from_slice(&spec.index.to_le_bytes());
    out.extend_from_slice(&header);
    out.extend_from_slice(&(data_at as u32).to_le_bytes());
    out.extend_from_slice(&(chunks.len() as u16).to_le_bytes());
    out.extend_from_slice(&spec.method.to_le_bytes());
    out.extend_from_slice(&files);
    out.extend_from_slice(&blocks);
    assert_eq!(out.len(), length);
    out
}
