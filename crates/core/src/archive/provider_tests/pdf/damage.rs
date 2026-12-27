//! What a PDF gives that is damaged, or that was made to do harm (#1072).

use super::*;

const RC4: &[u8] = fixture!("rc4-128.pdf");
const AES_256: &[u8] = fixture!("aes-256.pdf");

fn position(data: &[u8], text: &str) -> usize {
    let found = data
        .windows(text.len())
        .rposition(|bytes| bytes == text.as_bytes());
    found.unwrap_or_else(|| panic!("the document has {text}"))
}

/// `data` with the last `from` replaced by `to`.
fn replaced(data: &[u8], from: &str, to: &str) -> Vec<u8> {
    let at = position(data, from);
    [&data[..at], to.as_bytes(), &data[at + from.len()..]].concat()
}

fn open_locked(data: &[u8]) -> (TempArchive, ArchiveSnapshot) {
    let file = TempArchive::new(data);
    let doc = open_with(&file, &ArchiveLimits::default(), Some("open-me")).unwrap();
    (file, doc)
}

/// Extracts everything and checks that nothing is missing.
fn extracted(doc: &ArchiveSnapshot) -> ExtractionReport {
    let folder = support::Folder::new();
    let report = extract_archive(
        doc,
        &ExtractionSelection::All,
        &folder.path().join("out"),
        &ExtractionLimits::default(),
        &CancellationToken::new(),
        &mut |_| {},
    )
    .unwrap();
    assert!(report.is_whole(), "{report:?}");
    report
}

/// Add a table whose rows and trailer are given. A row is the number, the
/// offset, the generation and the letter.
fn table(data: &mut Vec<u8>, rows: &[(u32, usize, u16, char)], trailer: &str) -> usize {
    let start = data.len();
    data.extend(b"xref\n");
    for (number, at, generation, letter) in rows {
        data.extend(format!("{number} 1\n{at:010} {generation:05} {letter} \n").bytes());
    }
    let end = format!("trailer\n<< /Size 100 {trailer} >>\nstartxref\n{start}\n%%EOF\n");
    data.extend(end.bytes());
    start
}

/// The rows of the objects that were written.
fn rows(pdf: &Pdf) -> Vec<(u32, usize, u16, char)> {
    let rows = pdf.rows.iter();
    rows.map(|&(number, at)| (number, at, 0, 'n')).collect()
}

fn object_stream(objects: &[(u32, &str)]) -> Vec<u8> {
    let (entries, data) = stored_objects(objects);
    let entries = format!("{entries} /Filter /FlateDecode");
    stream(&entries, &deflate(data.as_bytes()))
}

/// The entries and the data of an object stream.
fn stored_objects(objects: &[(u32, &str)]) -> (String, String) {
    let (mut head, mut body) = (String::new(), String::new());
    for (number, text) in objects {
        head += &format!("{number} {} ", body.len());
        body += &format!("{text} ");
    }
    let entries = format!("/Type /ObjStm /N {} /First {}", objects.len(), head.len());
    (entries, head + &body)
}

/// Add a cross-reference stream. A row is the number, and the kind and the
/// two fields of it.
fn packed_table(pdf: &mut Pdf, number: u32, rows: &[(u32, u8, u32, u16)]) -> usize {
    let index: String = rows.iter().map(|row| format!("{} 1 ", row.0)).collect();
    let data: Vec<u8> = rows
        .iter()
        .flat_map(|(_, kind, second, third)| {
            let mut row = vec![*kind];
            row.extend(second.to_be_bytes());
            row.extend(third.to_be_bytes());
            row
        })
        .collect();
    let entries = format!("/Type /XRef /W [1 4 2] /Size 100 /Index [{index}] /Root 1 0 R");
    let start = pdf.out.len();
    pdf.stream(number, &entries, &data);
    start
}

/// End the document with a cross-reference stream for the objects that were
/// written and for `inside`: objects, their object stream and their index.
fn with_packed_table(pdf: &mut Pdf, inside: &[(u32, u32, u16)]) -> Vec<u8> {
    let rows = pdf.rows.iter();
    let mut rows: Vec<_> = rows
        .map(|&(number, at)| (number, 1, at as u32, 0))
        .collect();
    rows.extend(
        inside
            .iter()
            .map(|&(number, stream, index)| (number, 2, stream, index)),
    );
    let start = packed_table(pdf, 99, &rows);
    pdf.out
        .extend(format!("startxref\n{start}\n%%EOF\n").bytes());
    std::mem::take(&mut pdf.out)
}

/// The document is whole apart from `warning`, which the list, a test and an
/// extraction give.
fn only_warns(doc: &ArchiveSnapshot, warning: &str) {
    let has = |notes: &[String]| notes.iter().filter(|note| note.contains(warning)).count();
    assert_eq!(has(&doc.warnings), 1, "{:?}", doc.warnings);
    let tested = support::test(doc);
    assert_eq!(has(&tested.warnings), 1, "{:?}", tested.warnings);
    assert_eq!(tested.archive_damage, None);
    let report = extracted(doc);
    assert_eq!(has(&report.warnings), 1, "{:?}", report.warnings);
    assert_eq!(report.archive_damage, None);
}

/// Something that no entry stands for cannot be read, at `place`.
fn is_damaged(doc: &ArchiveSnapshot, place: &str) {
    let damage = support::test(doc).archive_damage.unwrap_or_default();
    assert!(damage.contains(place), "{place}: {damage}");
    let warned = doc.warnings.iter().any(|note| note.contains(&damage));
    assert!(warned, "{:?}", doc.warnings);
    support::misses_the_rest(doc, entry(doc, "a.bin").id);
}

#[test]
fn the_pages_are_named_as_not_listed() {
    let (_file, doc) = open(FILES);
    let missing = doc.session.unlisted_part().unwrap();
    assert!(missing.contains("pages"), "{missing}");
    // They are no damage.
    assert_eq!(support::test(&doc).archive_damage, None);
    assert!(doc.warnings.is_empty(), "{:?}", doc.warnings);
}

