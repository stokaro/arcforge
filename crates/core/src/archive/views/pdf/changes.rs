//! Small documents with one change: one bit, a cut, or one letter of a name.
//! Each of them gives the same files, or the reader says that something is
//! wrong. No file goes missing or gets other bytes in silence.

use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, Instant};

use md5::{Digest as _, Md5};

use super::memory::Memory;
use super::syntax::is_delimiter;
use crate::archive::{
    ArchiveError, ArchiveLimits, ArchivePassword, CancellationToken, FilenamePolicy,
    OpenProgressSink, StreamLimits,
};

/// The files of a document, and whether the reader has something to say
/// about it.
#[derive(Debug)]
struct Read {
    files: Vec<(String, Vec<u8>)>,
    told: Vec<String>,
}

fn read(bytes: Vec<u8>, password: Option<&str>) -> Result<Read, ArchiveError> {
    let policy = FilenamePolicy::default();
    let cancel = CancellationToken::new();
    let password = password.map(|text| ArchivePassword::new(text.into()).unwrap());
    let opened = super::open(
        Memory::of(bytes),
        None,
        &policy,
        &ArchiveLimits::default(),
        &cancel,
        password.as_ref(),
        &OpenProgressSink::default(),
    )?;
    let mut read = Read {
        files: Vec::new(),
        told: opened.contents.warnings.clone(),
    };
    let limits = StreamLimits::user_started();
    let mut stream = opened.session.begin_stream(&policy, &limits, &cancel)?;
    for entry in &opened.contents.entries {
        read.told.extend(entry.warnings.iter().cloned());
        let mut data = Vec::new();
        match stream.copy_entry(entry.id, &mut data, &mut |_| {}) {
            Ok(_) => read.files.push((entry.name.display.clone(), data)),
            Err(error) => {
                read.told.push(error.to_string());
                assert!(stream.resume_after_entry_error(), "{error}");
            }
        }
    }
    read.files.sort();
    Ok(read)
}

/// A document that is written in the test.
struct Pdf {
    out: Vec<u8>,
    rows: Vec<(u32, usize)>,
}

impl Pdf {
    fn new() -> Self {
        Self {
            out: b"%PDF-1.7\n".to_vec(),
            rows: Vec::new(),
        }
    }

    fn object(mut self, number: u32, body: impl AsRef<[u8]>) -> Self {
        self.rows.push((number, self.out.len()));
        self.out.extend(format!("{number} 0 obj\n").bytes());
        self.out.extend(body.as_ref());
        self.out.extend(b"\nendobj\n");
        self
    }

    fn stream(self, number: u32, entries: &str, data: &[u8]) -> Self {
        self.object(number, stream(entries, data))
    }

    /// End the document, or one update of it, with a table.
    fn table(mut self, free: &[(u32, u32)], trailer: &str) -> (Self, usize) {
        let start = self.out.len();
        let mut rows: Vec<_> = std::mem::take(&mut self.rows)
            .into_iter()
            .map(|(number, at)| (number, format!("{at:010} 00000 n \n")))
            .collect();
        rows.extend(free.iter().map(|&(number, generation)| {
            let generation = if number == 0 { 65535 } else { generation };
            (number, format!("0000000000 {generation:05} f \n"))
        }));
        rows.sort();
        self.out.extend(b"xref\n");
        let mut at = 0;
        while at < rows.len() {
            let mut end = at + 1;
            while end < rows.len() && rows[end].0 == rows[end - 1].0 + 1 {
                end += 1;
            }
            self.out
                .extend(format!("{} {}\n", rows[at].0, end - at).bytes());
            rows[at..end]
                .iter()
                .for_each(|(_, row)| self.out.extend(row.bytes()));
            at = end;
        }
        let size = rows.last().map_or(0, |row| row.0 + 1);
        self.out.extend(
            format!(
                "trailer\n<< /Size {size} /Root 1 0 R {trailer} >>\nstartxref\n{start}\n%%EOF\n"
            )
            .bytes(),
        );
        (self, start)
    }

