//! Read a computed HFS+ volume back with ArcForge's own reader.

use std::collections::BTreeMap;

use super::*;
use crate::archive::folder_index::{FolderIndex, FolderPlatform, ItemId};
use crate::archive::folder_volume::{FolderVolume, VolumeLabel, VolumePart};

const LABEL: VolumeLabel<'static> = VolumeLabel {
    name: "Field Kit",
    identity: 0x0123_4567_89ab_cdef,
    modified: 1_700_000_000,
};

fn volume(snapshot: &ArchiveSnapshot) -> FolderVolume {
    let cancel = CancellationToken::new();
    let limits = ExtractionLimits::default();
    let index = FolderIndex::build(snapshot, FolderPlatform::MacOs, &limits, &cancel).unwrap();
    FolderVolume::new(index, &LABEL, &cancel).unwrap()
}

/// Write the whole volume in reads of `step` bytes.
fn image(volume: &FolderVolume, step: usize, content: impl Fn(ItemId) -> Vec<u8>) -> TempArchive {
    let mut image = Vec::new();
    while let Some(part) = volume.part(image.len() as u64, step) {
        match part {
            VolumePart::Bytes(bytes) => {
                assert!(!bytes.is_empty() && bytes.len() <= step);
                image.extend(bytes);
            }
            VolumePart::File {
                item,
                offset,
                length,
            } => {
                assert!(length > 0 && length <= step);
                let content = content(item);
                image.extend(&content[offset as usize..][..length]);
            }
        }
    }
    assert_eq!(image.len() as u64, volume.len());
    TempArchive::new(&image)
}

/// The path, size and content of each listed file.
fn files(snapshot: &ArchiveSnapshot) -> BTreeMap<String, Vec<u8>> {
    snapshot
        .entries
        .iter()
        .filter(|entry| entry.kind == EntryKind::File)
        .map(|entry| (entry.name.display.clone(), read(snapshot, entry.id)))
        .collect()
}

fn read(snapshot: &ArchiveSnapshot, id: EntryId) -> Vec<u8> {
    preview(snapshot, id).bytes.to_vec()
}

fn content(snapshot: &ArchiveSnapshot, volume: &FolderVolume, item: ItemId) -> Vec<u8> {
    let entry = volume.index().item(item).unwrap().data_entry.unwrap();
    read(snapshot, entry)
}

#[test]
fn a_volume_shows_the_files_of_an_archive() {
    let long = vec![7; 10_000];
    let entries = [
        EntryFixture::stored(b"Notes/B.txt", b"upper"),
        EntryFixture::stored(b"Notes/b.txt", b"lower"),
        EntryFixture::stored(b"Notes/", b""),
        EntryFixture::stored(b"Empty/", b""),
        EntryFixture::stored(b"Blank", b""),
        EntryFixture::stored(b"Long.bin", &long),
        EntryFixture {
            flags: 0x800,
            ..EntryFixture::stored("Caf\u{e9}/\u{ac00}.txt".as_bytes(), b"names")
        },
        EntryFixture::stored(b"One/Two/Three/Deep.txt", b"deep"),
    ];
    let file = TempArchive::new(&zip_fixture(&entries, b"").bytes);
    let archive = file.open();
    let volume = volume(&archive);
    assert_eq!(volume.omitted(), 0);
    let whole = image(&volume, 1 << 20, |item| content(&archive, &volume, item));
    if let Some(to) = std::env::var_os("ARCFORGE_VOLUME_OUT") {
        fs::copy(&whole.path, to).unwrap();
    }
    for step in [1000, 4096, 10_007] {
        let same = image(&volume, step, |item| content(&archive, &volume, item));
        assert_eq!(
            fs::read(&same.path).unwrap(),
            fs::read(&whole.path).unwrap()
        );
    }

    let mut expected = files(&archive);
    let decomposed = expected.remove("Caf\u{e9}/\u{ac00}.txt").unwrap();
    expected.insert("Cafe\u{301}/\u{1100}\u{1161}.txt".into(), decomposed);
    expected.insert(".metadata_never_index".into(), Vec::new());
    let listed = whole.open();
    assert_eq!(listed.capabilities().format.id, "hfsx");
    assert_eq!(files(&listed), expected);
    let folders = listed.entries.iter().filter(|entry| entry.is_directory);
    assert_eq!(folders.count(), 6);
}

/// Enough files for a tree of three levels, with a folder that spans many
/// nodes and one file for each of many folders.
#[test]
fn a_large_folder_fills_several_levels_of_the_catalog() {
    let mut entries = Vec::new();
    for number in 0..6000 {
        let name = format!("Many/A rather long name for file {number:05}.txt");
        entries.push(EntryFixture::stored(name.as_bytes(), name.as_bytes()));
    }
    for number in 0..1500 {
        let name = format!("Folder {number}/Only file.txt");
        entries.push(EntryFixture::stored(name.as_bytes(), name.as_bytes()));
    }
    let file = TempArchive::new(&zip_fixture(&entries, b"").bytes);
    let archive = file.open();
    let volume = volume(&archive);
    let names: std::collections::HashMap<ItemId, &[u8]> = archive
        .entries
        .iter()
        .map(|entry| {
            (
                volume.index().for_entry(entry.id).unwrap(),
                &*entry.name.display,
            )
        })
        .map(|(item, name)| (item, name.as_bytes()))
        .collect();
    let whole = image(&volume, 1 << 20, |item| names[&item].to_vec());
    if let Some(to) = std::env::var_os("ARCFORGE_VOLUME_OUT") {
        fs::copy(&whole.path, Path::new(&to).with_extension("large.img")).unwrap();
    }
    let listed = whole.open();
    // The own files, the folders and the file that turns indexing off.
    assert_eq!(listed.entries.len(), 7500 + 1501 + 1);
    for entry in &listed.entries {
        if entry.kind == EntryKind::File && !entry.name.display.starts_with('.') {
            assert_eq!(entry.size, entry.name.display.len() as u64);
        }
    }
    for path in [
        "Many/A rather long name for file 05999.txt",
        "Folder 777/Only file.txt",
    ] {
        let entry = listed.entries.iter().find(|e| e.name.display == path);
        assert_eq!(read(&listed, entry.unwrap().id), path.as_bytes());
    }
}