#[test]
fn an_object_that_cannot_be_read_is_damage() {
    let mut pdf = one("", b"hello");
    pdf.object(7, "<< /Type /Filespec lost.bin (x) >>");
    let place = format!("object 7 at byte {}", pdf.rows[4].1);
    let (_file, doc) = open(&pdf.done());
    is_damaged(&doc, &place);
    assert_eq!(names(&doc), ["a.bin"]);

    // The list of attachments names a record that cannot be read.
    let mut pdf = Pdf::new();
    pdf.object(
        1,
        "<< /Names << /EmbeddedFiles << /Names [(a) 3 0 R (b) 5 0 R] >> >> >>",
    )
    .object(3, "<< /F (a.bin) /EF << /F 4 0 R >> >>")
    .stream(4, "/Type /EmbeddedFile", b"hello")
    .object(5, "<< /F (b.bin) /EF << /F 6 0 R >> 5 >>")
    .stream(6, "/Type /EmbeddedFile", b"other");
    let (_file, doc) = open(&pdf.done());
    let lost = entry(&doc, "b").id;
    let damage = support::test(&doc).archive_damage.unwrap();
    assert!(damage.contains("object 5 at byte"), "{damage}");
    let report = support::leaves_out(&doc, &[lost]);
    assert!(report.archive_damage.is_some());

    // The catalog is not there.
    let mut pdf = Pdf::new();
    pdf.object(1, "null")
        .object(3, "<< /F (a.bin) /EF << /F 4 0 R >> >>")
        .stream(4, "/Type /EmbeddedFile", b"hello");
    let (_file, doc) = open(&pdf.done());
    is_damaged(&doc, "no catalog");

    // Something else follows the value, or stands in its place.
    let mut pdf = one("", b"hello");
    pdf.object(
        7,
        "<< /Type /Metadata /Length 5 >>\nstrfam\nother\nendstream",
    );
    let whole = pdf.done();
    let place = format!("object 7 at byte {}", position(&whole, "7 0 obj"));
    let (_file, doc) = open(&whole);
    is_damaged(&doc, &place);
    for changed in [
        replaced(&whole, "<< /Type /Metadata", "=< /Type /Metadata"),
        replaced(&whole, "/Type /Metadata", "/Typ% /Metadata"),
        replaced(&whole, "/Length 5", "/Length x"),
    ] {
        let (_file, doc) = open(&changed);
        is_damaged(&doc, &place);
    }
    // The same in an object stream.
    for text in ["=< /S /JavaScript /JS (lost) >>", "<< /S /Launch >> /JS"] {
        let mut pdf = one("", b"hello");
        pdf.object(5, object_stream(&[(6, text), (8, "(other)")]));
        let (_file, doc) = open(&with_packed_table(&mut pdf, &[(6, 5, 0), (8, 5, 1)]));
        is_damaged(&doc, "object 6 in object stream 5");
    }

    // The table and an object name an object, and there is none.
    let mut pdf = one("", b"hello");
    pdf.object(8, "<< /Next 9 0 R >>");
    let mut rows = rows(&pdf);
    rows.push((9, 20, 0, 'n'));
    table(&mut pdf.out, &rows, "/Root 1 0 R");
    let (_file, doc) = open(&std::mem::take(&mut pdf.out));
    is_damaged(&doc, "object 9 at byte 20");
}

#[test]
fn an_object_stream_that_cannot_be_read_is_damage() {
    let build = |change: &dyn Fn(&mut Vec<u8>)| {
        let mut pdf = one("", b"hello");
        let mut packed = object_stream(&[
            (6, "<< /F (b.bin) /EF << /F 7 0 R >> >>"),
            (8, "<< /S /JavaScript /JS (hidden) >>"),
        ]);
        change(&mut packed);
        pdf.stream(7, "/Type /EmbeddedFile", b"other")
            .object(5, packed);
        let mut rows: Vec<_> = pdf
            .rows
            .iter()
            .map(|&(number, at)| (number, 1, at as u32, 0))
            .collect();
        rows.extend([(6, 2, 5, 0), (8, 2, 5, 1)]);
        let start = packed_table(&mut pdf, 9, &rows);
        let end = format!("startxref\n{start}\n%%EOF\n");
        pdf.out.extend(end.bytes());
        std::mem::take(&mut pdf.out)
    };
    let (_file, doc) = open(&build(&|_| {}));
    assert_eq!(names(&doc), ["a.bin", "b.bin", "Scripts/script.js"]);
    assert_eq!(support::test(&doc).archive_damage, None);
    // The packed data, the name of its filter, and the checksum at its end.
    for place in [
        ("stream\n", 7 + 12),
        ("/FlateDecode", 3),
        ("\nendstream", usize::MAX),
    ] {
        let (_file, doc) = open(&build(&|packed| {
            let at = position(packed, place.0).wrapping_add(place.1);
            packed[at] ^= 1;
        }));
        is_damaged(&doc, "object stream 5 at byte");
    }
}

#[test]
fn an_object_stream_that_nobody_knows_is_damage() {
    // The table is lost too, so nothing says what was in the stream.
    for changes in [0, 1] {
        let mut pdf = one("", b"hello");
        let mut packed = object_stream(&[(6, "<< /F (b.bin) /EF << /F 7 0 R >> >>")]);
        let at = position(&packed, "stream\n") + 7 + 12;
        packed[at] ^= changes;
        pdf.stream(7, "/Type /EmbeddedFile", b"other")
            .object(5, packed);
        let place = format!("object stream 5 at byte {}", pdf.rows[5].1);
        let (_file, doc) = open(&std::mem::take(&mut pdf.out));
        if changes == 0 {
            assert_eq!(names(&doc), ["a.bin", "b.bin"]);
        } else {
            is_damaged(&doc, &place);
        }
    }
}

