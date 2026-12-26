//! Independent, compressed regular test images. Only the test loader inflates them.
mod apfs_snapshots;
mod apple;
mod compressed;
mod discs;
mod ext;
mod hfs;
mod names;
mod ntfs;
mod optical;
mod squashfs;
use super::*;
use std::io::Read as _;

const FAT12: &[u8] = include_bytes!("../../../../../../tests/fixtures/disk/fat12.img.gz");
const FAT16: &[u8] = include_bytes!("../../../../../../tests/fixtures/disk/fat16.img.gz");
const FAT32: &[u8] = include_bytes!("../../../../../../tests/fixtures/disk/fat32.img.gz");
pub(super) const JOURNAL: &[u8] =
    include_bytes!("../../../../../../tests/fixtures/disk/journal.img.gz");

pub(super) fn image(packed: &[u8]) -> Vec<u8> {
    let mut bytes = Vec::new();
    flate2::read::GzDecoder::new(packed)
        .take(64 << 20)
        .read_to_end(&mut bytes)
        .unwrap();
    assert!(bytes.len() < 64 << 20);
    bytes
}

fn verify_fat(doc: &ArchiveSnapshot) {
    assert_eq!(doc.capabilities().format.id, "fat");
    assert_eq!(doc.entries.len(), 5);
    for name in ["Documents", "Empty"] {
        let id = entry(doc, name);
        assert!(doc.entry(id).unwrap().is_directory);
    }
    let id = entry(doc, "Documents/Field notes.txt");
    let row = doc.entry(id).unwrap();
    assert_eq!(row.modified.as_deref(), Some("2026-01-16 12:30:00"));
    assert!(row.modified_time.dos_seconds.is_some());
    assert_eq!(row.modified_time.utc_seconds, None);
    assert_eq!(read_entry(doc, id).unwrap(), b"Blue notes.\n");
    assert!(read_entry(doc, entry(doc, "BLANK.BIN")).unwrap().is_empty());
    assert_eq!(
        read_entry(doc, entry(doc, "Documents/Palette.bin")).unwrap(),
        (0u8..=255).cycle().take(1280).collect::<Vec<_>>()
    );
    assert!(!doc.capabilities().format.write);
}

#[test]
fn three_fat_widths_have_independent_empty_folder_and_long_name_samples() {
    for (sample, kind) in [(FAT12, "FAT12"), (FAT16, "FAT16"), (FAT32, "FAT32")] {
        let dir = Folder::new();
        let file = dir.write("Table", &image(sample));
        let doc = open(&file, &budget(), None).unwrap();
        verify_fat(&doc);
        assert!(
            doc.session
                .metadata_properties(None)
                .format_details
                .iter()
                .any(|d| d.value == kind)
        );
    }
}

#[test]
fn the_partition_to_filesystem_path_needs_no_spool_or_extra_sector() {
    let dir = Folder::new();
    let data = image(JOURNAL);
    let path = dir.write("journal.img", &data);
    let limits = TraversalLimits {
        max_temp_bytes: 0,
        ..Default::default()
    };
    let budget = TraversalBudget::new(limits, &CancellationToken::new());
    let disk = open(&path, &budget, None).unwrap();
    let volume = nested(&disk, 0, &budget, Some(0)).unwrap();
    drop(disk);
    verify_fat(&volume);
    let note = entry(&volume, "Documents/Field notes.txt");
    replace(&path, &data);
    assert!(matches!(
        read_entry(&volume, note),
        Err(ArchiveError::SourceChanged)
    ));
    let mut data = data;
    data[1048576 + 19..1048576 + 21].copy_from_slice(&2881u16.to_le_bytes());
    replace(&path, &data);
    let disk = open(&path, &budget, None).unwrap();
    assert!(matches!(
        nested(&disk, 0, &budget, Some(0)),
        Err(ArchiveError::InvalidArchive(_))
    ));
}

/// Observe every physical read below the image mapper. No host window is
/// exposed, so the file system and partition readers must use this source.
#[derive(Debug)]
struct ObservedDisk {
    bytes: HostFile,
    origin: Arc<ImageOrigin>,
    allowed: std::sync::Mutex<SourceWindow>,
    reads: AtomicUsize,
}

