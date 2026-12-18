//! The results that docs/research/documents-debug-media.md cites, on the
//! committed fixtures, and bounded failures on inputs built here.

use arcforge_documents_debug_media::{Budget, Kind, Row, flv, pdb, pdf, sha256, swf_view};
use std::io::{Read, Write};
use std::sync::atomic::{AtomicBool, Ordering};

const MIB: u64 = 1 << 20;

fn fixture(name: &str) -> Vec<u8> {
    std::fs::read(format!("{}/fixtures/{name}", env!("CARGO_MANIFEST_DIR"))).unwrap()
}

fn read(data: &[u8], password: &str, bytes: u64, cancel: &AtomicBool) -> anyhow::Result<Vec<Row>> {
    let mut budget = Budget::new(bytes, 100_000, cancel);
    match &data[..3] {
        b"%PD" => pdf::read(data.to_vec(), password, &mut budget),
        b"FLV" => flv::read(data, &mut budget),
        b"FWS" | b"CWS" | b"ZWS" => swf_view::read(data, &mut budget),
        _ => pdb::read(data, &mut budget),
    }
}

fn rows(data: &[u8], password: &str) -> Vec<Row> {
    read(data, password, 16 * MIB, &AtomicBool::new(false)).unwrap()
}

fn error(data: &[u8]) -> String {
    format!(
        "{:#}",
        read(data, "", 16 * MIB, &AtomicBool::new(false)).unwrap_err()
    )
}

#[track_caller]
fn has(rows: &[Row], kind: Kind, name: &str, hash: &str) {
    let found = rows
        .iter()
        .any(|r| r.kind == kind && r.name == name && sha256(&r.data).starts_with(hash));
    assert!(found, "no {kind:?} row {name} with {hash}");
}

#[test]
fn pdf_keeps_attachments_scripts_and_images_apart() {
    let rows = rows(&fixture("attachments.pdf"), "");
    // The hashes of the generator's inputs, also read by pikepdf and lopdf.
    for (name, hash) in [
        ("notes.txt | notes copy.txt", "c121f648"),
        ("données.csv", "b578a684"),
        ("invoice.xml", "ca82c940"),
        ("../../escape.txt", "e38bc4e4"),
        ("pinned.bin", "41a8df8d"),
        ("damaged.txt", "4e05d169"),
        ("metadata.xmp", "a314e94e"),
    ] {
        has(&rows, Kind::Unpacked, name, hash);
    }
    let damaged = rows.iter().find(|r| r.name == "damaged.txt").unwrap();
    assert!(damaged.note.contains("MD5 differs"));
    has(&rows, Kind::Raw, "image.jpg", "c809230a");
    has(&rows, Kind::Raw, "image.stored", "0fda1136");
    has(&rows, Kind::Generated, "image.png", "220639bb");
    assert_eq!(
        rows.iter()
            .filter(|r| r.note == "JavaScript, not run")
            .count(),
        3
    );
    let outside = rows
        .iter()
        .find(|r| r.name.ends_with("never-fetched.txt"))
        .unwrap();
    assert!(outside.kind == Kind::Note && outside.data.is_empty());
}

#[test]
fn pdf_asks_for_a_password_when_only_attachments_are_encrypted() {
    let data = fixture("attachments-only-encryption.pdf");
    assert!(error(&data).contains("need a password"));
    let rows = rows(&data, "open-me");
    has(&rows, Kind::Unpacked, "named.txt", "3063e057");
    let secret = rows.iter().find(|r| r.name == "secret.txt").unwrap();
    assert!(
        secret.note.contains("MD5 differs"),
        "an undecrypted file must not pass"
    );
}

#[test]
fn pdb_containers_hold_the_same_streams() {
    let cancel = AtomicBool::new(false);
    let streams = |name: &str| {
        let (data, mut budget) = (fixture(name), Budget::new(MIB, 100_000, &cancel));
        let file = pdb::Container::open(&data, &mut budget).unwrap();
        (1..file.len())
            .map(|i| file.stream(i, &mut budget).unwrap())
            .collect::<Vec<_>>()
    };
    let expected = streams("sample.pdb");
    assert_eq!(expected.len(), 19);
    for name in ["sample-msf2.pdb", "sample.pdz", "sample-span.pdz"] {
        assert!(streams(name) == expected, "{name}");
    }
}

#[test]
fn pdb_source_paths_are_notes_and_embedded_source_is_bytes() {
    let rows = rows(&fixture("sample.pdb"), "");
    let path = rows.iter().find(|r| r.name == r"C:\work\main.c").unwrap();
    assert!(path.kind == Kind::Note && path.data.is_empty());
    assert!(
        path.note
            .contains(&sha256(include_bytes!("../pdb-src/main.c")))
    );
    let view = rows.iter().find(|r| r.name == "view.natvis").unwrap();
    assert_eq!(view.data, include_bytes!("../pdb-src/view.natvis"));
    assert!(view.note.contains("CRC ok"));
}

#[test]
fn swf_wrappers_hold_one_movie() {
    for name in ["sample-fws.swf", "sample-cws.swf", "sample-zws.swf"] {
        let rows = rows(&fixture(name), "");
        has(&rows, Kind::Unpacked, "movie.swf", "492ff0dd");
        has(&rows, Kind::Raw, "1.jpg", "c809230a");
        has(&rows, Kind::Raw, "4.bin", "b654408b");
        has(&rows, Kind::Raw, "3.sound", "48a80111");
        has(&rows, Kind::Generated, "2.png", "0c0c8b63");
        has(&rows, Kind::Raw, "frame1.abc", "29be6718");
        assert!(
            rows.iter()
                .any(|r| r.note == "import address, not fetched" && r.data.is_empty())
        );
    }
}