#[test]
fn an_object_stream_that_needs_itself_ends() {
    let needs = |packed: Vec<u8>, key: &str, number: u32| {
        let at = position(&packed, &format!("/{key} ")) + key.len() + 2;
        let digits = packed[at..].iter().take_while(|byte| byte.is_ascii_digit());
        let end = at + digits.count();
        let value = format!("{number} 0 R");
        [&packed[..at], value.as_bytes(), &packed[end..]].concat()
    };
    let two = |number| object_stream(&[(number, "1"), (number + 1, "<< /A 1 >>")]);
    let mut cases: Vec<Vec<(u32, Vec<u8>)>> = ["N", "First", "Length"]
        .iter()
        .map(|key| vec![(20, needs(two(7), key, 7))])
        .collect();
    cases.push(vec![
        (20, needs(two(7), "N", 9)),
        (21, needs(two(9), "N", 7)),
    ]);
    // Each stream needs the next one, without a circle.
    let chain = (0..8000).map(|link| {
        (
            30_000 + link,
            needs(two(100 + 2 * link), "N", 102 + 2 * link),
        )
    });
    cases.push(chain.collect());
    let check = move || {
        for streams in cases {
            let mut pdf = one("", b"hello");
            let mut inside = Vec::new();
            for (number, packed) in streams {
                pdf.object(number, packed);
                let first = match number {
                    20 => 7,
                    21 => 9,
                    number => 100 + 2 * (number - 30_000),
                };
                inside.extend([(first, number, 0), (first + 1, number, 1)]);
            }
            let whole = with_packed_table(&mut pdf, &inside);
            let end = position(&whole, "99 0 obj");
            for data in [&whole, &whole[..end]] {
                let (_file, doc) = open(data);
                assert_eq!(bytes(&doc, "a.bin"), b"hello");
            }
        }
    };
    with_small_stack(check);
}

#[test]
fn names_that_are_damaged_are_told() {
    let script = "<< /S /JavaScript /JS (app.alert\\(1\\)) >>";
    let mut pdf = one("/Filter /FlateDecode", &deflate(b"hello"));
    pdf.object(7, script).stream(8, "/Type /Metadata", b"<x/>");
    let whole = pdf.done();
    let (_file, doc) = open(&whole);
    assert!(doc.warnings.is_empty(), "{:?}", doc.warnings);
    for (name, change) in [
        ("/Filter ", "/Filtfr "),
        ("/Filter ", "/Filter\""),
        ("/Names ", "/Namds "),
        ("/Names ", "/Names0"),
        ("/EmbeddedFiles ", "/EmbeddedFilds "),
        ("/Metadata", "/Metadatb"),
        ("/Root 1", "/Root 4"),
    ] {
        let data = replaced(&whole, name, change);
        let (_file, doc) = open(&data);
        assert!(!doc.warnings.is_empty(), "{change}");
        let tested = support::test(&doc);
        let is_told = tested.archive_damage.is_some() || !tested.warnings.is_empty();
        assert!(is_told, "{change}");
    }
    // A name that only starts like a known one is another one.
    let other = "<< /Widths [1] /TypeOf /Font /Filters (a) >>";
    let (_file, doc) = open(&one("", b"hello").object(7, other).done());
    assert!(doc.warnings.is_empty(), "{:?}", doc.warnings);

    let (_file, doc) = open(&replaced(&whole, "/Root 1", "/Root 7"));
    only_warns(&doc, "names object 7 as the catalog, which it is not");
    assert_eq!(bytes(&doc, "a.bin"), b"hello");

    let without = |from: &str, to: &str, text: &str| {
        let (_file, doc) = open(&replaced(&whole, from, to));
        let found = doc.warnings.iter().any(|note| note.contains(text));
        assert!(found, "{to}: {:?}", doc.warnings);
    };
    without("/EF ", "/EG ", "the data of 1 file that nothing names");
    without(
        "/JS ",
        "/JT ",
        "1 object of the PDF names a script that is not there",
    );
    without("\n%%EOF\n", "", "The mark at the end of the PDF is missing");
}

#[test]
fn a_length_that_leaves_spaces_out_is_told() {
    let whole = one("", b"hello\n").done();
    let (_file, doc) = open(&replaced(&whole, "/Length 6", "/Length 5"));
    assert_eq!(bytes(&doc, "a.bin"), b"hello");
    let warnings = &entry(&doc, "a.bin").warnings;
    assert!(
        warnings[0].contains("can state a wrong length"),
        "{warnings:?}"
    );
}

#[test]
fn objects_that_the_table_has_no_place_for() {
    // The writer of macOS does this in each document with a structure.
    let mut pdf = one("", b"hello");
    pdf.object(7, "<< /Type /StructTreeRoot /ParentTree 8 0 R >>");
    pdf.rows.push((8, 0));
    pdf.rows.push((9, 0));
    let (_file, doc) = open(&pdf.done());
    assert!(doc.warnings.is_empty(), "{:?}", doc.warnings);

    let mut pdf = one("", b"hello");
    pdf.object(7, "<< /Type /Annot /FS 8 0 R >>");
    pdf.rows.push((8, 0));
    let (_file, doc) = open(&pdf.done());
    only_warns(&doc, "has no place for 1 object that the document uses");
}

#[test]
fn the_parts_of_a_form_are_no_lost_files() {
    let mut pdf = one("", b"hello");
    pdf.object(7, "<< /XFA [(template) 8 0 R (datasets) 9 0 R] >>")
        .stream(8, "/Type /EmbeddedFile", b"<a/>")
        .stream(9, "/Type /EmbeddedFile", b"<b/>");
    let (_file, doc) = open(&pdf.done());
    assert!(doc.warnings.is_empty(), "{:?}", doc.warnings);
}

/// A reader that takes them one after the other would read the file many
/// times, and pass the limit of what it reads.
#[test]
fn trailers_without_an_end_are_read_once() {
    let objects = one("", b"hello").out;
    for trailer in ["trailer(", "trailer<<(", "trailer<</A("] {
        let data = [&objects[..], trailer.repeat(10_000).as_bytes()].concat();
        let (_file, doc) = open(&data);
        assert_eq!(bytes(&doc, "a.bin"), b"hello");
        is_damaged(&doc, "the end of the document is missing");
    }
}