    /// End the document with a cross-reference stream. `inside` has the
    /// objects in object streams: the number, the stream and the index.
    fn packed(mut self, number: u32, inside: &[(u32, u32, u16)]) -> Vec<u8> {
        let start = self.out.len();
        self.rows.push((number, start));
        let mut rows = vec![(0, 0_u8, 0_u32, 65535_u16)];
        rows.extend((self.rows.iter()).map(|&(number, at)| (number, 1, at as u32, 0)));
        rows.extend((inside.iter()).map(|&(number, stream, index)| (number, 2, stream, index)));
        rows.sort();
        let size = rows.last().unwrap().0 + 1;
        let index: Vec<String> = rows.iter().map(|row| format!("{} 1", row.0)).collect();
        let data: Vec<u8> = rows
            .iter()
            .flat_map(|(_, kind, second, third)| {
                let mut row = vec![*kind];
                row.extend(&second.to_be_bytes()[1..]);
                row.extend(third.to_be_bytes());
                row
            })
            .collect();
        let entries = format!(
            "/Type /XRef /Size {size} /W [1 3 2] /Index [{}] /Root 1 0 R",
            index.join(" ")
        );
        self = self.stream(number, &entries, &data);
        self.out
            .extend(format!("startxref\n{start}\n%%EOF\n").bytes());
        self.out
    }
}

fn stream(entries: &str, data: &[u8]) -> Vec<u8> {
    let mut out = format!("<< {entries} /Length {} >>\nstream\n", data.len()).into_bytes();
    out.extend(data);
    out.extend(b"\nendstream");
    out
}

fn deflate(data: &[u8]) -> Vec<u8> {
    use std::io::Write as _;
    let mut encoder = flate2::write::ZlibEncoder::new(Vec::new(), flate2::Compression::default());
    encoder.write_all(data).unwrap();
    encoder.finish().unwrap()
}

fn object_stream(objects: &[(u32, &str)], packed: bool) -> Vec<u8> {
    let (mut head, mut body) = (String::new(), String::new());
    for (number, text) in objects {
        head += &format!("{number} {} ", body.len());
        body += &format!("{text} ");
    }
    let entries = format!("/Type /ObjStm /N {} /First {}", objects.len(), head.len());
    let data = (head + &body).into_bytes();
    if packed {
        stream(&format!("{entries} /Filter /FlateDecode"), &deflate(&data))
    } else {
        stream(&entries, &data)
    }
}

/// The entries of an attachment that is stored, with its size and checksum.
fn stored(data: &[u8]) -> String {
    let md5: String = Md5::digest(data)
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect();
    format!(
        "/Type /EmbeddedFile /Params << /Size {} /CheckSum <{md5}> >>",
        data.len()
    )
}

const PACKED: &str = "/Type /EmbeddedFile /Filter /FlateDecode";
const IMAGE: &str = "/Type /XObject /Subtype /Image /Width 2 /Height 2 /ColorSpace /DeviceGray /BitsPerComponent 8 /Filter /FlateDecode";

/// The objects without data of a document with every kind of file.
const VALUES: [(u32, &str); 10] = [
    (
        1,
        "<< /Type /Catalog /Pages 2 0 R /Names 3 0 R /Metadata 20 0 R /AF [9 0 R] >>",
    ),
    (2, "<< /Type /Pages /Count 1 /Kids [4 0 R] >>"),
    (
        3,
        "<< /EmbeddedFiles << /Kids [5 0 R] >> /JavaScript << /Names [(run) 6 0 R] >> >>",
    ),
    (
        4,
        "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 9 9] /Resources << /XObject << /I 21 0 R >> >> /Annots [8 0 R] >>",
    ),
    (5, "<< /Names [(a) 7 0 R] >>"),
    (6, "<< /S /JavaScript /JS (app.alert\\(1\\)) >>"),
    (
        7,
        "<< /Type /Filespec /F (a.txt) /UF (a.txt) /EF << /F 22 0 R >> >>",
    ),
    (
        8,
        "<< /Type /Annot /Subtype /FileAttachment /Rect [0 0 9 9] /FS 10 0 R >>",
    ),
    (
        9,
        "<< /Type /Filespec /F (c.txt) /AFRelationship /Data /EF << /F 24 0 R >> >>",
    ),
    (10, "<< /Type /Filespec /F (b.txt) /EF << /F 23 0 R >> >>"),
];