#[test]
fn flv_keeps_payload_and_elementary_stream_apart() {
    let mpeg4 = rows(&fixture("h264-aac.flv"), "");
    has(&mpeg4, Kind::Raw, "audio.payload", "35c6de8e");
    has(&mpeg4, Kind::Generated, "audio.aac", "e5d00050");
    has(&mpeg4, Kind::Generated, "video.h264", "ea7d8b80");
    let old = rows(&fixture("h263-mp3.flv"), "");
    has(&old, Kind::Generated, "audio.mp3", "49bddae0");
    assert!(
        !old.iter()
            .any(|r| r.kind == Kind::Generated && r.name.starts_with("video"))
    );
}

#[test]
fn damaged_inputs_fail_without_output() {
    let mut pdb = fixture("sample.pdb");
    pdb[44..48].copy_from_slice(&u32::MAX.to_le_bytes());
    assert!(error(&pdb).contains("directory size"));

    let cws = fixture("sample-cws.swf");
    assert!(error(&cws[..400]).contains("deflate"));
    let mut fws = fixture("sample-fws.swf");
    fws.truncate(800);
    error(&fws);

    let mut flv = fixture("h264-aac.flv");
    flv[14..17].fill(0xff);
    assert!(error(&flv).contains("outside"));

    let pdf = fixture("attachments.pdf");
    for length in [0, 9, 100, 1000, 3000, 6000] {
        // A cut file may still give whole objects, but it returns.
        let _ = read(
            &[&b"%PDF-1.7\n"[..], &pdf[..length]].concat(),
            "",
            MIB,
            &AtomicBool::new(false),
        );
    }
}

/// A document whose name tree and destination refer to themselves.
fn cyclic_pdf(attachment: &[u8]) -> Vec<u8> {
    let mut out = b"%PDF-1.7\n".to_vec();
    let deflate = [
        &b"/Type /EmbeddedFile /Filter /FlateDecode /Length "[..],
        attachment.len().to_string().as_bytes(),
    ]
    .concat();
    let bodies: [Vec<u8>; 7] = [
        b"<< /Type /Catalog /Pages 2 0 R /Names << /EmbeddedFiles 4 0 R >> /A 7 0 R >>".to_vec(),
        b"<< /Type /Pages /Kids [3 0 R 2 0 R] /Count 2 >>".to_vec(),
        b"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 9 9] >>".to_vec(),
        b"<< /Names [(a) 5 0 R] /Kids [4 0 R 4 0 R] >>".to_vec(),
        b"<< /Type /Filespec /F (a.bin) /EF << /F 6 0 R >> /Next 5 0 R >>".to_vec(),
        [
            &b"<< "[..],
            &deflate,
            b" >>\nstream\n",
            attachment,
            b"\nendstream",
        ]
        .concat(),
        b"7 0 R".to_vec(),
    ];
    let mut offsets = Vec::new();
    for (index, body) in bodies.iter().enumerate() {
        offsets.push(out.len());
        writeln!(out, "{} 0 obj", index + 1).unwrap();
        out.extend_from_slice(body);
        out.extend_from_slice(b"\nendobj\n");
    }
    let table = out.len();
    out.extend_from_slice(b"xref\n0 8\n0000000000 65535 f \n");
    for offset in offsets {
        writeln!(out, "{offset:010} 00000 n ").unwrap();
    }
    write!(
        out,
        "trailer\n<< /Size 8 /Root 1 0 R >>\nstartxref\n{table}\n%%EOF\n"
    )
    .unwrap();
    out
}

fn zeros(length: u64) -> Vec<u8> {
    let mut packer = flate2::write::ZlibEncoder::new(Vec::new(), flate2::Compression::best());
    std::io::copy(&mut std::io::repeat(0).take(length), &mut packer).unwrap();
    packer.finish().unwrap()
}

#[test]
fn cyclic_names_give_one_attachment() {
    let rows = rows(&cyclic_pdf(&zeros(1000)), "");
    assert_eq!(
        rows.iter()
            .filter(|r| r.name == "a.bin" && r.data.len() == 1000)
            .count(),
        1
    );
}

#[test]
fn bombs_stop_at_the_output_limit() {
    let bomb = zeros(128 * MIB);
    assert!(error(&cyclic_pdf(&bomb)).contains("output limit"));
    let swf = [
        &b"CWS\x06"[..],
        &(8 + (128 * MIB) as u32).to_le_bytes(),
        &bomb,
    ]
    .concat();
    assert!(error(&swf).contains("output limit"));
}

#[test]
fn cancellation_stops_each_reader_inside_one_object() {
    // The stop flag is set while the decoder is inside a 4 GiB stream.
    let bomb = zeros(4096 * MIB);
    let swf = [&b"CWS\x06"[..], &u32::MAX.to_le_bytes(), &bomb].concat();
    for data in [cyclic_pdf(&bomb), swf] {
        let cancel = AtomicBool::new(false);
        let (result, late) = std::thread::scope(|scope| {
            let work = scope.spawn(|| {
                let result = read(&data, "", 1 << 40, &cancel);
                (result, std::time::Instant::now())
            });
            std::thread::sleep(std::time::Duration::from_millis(5));
            cancel.store(true, Ordering::Relaxed);
            let stop = std::time::Instant::now();
            let (result, end) = work.join().unwrap();
            (result, end.saturating_duration_since(stop))
        });
        assert_eq!(result.unwrap_err().to_string(), "canceled");
        assert!(late.as_millis() < 500, "{late:?}");
    }
    for name in ["sample.pdb", "sample.pdz", "h264-aac.flv"] {
        let result = read(&fixture(name), "", MIB, &AtomicBool::new(true));
        assert_eq!(result.unwrap_err().to_string(), "canceled");
    }
}