/// Three object streams of 17 MiB, whose objects are needed in turn. They
/// are not read again for each of them.
#[test]
fn large_object_streams_stay_in_memory() {
    const SIZE: usize = 17 * 1024 * 1024;
    let count = 24;
    for is_one_list in [true, false] {
        let mut pdf = Pdf::new();
        let pair = |i: u32| format!("(k{i:02}) {} 0 R", 100 + i);
        if is_one_list {
            let list: String = (0..count).map(pair).collect();
            pdf.object(3, format!("<< /Names [{list}] >>"));
        } else {
            let kids: String = (0..count).map(|i| format!("{} 0 R ", 200 + i)).collect();
            pdf.object(3, format!("<< /Kids [{kids}] >>"));
            for i in 0..count {
                pdf.object(200 + i, format!("<< /Names [{}] >>", pair(i)));
            }
        }
        pdf.object(1, "<< /Type /Catalog /Names << /EmbeddedFiles 3 0 R >> >>")
            .stream(4, "/Type /EmbeddedFile", b"hello");
        let mut inside = Vec::new();
        for container in 0..3 {
            let numbers: Vec<u32> = (0..count).filter(|i| i % 3 == container).collect();
            let texts: Vec<String> = numbers
                .iter()
                .map(|i| format!("<< /F (f{i}) /EF << /F 4 0 R >> >>"))
                .collect();
            let objects: Vec<(u32, &str)> = numbers
                .iter()
                .zip(&texts)
                .map(|(i, text)| (100 + i, text.as_str()))
                .collect();
            let (entries, mut data) = stored_objects(&objects);
            data.extend(std::iter::repeat_n(' ', SIZE - data.len()));
            pdf.stream(50 + container, &entries, data.as_bytes());
            let at = (0_u16..).zip(&numbers);
            inside.extend(at.map(|(index, i)| (100 + i, 50 + container, index)));
        }
        let file = TempArchive::new(&with_packed_table(&mut pdf, &inside));
        let limits = ArchiveLimits {
            max_metadata_bytes: 128 * 1024 * 1024,
            ..Default::default()
        };
        let doc = open_with(&file, &limits, None).unwrap();
        assert!(doc.warnings.is_empty(), "{:?}", doc.warnings);
        assert_eq!(names(&doc), ["f0"]);
    }
}

/// The reader comes back to itself for the values in a value, and for the
/// object that says how to read an object stream. Both have a limit, so a
/// small stack is enough for every document.
fn with_small_stack(check: impl FnOnce() + Send + 'static) {
    std::thread::Builder::new()
        .stack_size(1024 * 1024)
        .spawn(check)
        .unwrap()
        .join()
        .unwrap();
}

#[test]
fn an_update_that_is_cut_is_damage() {
    let whole = one("", b"hello").done();
    // One update adds a file, and one replaces the present one.
    let adds = "5 0 obj\n<< /F (b.bin) /EF << /F 6 0 R >> >>\nendobj\n6 0 obj\n<< /Length 5 >>\nstream\nother\nendstream\nendobj\n";
    let replaces =
        "4 0 obj\n<< /Type /EmbeddedFile /Length 5 >>\nstream\nnewer\nendstream\nendobj\n";
    for (update, data) in [(adds, b"hello"), (replaces, b"newer")] {
        for rest in ["", "xref\n0 1\n00000000", "7 0", "7 0 obj\n<< /A"] {
            let (_file, doc) = open(&[&whole, update.as_bytes(), rest.as_bytes()].concat());
            is_damaged(&doc, "the last change of the document");
            assert_eq!(bytes(&doc, "a.bin"), data, "{rest}");
        }
        // The file ends in the data of the update. The older file is there,
        // and the damage says that it is not the last one.
        let end = position(update.as_bytes(), "\nendstream") - 2;
        let (_file, doc) = open(&[&whole, &update.as_bytes()[..end]].concat());
        assert!(support::test(&doc).archive_damage.is_some());
    }
}

#[test]
fn a_document_shorter_than_it_says_is_damage() {
    // The first object of a document made for the web says how long it is.
    let mut pdf = Pdf::new();
    pdf.object(9, "<< /Linearized 1 /L 100000 /N 1 >>");
    pdf.out.extend(&one("", b"hello").done()[9..]);
    let (_file, doc) = open(&std::mem::take(&mut pdf.out));
    is_damaged(&doc, "should have 100000 bytes");

    // Only the offset of the table is missing. All objects are there.
    let whole = one("", b"hello").done();
    let end = position(&whole, "startxref\n") + 10;
    let (_file, doc) = open(&whole[..end]);
    only_warns(&doc, "The table of the PDF is damaged");
}

#[test]
fn a_wrong_table_is_no_damage_when_all_objects_are_found() {
    let data = one("", b"hello").done();
    let row = position(&data, "\n4 1\n") + 5;
    let mut one_row = data.clone();
    one_row[row..row + 10].copy_from_slice(b"0000000033");
    let (_file, doc) = open(&one_row);
    only_warns(&doc, "wrong for 1 object");
    let (_file, doc) = open(&replaced(&data, "xref\n0 1", "xref\nx 1"));
    only_warns(&doc, "The table of the PDF is damaged");
    // The table lacks an object that the document names, or it says that the
    // catalog is free.
    for number in [1, 3, 4] {
        let mut pdf = Pdf::new();
        pdf.object(
            1,
            "<< /Names << /EmbeddedFiles << /Names [(a) 3 0 R] >> >> >>",
        )
        .object(3, "<< /F (a.bin) /EF << /F 4 0 R >> >>")
        .stream(4, "/Type /EmbeddedFile", b"hello");
        let mut rows = rows(&pdf);
        rows.retain(|row| row.0 != number);
        if number == 1 {
            rows.push((1, 0, 0, 'f'));
        }
        table(&mut pdf.out, &rows, "/Root 1 0 R");
        let (_file, doc) = open(&std::mem::take(&mut pdf.out));
        assert_eq!(names(&doc), ["a.bin"], "{number}");
        assert_eq!(bytes(&doc, "a.bin"), b"hello", "{number}");
        only_warns(&doc, "wrong for 1 object");
    }
    // A wrong length that leads out of the file does not mean a cut one.
    let mut pdf = one("/Params << /Size 5 >>", b"hello");
    pdf.object(5, "<< >>");
    let long = replaced(&pdf.done(), "/Length 5", "/Length 99999");
    let (_file, doc) = open(&replaced(&long, "xref\n0 1", "xref\nx 1"));
    only_warns(&doc, "The table of the PDF is damaged");
}

