//! The folders of a cabinet as streams, for a provider that finds cabinets
//! inside another file, such as an MSI package (#90): no file is written.

use std::io::Read;
use std::sync::Arc;

use sha2::{Digest, Sha256};

use super::super::bytes::{CabinetFile, MemoryBytes};
use super::super::decode::FolderReader;
use super::super::format::Cabinet;
use super::super::set::CabinetSet;
use super::fixtures::{expected, fixture};

fn cabinet(name: &str) -> Cabinet {
    let file = CabinetFile::new(Arc::new(MemoryBytes(fixture(name))), name);
    Cabinet::read(file, &|| Ok(())).unwrap()
}

/// The SHA-256 of each file, read as a stream of its folder from where the
/// file starts.
fn digests(set: &CabinetSet) -> Vec<(String, String)> {
    set.files
        .iter()
        .map(|file| {
            let start = u64::from(file.record.offset);
            let mut reader =
                FolderReader::new(set, file.folder, start, Box::new(|_| Ok(()))).unwrap();
            reader.skip_to(start, &mut |_| {}).unwrap();
            let mut data = Vec::new();
            reader
                .take(u64::from(file.record.size))
                .read_to_end(&mut data)
                .unwrap();
            assert_eq!(data.len() as u64, u64::from(file.record.size));
            let name = String::from_utf8_lossy(&file.record.name).replace('\\', "/");
            (name, format!("{:x}", Sha256::digest(&data)))
        })
        .collect()
}

#[test]
fn every_file_reads_as_a_stream_of_its_folder() {
    for (name, wanted) in expected() {
        let cabinets = match name.strip_suffix("1.cab") {
            Some(stem) if stem.ends_with("-set") => (1..=3)
                .map(|number| format!("{stem}{number}.cab"))
                .filter(|part| super::fixtures::fixtures().iter().any(|(n, _)| n == part))
                .map(|part| cabinet(&part))
                .collect(),
            _ => vec![cabinet(name)],
        };
        let set = CabinetSet::join(cabinets, &|| Ok(())).unwrap();
        let wanted: Vec<(String, String)> = wanted
            .into_iter()
            .map(|entry| (entry.path, entry.sha256))
            .collect();
        assert_eq!(digests(&set), wanted, "{name}");
    }
}

/// A stored folder starts reading at the block that holds the file; a
/// compressed one decodes from its start, and the stream says how much it
/// read.
#[test]
fn a_stored_folder_seeks_to_the_block() {
    let stored = super::build::build(&super::build::spec(vec![
        super::build::file("a.bin", &[1; 40_000]),
        super::build::file("b.bin", &[2; 100]),
    ]));
    let file = CabinetFile::new(Arc::new(MemoryBytes(stored)), "stored.cab");
    let set = CabinetSet::join(vec![Cabinet::read(file, &|| Ok(())).unwrap()], &|| Ok(())).unwrap();
    let mut reader = FolderReader::new(&set, 0, 40_000, Box::new(|_| Ok(()))).unwrap();
    assert_eq!(reader.position(), 32_768);
    reader.skip_to(40_000, &mut |_| {}).unwrap();
    let mut data = Vec::new();
    reader.read_to_end(&mut data).unwrap();
    assert_eq!(data, [2; 100]);
    // Only the second block was read.
    assert_eq!(reader.bytes_read(), 40_100 - 32_768);

    let set = CabinetSet::join(vec![cabinet("mszip.cab")], &|| Ok(())).unwrap();
    let last = set.files.last().unwrap();
    let reader = FolderReader::new(
        &set,
        last.folder,
        u64::from(last.record.offset),
        Box::new(|_| Ok(())),
    )
    .unwrap();
    assert_eq!(reader.position(), 0);
}

/// The control a stream calls before each block can stop it.
#[test]
fn a_stream_stops_when_its_control_says() {
    let set = CabinetSet::join(vec![cabinet("lzx21.cab")], &|| Ok(())).unwrap();
    // The folder of zeros.bin and random.bin, in two blocks.
    let mut reader = FolderReader::new(
        &set,
        1,
        0,
        Box::new(|read| {
            if read > 1_000 {
                Err(super::super::super::ArchiveError::Cancelled)
            } else {
                Ok(())
            }
        }),
    )
    .unwrap();
    let mut data = Vec::new();
    let error = reader.read_to_end(&mut data).unwrap_err();
    assert!(error.to_string().contains("canceled"), "{error}");
    assert!(data.len() <= 32 * 1024);
}