impl ReadSource for ObservedDisk {
    fn len(&self) -> u64 {
        self.bytes.len()
    }
    fn identity(&self) -> &SourceIdentity {
        self.bytes.identity()
    }
    fn check_unchanged(&self) -> Result<(), ArchiveError> {
        self.bytes.check_unchanged()
    }
    fn image_origin(&self) -> Option<&Arc<ImageOrigin>> {
        Some(&self.origin)
    }

    fn read_at(&self, offset: u64, buffer: &mut [u8]) -> Result<usize, ArchiveError> {
        let request = SourceWindow::new(offset, buffer.len() as u64).unwrap();
        let range = *self.allowed.lock().unwrap();
        assert!(
            request.start() >= range.start() && request.end() <= range.end(),
            "{request:?} escaped {range:?}"
        );
        self.reads.fetch_add(1, Ordering::Relaxed);
        self.bytes.read_at(offset, buffer)
    }
}

#[test]
fn mapped_partition_reads_stay_inside_the_volume_even_with_an_extra_physical_sector() {
    const START: u64 = 2048 * 512;
    const SIZE: u64 = 2880 * 512;
    for sectors in [2880_u16, 2881] {
        let dir = Folder::new();
        let mut data = image(JOURNAL);
        // Keep real bytes on both sides. A one-sector overrun would
        // succeed against the image but must fail against the partition.
        data.extend([0xa5; 512]);
        let at = START as usize + 19;
        data[at..at + 2].copy_from_slice(&sectors.to_le_bytes());
        let path = dir.write("journal.img", &data);
        let trace = Arc::new(ObservedDisk {
            bytes: HostFile::open_selected(&path).unwrap(),
            origin: Arc::new(ImageOrigin {
                path: path.clone(),
                file: fs::File::open(&path).unwrap(),
            }),
            allowed: std::sync::Mutex::new(SourceWindow::whole(data.len() as u64)),
            reads: AtomicUsize::new(0),
        });
        let budget = TraversalBudget::new(
            TraversalLimits {
                max_temp_bytes: 0,
                ..Default::default()
            },
            &CancellationToken::new(),
        );
        let limits = ArchiveLimits::default();
        let names = FilenamePolicy::default();
        let disk = open_detected(
            builtin_registry(),
            trace.clone(),
            "journal.img",
            &path,
            None,
            &OpenRequest::new(&names, &limits, &budget),
        )
        .unwrap();
        let window = disk.session.entry_window(0).unwrap().unwrap();
        assert_eq!((window.start(), window.len()), (START, SIZE));
        assert!(trace.reads.swap(0, Ordering::Relaxed) > 0);
        *trace.allowed.lock().unwrap() = window;
        let result = nested(&disk, 0, &budget, Some(0));
        assert!(trace.reads.swap(0, Ordering::Relaxed) > 0);
        if sectors == 2880 {
            let volume = result.unwrap();
            let layers = &volume.location.as_ref().unwrap().layers;
            assert_eq!(layers.len(), 2);
            let entry = layers[1].entry.as_ref().unwrap();
            assert_eq!(entry.entry_id, 0);
            assert_eq!(entry.parent_snapshot, disk.id);
            assert_eq!(entry.parent_revision, disk.metadata_revision);
            drop(disk);
            verify_fat(&volume);
            assert!(trace.reads.load(Ordering::Relaxed) > 0);
        } else {
            assert!(matches!(result, Err(ArchiveError::InvalidArchive(_))));
        }
        assert_eq!(fs::read(path).unwrap(), data);
    }
}

fn invalid(data: &[u8], reason: &str) {
    let f = Folder::new();
    let path = f.write("unknown", data);
    match open(&path, &budget(), None) {
        Err(ArchiveError::InvalidArchive(message)) => assert!(
            message.to_lowercase().contains(reason),
            "{message}: wanted {reason}"
        ),
        Err(e) => panic!("expected {reason}, got {e:?}"),
        Ok(d) => panic!("{} accepted {reason}", d.capabilities().format.id),
    }
}