#[test]
fn a_row_for_nothing_is_only_a_warning() {
    // The place is outside of all objects, in an object, or in the data of a
    // stream. It ends nothing.
    let whole = one("", b"some 9 0 obj text");
    let data = &whole.out;
    for at in [
        5,
        position(data, "/Kids"),
        position(data, "/Type /EmbeddedFile"),
        position(data, "endobj\n4 0"),
        position(data, "stream\nsome") + 3,
        position(data, "9 0 obj"),
        9_999_999,
    ] {
        let mut pdf = one("", b"some 9 0 obj text");
        let mut rows = rows(&pdf);
        rows.push((8, at, 0, 'n'));
        table(&mut pdf.out, &rows, "/Root 1 0 R");
        let (_file, doc) = open(&std::mem::take(&mut pdf.out));
        assert_eq!(bytes(&doc, "a.bin"), b"some 9 0 obj text", "{at}");
        only_warns(&doc, "has 1 object that is not there");
    }
}

#[test]
fn a_reference_to_nothing_is_no_damage() {
    let build = |is_freed: bool| {
        let mut pdf = Pdf::new();
        pdf.object(
            1,
            "<< /Names << /EmbeddedFiles << /Names [(a) 3 0 R] >> /JavaScript 9 0 R >> >>",
        )
        .object(3, "<< /F (a.bin) /EF << /F 4 0 R >> >>")
        .stream(4, "/Type /EmbeddedFile", b"hello");
        if is_freed {
            pdf.object(9, "<< /Names [(run) << /S /JavaScript /JS (old) >>] >>");
        }
        pdf.table();
        let before = pdf.last.unwrap();
        if is_freed {
            let rows = [(9, 0, 1, 'f')];
            table(&mut pdf.out, &rows, &format!("/Root 1 0 R /Prev {before}"));
        }
        std::mem::take(&mut pdf.out)
    };
    for is_freed in [false, true] {
        let (_file, doc) = open(&build(is_freed));
        assert_eq!(names(&doc), ["a.bin"]);
        assert!(doc.warnings.is_empty(), "{:?}", doc.warnings);
        extracted(&doc);
    }
}

#[test]
fn a_table_that_is_lost_does_not_hide_its_objects() {
    // An update that has nothing to do with the files.
    let mut pdf = one("", b"hello");
    pdf.table().object(9, "<< /Producer (an update) >>");
    let whole = pdf.done();
    let (_file, doc) = open(&whole);
    assert!(doc.warnings.is_empty(), "{:?}", doc.warnings);
    let prev = position(&whole, "/Prev ");
    for (name, warning) in [
        ("/Prew ", "under the unknown key “Prew”"),
        ("/Prev/", "no place for the table under Prev"),
        // Without the place too.
        ("/Prew/", "wrong for"),
        ("/Prev-", "nothing under the unknown key"),
    ] {
        let mut data = whole.clone();
        data[prev..prev + 6].copy_from_slice(name.as_bytes());
        let (_file, doc) = open(&data);
        assert_eq!(bytes(&doc, "a.bin"), b"hello", "{name}");
        only_warns(&doc, warning);
    }
    // A row says that an object is free, and its place is the one of the
    // object.
    let data = one("", b"hello").done();
    let mut freed = data.clone();
    freed[position(&data, "\n4 1\n") + 5 + 17] = b'f';
    let (_file, doc) = open(&freed);
    assert_eq!(bytes(&doc, "a.bin"), b"hello");
    only_warns(&doc, "wrong for 1 object");
}

#[test]
fn slips_that_lose_nothing_are_no_damage() {
    for slip in [
        "<< /BaseFont /Arial,Unicode MS /Type /Font >>",
        "<< /Type / Font >>",
        "<< /Contents 8 0 R ) >>",
        // Without the mark at the end of the object, or with a comment.
        "<< /Type /Font >>\n8 0 obj\nnull",
        "[1 2] % a comment",
        "<< /Type /Font >> >>",
        "59endobj",
    ] {
        let mut pdf = one("", b"hello");
        pdf.object(7, slip);
        let (_file, doc) = open(&pdf.done());
        assert!(doc.warnings.is_empty(), "{slip}: {:?}", doc.warnings);
        assert_eq!(support::test(&doc).archive_damage, None, "{slip}");
    }
    // The same damage in the name of a value loses the value.
    for lost in [
        "<< /Type /Action xS /JavaScript /JS (lost) >>",
        "<< /S /JavaScript xJS (lost) >>",
        "<< /Type /Filespec xF (b.bin) >>",
    ] {
        let mut pdf = one("", b"hello");
        pdf.object(7, lost);
        let (_file, doc) = open(&pdf.done());
        is_damaged(&doc, "object 7 at byte");
    }
    // The rights of a form have a list under the name that a file has.
    let mut pdf = one("", b"hello");
    pdf.object(7, "<< /Type /TransformParams /EF [/Create /Delete] >>");
    let (_file, doc) = open(&pdf.done());
    assert_eq!(support::test(&doc).archive_damage, None);
}

