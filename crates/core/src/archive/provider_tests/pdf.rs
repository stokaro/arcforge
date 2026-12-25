//! The files in a PDF that is opened as `pdf` (#1072).

use sha2::{Digest as _, Sha256};

use super::super::members::test_support as support;
use super::*;

macro_rules! fixture {
    ($name:literal) => {
        include_bytes!(concat!("../../../../../tests/fixtures/pdf/", $name)).as_slice()
    };
}

/// The files of the study, which Python wrote.
macro_rules! study {
    ($name:literal) => {
        include_bytes!(concat!(
            "../../../../../research/documents-debug-media/fixtures/",
            $name
        ))
        .as_slice()
    };
}

const FILES: &[u8] = fixture!("files.pdf");

fn open_with(
    file: &TempArchive,
    limits: &ArchiveLimits,
    password: Option<&str>,
) -> Result<ArchiveSnapshot, ArchiveError> {
    let policy = FilenamePolicy::default();
    let budget = TraversalBudget::new(TraversalLimits::default(), &CancellationToken::new());
    let password = password.map(|text| ArchivePassword::new(text.into()).unwrap());
    let mut request = OpenRequest::new(&policy, limits, &budget);
    request.open_as = Some("pdf");
    request.password = password.as_ref();
    registry::builtin_registry().open_request(&file.path, &request)
}

fn open(bytes: &[u8]) -> (TempArchive, ArchiveSnapshot) {
    let file = TempArchive::new(bytes);
    let doc = open_with(&file, &ArchiveLimits::default(), None).unwrap();
    (file, doc)
}

fn refused(bytes: &[u8], limits: &ArchiveLimits) -> ArchiveError {
    open_with(&TempArchive::new(bytes), limits, None).unwrap_err()
}

fn names(doc: &ArchiveSnapshot) -> Vec<&str> {
    doc.entries
        .iter()
        .map(|entry| &*entry.name.display)
        .collect()
}

fn entry<'a>(doc: &'a ArchiveSnapshot, name: &str) -> &'a ArchiveEntry {
    let found = doc.entries.iter().find(|entry| entry.name.display == name);
    found.unwrap_or_else(|| panic!("{name} is listed: {:?}", names(doc)))
}

fn bytes(doc: &ArchiveSnapshot, name: &str) -> Vec<u8> {
    support::read(doc, entry(doc, name).id).unwrap()
}

fn detail(doc: &ArchiveSnapshot, name: &str, label: &str) -> Option<String> {
    support::detail(doc, Some(entry(doc, name).id), label)
}

fn fact(doc: &ArchiveSnapshot, label: &str) -> Option<String> {
    support::detail(doc, None, label)
}

/// The names of `files.pdf` and the SHA-256 of what they hold.
fn expected() -> Vec<(String, String)> {
    let mut expected: Vec<_> = std::str::from_utf8(fixture!("files.txt"))
        .unwrap()
        .lines()
        .map(|line| {
            let mut parts = line.splitn(3, ' ');
            let hash = parts.next().unwrap();
            (parts.nth(1).unwrap().to_owned(), hash.to_owned())
        })
        .collect();
    expected.sort();
    expected
}

fn found(doc: &ArchiveSnapshot) -> Vec<(String, String)> {
    let mut found: Vec<_> = doc
        .entries
        .iter()
        .map(|entry| {
            let data = support::read(doc, entry.id).unwrap();
            (
                entry.name.display.clone(),
                format!("{:x}", Sha256::digest(data)),
            )
        })
        .collect();
    found.sort();
    found
}

/// A PDF that is built in the test.
struct Pdf {
    out: Vec<u8>,
    rows: Vec<(u32, usize)>,
    last: Option<usize>,
}

impl Pdf {
    fn new() -> Self {
        Self {
            out: b"%PDF-1.7\n".to_vec(),
            rows: Vec::new(),
            last: None,
        }
    }