/// The streams of the same document.
fn streams(pdf: Pdf) -> Pdf {
    let text = b"the text of a file that is stored";
    pdf.stream(
        20,
        "/Type /Metadata /Subtype /XML /Filter /FlateDecode",
        &deflate(b"<?xpacket ?>"),
    )
    .stream(21, IMAGE, &deflate(&[1, 2, 3, 4]))
    .stream(22, &stored(text), text)
    .stream(23, PACKED, &deflate(b"the text of a file that is packed"))
    .stream(
        24,
        "/Type /EmbeddedFile /Filter /ASCIIHexDecode /Params << /Size 5 >>",
        b"68656c6c6f>",
    )
}

fn inner() -> Vec<u8> {
    let text = b"text of the inner file";
    Pdf::new()
        .object(
            1,
            "<< /Type /Catalog /Names << /EmbeddedFiles << /Names [(in.txt) 2 0 R] >> >> >>",
        )
        .object(2, "<< /Type /Filespec /F (in.txt) /EF << /F 3 0 R >> >>")
        .stream(3, "/Type /EmbeddedFile", text)
        .table(&[(0, 0)], "")
        .0
        .out
}

struct Sample {
    name: &'static str,
    data: Vec<u8>,
    password: Option<&'static str>,
}

fn samples() -> Vec<Sample> {
    let mut samples = Vec::new();
    let mut add = |name, data| {
        samples.push(Sample {
            name,
            data,
            password: None,
        });
    };
    let values = |pdf: Pdf| {
        let mut values = VALUES.iter();
        values.try_fold(pdf, |pdf, (number, value)| Some(pdf.object(*number, value)))
    };
    let whole = streams(values(Pdf::new()).unwrap());
    add("table", whole.table(&[(0, 0)], "").0.out);

    let inside: Vec<_> = VALUES
        .iter()
        .enumerate()
        .map(|(index, (number, _))| (*number, 30, index as u16))
        .collect();
    for (name, packed) in [("packed", true), ("stored-objects", false)] {
        let pdf = streams(Pdf::new()).object(30, object_stream(&VALUES, packed));
        add(name, pdf.packed(31, &inside));
    }

    // The objects of the note are only for readers of object streams.
    let (hidden, plain): (Vec<_>, Vec<_>) =
        (VALUES.into_iter()).partition(|(number, _)| [8, 10].contains(number));
    let mut pdf = Pdf::new();
    for (number, value) in plain {
        pdf = pdf.object(number, value);
    }
    let mut pdf = streams(pdf);
    let at = pdf.out.len() as u32;
    pdf = Pdf {
        out: {
            let mut out = std::mem::take(&mut pdf.out);
            out.extend(b"30 0 obj\n");
            out.extend(object_stream(&hidden, true));
            out.extend(b"\nendobj\n");
            out
        },
        rows: pdf.rows,
    };
    let place = pdf.out.len();
    let mut rows = Vec::new();
    for (kind, second, third) in [(2_u8, 30_u32, 0_u16), (2, 30, 1), (1, at, 0)] {
        rows.push(kind);
        rows.extend(&second.to_be_bytes()[1..]);
        rows.extend(third.to_be_bytes());
    }
    pdf.out.extend(b"31 0 obj\n");
    pdf.out.extend(stream(
        "/Type /XRef /Size 32 /W [1 3 2] /Index [8 1 10 1 30 1] /Root 1 0 R",
        &rows,
    ));
    pdf.out.extend(b"\nendobj\n");
    let free = [(0, 0), (8, 0), (10, 0), (30, 0), (31, 0)];
    add(
        "hybrid",
        pdf.table(&free, &format!("/XRefStm {place}")).0.out,
    );

    // An update replaces one file, adds one and frees an object.
    let (pdf, first) = streams(values(Pdf::new()).unwrap())
        .object(11, "<< /Old true >>")
        .table(&[(0, 0)], "");
    let text = b"the new text";
    let pdf = pdf
        .stream(22, &stored(text), text)
        .object(5, "<< /Names [(a) 7 0 R (d) 12 0 R] >>")
        .object(12, "<< /Type /Filespec /F (d.txt) /EF << /F 25 0 R >> >>")
        .stream(25, PACKED, &deflate(b"one more file"));
    add(
        "updated",
        pdf.table(&[(11, 1)], &format!("/Prev {first}")).0.out,
    );
    // An update that touches no file.
    let (pdf, first) = streams(values(Pdf::new()).unwrap()).table(&[(0, 0)], "");
    let pdf = pdf.object(13, "<< /Producer (an update) >>");
    add(
        "noted",
        pdf.table(&[], &format!("/Info 13 0 R /Prev {first}")).0.out,
    );

    // A PDF that is stored in this one, before and after the other objects.
    let inner = inner();
    let list = "<< /Type /Catalog /Names << /EmbeddedFiles << /Names [(a.pdf) 4 0 R (b.txt) 6 0 R] >> >> >>";
    let (first, second) = (
        "<< /Type /Filespec /F (a.pdf) /EF << /F 5 0 R >> >>",
        "<< /Type /Filespec /F (b.txt) /EF << /F 7 0 R >> >>",
    );
    let text = b"text of b";
    let pdf = Pdf::new()
        .object(1, list)
        .object(4, first)
        .object(6, second)
        .stream(7, &stored(text), text)
        .stream(5, "/Type /EmbeddedFile", &inner);
    add("inner-last", pdf.table(&[(0, 0)], "").0.out);
    let pdf = Pdf::new()
        .stream(5, "/Type /EmbeddedFile", &inner)
        .stream(7, &stored(text), text)
        .object(4, first)
        .object(6, second)
        .object(1, list);
    add("inner-first", pdf.table(&[(0, 0)], "").0.out);
    let pdf = Pdf::new()
        .object(
            5,
            [
                b"<< /Type /EmbeddedFile /Length 8 0 R >>\nstream\n",
                &*inner,
                b"\nendstream",
            ]
            .concat(),
        )
        .object(8, inner.len().to_string())
        .object(4, first)
        .object(6, second)
        .stream(7, &stored(text), text)
        .object(1, list);
    add("inner-length", pdf.table(&[(0, 0)], "").0.out);

    macro_rules! fixture {
        ($name:literal) => {
            include_bytes!(concat!(
                env!("CARGO_MANIFEST_DIR"),
                "/../../tests/fixtures/pdf/",
                $name
            ))
            .to_vec()
        };
    }
    for (name, data, password) in [
        ("files", fixture!("files.pdf"), None),
        ("object-streams", fixture!("object-streams.pdf"), None),
        ("rc4-128", fixture!("rc4-128.pdf"), Some("open-me")),
        ("aes-128", fixture!("aes-128.pdf"), Some("open-me")),
        (
            "metadata-aes-128",
            fixture!("page-metadata-aes-128.pdf"),
            Some("open-me"),
        ),
        (
            "metadata-aes-256",
            fixture!("page-metadata-aes-256.pdf"),
            Some("open-me"),
        ),
        ("aes-256", fixture!("aes-256.pdf"), Some("open-me")),
        (
            "attachments-aes-256",
            fixture!("no-images-aes-256.pdf"),
            Some("open-me"),
        ),
    ] {
        samples.push(Sample {
            name,
            data,
            password,
        });
    }
    samples
}

