//! The same two-segment, unencrypted ISZ layout as check_sets.py.
use super::*;

fn field(b: &mut [u8], at: usize, n: usize) {
    b[at..at + 4].copy_from_slice(&u32::try_from(n).unwrap().to_le_bytes());
}

fn stored() -> Vec<u8> {
    let data = image(PLAIN);
    let mut image = image(ISZ_ZLIB);
    image.truncate(48);
    field(&mut image, 12, data.len() / 2048);
    field(&mut image, 25, data.len().div_ceil(32768));
    for chunk in data.chunks(32768) {
        let n = u32::try_from(chunk.len()).unwrap() | (1 << 22);
        for b in &n.to_le_bytes()[..3] {
            image.push(b ^ !b"IsZ!"[image.len() % 4]);
        }
    }
    let at = image.len();
    field(&mut image, 43, at);
    image.extend(data);
    image
}

fn split(bytes: &[u8], chunks: usize, end: usize, left: usize) -> (Vec<u8>, Vec<u8>) {
    let mut h = bytes[..48].to_vec();
    let count = u32::from_le_bytes(h[25..29].try_into().unwrap()) as usize;
    let at = 48 + count * 3;
    let start = at + 72;
    let cut = end - left;
    let sizes = [start + cut, 48 + bytes.len() - at - cut];
    field(&mut h, 17, sizes[0].max(sizes[1]));
    field(&mut h, 35, 120);
    field(&mut h, 39, 48);
    field(&mut h, 43, start);
    let mut table = vec![0; 72];
    for (offset, values) in [
        (0, [sizes[0], 0, chunks, 0, start, left]),
        (24, [sizes[1], 0, count - chunks, chunks, 48 + left, 0]),
    ] {
        for (i, n) in values.into_iter().enumerate() {
            field(&mut table, offset + 4 * i, n);
        }
    }
    let mut second = h.clone();
    second[34] = 1;
    second.extend_from_slice(&bytes[at + cut..]);
    h.extend(table.iter().enumerate().map(|(i, b)| b ^ !b"IsZ!"[i % 4]));
    h.extend_from_slice(&bytes[48..at + cut]);
    (h, second)
}

#[test]
fn stored_chunks_cross_the_boundary_with_all_three_naming_schemes() {
    let (a, b) = split(&stored(), 7, 7 * 32768, 6401);
    let want = image(PLAIN);
    for (first, last) in [
        ("Sample.isz", "Sample.i01"),
        ("Clip.part01.isz", "Clip.part02.isz"),
        ("Copy.part001.isz", "Copy.part002.isz"),
    ] {
        let f = Folder::new();
        let path = f.write(first, &a);
        let last = f.write(last, &b);
        let doc = open(&path, &budget(), None).unwrap();
        let id = entry(&doc, "Image.iso");
        assert!(read_entry(&doc, id).unwrap() == want);
        let inner = nested(&doc, id, &budget(), None).unwrap();
        assert_eq!(
            read_entry(&inner, entry(&inner, "README.TXT")).unwrap(),
            b"ArcForge optical input\n"
        );
        assert!(matches!(
            open(&last, &budget(), None),
            Err(ArchiveError::Unsupported(_))
        ));
        let stopped = budget();
        stopped.cancellation().cancel();
        assert!(matches!(
            open(&path, &stopped, None),
            Err(ArchiveError::Cancelled)
        ));
        replace(&last, &vec![0; b.len()]);
        assert_eq!(read_entry(&doc, id), Err(ArchiveError::SourceChanged));
    }
}

#[test]
fn packed_chunks_read_across_the_second_header_without_decoding_it() {
    for (single, n, end) in [(ISZ_ZLIB, 2, 1140), (ISZ_BZIP2, 1, 1102)] {
        for left in [0, 71] {
            let (a, b) = split(&image(single), n, end, left);
            let f = Folder::new();
            let path = f.write("Disc.isz", &a);
            f.write("Disc.i01", &b);
            let doc = open(&path, &budget(), None).unwrap();
            let id = entry(&doc, "Image.iso");
            assert!(read_entry(&doc, id).unwrap() == image(HDIUTIL));
        }
    }
}

#[test]
fn mismatched_sizes_headers_and_table_boundaries_are_rejected() {
    let (a, b) = split(&stored(), 7, 7 * 32768, 6401);
    let f = Folder::new();
    let path = f.write("Disc.isz", &a);
    assert!(open(&path, &budget(), None).is_err());
    for at in [0, 4, 5, 6, 10, 12, 16, 17, 25, 29, 33, 34] {
        let mut other = b.clone();
        other[at] ^= 1;
        f.write("Disc.i01", &other);
        assert!(
            open(&path, &budget(), None).is_err(),
            "next header byte {at}"
        );
    }
    f.write("Disc.i01", &b[..b.len() - 1]);
    assert!(open(&path, &budget(), None).is_err());
    f.write("Disc.i01", &b);
    for at in [35, 39, 43, 48, 56, 60, 64, 68, 72, 80, 84, 88, 92, 96] {
        let mut changed = a.clone();
        changed[at] ^= 1;
        f.write("Disc.isz", &changed);
        assert!(open(&path, &budget(), None).is_err(), "table byte {at}");
    }
}