    fn object(&mut self, number: u32, body: impl AsRef<[u8]>) -> &mut Self {
        self.rows.push((number, self.out.len()));
        self.out.extend(format!("{number} 0 obj\n").bytes());
        self.out.extend(body.as_ref());
        self.out.extend(b"\nendobj\n");
        self
    }

    fn stream(&mut self, number: u32, entries: &str, data: &[u8]) -> &mut Self {
        self.object(number, stream(entries, data))
    }

    /// End the document, or one update of it.
    fn table(&mut self) -> &mut Self {
        let start = self.out.len();
        self.out.extend(b"xref\n");
        if self.last.is_none() {
            self.out.extend(b"0 1\n0000000000 65535 f \n");
        }
        for (number, at) in std::mem::take(&mut self.rows) {
            self.out
                .extend(format!("{number} 1\n{at:010} 00000 n \n").bytes());
        }
        let prev = self
            .last
            .map(|last| format!("/Prev {last}"))
            .unwrap_or_default();
        self.out.extend(
            format!("trailer\n<< /Size 100 /Root 1 0 R {prev} >>\nstartxref\n{start}\n%%EOF\n")
                .bytes(),
        );
        self.last = Some(start);
        self
    }

    fn done(&mut self) -> Vec<u8> {
        if !self.rows.is_empty() {
            self.table();
        }
        std::mem::take(&mut self.out)
    }
}

fn stream(entries: &str, data: &[u8]) -> Vec<u8> {
    let mut out = format!("<< {entries} /Length {} >>\nstream\n", data.len()).into_bytes();
    out.extend(data);
    out.extend(b"\nendstream");
    out
}

fn deflate(data: &[u8]) -> Vec<u8> {
    let mut encoder = flate2::write::ZlibEncoder::new(Vec::new(), flate2::Compression::default());
    encoder.write_all(data).unwrap();
    encoder.finish().unwrap()
}

fn numbers(count: u32) -> Vec<u8> {
    (0..count)
        .flat_map(|value| (value * 7919).to_le_bytes())
        .collect()
}

/// One attachment `a.bin`, whose stream is object 4.
fn one(entries: &str, data: &[u8]) -> Pdf {
    let mut pdf = Pdf::new();
    pdf.object(
        1,
        "<< /Type /Catalog /Pages 2 0 R /Names << /EmbeddedFiles 3 0 R >> >>",
    )
    .object(2, "<< /Type /Pages /Kids [] /Count 0 >>")
    .object(3, "<< /Names [(a) << /F (a.bin) /EF << /F 4 0 R >> >>] >>")
    .stream(4, &format!("/Type /EmbeddedFile {entries}"), data);
    pdf
}

#[test]
fn a_document_opens_by_default_as_no_archive() {
    let file = TempArchive::new(FILES);
    let result = registry::builtin_registry().open(
        &file.path,
        &FilenamePolicy::default(),
        &ArchiveLimits::default(),
        &CancellationToken::new(),
    );
    assert!(result.is_err(), "{result:?}");
}