#[derive(Clone, Copy, Debug)]
enum Change {
    Bit(usize, u8),
    Cut(usize),
    /// The letter at this place of a name becomes the next one.
    Letter(usize),
}

impl Change {
    fn all(data: &[u8]) -> Vec<Self> {
        let mut all: Vec<Self> = (0..data.len())
            .flat_map(|at| (0..8).map(move |bit| Self::Bit(at, bit)))
            .collect();
        all.extend((0..data.len()).map(Self::Cut));
        let mut in_name = false;
        for (at, &byte) in data.iter().enumerate() {
            if in_name && byte.is_ascii_alphabetic() {
                all.push(Self::Letter(at));
            }
            in_name = byte == b'/' || in_name && !is_delimiter(byte);
        }
        all
    }

    fn make(self, data: &[u8]) -> Vec<u8> {
        let mut data = data.to_vec();
        match self {
            Self::Bit(at, bit) => data[at] ^= 1 << bit,
            Self::Cut(length) => data.truncate(length),
            Self::Letter(at) => data[at] = if data[at] == b'z' { b'a' } else { data[at] + 1 },
        }
        data
    }
}

/// How the reader takes a change. From `Renamed` on, nothing in the document
/// shows that it was changed.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Answer {
    Same,
    Told,
    Refused,
    /// All files are there with their bytes, and a name is another one.
    Renamed,
    /// The change is in the data of a file that has no checksum.
    Data,
    /// The change is in a text of the document: a name or a script.
    Text,
    /// The end of the line after the data of a file is a part of it, or the
    /// other way around.
    Line,
    /// The document ends where it ended before an update.
    Older,
}