#[test]
fn values_that_are_named_many_times_are_not_copied_without_a_limit() {
    // Each list has a thousand times the next one: 10^12 strings.
    let list = |next: u32| format!("[{}]", format!("{next} 0 R ").repeat(1000));
    let lists = |pdf: &mut Pdf| {
        for number in 20..24 {
            pdf.object(number, list(number + 1));
        }
        pdf.object(24, format!("({})", "x".repeat(1000)));
    };
    for encryption in [
        "/V 1 /R 2 /X 20 0 R",
        "/V 4 /R 4 /O 20 0 R /U 20 0 R /CF << /StdCF 20 0 R >>",
    ] {
        let mut pdf = one("", b"hello");
        pdf.object(6, format!("<< /Filter /Standard {encryption} >>"));
        lists(&mut pdf);
        let rows = rows(&pdf);
        table(&mut pdf.out, &rows, "/Root 1 0 R /Encrypt 6 0 R");
        let error = refused(&std::mem::take(&mut pdf.out), &ArchiveLimits::default());
        let is_expected = matches!(
            error,
            ArchiveError::InvalidArchive(_) | ArchiveError::LimitExceeded(_)
        );
        assert!(is_expected, "{encryption}: {error:?}");
    }
    let many_keys: String = (0..1000).map(|key| format!("/K{key} 20 0 R ")).collect();
    for (entries, is_read) in [
        ("/Filter 20 0 R", false),
        ("/Filter [/FlateDecode 20 0 R]", false),
        ("/Filter /FlateDecode /DecodeParms 20 0 R", true),
        (
            "/Filter /FlateDecode /DecodeParms << /Predictor 20 0 R >>",
            true,
        ),
        (
            &format!("/Filter /FlateDecode /DecodeParms << {many_keys} >>"),
            true,
        ),
        (
            "/Filter /FlateDecode /Params << /Size 20 0 R /CheckSum 20 0 R >>",
            true,
        ),
    ] {
        let mut pdf = one(entries, &deflate(b"hello"));
        lists(&mut pdf);
        let (_file, doc) = open(&pdf.done());
        let data = support::read(&doc, entry(&doc, "a.bin").id);
        assert_eq!(data.is_ok(), is_read, "{entries}: {data:?}");
    }
}

#[test]
fn circles_through_values_that_are_no_objects_end() {
    let image = "/Type /XObject /Subtype /Image /Width 1 /Height 1 /BitsPerComponent 8 /ColorSpace /DeviceGray";
    let page = "<< /Type /Page /Resources << /XObject << /I 8 0 R >> >> >>";
    let mut pdf = Pdf::new();
    pdf.object(
        1,
        "<< /Pages << /Kids 7 0 R >> /Names << /EmbeddedFiles << /Kids 6 0 R >> /JavaScript << /Kids 6 0 R >> >> >>",
    )
    .object(3, "<< /F (a.bin) /EF << /F 4 0 R >> >>")
    .stream(4, "/Type /EmbeddedFile", b"hello")
    .object(6, "[<< /Kids 6 0 R /Names 9 0 R >> << /Kids [6 0 R] /Names [(a) 3 0 R] >>]")
    .object(7, format!("[<< /Kids 7 0 R >> {page} << /Kids [7 0 R] >>]"))
    .stream(8, image, b"x")
    .object(9, "[(a) 3 0 R]");
    let (_file, doc) = open(&pdf.done());
    assert_eq!(names(&doc), ["a.bin", "Images/0001.samples"]);
    let page = detail(&doc, "Images/0001.samples", "First page");
    assert_eq!(page.as_deref(), Some("1"));
}

#[test]
fn only_the_metadata_of_the_document_is_open() {
    for data in [
        fixture!("page-metadata-aes-128.pdf"),
        fixture!("page-metadata-aes-256.pdf"),
    ] {
        let (_file, doc) = open_locked(data);
        for (name, start) in [
            ("Metadata/document.xmp", "<?xpacket document"),
            ("Metadata/object 5.xmp", "<?xpacket page"),
        ] {
            let data = bytes(&doc, name);
            assert!(data.starts_with(start.as_bytes()), "{name}: {data:?}");
        }
    }
}

#[test]
fn encrypted_data_is_never_given_as_a_file() {
    // One changed byte in the word before the trailer, or in the name of the
    // encryption. The key can be made.
    for data in [
        replaced(RC4, "trailer", "tra1ler"),
        replaced(RC4, "/Encrypt ", "/Encrqpt "),
        replaced(AES_256, "/Encrypt ", "/Encrqpt "),
    ] {
        let (_file, doc) = open_locked(&data);
        assert_eq!(found(&doc), expected());
        let error = open_with(&TempArchive::new(&data), &ArchiveLimits::default(), None);
        let error = error.unwrap_err();
        assert!(
            matches!(error, ArchiveError::PasswordRequired { .. }),
            "{error:?}"
        );
    }
    // The end is missing with the identifier that the key needs.
    let cut = &RC4[..position(RC4, "xref\n0 ")];
    for password in [None, Some("open-me")] {
        let file = TempArchive::new(cut);
        let error = open_with(&file, &ArchiveLimits::default(), password).unwrap_err();
        let ArchiveError::InvalidArchive(reason) = error else {
            panic!("{error:?}");
        };
        assert!(reason.contains("encrypted"), "{reason}");
    }
    // The key of AES-256 needs none.
    let cut = &AES_256[..position(AES_256, "startxref")];
    let start = position(cut, " obj\n") - 6;
    let (_file, doc) = open_locked(&cut[..start]);
    assert!(support::test(&doc).archive_damage.is_some());
    let notes = bytes(&doc, "Metadata/document.xmp");
    assert!(notes.starts_with(b"<?xpacket"), "{notes:?}");
}

#[test]
fn a_number_that_is_used_again_is_another_object() {
    let list = "<< /Names << /EmbeddedFiles << /Names [(a) 3 0 R] >> >> >>";
    let first = |root: &str| {
        let mut pdf = Pdf::new();
        pdf.object(1, root)
            .object(3, "<< /F (a.bin) /EF << /F 4 0 R >> >>")
            .stream(4, "/Type /EmbeddedFile", b"hello")
            .table();
        pdf
    };
    // An update frees object 4, and uses its number for the text of a page.
    // The record of the file is still there.
    let update = |pdf: &mut Pdf, root: &str| {
        let root_at = pdf.out.len();
        pdf.out.extend(format!("1 0 obj\n{root}\nendobj\n").bytes());
        let page_at = pdf.out.len();
        pdf.out
            .extend(b"4 1 obj\n<< /Length 4 >>\nstream\nBT q\nendstream\nendobj\n");
        let before = pdf.last.unwrap();
        table(
            &mut pdf.out,
            &[(1, root_at, 0, 'n'), (4, page_at, 1, 'n')],
            &format!("/Root 1 0 R /Prev {before}"),
        );
        std::mem::take(&mut pdf.out)
    };
    // The list does not have the file any longer: it was removed.
    let (_file, doc) = open(&update(&mut first(list), "<< /Type /Catalog >>"));
    assert!(names(&doc).is_empty(), "{:?}", names(&doc));
    assert!(doc.warnings.is_empty(), "{:?}", doc.warnings);
    // The list has it, and its data is not there.
    let (_file, doc) = open(&update(&mut first(list), list));
    assert_eq!(names(&doc), ["a.bin"]);
    let id = entry(&doc, "a.bin").id;
    assert!(support::read(&doc, id).is_err());
    let tested = support::test(&doc);
    assert_eq!(tested.outcome, TestOutcome::Damaged);
}