#[test]
fn every_kind_of_file_is_listed_and_read() {
    let (_file, doc) = open(FILES);
    assert_eq!(doc.capabilities().format.id, "pdf");
    assert_eq!(
        names(&doc),
        [
            "notes.txt",
            "données.csv",
            "escape.txt",
            "pinned.bin",
            "invoice.xml",
            "Scripts/Start.js",
            "Scripts/script.js",
            "Metadata/document.xmp",
            "Images/0001.samples",
            "Images/0002.jpg",
            "Images/0002-mask.samples",
            "Media/sound.samples",
            "Media/model.u3d",
        ]
    );
    assert_eq!(found(&doc), expected());
    assert!(doc.warnings.is_empty(), "{:?}", doc.warnings);
    let read = |label: &str| fact(&doc, label);
    assert_eq!(read("Pages").as_deref(), Some("2"));
    assert_eq!(read("PDF version").as_deref(), Some("1.7"));
    let addresses = read("Addresses, not opened").unwrap();
    assert!(addresses.contains("https://example.com/"), "{addresses}");
    let outside = read("Files outside the document, not opened").unwrap();
    assert!(outside.contains("tools/run.exe"), "{outside}");

    let read = |name: &str, label: &str| detail(&doc, name, label).unwrap_or_default();
    assert_eq!(read("notes.txt", "Object"), "8 0 R");
    assert_eq!(read("notes.txt", "Media type"), "text/plain");
    assert_eq!(read("notes.txt", "Description"), "Two names");
    assert!(read("notes.txt", "Also named").contains("notes copy.txt"));
    assert_eq!(read("escape.txt", "Recorded name"), "../../escape.txt");
    assert_eq!(read("invoice.xml", "Relationship"), "Data");
    assert_ne!(
        read("invoice.xml", "Named by"),
        read("pinned.bin", "Named by")
    );
    assert_eq!(read("Images/0002.jpg", "First page"), "2");
    let notes = entry(&doc, "notes.txt");
    assert_eq!(notes.container.codec.as_deref(), Some("deflate"));
    assert_eq!(notes.container.checksums.len(), 1);
    assert_eq!(notes.size, 320);
    assert!(notes.modified.as_deref().unwrap().starts_with("2026-01-02"));

    let tested = support::test(&doc);
    // Only some of the files have a checksum.
    assert_eq!(tested.outcome, TestOutcome::Unverified, "{tested:?}");
    let folder = support::Folder::new();
    let output = folder.path().join("out");
    let report = extract_archive(
        &doc,
        &ExtractionSelection::All,
        &output,
        &ExtractionLimits::default(),
        &CancellationToken::new(),
        &mut |_| {},
    )
    .unwrap();
    assert!(report.is_whole(), "{report:?}");
    for (name, hash) in expected() {
        let written = fs::read(output.join(&name)).unwrap();
        assert_eq!(format!("{:x}", Sha256::digest(written)), hash, "{name}");
    }
}

#[test]
fn object_streams_hold_the_same_files() {
    let (_file, doc) = open(fixture!("object-streams.pdf"));
    assert_eq!(found(&doc), expected());
    assert!(doc.warnings.is_empty(), "{:?}", doc.warnings);
}

#[test]
fn each_encryption_opens_with_both_passwords() {
    for (name, data) in [
        ("rc4-40", fixture!("rc4-40.pdf")),
        ("rc4-128", fixture!("rc4-128.pdf")),
        ("aes-128", fixture!("aes-128.pdf")),
        (
            "aes-128-open-metadata",
            fixture!("aes-128-open-metadata.pdf"),
        ),
        ("aes-256-r5", fixture!("aes-256-r5.pdf")),
        ("aes-256", fixture!("aes-256.pdf")),
    ] {
        let file = TempArchive::new(data);
        let limits = ArchiveLimits::default();
        let error = open_with(&file, &limits, None).unwrap_err();
        assert!(
            matches!(error, ArchiveError::PasswordRequired { .. }),
            "{name}: {error:?}"
        );
        let error = open_with(&file, &limits, Some("wrong")).unwrap_err();
        assert!(
            matches!(error, ArchiveError::WrongPassword { .. }),
            "{name}: {error:?}"
        );
        for password in ["open-me", "owner-me"] {
            let doc = open_with(&file, &limits, Some(password)).unwrap();
            assert_eq!(found(&doc), expected(), "{name} with {password}");
            assert!(doc.entries.iter().all(|entry| entry.encrypted), "{name}");
            let encryption = fact(&doc, "Encryption").unwrap();
            assert!(!encryption.contains("without a password"), "{encryption}");
        }
    }
}

#[test]
fn a_document_with_only_permissions_needs_no_password() {
    let (_file, doc) = open(fixture!("aes-256-permissions.pdf"));
    assert_eq!(found(&doc), expected());
    assert!(doc.entries.iter().all(|entry| !entry.encrypted));
    let encryption = fact(&doc, "Encryption").unwrap();
    assert!(encryption.contains("without a password"), "{encryption}");
}

