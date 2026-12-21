use arcforge_core::archive::{
    ArchiveError, ArchiveLimits, CancellationToken, ExtractionLimits, FilenamePolicy,
    folder_index::{FolderIndex, FolderPlatform, ItemId},
    open_archive, open_entry_preview_range,
};
use std::time::Instant;

fn main() {
    let path = std::env::args_os().nth(1).unwrap();
    let per = match std::path::Path::new(&path)
        .file_name()
        .unwrap()
        .to_str()
        .unwrap()
    {
        "tree.zip" => 100,
        "flat.zip" => 100_000,
        _ => panic!("expected tree.zip or flat.zip"),
    };
    let profile = std::env::args().nth(2);
    let platform = match profile.as_deref() {
        None | Some("macos") => FolderPlatform::MacOs,
        Some("windows") => FolderPlatform::Windows,
        Some("linux") => FolderPlatform::Linux,
        _ => panic!("expected macos, windows or linux"),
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
    let tree =
        FolderIndex::build(&snapshot, platform, &ExtractionLimits::default(), &cancel).unwrap();
    println!("folder_us {}", t.elapsed().as_micros());
    assert_eq!(tree.children(ItemId::ROOT).unwrap().len(), 100_000 / per);
    assert!(tree.omissions().is_empty());
    let t = Instant::now();
    let mut checked = 0;
    for parent in tree.children(ItemId::ROOT).unwrap() {
        let folder = tree.item(*parent).unwrap();
        assert_eq!(tree.lookup(ItemId::ROOT, folder.name()), Some(*parent));
        let upper = folder.name().to_ascii_uppercase();
        assert_eq!(
            tree.lookup(ItemId::ROOT, &upper),
            (platform == FolderPlatform::Windows).then_some(*parent)
        );
        let children = tree.children(*parent).unwrap();
        assert_eq!(children.len(), per);
        for id in children {
            let item = tree.item(*id).unwrap();
            assert_eq!(tree.lookup(*parent, item.name()), Some(*id));
            if platform == FolderPlatform::Windows {
                assert_eq!(
                    tree.lookup(*parent, &item.name().to_ascii_uppercase()),
                    Some(*id)
                );
            }
            assert_eq!(tree.for_entry(item.data_entry.unwrap()), Some(*id));
            checked += 1;
        }
    }
    assert_eq!(checked, 100_000);
    println!("walk_lookup_us {}", t.elapsed().as_micros());
    // A new directory check cannot fit. Every reuse below has the same limit.
    let small = ArchiveLimits {
        max_read_bytes: 4096,
        ..limits.clone()
    };
    assert!(matches!(
        snapshot.positioned_reads(&small, &cancel),
        Err(ArchiveError::LimitExceeded(_))
    ));
    let t = Instant::now();
    let reads = snapshot.positioned_reads(&limits, &cancel).unwrap();
    println!("start_us {}", t.elapsed().as_micros());
    for id in [99_999, 0, 50_000] {
        let expected = format!("file {id}\n").repeat(4).into_bytes();
        let now = Instant::now();
        let reader = reads.open(id, &small, &cancel).unwrap().unwrap();
        let data = reader.read_at(0, 4096, &small, &cancel).unwrap();
        println!("session_us {id} {}", now.elapsed().as_micros());
        assert_eq!(data, expected);
        // Only the original no-argument comparison opens one-off previews.
        if profile.is_some() {
            continue;
        }
        let now = Instant::now();
        let reader = open_entry_preview_range(&snapshot, id, &limits, &cancel)
            .unwrap()
            .unwrap();
        let data = reader.read(0, &limits, &cancel).unwrap().bytes;
        println!("preview_us {id} {}", now.elapsed().as_micros());
        assert_eq!(data, expected);
    }
    drop(snapshot);
    let now = Instant::now();
    let mut durations = Vec::new();
    for index in 0..1000 {
        let id = (index * 7919 + 877) % 100_000;
        let t = Instant::now();
        let reader = reads.open(id, &small, &cancel).unwrap().unwrap();
        let data = reader.read_at(0, 4096, &small, &cancel).unwrap();
        durations.push(t.elapsed().as_nanos());
        assert_eq!(data, format!("file {id}\n").repeat(4).into_bytes());
    }
    println!("random_1000_us {}", now.elapsed().as_micros());
    println!("budget_bytes 4096 rejected_start 1 verified_reads 1003");
    durations.sort_unstable();
    println!(
        "session_ns p50 {} p95 {} max {}",
        durations[499], durations[949], durations[999]
    );
}