#[test]
fn what_is_after_the_end_is_no_part_of_the_document() {
    let whole = one("", b"hello").done();
    for padding in [&[0; 5000][..], b"\r\n\x1a", b" \n\0\0\n", b""] {
        let (_file, doc) = open(&[&whole, padding].concat());
        assert!(doc.warnings.is_empty(), "{:?}", doc.warnings);
        assert_eq!(support::test(&doc).archive_damage, None);
        assert_eq!(bytes(&doc, "a.bin"), b"hello");
    }
    // What is left of a transfer in parts, or a number.
    for rest in ["0\r\n\r\n", "20261225\n"] {
        let (_file, doc) = open(&[&whole, rest.as_bytes()].concat());
        only_warns(&doc, "bytes after the document ends");
    }
    let page = "<html>an error page</html>".repeat(200);
    let (_file, doc) = open(&[&whole, &b"\n\0"[..], page.as_bytes()].concat());
    let at = whole.len() + 2;
    only_warns(
        &doc,
        &format!("{} bytes after the document ends at {at}", page.len()),
    );
}

#[test]
fn a_length_that_is_too_large_gives_no_other_bytes() {
    // The length ends after the mark of the end, or before `endobj`.
    let data = one("", b"hello, world").done();
    for (length, is_whole) in [("22", false), ("99", false), ("03", true), ("13", true)] {
        let changed = replaced(&data, "/Length 12", &format!("/Length {length}"));
        let (_file, doc) = open(&changed);
        let id = entry(&doc, "a.bin").id;
        let warnings = &entry(&doc, "a.bin").warnings;
        assert!(!warnings.is_empty() || length == "13", "{length}");
        if is_whole {
            assert_eq!(bytes(&doc, "a.bin").trim_ascii_end(), b"hello, world");
        } else {
            // Some of the file can be missing, and nothing checks it.
            let error = support::read(&doc, id).unwrap_err().to_string();
            assert!(error.contains("only 12 are there"), "{length}: {error}");
            support::leaves_out(&doc, &[id]);
        }
    }
    // Here the document has the size of the file.
    let data = one("/Params << /Size 12 >>", b"hello, world").done();
    let (_file, doc) = open(&replaced(&data, "/Length 12", "/Length 99"));
    assert_eq!(bytes(&doc, "a.bin"), b"hello, world");
    extracted(&doc);
}

/// A document that stores another one, with the file `in.txt`, as its first
/// or its last object.
fn with_inner(entries: &str, is_first: bool) -> (Vec<u8>, Vec<u8>) {
    let mut inner = Pdf::new();
    inner
        .object(
            1,
            "<< /Names << /EmbeddedFiles << /Names [(in.txt) 2 0 R] >> >> >>",
        )
        .object(2, "<< /F (in.txt) /EF << /F 3 0 R >> >>")
        .stream(3, "/Type /EmbeddedFile", b"text of the inner file");
    let inner = inner.done();
    let mut pdf = Pdf::new();
    if is_first {
        pdf.stream(5, &format!("/Type /EmbeddedFile {entries}"), &inner);
    }
    pdf.object(
        1,
        "<< /Names << /EmbeddedFiles << /Names [(a) 4 0 R (b) 6 0 R] >> >> >>",
    )
    .object(4, "<< /F (a.pdf) /EF << /F 5 0 R >> >>")
    .object(6, "<< /F (b.bin) /EF << /F 7 0 R >> >>")
    .stream(7, "/Type /EmbeddedFile", b"other");
    if !is_first {
        pdf.stream(5, &format!("/Type /EmbeddedFile {entries}"), &inner);
    }
    (pdf.done(), inner)
}

#[test]
fn a_cut_after_a_stored_pdf_is_damage() {
    for is_first in [true, false] {
        let (whole, inner) = with_inner("", is_first);
        let (_file, doc) = open(&whole);
        assert_eq!(bytes(&doc, "a.pdf"), inner);
        let start = position(&whole, "%PDF-");
        let end = start + inner.len();
        // In the last mark of the inner document, after it, and in the end
        // mark of the stream.
        for length in [end - 9, end - 1, end, end + 1, end + 6] {
            let file = TempArchive::new(&whole[..length]);
            let doc = match open_with(&file, &ArchiveLimits::default(), None) {
                Ok(doc) => doc,
                Err(error) => {
                    assert!(is_first, "{length}: {error}");
                    continue;
                }
            };
            assert!(
                !names(&doc).contains(&"in.txt"),
                "{length}: {:?}",
                names(&doc)
            );
            let damage = support::test(&doc).archive_damage.unwrap_or_default();
            assert!(
                damage.contains("the data of object 5"),
                "{length}: {damage}"
            );
        }
    }
}

#[test]
fn data_without_a_length_ends_where_that_is_certain() {
    // The only end mark is the right one.
    let data = one("", b"hello, world").done();
    for key in ["/Lengti", "/Xength"] {
        let (_file, doc) = open(&replaced(&data, "/Length", key));
        assert_eq!(bytes(&doc, "a.bin"), b"hello, world");
        let warnings = &entry(&doc, "a.bin").warnings;
        assert!(warnings[0].contains("states no length"), "{warnings:?}");
        extracted(&doc);
    }
    // A stored document has end marks too, and a text can have the word.
    let (whole, inner) = with_inner("", true);
    let length = format!("/Length {}", inner.len());
    let mut wrong = length.clone();
    wrong.replace_range(
        8..9,
        if wrong[8..].starts_with('2') {
            "1"
        } else {
            "2"
        },
    );
    for change in [length.replace("Length", "Lengti"), wrong] {
        let (_file, doc) = open(&replaced(&whole, &length, &change));
        assert_eq!(names(&doc), ["a.pdf", "b.bin"], "{change}");
        support::leaves_out(&doc, &[entry(&doc, "a.pdf").id]);
    }
    let text = b"the word endstream in a text";
    let data = one("", text).done();
    let (_file, doc) = open(&replaced(&data, "/Length", "/Lengti"));
    let error = support::read(&doc, entry(&doc, "a.bin").id).unwrap_err();
    assert!(error.to_string().contains("where its data ends"), "{error}");
}