#[test]
fn encrypted_attachments_of_an_open_document_ask_when_they_are_read() {
    let (file, doc) = open(study!("attachments-only-encryption.pdf"));
    let locked = entry(&doc, "named.txt");
    assert!(locked.encrypted);
    let error = support::read(&doc, locked.id).unwrap_err();
    assert!(
        matches!(error, ArchiveError::PasswordRequired { .. }),
        "{error:?}"
    );
    let limits = ArchiveLimits::default();
    let doc = open_with(&file, &limits, Some("open-me")).unwrap();
    let hash = format!("{:x}", Sha256::digest(bytes(&doc, "named.txt")));
    assert!(hash.starts_with("3063e057"), "{hash}");
}

#[test]
fn an_update_replaces_and_adds_files() {
    let mut pdf = one("", b"first");
    pdf.table();
    pdf.stream(4, "/Type /EmbeddedFile", b"second")
        .object(
            3,
            "<< /Names [(a) << /F (a.bin) /EF << /F 4 0 R >> >> (b) << /F (b.bin) /EF << /F 5 0 R >> >>] >>",
        )
        .stream(5, "/Type /EmbeddedFile", b"added");
    let (_file, doc) = open(&pdf.done());
    assert_eq!(names(&doc), ["a.bin", "b.bin"]);
    assert_eq!(bytes(&doc, "a.bin"), b"second");
    assert_eq!(bytes(&doc, "b.bin"), b"added");
    assert_eq!(fact(&doc, "Cross-reference tables").as_deref(), Some("2"));
}

#[test]
fn scripts_with_the_same_text_are_one_file() {
    let mut pdf = one("", b"hello");
    pdf.object(5, "<< /S /JavaScript /JS (one\\(\\);) >>")
        .object(6, "<< /S /JavaScript /JS <6F6E6528293B> >>")
        .object(7, "<< /S /JavaScript /JS (two\\(\\);) >>");
    let (_file, doc) = open(&pdf.done());
    assert_eq!(
        names(&doc),
        ["a.bin", "Scripts/script.js", "Scripts/script (1).js"]
    );
    assert_eq!(bytes(&doc, "Scripts/script.js"), b"one();");
    assert_eq!(bytes(&doc, "Scripts/script (1).js"), b"two();");
    let used = detail(&doc, "Scripts/script.js", "Used by");
    assert_eq!(used.as_deref(), Some("2 actions"));
}

#[test]
fn a_repeated_name_and_a_name_with_bad_characters_are_changed() {
    let mut pdf = Pdf::new();
    pdf.object(
        1,
        "<< /Type /Catalog /Names << /EmbeddedFiles << /Names [\
         (a) << /F (a.txt) /EF << /F 2 0 R >> >> (b) << /F (A.txt) /EF << /F 3 0 R >> >> \
         (c) << /F (..) /EF << /F 4 0 R >> >> ] >> >> >>",
    );
    for number in 2..5 {
        pdf.stream(
            number,
            "/Type /EmbeddedFile",
            format!("{number}").as_bytes(),
        );
    }
    let (_file, doc) = open(&pdf.done());
    assert_eq!(names(&doc)[..2], ["a.txt", "A (1).txt"]);
    assert_eq!(doc.entries.len(), 3);
}