const ANSWERS: usize = 8;

/// The places of the data of all streams.
fn stream_data(data: &[u8]) -> Vec<std::ops::Range<usize>> {
    let find = |mark: &str, from: usize| {
        let mut rest = data[from..].windows(mark.len());
        rest.position(|bytes| bytes == mark.as_bytes())
            .map(|at| from + at + mark.len())
    };
    let number = |at: usize| {
        let rest = data[at..].iter();
        rest.take_while(|byte| byte.is_ascii_digit())
            .fold(0, |sum, digit| sum * 10 + usize::from(digit - b'0'))
    };
    let mut places = Vec::new();
    let mut at = 0;
    while let Some(start) = find("\nstream\n", at) {
        let length = data[at..start].windows(8).rposition(|it| it == b"/Length ");
        let length = at + length.unwrap() + 8;
        let mut size = number(length);
        if data[length..].starts_with(format!("{size} 0 R").as_bytes()) {
            size = number(find(&format!("\n{size} 0 obj\n"), 0).unwrap());
        }
        places.push(start..start + size);
        at = start + size;
    }
    places
}

/// Whether the byte at `at` is in a text, and whether it is in the data of a
/// stream.
fn place(data: &[u8], at: usize) -> (bool, bool) {
    let in_data = stream_data(data).iter().any(|place| place.contains(&at));
    let line = data[..at]
        .iter()
        .rposition(|&byte| byte == b'\n')
        .map_or(0, |line| line + 1);
    let mut depth = 0;
    let mut is_hex = false;
    let mut before = 0;
    for &byte in &data[line..=at] {
        match byte {
            b'(' if before != b'\\' => depth += 1,
            b')' if before != b'\\' => depth -= 1,
            b'<' => is_hex = before != b'<',
            b'>' => is_hex = false,
            _ => {}
        }
        before = byte;
    }
    (!in_data && (depth > 0 || is_hex), in_data)
}

/// Why nobody can see that `read` is not what the document had.
fn unseen(sample: &Sample, good: &Read, read: &Read, change: Change) -> Option<Answer> {
    let at = match change {
        Change::Cut(length) => {
            let rest = sample.data[..length].trim_ascii_end();
            return rest.ends_with(b"%%EOF").then_some(Answer::Older);
        }
        Change::Bit(at, _) | Change::Letter(at) => at,
    };
    let contents = |read: &Read, is_trimmed: bool| {
        let mut contents: Vec<Vec<u8>> = (read.files.iter())
            .map(|(_, data)| {
                if is_trimmed {
                    data.trim_ascii_end()
                } else {
                    data
                }
                .to_vec()
            })
            .collect();
        contents.sort();
        contents
    };
    if contents(good, false) == contents(read, false) {
        return Some(Answer::Renamed);
    }
    if contents(good, true) == contents(read, true) {
        return Some(Answer::Line);
    }
    let names =
        |read: &Read| -> Vec<String> { read.files.iter().map(|(name, _)| name.clone()).collect() };
    let is_one = good.files.len() == read.files.len()
        && (good.files.iter())
            .filter(|file| !read.files.contains(file))
            .count()
            == 1;
    match place(&sample.data, at) {
        (true, _) if is_one => Some(Answer::Text),
        (_, true) if is_one && names(good) == names(read) => Some(Answer::Data),
        _ => None,
    }
}

