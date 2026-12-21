use arcforge_core::archive::{
    ArchiveLimits, CacheLimits, CancellationToken, DecodedCache, FilenamePolicy, OpenProgressSink,
    StreamLimits, open_archive, prepare_entry_preview_range,
};
use std::sync::Arc;
use std::time::Instant;

fn expected(id: u64) -> Vec<u8> {
    format!("entry {id:06} xyz\n").repeat(8).into_bytes()
}

fn main() {
    let path = std::env::args_os().nth(1).unwrap();
    let cancel = CancellationToken::new();
    let limits = ArchiveLimits::user_started();
    let stream = StreamLimits::user_started();
    let now = Instant::now();
    let snapshot = Arc::new(
        open_archive(
            std::path::Path::new(&path),
            &FilenamePolicy::default(),
            &limits,
            &cancel,
        )
        .unwrap(),
    );
    let count = snapshot.entries.len() as u64;
    println!("list_ns {count} {}", now.elapsed().as_nanos());
    assert!(matches!(count, 1_000 | 100_000));
    let bytes = expected(0).len() as u64;
    let now = Instant::now();
    let mut cache = DecodedCache::new(
        snapshot.clone(),
        CacheLimits {
            max_files: 2,
            max_bytes: bytes * 2,
        },
        &limits,
        &cancel,
    )
    .unwrap();
    println!("start_ns {count} {}", now.elapsed().as_nanos());
    // Alternate which path gets the first access. Evict on each new
    // file after the first two. Probe the start, middle and end.
    for (n, id) in [count - 1, 0, count / 2, count / 4, 3 * count / 4, 19]
        .into_iter()
        .enumerate()
    {
        let want = expected(id);
        let baseline = || {
            let start = Instant::now();
            let range = prepare_entry_preview_range(
                &snapshot,
                id,
                &stream,
                &cancel,
                &OpenProgressSink::default(),
            )
            .unwrap();
            let data = range.read(0, &limits, &cancel).unwrap().bytes;
            let ns = start.elapsed().as_nanos();
            assert_eq!(data, want);
            println!("preview_ns {id} {ns}");
        };
        if n % 2 == 0 {
            baseline();
        }
        assert!(
            cache
                .read_at(id, 0, 4096, &limits, &cancel)
                .unwrap()
                .is_none()
        );
        let start = Instant::now();
        let totals = cache.prepare(&[id], &stream, &cancel, &mut |_| {}).unwrap();
        let data = cache
            .read_at(id, 0, 4096, &limits, &cancel)
            .unwrap()
            .unwrap();
        let ns = start.elapsed().as_nanos();
        assert_eq!(data, want);
        assert_eq!((totals.entries, totals.bytes_written), (1, bytes));
        println!("prepare_ns {id} {ns}");
        println!("stream_read_bytes {id} {}", totals.bytes_read);
        assert_eq!(cache.files(), 2.min(n + 1));
        assert_eq!(cache.bytes(), bytes * cache.files() as u64);
        if n % 2 == 1 {
            baseline();
        }
        let mut hits = Vec::with_capacity(100);
        for _ in 0..100 {
            let start = Instant::now();
            let data = cache
                .read_at(id, 0, 4096, &limits, &cancel)
                .unwrap()
                .unwrap();
            hits.push(start.elapsed().as_nanos());
            assert_eq!(data, want);
        }
        hits.sort_unstable();
        println!("hit_ns_p50 {id} {}", hits[49]);
        println!("hit_ns_p95 {id} {}", hits[94]);
        let hits = cache
            .prepare(&[id], &stream, &cancel, &mut |_| {
                panic!("unexpected decode")
            })
            .unwrap();
        assert_eq!(
            (hits.entries, hits.bytes_read, hits.bytes_written),
            (0, 0, 0)
        );
    }
    cache.clear();
    assert_eq!((cache.files(), cache.bytes()), (0, 0));
}