#[test]
fn a_damaged_file_is_left_out_and_the_others_come_out() {
    // One changed byte in the middle of the packed notes.
    let mut data = FILES.to_vec();
    let at = data
        .windows(8)
        .position(|bytes| bytes == b"8 0 obj\n")
        .unwrap();
    let start = data[at..]
        .windows(7)
        .position(|bytes| bytes == b"stream\n")
        .unwrap();
    data[at + start + 7 + 12] ^= 0x55;
    let (_file, doc) = open(&data);
    let id = entry(&doc, "notes.txt").id;
    support::leaves_out(&doc, &[id]);

    for (what, entries, data) in [
        // The packed data ends in the middle.
        (
            "cut",
            "/Filter /FlateDecode",
            &deflate(&numbers(4000))[..5000],
        ),
        ("size", "/Params << /Size 4 >>", b"hello".as_slice()),
        (
            "checksum",
            "/Params << /CheckSum <00000000000000000000000000000000> >>",
            b"hello",
        ),
    ] {
        let mut pdf = one(entries, data);
        pdf.object(5, "<< /S /JavaScript /JS (whole) >>");
        let (_file, doc) = open(&pdf.done());
        let id = entry(&doc, "a.bin").id;
        let error = support::read(&doc, id).unwrap_err();
        assert!(
            matches!(error, ArchiveError::InvalidArchive(_)),
            "{what}: {error:?}"
        );
        support::leaves_out(&doc, &[id]);
        assert_eq!(bytes(&doc, "Scripts/script.js"), b"whole", "{what}");
    }
}

#[test]
fn an_unknown_filter_is_named_and_not_read() {
    let mut pdf = one("/Filter /SomethingNew", b"hello");
    pdf.object(5, "<< /S /JavaScript /JS (whole) >>");
    let (_file, doc) = open(&pdf.done());
    let id = entry(&doc, "a.bin").id;
    support::leaves_unread(&doc, id, "SomethingNew");
}

#[test]
fn a_wrong_length_is_corrected_and_reported() {
    let data = one("", b"hello, world").done();
    let at = data
        .windows(10)
        .position(|bytes| bytes == b"/Length 12")
        .unwrap();
    for wrong in [b"/Length 99", b"/Length 03"] {
        let mut data = data.clone();
        data[at..at + 10].copy_from_slice(wrong);
        let (_file, doc) = open(&data);
        assert_eq!(bytes(&doc, "a.bin"), b"hello, world");
        assert!(!entry(&doc, "a.bin").warnings.is_empty());
    }
}

#[test]
fn a_document_without_its_table_is_searched() {
    let find = |needle: &[u8]| {
        let found = FILES
            .windows(needle.len())
            .rposition(|bytes| bytes == needle);
        found.unwrap()
    };
    // The offset of the table is wrong, and then there is no table.
    let mut wrong = FILES.to_vec();
    let at = find(b"startxref\n") + 10;
    wrong[at..at + 4].copy_from_slice(b"0007");
    for (data, is_cut) in [(wrong, false), (FILES[..find(b"xref\n0 ")].to_vec(), true)] {
        let (_file, doc) = open(&data);
        assert_eq!(found(&doc), expected());
        assert!(doc.warnings.iter().any(|text| text.contains("damaged")));
        if is_cut {
            support::misses_the_rest(&doc, entry(&doc, "notes.txt").id);
        }
    }
    // A cut inside the objects keeps the files before it.
    let (_file, doc) = open(&FILES[..find(b"21 0 obj")]);
    assert_eq!(bytes(&doc, "notes.txt").len(), 320);
    assert!(!names(&doc).contains(&"Media/model.u3d"));
}

#[test]
fn mistakes_that_other_readers_accept_are_accepted() {
    // The table numbers the row of object 0 as 1.
    let good = one("/Params << /CheckSum \"5D41\" /Size 5 >>", b"hello").done();
    let text = String::from_utf8(good).unwrap();
    let start = text.rfind("xref\n0 1\n").unwrap();
    let rows: String = text[start..]
        .lines()
        .filter(|line| line.ends_with(" n "))
        .map(|line| format!("{line}\n"))
        .collect();
    let table = format!(
        "xref\n1 5\n0000000000 65535 f \n{rows}trailer\n<< /Root 1 0 R >>\nstartxref\n{start}\n%%EOF\n"
    );
    let (_file, doc) = open(format!("{}{table}", &text[..start]).as_bytes());
    assert_eq!(bytes(&doc, "a.bin"), b"hello");
    assert!(doc.warnings.is_empty(), "{:?}", doc.warnings);
}