/// What came of a change, or what is wrong with it.
fn answer(sample: &Sample, good: &Read, change: Change) -> Result<Answer, String> {
    let data = change.make(&sample.data);
    let started = Instant::now();
    let read = std::panic::catch_unwind(|| read(data, sample.password));
    let took = started.elapsed();
    if took > Duration::from_secs(10) {
        return Err(format!("takes {took:?}"));
    }
    let read = match read {
        Err(_) => return Err("panics".into()),
        Ok(Err(_)) => return Ok(Answer::Refused),
        Ok(Ok(read)) => read,
    };
    if !read.told.is_empty() {
        return Ok(Answer::Told);
    }
    if read.files == good.files {
        return Ok(Answer::Same);
    }
    if let Some(answer) = unseen(sample, good, &read, change) {
        return Ok(answer);
    }
    let missing: Vec<_> = (good.files.iter())
        .filter(|file| !read.files.contains(file))
        .map(|(name, _)| name)
        .collect();
    let new: Vec<_> = (read.files.iter())
        .filter(|file| !good.files.contains(file))
        .map(|(name, data)| (name, String::from_utf8_lossy(&data[..data.len().min(40)])))
        .collect();
    Err(format!("loses {missing:?} and has {new:?}"))
}

#[test]
fn no_change_loses_a_file_in_silence() {
    let is_whole = std::env::var_os("ARCFORGE_PDF_CHANGES").is_some();
    let threads = if is_whole { 5 } else { 2 };
    let only = std::env::var("ARCFORGE_PDF_SAMPLES")
        .ok()
        .filter(|only| !only.is_empty());
    let mut wrong = Vec::new();
    for sample in samples() {
        if only
            .as_ref()
            .is_some_and(|only| !only.split(',').any(|name| name == sample.name))
        {
            continue;
        }
        let good = read(sample.data.clone(), sample.password).unwrap();
        assert!(good.told.is_empty(), "{}: {:?}", sample.name, good.told);
        assert!(!good.files.is_empty(), "{}", sample.name);
        let mut changes = Change::all(&sample.data);
        if !is_whole {
            // To make a key from a password takes long, most of all for
            // AES-256.
            let count = match (sample.password, sample.name.ends_with("256")) {
                (None, _) => 1000,
                (Some(_), false) => 60,
                (Some(_), true) => 8,
            };
            let step = (changes.len() / count) | 1;
            changes = changes.into_iter().step_by(step).collect();
        }
        let next = AtomicUsize::new(0);
        let started = Instant::now();
        let parts: Vec<_> = std::thread::scope(|scope| {
            let work = || {
                let mut counts = [0_usize; ANSWERS];
                let mut wrong = Vec::new();
                while let Some(&change) = changes.get(next.fetch_add(1, Ordering::Relaxed)) {
                    match answer(&sample, &good, change) {
                        Ok(answer) => counts[answer as usize] += 1,
                        Err(reason) => wrong.push((change, reason)),
                    }
                }
                (counts, wrong)
            };
            let running: Vec<_> = (0..threads).map(|_| scope.spawn(work)).collect();
            running
                .into_iter()
                .map(|thread| thread.join().unwrap())
                .collect()
        });
        let mut counts = [0; ANSWERS];
        let before = wrong.len();
        for (part, found) in parts {
            (0..ANSWERS).for_each(|index| counts[index] += part[index]);
            for (change, reason) in found {
                let (Change::Bit(at, _) | Change::Cut(at) | Change::Letter(at)) = change;
                let near = &sample.data[at.saturating_sub(24)..(at + 24).min(sample.data.len())];
                wrong.push(format!(
                    "{} {change:?} {reason} near {}",
                    sample.name,
                    near.escape_ascii()
                ));
            }
        }
        for line in &wrong[before..] {
            eprintln!("{line}");
        }
        eprintln!(
            "{}: {} bytes, {} files, {} changes: {} the same, {} told, {} refused, {} wrong, unseen {:?}, {:?}",
            sample.name,
            sample.data.len(),
            good.files.len(),
            changes.len(),
            counts[Answer::Same as usize],
            counts[Answer::Told as usize],
            counts[Answer::Refused as usize],
            wrong.len() - before,
            &counts[Answer::Renamed as usize..],
            started.elapsed()
        );
    }
    assert!(wrong.is_empty(), "{}\n{}", wrong.len(), wrong.join("\n"));
}