#[test]
fn fat_rejects_bad_geometry_shared_or_looped_clusters_and_damaged_names() {
    let original = image(FAT12);
    invalid(&original[..original.len() - 1], "length");
    for (offset, change, reason) in [
        (13, 0, "cluster"),
        (512 + 3, 2, "copies"),
        (16960 + 13, 1, "checksum"),
        (17088 + 26, 4, "short"),
        (17024 + 28, 0, "empty"),
        (17024 + 29, 20, "short"),
        (9792 + 26, 0, "cluster"),
        (16928 + 26, 2, "parent"),
    ] {
        let mut data = original.clone();
        data[offset] = change;
        invalid(&data, reason);
    }
    // A second name references the same complete 12 bytes. Keep
    // file length consistent so only the ownership check can reject it.
    let mut alias = original.clone();
    alias[17088 + 26..17088 + 32].copy_from_slice(&original[17024 + 26..17024 + 32]);
    invalid(&alias, "overlap");
    // Link cluster 2 to itself in both FAT12 copies.
    let mut data = original.clone();
    for at in [512 + 3, 5120 + 3] {
        data[at] = 2;
        data[at + 1] &= 0xf0;
    }
    invalid(&data, "overlap");
    let mut data = image(FAT32);
    data[44..48].copy_from_slice(&0xfffffffeu32.to_le_bytes());
    invalid(&data, "cluster");
}

const XF: &[u8] = include_bytes!("../../../../../../tests/fixtures/disk/exfat.img.gz");
const ROOT: usize = (2 << 20) + 3 * 4096;
const NOTE: usize = ROOT + 128;
const BLOCKS: usize = NOTE + 96;

fn xf_change(data: &mut [u8], at: usize, change: impl FnOnce(&mut [u8])) {
    let set = &mut data[at..at + 96];
    change(set);
    let s = set[..2]
        .iter()
        .chain(&set[4..])
        .fold(0u16, |c, b| c.rotate_right(1).wrapping_add(u16::from(*b)));
    set[2..4].copy_from_slice(&s.to_le_bytes());
}

#[test]
fn exfat_reads_contiguous_and_fragmented_files_under_the_allocation_bitmap() {
    let dir = Folder::new();
    let file = dir.write("volume", &image(XF));
    let doc = open(&file, &budget(), None).unwrap();
    assert_eq!(doc.capabilities().format.id, "exfat");
    assert_eq!(doc.entries.len(), 4);
    let note = entry(&doc, "Notes.txt");
    assert_eq!(
        doc.entry(note).unwrap().modified_time.utc_seconds,
        Some(1768566600)
    );
    assert_eq!(read_entry(&doc, note).unwrap(), b"Blue notes.\n");
    assert_eq!(
        read_entry(&doc, entry(&doc, "Blocks.bin")).unwrap(),
        [vec![b'A'; 4096], vec![b'B'; 528]].concat()
    );
    assert_eq!(
        read_entry(&doc, entry(&doc, "Cards/Card.txt")).unwrap(),
        b"A blue card.\n"
    );
    assert!(doc.entry(entry(&doc, "Cards")).unwrap().is_directory);
}

#[test]
fn exfat_valid_data_length_never_exposes_unwritten_bytes() {
    let dir = Folder::new();
    let mut disk = image(XF);
    xf_change(&mut disk, BLOCKS, |b| {
        b[40..48].copy_from_slice(&5_u64.to_le_bytes())
    });
    let file = dir.write("volume", &disk);
    let doc = open(&file, &budget(), None).unwrap();
    let id = entry(&doc, "Blocks.bin");
    assert_eq!(
        read_entry(&doc, id).unwrap(),
        [vec![b'A'; 5], vec![0; 4619]].concat()
    );
    let cancel = CancellationToken::new();
    let limits = StreamLimits {
        max_total_bytes: 4096,
        ..Default::default()
    };
    let mut reader = begin_stream(&doc, &limits, &cancel).unwrap();
    let mut output = Vec::new();
    assert!(matches!(
        reader.copy_entry(id, &mut output, &mut |_| {}),
        Err(ArchiveError::LimitExceeded(_))
    ));
    assert!(output.is_empty());
}

#[test]
fn exfat_checks_both_boot_regions_allocation_names_and_directory_lengths() {
    let source = image(XF);
    for (at, bit, reason) in [
        (100, 1, "boot checksum"),
        (12 * 512 + 100, 1, "boot checksum"),
        (NOTE + 66, 1, "set checksum"),
        (2 << 20, 16, "unallocated"),
        ((2 << 20) + 4096, 1, "up-case"),
        ((1 << 20) + 7 * 4, 14, "overlap"),
    ] {
        let mut b = source.clone();
        b[at] ^= bit;
        invalid(&b, reason);
    }
    for (off, value, reason) in [
        (36, 1, "name hash"),
        (40, 18, "valid data"),
        (52, 5, "overlap"),
    ] {
        let mut b = source.clone();
        xf_change(&mut b, NOTE, |x| x[off] = value);
        invalid(&b, reason);
    }
    let mut b = source;
    xf_change(&mut b, BLOCKS + 96, |x| x[40] = 1);
    invalid(&b, "valid data");
}