/// Some programs write the changed document after the old one, with places that
/// count from its own start.
#[test]
fn a_document_after_another_one_is_not_a_part_of_its_last_file() {
    let first = one("", b"hello").done();
    let first = replaced(&first, "/Length 5", "/Length 9");
    let second = one("", b"other!").done();
    let (_file, doc) = open(&[first, second].concat());
    only_warns(&doc, "ArcForge looked for the objects");
    assert_eq!(bytes(&doc, "a.bin"), b"other!");
}

#[test]
fn a_record_without_data_is_one_entry() {
    for record in [
        "<< /F (lost.txt) /EF << /F 9 0 R >> >>",
        "<< /F (lost.txt) /EF << >> >>",
    ] {
        let mut pdf = Pdf::new();
        let list = format!("<< /EmbeddedFiles << /Names [(a) {record}] >> >>");
        pdf.object(1, format!("<< /Names {list} >>"));
        let (_file, doc) = open(&pdf.done());
        assert_eq!(names(&doc), ["lost.txt"], "{record}");
    }
}

#[test]
fn a_hybrid_table_shows_the_objects_that_it_hides() {
    let mut pdf = Pdf::new();
    pdf.object(
        1,
        "<< /Names << /EmbeddedFiles << /Names [(a) 3 0 R (b) 6 0 R] >> >> >>",
    )
    .object(3, "<< /F (a.bin) /EF << /F 4 0 R >> >>")
    .stream(4, "/Type /EmbeddedFile", b"hello");
    let mut plain = rows(&pdf);
    pdf.stream(7, "/Type /EmbeddedFile", b"other").object(
        8,
        object_stream(&[(6, "<< /F (b.bin) /EF << /F 7 0 R >> >>")]),
    );
    let at = |pdf: &Pdf, number| pdf.rows.iter().find(|row| row.0 == number).unwrap().1 as u32;
    let packed = [(6, 2, 8, 0), (7, 1, at(&pdf, 7), 0), (8, 1, at(&pdf, 8), 0)];
    let hybrid = packed_table(&mut pdf, 9, &packed);
    plain.extend([(6, 0, 0, 'f'), (7, 0, 0, 'f'), (8, 0, 0, 'f')]);
    let trailer = format!("/Root 1 0 R /XRefStm {hybrid}");
    let start = table(&mut pdf.out, &plain, &trailer);
    let mut data = std::mem::take(&mut pdf.out);
    let (_file, doc) = open(&data);
    assert_eq!(bytes(&doc, "a.bin"), b"hello");
    assert_eq!(bytes(&doc, "b.bin"), b"other");
    assert!(doc.warnings.is_empty(), "{:?}", doc.warnings);

    // An update takes the file out.
    let root = data.len();
    data.extend(b"1 0 obj\n<< /Names << /EmbeddedFiles << /Names [(a) 3 0 R] >> >> >>\nendobj\n");
    let rows = [(1, root, 0, 'n'), (6, 0, 1, 'f'), (7, 0, 1, 'f')];
    table(&mut data, &rows, &format!("/Root 1 0 R /Prev {start}"));
    let (_file, doc) = open(&data);
    assert_eq!(names(&doc), ["a.bin"]);
}

/// Open a document with more time than an open has by default, for a computer
/// that is busy with other work.
fn open_slowly(bytes: &[u8]) -> (TempArchive, ArchiveSnapshot) {
    let file = TempArchive::new(bytes);
    let limits = ArchiveLimits {
        operation_timeout: std::time::Duration::from_secs(60),
        ..ArchiveLimits::default()
    };
    let doc = open_with(&file, &limits, None).unwrap();
    (file, doc)
}

/// Each of these took time with the square of its size: minutes and more.
#[test]
fn many_small_parts_take_no_long_time() {
    // All rows give a wrong place in the object stream.
    let count = 60_000;
    let mut pdf = one("", b"hello");
    let objects: Vec<_> = (0..count).map(|index| (index + 100, "0")).collect();
    pdf.object(8, object_stream(&objects));
    let mut rows: Vec<_> = pdf
        .rows
        .iter()
        .map(|&(number, at)| (number, 1, at as u32, 0))
        .collect();
    rows.extend((0..count).map(|index| (index + 100, 2, 8, 0)));
    let start = packed_table(&mut pdf, 9, &rows);
    pdf.out
        .extend(format!("startxref\n{start}\n%%EOF\n").bytes());
    let (_file, doc) = open_slowly(&std::mem::take(&mut pdf.out));
    assert_eq!(names(&doc), ["a.bin"]);

    // All pages have the drawings of the node above them.
    let pages = "<< /Type /Page >> ".repeat(20_000);
    let drawings: String = (0..20_000).map(|name| format!("/X{name} 9 0 R ")).collect();
    let mut pdf = Pdf::new();
    pdf.object(1, "<< /Pages 2 0 R >>").object(
        2,
        format!("<< /Resources << /XObject << {drawings} >> >> /Kids [{pages}] >>"),
    );
    pdf.stream(8, "/Subtype /Image /Width 1 /Height 1", b"x");
    let (_file, doc) = open_slowly(&pdf.done());
    assert_eq!(doc.entries.len(), 1);

    // Objects whose string has no end, in a document without a table.
    let data = [b"%PDF-1.4\n".to_vec(), b"1 0 obj (".repeat(50_000)].concat();
    let (_file, doc) = open_slowly(&data);
    assert!(support::test(&doc).archive_damage.is_some());
}
