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

/// Entries with metadata that the ZIP fixture does not write.
fn changed(names: &[&str], change: impl FnOnce(&mut [ArchiveEntry])) -> ArchiveSnapshot {
    let entries: Vec<_> = names
        .iter()
        .map(|name| EntryFixture::stored(name.as_bytes(), name.as_bytes()))
        .collect();
    let file = TempArchive::new(&zip_fixture(&entries, b"").bytes);
    let mut snapshot = file.open();
    change(&mut snapshot.entries);
    snapshot
}

#[test]
fn links_rights_and_dates_reach_the_volume() {
    let names = ["Docs/Guide.txt", "Tools/run", "Tools/Latest"];
    let archive = changed(&names, |entries| {
        entries[1].posix_permissions = Some(0o775);
        entries[2].kind = EntryKind::Symlink;
        entries[2].link = Some(EntryLink::Symbolic {
            target: Some("../Docs/Guide.txt".into()),
            directory: None,
            junction: false,
        });
        entries[0].modified_time.utc_seconds = Some(1_600_000_000);
    });
    let volume = volume(&archive);
    assert_eq!(volume.omitted(), 0);
    let whole = image(&volume, 1 << 20, |item| {
        let entry = volume.index().item(item).unwrap().data_entry.unwrap();
        names[entry as usize].as_bytes().to_vec()
    });
    let listed = whole.open();
    let find = |path: &str| {
        let entry = listed.entries.iter().find(|e| e.name.display == path);
        entry.unwrap_or_else(|| panic!("{path} is missing"))
    };
    let link = find("Tools/Latest");
    assert_eq!(link.kind, EntryKind::Symlink);
    // A disk image keeps the target of a link as its content.
    assert_eq!(read(&listed, link.id), b"../Docs/Guide.txt");
    let mode = |path| find(path).unix_mode.unwrap() & 0o7777;
    assert_eq!(mode("Tools/run"), 0o755);
    assert_eq!(mode("Docs/Guide.txt"), 0o644);
    assert_eq!(mode("Docs"), 0o755);
    let date = |path| find(path).modified_time.utc_seconds;
    assert_eq!(date("Docs/Guide.txt"), Some(1_600_000_000));
    assert_eq!(date("Tools"), Some(LABEL.modified));
}

#[test]
fn a_folder_that_does_not_fit_takes_its_files_along() {
    // Each letter becomes three units, so the name needs 300.
    let folder = "\u{1d6}".repeat(100);
    let inside = format!("{folder}/Inside.txt");
    let names = ["Kept.txt", &inside, ".metadata_never_index"];
    let entries = names.map(|name| EntryFixture {
        flags: 0x800,
        ..EntryFixture::stored(name.as_bytes(), b"text")
    });
    let file = TempArchive::new(&zip_fixture(&entries, b"").bytes);
    let archive = file.open();
    let volume = volume(&archive);
    assert_eq!(volume.omitted(), 2);
    let whole = image(&volume, 1 << 20, |item| content(&archive, &volume, item));
    let expected = [names[2], names[0]].map(|name| (name.to_owned(), b"text".to_vec()));
    assert_eq!(files(&whole.open()), BTreeMap::from(expected));
}

#[test]
fn macos_meets_no_file_when_it_looks_for_the_kind_of_disk() {
    let volume = volume(&changed(&["First.bin", "Last.bin"], |entries| {
        entries[0].container.size = Some(5 << 20);
    }));
    let end = volume.len();
    // Offsets that the disk image reader of macOS 13 and 27 asked for.
    let start = [0, 512, 32_768, 131_072, 262_144, 524_288, 1 << 20];
    let back = [2560, 1024, 512, 12, 132_096, 526_848].map(|at| end - at);
    for at in start.into_iter().chain(back) {
        let part = volume.part(at, 2048);
        assert!(matches!(part, Some(VolumePart::Bytes(_))), "{at} of {end}");
    }
}

#[test]
fn a_huge_file_takes_larger_blocks_and_its_last_byte_is_in_place() {
    const SIZE: u64 = 20 << 40;
    let archive = changed(&["Huge.bin", "Small.txt"], |entries| {
        entries[0].container.size = Some(SIZE);
    });
    let volume = volume(&archive);
    let Some(VolumePart::Bytes(start)) = volume.part(0, 4096) else {
        panic!("The volume starts with its header.");
    };
    let block = u32::from_be_bytes(start[1024 + 40..][..4].try_into().unwrap());
    assert_eq!(block, 16_384);
    let huge = volume.index().for_entry(0).unwrap();
    let begin = (0..volume.len())
        .step_by(block as usize)
        .find(|&at| matches!(volume.part(at, 1), Some(VolumePart::File { .. })))
        .unwrap();
    let last = VolumePart::File {
        item: huge,
        offset: SIZE - 1,
        length: 1,
    };
    assert_eq!(volume.part(begin + SIZE - 1, 4096), Some(last));
    assert!(matches!(
        volume.part(begin + SIZE, 4096),
        Some(VolumePart::File { item, offset: 0, .. }) if item != huge
    ));
    assert_eq!(volume.part(volume.len(), 1), None);
}