#[test]
fn the_fat_type_text_is_informational() {
    for (sample, at) in [(FAT12, 54), (FAT16, 54), (FAT32, 82)] {
        let f = Folder::new();
        let mut b = image(sample);
        b[at..at + 8].fill(b' ');
        verify_fat(&open(&f.write("volume", &b), &budget(), None).unwrap());
    }
}

#[test]
fn fat_mirrors_agree_on_entries_even_with_different_padding() {
    let f = Folder::new();
    let mut b = image(FAT12);
    b[5120 + 4607] ^= 1;
    b[5120 + 4273] ^= 0xf0;
    verify_fat(&open(&f.write("volume", &b), &budget(), None).unwrap());
    let mut b = image(FAT32);
    let at = (u16::from_le_bytes([b[14], b[15]]) as usize
        + u32::from_le_bytes(b[36..40].try_into().unwrap()) as usize)
        * 512;
    b[at + 11] ^= 0xf0;
    verify_fat(&open(&f.write("other", &b), &budget(), None).unwrap());
}

#[cfg(any(unix, windows))]
#[test]
fn a_tar_member_name_does_not_identify_a_volume() {
    let f = Folder::new();
    for name in ["01 EXFAT   Notes.txt", "01 NTFS    Manual.txt"] {
        let path = f.write(name, &tar_of(name, b"blue"));
        let d = detect_file(&path, &budget()).unwrap();
        assert_eq!(d.interpretations.len(), 1, "{d:?}");
        assert_eq!(
            open(&path, &budget(), None)
                .unwrap()
                .capabilities()
                .format
                .id,
            "tar-ustar"
        );
    }
}

#[test]
fn exfat_directory_scratch_space_is_reused_between_siblings() {
    let mut b = image(XF);
    let base = BLOCKS + 96;
    for i in 1..=24u8 {
        let at = base + usize::from(i) * 96;
        let cluster = 10 + i;
        let bit = usize::from(cluster - 2);
        b[(2 << 20) + bit / 8] |= 1 << (bit % 8);
        b.copy_within(base..base + 96, at);
        xf_change(&mut b, at, |set| {
            set[52] = cluster;
            set[66] = b'A' + i;
            set[68] = b'o';
            let name = set[66..76].iter().fold(0u16, |n, b| {
                n.rotate_right(1)
                    .wrapping_add(u16::from(b.to_ascii_uppercase()))
            });
            set[36..38].copy_from_slice(&name.to_le_bytes());
        });
    }
    let f = Folder::new();
    let path = f.write("volume", &b);
    let check = |bytes| {
        open_archive(
            &path,
            &FilenamePolicy::default(),
            &ArchiveLimits {
                decoder_memory: crate::archive::DecoderMemory::Allowed(bytes),
                ..Default::default()
            },
            &CancellationToken::new(),
        )
    };
    assert!(matches!(
        check(128 << 10),
        Err(ArchiveError::MemoryNeeded { .. })
    ));
    assert_eq!(check(208 << 10).unwrap().entries.len(), 28);
}

#[test]
fn a_fat_volume_refuses_an_oversized_listing_and_canceled_reads() {
    let dir = Folder::new();
    let path = dir.write("volume", &image(FAT12));
    let limited = TraversalBudget::new(
        TraversalLimits {
            max_read_bytes: 1024,
            ..Default::default()
        },
        &CancellationToken::new(),
    );
    assert!(matches!(
        open(&path, &limited, None),
        Err(ArchiveError::LimitExceeded(_))
    ));
    let doc = open(&path, &budget(), None).unwrap();
    let id = entry(&doc, "Documents/Palette.bin");
    let cancel = CancellationToken::new();
    let mut stream = begin_stream(&doc, &StreamLimits::default(), &cancel).unwrap();
    let mut output = Vec::new();
    cancel.cancel();
    assert!(stream.copy_entry(id, &mut output, &mut |_| {}).is_err());
    assert!(output.is_empty());
}