#[test]
fn offsets_that_count_from_a_late_header_are_found() {
    let mut data = b"MIME part\r\n\r\n".to_vec();
    data.extend(FILES);
    let (_file, doc) = open(&data);
    assert_eq!(found(&doc), expected());
    assert!(doc.warnings.is_empty(), "{:?}", doc.warnings);
}

#[test]
fn a_single_lost_object_is_found_again() {
    let mut data = FILES.to_vec();
    let row = data
        .windows(6)
        .position(|bytes| bytes == b"xref\n0")
        .unwrap();
    let rows = row + data[row..].iter().position(|&byte| byte == b'0').unwrap();
    let rows = rows + data[rows..].iter().position(|&byte| byte == b'\n').unwrap() + 1;
    // The row of object 8, the notes.
    data[rows + 8 * 20..rows + 8 * 20 + 10].copy_from_slice(b"0000000033");
    let (_file, doc) = open(&data);
    assert_eq!(found(&doc), expected());
    assert!(!doc.warnings.is_empty());
}

#[test]
fn a_stream_in_another_file_is_not_opened() {
    let (_file, doc) = open(&one("/F (/etc/hosts)", b"").done());
    let error = support::read(&doc, entry(&doc, "a.bin").id).unwrap_err();
    assert!(error.to_string().contains("/etc/hosts"), "{error}");
}

#[test]
fn media_of_pages_are_files() {
    let mut pdf = one("", b"hello");
    // A rendition, a rich media annotation, a movie outside the document and
    // a 3D stream with a script.
    pdf.object(
        5,
        "<< /S /Rendition /R << /S /MR /C << /S /MCD /CT (video/mp4) /D << /Type /Filespec /F (clip.mp4) /EF << /F 6 0 R >> >> >> >> >>",
    )
    .stream(6, "/Type /EmbeddedFile", b"clip")
    .object(
        7,
        "<< /Subtype /RichMedia /RichMediaContent << /Assets << /Names [(show.swf) << /Type /Filespec /F (show.swf) /EF << /F 8 0 R >> >>] >> >> >>",
    )
    .stream(8, "/Type /EmbeddedFile", b"FWS")
    .object(9, "<< /Subtype /Movie /Movie << /F (outside.avi) >> >>")
    .stream(10, "/Type /3D /Subtype /PRC /OnInstantiate 11 0 R", b"PRC")
    .stream(11, "", b"spin();");
    let (_file, doc) = open(&pdf.done());
    for (name, data) in [
        ("clip.mp4", b"clip".as_slice()),
        ("show.swf", b"FWS"),
        ("Media/model.prc", b"PRC"),
        ("Scripts/script.js", b"spin();"),
    ] {
        assert_eq!(bytes(&doc, name), data, "{name}");
    }
    assert_eq!(doc.entries.len(), 5, "{:?}", names(&doc));
    let outside = fact(&doc, "Files outside the document, not opened");
    assert!(outside.is_some_and(|names| names.contains("outside.avi")));
}

#[test]
fn circles_and_deep_nesting_end() {
    let circle =
        {
            let mut pdf = Pdf::new();
            pdf.object(
            1,
            "<< /Type /Catalog /Pages 2 0 R /Names << /EmbeddedFiles 3 0 R /JavaScript 3 0 R >> >>",
        )
        .object(2, "<< /Type /Pages /Kids [2 0 R 2 0 R] /Count 2 >>")
        .object(3, "<< /Kids [3 0 R 4 0 R 3 0 R] >>")
        .object(4, "<< /Kids [3 0 R] /Names [(a) 5 0 R (b) 6 0 R] >>")
        .object(5, "5 0 R")
        .object(6, "<< /F (a.bin) /EF << /F 7 0 R >> >>")
        .stream(7, "/Type /EmbeddedFile /Length 7 0 R /Filter 5 0 R", b"hello");
            pdf.done()
        };
    let (_file, doc) = open(&circle);
    assert!(names(&doc).contains(&"a.bin"), "{:?}", names(&doc));

    let mut nested = b"[".repeat(200_000);
    nested.extend(b"]".repeat(200_000));
    let mut pdf = one("", b"hello");
    pdf.object(9, nested);
    let (_file, doc) = open(&pdf.done());
    assert_eq!(bytes(&doc, "a.bin"), b"hello");

    // An update that names itself as the one before.
    let mut data = one("", b"hello").done();
    let text = String::from_utf8_lossy(&data).into_owned();
    let start = text.rfind("startxref\n").unwrap() + 10;
    let offset = text[start..].lines().next().unwrap().to_owned();
    let trailer = text.rfind("/Root 1 0 R ").unwrap();
    data.splice(
        trailer..trailer,
        format!("/Prev {offset} /XRefStm {offset} ").bytes(),
    );
    let (_file, doc) = open(&data);
    assert_eq!(bytes(&doc, "a.bin"), b"hello");
}

