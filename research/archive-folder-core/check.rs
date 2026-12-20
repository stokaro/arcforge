use arcforge_core::archive::{
    ArchiveLimits, CancellationToken, ExtractionLimits, FilenamePolicy,
    folder_index::{FolderIndex, FolderPlatform, ItemId},
    open_archive, open_entry_preview_range,
};
use std::time::Instant;

fn main() {
    let path = std::env::args_os().nth(1).unwrap();
    let per = if path.to_string_lossy().contains("tree.zip") {
        100
    } else {
        100_000
    };
    let cancel = CancellationToken::new();
    let limits = ArchiveLimits::user_started();
    let t = Instant::now();
    let snapshot = open_archive(
        std::path::Path::new(&path),
        &FilenamePolicy::default(),
        &limits,
        &cancel,
    )
    .unwrap();
    println!("list_us {}", t.elapsed().as_micros());
    let t = Instant::now();
    let tree = FolderIndex::build(
        &snapshot,
        FolderPlatform::MacOs,
        &ExtractionLimits::default(),
        &cancel,
    )
    .unwrap();
    println!("folder_us {}", t.elapsed().as_micros());
    assert_eq!(tree.children(ItemId::ROOT).unwrap().len(), 100_000 / per);
    assert!(tree.omissions().is_empty());
    let t = Instant::now();
    let mut checked = 0;
    for parent in tree.children(ItemId::ROOT).unwrap() {
        let folder = tree.item(*parent).unwrap();
        assert_eq!(tree.lookup(ItemId::ROOT, folder.name()), Some(*parent));
        let children = tree.children(*parent).unwrap();
        assert_eq!(children.len(), per);
        for id in children {
            let item = tree.item(*id).unwrap();
            assert_eq!(tree.lookup(*parent, item.name()), Some(*id));
            assert_eq!(tree.for_entry(item.data_entry.unwrap()), Some(*id));
            checked += 1;
        }
    }
    assert_eq!(checked, 100_000);
    println!("walk_lookup_us {}", t.elapsed().as_micros());
    let t = Instant::now();
    let reads = snapshot.positioned_reads(&limits, &cancel).unwrap();
    println!("start_us {}", t.elapsed().as_micros());
    for id in [99_999, 0, 50_000] {
        let expected = format!("file {id}\n").repeat(4).into_bytes();
        let now = Instant::now();
        let reader = reads.open(id, &limits, &cancel).unwrap().unwrap();
        let data = reader.read_at(0, 4096, &limits, &cancel).unwrap();
        println!("session_us {id} {}", now.elapsed().as_micros());
        assert_eq!(data, expected);
        let now = Instant::now();
        let reader = open_entry_preview_range(&snapshot, id, &limits, &cancel)
            .unwrap()
            .unwrap();
        let data = reader.read(0, &limits, &cancel).unwrap().bytes;
        println!("preview_us {id} {}", now.elapsed().as_micros());
        assert_eq!(data, expected);
    }
    let now = Instant::now();
    let mut durations = Vec::new();
    for index in 0..1000 {
        let id = (index * 7919 + 877) % 100_000;
        let t = Instant::now();
        let reader = reads.open(id, &limits, &cancel).unwrap().unwrap();
        let data = reader.read_at(0, 4096, &limits, &cancel).unwrap();
        durations.push(t.elapsed().as_nanos());
        assert_eq!(data, format!("file {id}\n").repeat(4).into_bytes());
    }
    println!("random_1000_us {}", now.elapsed().as_micros());
    durations.sort_unstable();
    println!(
        "session_ns p50 {} p95 {} max {}",
        durations[499], durations[949], durations[999]
    );
}