#[test]
fn a_document_made_to_use_much_memory_stops() {
    let small = ArchiveLimits {
        decoder_memory: DecoderMemory::Allowed(16 << 20),
        ..ArchiveLimits::default()
    };
    // Object streams that give 64 MiB of zeros each.
    let bomb = deflate(&vec![b' '; 64 << 20]);
    let mut pdf = Pdf::new();
    pdf.object(1, "<< /Type /Catalog >>");
    for number in 2..6 {
        pdf.stream(
            number,
            "/Type /ObjStm /N 1 /First 4 /Filter /FlateDecode",
            &bomb,
        );
    }
    let rows: Vec<u8> = (0..6_u32)
        .flat_map(|number| {
            let at = pdf
                .rows
                .iter()
                .find(|row| row.0 == number)
                .map(|row| row.1 as u32);
            let mut row = vec![u8::from(at.is_some())];
            row.extend(at.unwrap_or_default().to_be_bytes());
            row.push(0);
            row
        })
        // Objects 6 to 9 are in the streams.
        .chain((2..6_u32).flat_map(|stream| {
            let mut row = vec![2];
            row.extend(stream.to_be_bytes());
            row.push(0);
            row
        }))
        .collect();
    let start = pdf.out.len();
    pdf.rows.clear();
    pdf.object(
        10,
        stream("/Type /XRef /W [1 4 1] /Size 10 /Root 1 0 R", &rows),
    );
    pdf.out
        .extend(format!("startxref\n{start}\n%%EOF\n").bytes());
    let data = std::mem::take(&mut pdf.out);
    let error = refused(&data, &small);
    assert!(
        matches!(
            error,
            ArchiveError::LimitExceeded(_) | ArchiveError::MemoryNeeded { .. }
        ),
        "{error:?}"
    );

    // A table that says it has very many rows ends with the file.
    let table = "xref\n0 4000000000\n0000000000 65535 f \ntrailer\n<< /Root 1 0 R >>\n";
    let mut data = b"%PDF-1.4\n1 0 obj\n<< /Type /Catalog >>\nendobj\n".to_vec();
    let start = data.len();
    data.extend(format!("{table}startxref\n{start}\n%%EOF\n").bytes());
    let (_file, doc) = open(&data);
    assert!(doc.entries.is_empty());
}

#[test]
fn a_large_file_streams_and_can_be_canceled() {
    // 256 MiB, four times what the reader once stopped at.
    let zeros = {
        let mut encoder = flate2::write::ZlibEncoder::new(Vec::new(), flate2::Compression::fast());
        let block = vec![0; 1 << 20];
        for _ in 0..256 {
            encoder.write_all(&block).unwrap();
        }
        encoder.finish().unwrap()
    };
    let (_file, doc) = open(&one("/Filter /FlateDecode", &zeros).done());
    let id = entry(&doc, "a.bin").id;
    let mut size = CountingWriter(0);
    support::copy(
        &doc,
        id,
        &StreamLimits::user_started(),
        &CancellationToken::new(),
        &mut size,
    )
    .unwrap();
    assert_eq!(size.0, 256 << 20);
    support::cancel_inside(&doc, id, 1 << 20);
}

struct CountingWriter(u64);

impl Write for CountingWriter {
    fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
        self.0 += bytes.len() as u64;
        Ok(bytes.len())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

#[test]
fn limits_of_a_script_apply_to_the_list() {
    let file = TempArchive::new(study!("stored-files.pdf"));
    let doc = open_with(&file, &ArchiveLimits::default(), None).unwrap();
    assert_eq!(bytes(&doc, "part.bin"), b"\x00\xff\x10\x0a\x01");
    assert_eq!(
        bytes(&doc, "readme.txt"),
        b"Keep\nendstream\nendobj\nthese lines.\n"
    );
    for limits in [
        ArchiveLimits {
            max_entries: 1,
            ..Default::default()
        },
        ArchiveLimits {
            max_metadata_bytes: 64,
            ..Default::default()
        },
        ArchiveLimits {
            max_read_bytes: 24,
            ..Default::default()
        },
    ] {
        let error = open_with(&file, &limits, None).unwrap_err();
        assert!(matches!(error, ArchiveError::LimitExceeded(_)), "{error:?}");
    }
    // The bytes of a file are no metadata.
    let limits = ArchiveLimits {
        max_metadata_bytes: 4096,
        ..Default::default()
    };
    for size in [0_u32, 9_000, 16_300, 16_384, 65_536] {
        let payload = &numbers(size.div_ceil(4))[..size as usize];
        let file = TempArchive::new(&one("", payload).done());
        let doc = open_with(&file, &limits, None).unwrap();
        assert_eq!(bytes(&doc, "a.bin"), payload);
    }
}

#[test]
fn lists_and_names_can_be_separate_objects() {
    let count = 700;
    let list: String = (0..count)
        .map(|i| {
            let (name, data) = (i * 2 + 3, i * 2 + 4);
            format!("(key{i:04}) << /F {name} 0 R /EF << /F {data} 0 R >> >> ")
        })
        .collect();
    let mut pdf = Pdf::new();
    pdf.object(
        1,
        "<< /Type /Catalog /Names << /EmbeddedFiles << /Names 2 0 R >> >> >>",
    )
    .object(2, format!("[{list}]"));
    for i in 0..count {
        pdf.object(i * 2 + 3, format!("(file{i:04}.txt)")).stream(
            i * 2 + 4,
            "/Type /EmbeddedFile",
            format!("attachment {i}").as_bytes(),
        );
    }
    let (_file, doc) = open(&pdf.done());
    assert_eq!(doc.entries.len(), count as usize);
    assert_eq!(bytes(&doc, "file0000.txt"), b"attachment 0");
    assert_eq!(bytes(&doc, "file0699.txt"), b"attachment 699");
}

#[test]
fn a_changed_byte_never_breaks_the_reader() {
    let limits = ArchiveLimits {
        max_preview_bytes: 1 << 20,
        ..ArchiveLimits::default()
    };
    // The key of AES-256 takes long in a build without optimization.
    for (data, password, step) in [
        (FILES, None, 23),
        (fixture!("object-streams.pdf"), None, 23),
        (fixture!("aes-256.pdf"), Some("open-me"), 211),
    ] {
        for at in (0..data.len()).step_by(step) {
            let mut changed = data.to_vec();
            changed[at] ^= 1 << (at % 8);
            let file = TempArchive::new(&changed);
            let Ok(doc) = open_with(&file, &limits, password) else {
                continue;
            };
            let mut stream = doc
                .session
                .begin_stream(
                    &doc.policy,
                    &StreamLimits::user_started(),
                    &CancellationToken::new(),
                )
                .unwrap();
            for entry in &doc.entries {
                let copied = stream.copy_entry(entry.id, &mut std::io::sink(), &mut |_| {});
                assert!(copied.is_ok() || stream.resume_after_entry_error());
            }
        }
    }
}
