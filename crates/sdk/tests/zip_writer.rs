//! `ZipWriter` on real files and streams: what it writes is read back with
//! `Archive`, and every failure has its code and leaves a ZIP that can go on.

use std::error::Error as _;
use std::fs;
use std::io::{self, Read, Seek, SeekFrom, Write};
use std::path::Path;
use std::time::{Duration, SystemTime};

use arcforge_sdk::{
    Archive, EntryKind, EntryOptions, ErrorCode, ExtractOptions, Job, Limits, OpenOptions, Phase,
    TestOutcome, ZipMethod, ZipOptions, ZipWriter,
};

const METHODS: [ZipMethod; 4] = [
    ZipMethod::Stored,
    ZipMethod::Deflate,
    ZipMethod::Bzip2,
    ZipMethod::Lzma,
];

/// Repeatable numbers.
struct Numbers(u64);

impl Numbers {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }

    fn below(&mut self, end: u64) -> u64 {
        self.next() % end
    }

    /// Bytes that compress a little, more or less.
    fn bytes(&mut self, length: usize) -> Vec<u8> {
        let letters = 1 + self.below(255);
        (0..length).map(|_| (self.below(letters)) as u8).collect()
    }
}

/// Gives `data` in pieces of odd sizes, then fails when it is told to.
struct Pieces<'a> {
    data: &'a [u8],
    numbers: Numbers,
    fails: bool,
}

impl<'a> Pieces<'a> {
    fn new(data: &'a [u8], seed: u64) -> Self {
        Self {
            data,
            numbers: Numbers(seed | 1),
            fails: false,
        }
    }

    fn failing(data: &'a [u8], seed: u64) -> Self {
        Self {
            fails: true,
            ..Self::new(data, seed)
        }
    }
}

impl Read for Pieces<'_> {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        if self.numbers.below(8) == 0 {
            return Err(io::ErrorKind::Interrupted.into());
        }
        if self.data.is_empty() && self.fails {
            return Err(io::Error::new(
                io::ErrorKind::ConnectionReset,
                "the peer went",
            ));
        }
        let most = 1 + self.numbers.below(100_000) as usize;
        let count = most.min(buffer.len()).min(self.data.len());
        buffer[..count].copy_from_slice(&self.data[..count]);
        self.data = &self.data[count..];
        Ok(count)
    }
}

fn file_writer(file: &fs::File) -> ZipWriter<'static> {
    ZipWriter::new(
        file.try_clone().unwrap(),
        &ZipOptions::default(),
        &Job::new(),
    )
    .unwrap()
}

/// The files of the ZIP `bytes` with their data, after a test of it.
fn read_back(bytes: &[u8], password: Option<&str>) -> Vec<(String, Vec<u8>)> {
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join("read.zip");
    fs::write(&path, bytes).unwrap();
    let mut options = OpenOptions::default();
    if let Some(password) = password {
        options = options.with_password(password);
    }
    let job = Job::new();
    let archive = Archive::open(&path, &options, &job).unwrap();
    let tested = archive.test(&job).unwrap();
    if !archive.entries().is_empty() {
        assert_eq!(tested.outcome, TestOutcome::Verified, "{tested:?}");
    }
    let output = folder.path().join("out");
    archive
        .extract(&output, &ExtractOptions::default(), &job)
        .unwrap();
    archive
        .entries()
        .iter()
        .filter(|entry| entry.kind == EntryKind::File)
        .map(|entry| {
            let data = fs::read(output.join(Path::new(&entry.path))).unwrap();
            assert_eq!(entry.size, Some(data.len() as u64), "{}", entry.path);
            (entry.path.clone(), data)
        })
        .collect()
}

fn contents(file: &mut fs::File) -> Vec<u8> {
    let mut bytes = Vec::new();
    file.seek(SeekFrom::Start(0)).unwrap();
    file.read_to_end(&mut bytes).unwrap();
    bytes
}

/// Random entries of every method and level, with and without a password, in
/// a file and in a stream. Some fail on the way, and the archive in a file is
/// the one that is written without them.
#[test]
fn random_entries_read_back_and_failed_ones_leave_nothing() {
    for seed in 1..=24_u64 {
        let mut numbers = Numbers(seed * 0x9e37_79b9);
        let password = (seed % 4 == 0).then_some("a password");
        let mut options = ZipOptions::default();
        if let Some(password) = password {
            options = options.with_password(password);
        }
        let mut file = tempfile::tempfile().unwrap();
        let mut good = tempfile::tempfile().unwrap();
        let job = Job::new();
        let mut zip = ZipWriter::new(file.try_clone().unwrap(), &options, &job).unwrap();
        let mut without = ZipWriter::new(good.try_clone().unwrap(), &options, &job).unwrap();
        let mut expected = Vec::new();
        for index in 0..3 + numbers.below(8) {
            let length = match numbers.below(4) {
                0 => 0,
                1 => numbers.below(300),
                2 => 65_530 + numbers.below(12),
                _ => numbers.below(400_000),
            };
            let data = numbers.bytes(length as usize);
            let method = METHODS[numbers.below(4) as usize];
            let mut entry = EntryOptions::default().with_method(method);
            if method != ZipMethod::Stored {
                // The higher levels of LZMA take their memory for a test.
                entry = entry.with_level(1 + numbers.below(6) as u8);
            }
            if numbers.below(2) == 0 {
                let time = Duration::from_secs(1_700_000_000 + numbers.below(1 << 25));
                entry = entry.with_modified(SystemTime::UNIX_EPOCH + time);
            }
            let name = format!("folder {}/entry-{index}-é.bin", numbers.below(3));
            if numbers.below(3) == 0 {
                let before = zip_error(zip.add(&name, Pieces::failing(&data, index), &entry));
                assert_eq!(before.code(), ErrorCode::ReaderFailed);
                let source = before
                    .source()
                    .unwrap()
                    .downcast_ref::<io::Error>()
                    .unwrap();
                assert_eq!(source.kind(), io::ErrorKind::ConnectionReset);
                assert!(before.to_string().contains("the peer went"), "{before}");
            }
            let added = zip.add(&name, Pieces::new(&data, seed), &entry).unwrap();
            assert_eq!(added.size, length);
            without.add(&name, &data[..], &entry).unwrap();
            expected.push((name, data));
        }
        zip.add_folder("empty/", &EntryOptions::default()).unwrap();
        without
            .add_folder("empty", &EntryOptions::default())
            .unwrap();
        let summary = zip.finish().unwrap();
        without.finish().unwrap();
        assert_eq!(summary.entries, expected.len() as u64 + 1);
        let bytes = contents(&mut file);
        assert_eq!(bytes.len() as u64, summary.bytes_written);
        assert_eq!(read_back(&bytes, password), expected, "seed {seed}");
        if password.is_none() {
            assert_eq!(bytes, contents(&mut good), "seed {seed}");
        }

        let mut stream = Vec::new();
        let mut zip = ZipWriter::stream(&mut stream, &options, &job).unwrap();
        for (name, data) in &expected {
            let method = METHODS[numbers.below(4) as usize];
            let entry = EntryOptions::default().with_method(method).with_level(1);
            zip.add(name, &data[..], &entry).unwrap();
        }
        zip.finish().unwrap();
        assert_eq!(
            read_back(&stream, password),
            expected,
            "stream, seed {seed}"
        );
    }
}

fn zip_error<T: std::fmt::Debug>(result: arcforge_sdk::Result<T>) -> arcforge_sdk::Error {
    result.unwrap_err()
}

/// A stream keeps what it got. An entry that failed before anything of it was
/// written costs nothing, and after a longer one the ZIP cannot go on.
#[test]
fn a_stream_goes_on_only_after_an_entry_it_got_nothing_of() {
    let long = Numbers(3).bytes(500_000);
    let stored = EntryOptions::default().with_method(ZipMethod::Stored);
    let mut stream = Vec::new();
    let mut zip = ZipWriter::stream(&mut stream, &ZipOptions::default(), &Job::new()).unwrap();
    let error = zip_error(zip.add("a", Pieces::failing(&long[..40_000], 5), &stored));
    assert_eq!(error.code(), ErrorCode::ReaderFailed);
    zip.add("a", &long[..], &stored).unwrap();
    zip.finish().unwrap();
    assert_eq!(read_back(&stream, None), [("a".to_owned(), long.clone())]);

    let mut stream = Vec::new();
    let mut zip = ZipWriter::stream(&mut stream, &ZipOptions::default(), &Job::new()).unwrap();
    let error = zip_error(zip.add("a", Pieces::failing(&long, 5), &stored));
    assert_eq!(error.code(), ErrorCode::ReaderFailed);
    for error in [
        zip_error(zip.add("b", &b"b"[..], &stored)),
        zip_error(zip.finish()),
    ] {
        assert_eq!(error.code(), ErrorCode::Io);
        assert!(error.to_string().contains("write the ZIP again"), "{error}");
    }
}

#[test]
fn a_zip_without_entries_is_one() {
    let mut file = tempfile::tempfile().unwrap();
    let summary = file_writer(&file).finish().unwrap();
    assert_eq!((summary.entries, summary.bytes_written), (0, 22));
    assert!(read_back(&contents(&mut file), None).is_empty());
}

#[test]
fn a_name_is_refused_by_the_documented_rules_and_nothing_is_written() {
    let mut file = tempfile::tempfile().unwrap();
    let mut zip = file_writer(&file);
    let options = EntryOptions::default();
    let deep = vec!["d"; 65].join("/");
    let long = "n".repeat(4097);
    for name in [
        "",
        "/a",
        "a//b",
        "a/",
        ".",
        "a/./b",
        "..",
        "../a",
        "a/../../b",
        "a\\b",
        "..\\a",
        "C:/a",
        "c:a",
        "a\0b",
        "._.",
        "a/._.",
        &deep,
        &long,
    ] {
        let error = zip_error(zip.add(name, &b"data"[..], &options));
        assert_eq!(error.code(), ErrorCode::InvalidName, "{name:?}: {error}");
        assert_eq!(error.code().name(), "invalid_name");
    }
    for name in ["", "/", "a//", "../a/", "a\\"] {
        let error = zip_error(zip.add_folder(name, &options));
        assert_eq!(error.code(), ErrorCode::InvalidName, "{name:?}: {error}");
    }
    // Names of other systems, and names that differ in case or in form, are
    // entries like any other.
    let names = [
        "10:30.txt",
        "Notes",
        "notes",
        "caf\u{e9}",
        "cafe\u{301}",
        "nul",
        "a b/ü",
    ];
    for name in names {
        zip.add(name, &b"data"[..], &options).unwrap();
    }
    zip.add_folder("folder/", &options).unwrap();
    for name in names {
        let error = zip_error(zip.add(name, &b"data"[..], &options));
        assert_eq!(error.code(), ErrorCode::DuplicateName, "{name:?}: {error}");
    }
    for error in [
        zip_error(zip.add_folder("folder", &options)),
        zip_error(zip.add("folder", &b"data"[..], &options)),
        zip_error(zip.add_folder("Notes", &options)),
    ] {
        assert_eq!(error.code(), ErrorCode::DuplicateName, "{error}");
    }
    assert_eq!(zip.finish().unwrap().entries, names.len() as u64 + 1);
    // As written by hand.
    let mut again = tempfile::tempfile().unwrap();
    let mut zip = file_writer(&again);
    for name in names {
        zip.add(name, &b"data"[..], &options).unwrap();
    }
    zip.add_folder("folder", &options).unwrap();
    zip.finish().unwrap();
    assert_eq!(contents(&mut file), contents(&mut again));
}

/// Reads as a program does that goes through the file once: each local header
/// has the sizes and the checksum, and no data descriptor follows.
#[test]
fn a_file_has_the_sizes_in_the_local_headers() {
    let mut file = tempfile::tempfile().unwrap();
    let mut zip = file_writer(&file);
    let mut numbers = Numbers(77);
    let mut expected = Vec::new();
    for (index, method) in METHODS.into_iter().cycle().take(8).enumerate() {
        let data = numbers.bytes(if index < 4 { 1_000 } else { 300_000 });
        let options = EntryOptions::default().with_method(method).with_level(2);
        let added = zip.add(&format!("{index}"), &data[..], &options).unwrap();
        expected.push((data, added));
    }
    zip.finish().unwrap();
    let bytes = contents(&mut file);
    let mut at = 0;
    for (data, added) in expected {
        let header = &bytes[at..];
        assert_eq!(header[..4], *b"PK\x03\x04");
        let short = |from: usize| u16::from_le_bytes([header[from], header[from + 1]]);
        let long = |from: usize| u32::from_le_bytes(header[from..from + 4].try_into().unwrap());
        assert_eq!(short(6) & 8, 0, "no descriptor");
        assert_eq!(long(14), crc32fast::hash(&data));
        assert_eq!(u64::from(long(18)), added.compressed_size);
        assert_eq!(long(22) as usize, data.len());
        at += 30 + usize::from(short(26)) + usize::from(short(28)) + long(18) as usize;
    }
    assert_eq!(bytes[at..at + 4], *b"PK\x01\x02");
}

/// The time zone aside, nothing of the computer or of the moment is in it.
#[test]
fn the_same_calls_give_the_same_bytes() {
    let write = |seed| {
        let mut stream = Vec::new();
        let mut zip = ZipWriter::stream(&mut stream, &ZipOptions::default(), &Job::new()).unwrap();
        let data = Numbers(4).bytes(300_000);
        for method in METHODS {
            let options = EntryOptions::default()
                .with_method(method)
                .with_unix_mode(0o600)
                .with_comment("a note");
            zip.add(&format!("{method:?}"), Pieces::new(&data, seed), &options)
                .unwrap();
        }
        zip.finish().unwrap();
        stream
    };
    let bytes = write(1);
    assert_eq!(bytes, write(2));
    std::thread::sleep(Duration::from_millis(2_100));
    assert_eq!(bytes, write(3));
    // 1 January 1980, 00:00.
    assert_eq!(bytes[10..14], [0, 0, 0x21, 0]);
}

/// Counts its reads, and cancels the job in one of them.
struct Canceling<'a> {
    job: &'a Job,
    at: usize,
    reads: usize,
}

impl Read for Canceling<'_> {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        self.reads += 1;
        if self.reads == self.at {
            self.job.cancel();
        }
        let count = buffer.len().min(1000);
        buffer[..count].fill(7);
        Ok(count)
    }
}

#[test]
fn a_cancel_stops_before_the_next_read() {
    let file = tempfile::tempfile().unwrap();
    for at in [1, 2, 200] {
        file.set_len(0).unwrap();
        let job = Job::new();
        let target = file.try_clone().unwrap();
        let mut zip = ZipWriter::new(target, &ZipOptions::default(), &job).unwrap();
        let mut reader = Canceling {
            job: &job,
            at,
            reads: 0,
        };
        let options = EntryOptions::default();
        let error = zip_error(zip.add("endless", &mut reader, &options));
        assert_eq!(error.code(), ErrorCode::Canceled);
        assert_eq!(reader.reads, at);
        let error = zip_error(zip.add("next", &b"next"[..], &options));
        assert_eq!(error.code(), ErrorCode::Canceled);
        assert_eq!(zip_error(zip.finish()).code(), ErrorCode::Canceled);
    }
}

/// Takes `room` bytes and then fails.
struct Full {
    room: usize,
    kind: io::ErrorKind,
}

impl Write for Full {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        if bytes.len() > self.room {
            return Err(self.kind.into());
        }
        self.room -= bytes.len();
        Ok(bytes.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

#[test]
fn a_target_that_fails_is_told_from_a_reader_that_does() {
    let data = Numbers(9).bytes(400_000);
    for (kind, code) in [
        (io::ErrorKind::BrokenPipe, ErrorCode::Io),
        (io::ErrorKind::StorageFull, ErrorCode::InsufficientSpace),
    ] {
        for room in [0, 100, 100_000] {
            let target = Full { room, kind };
            let options = ZipOptions::default();
            let mut zip = ZipWriter::stream(target, &options, &Job::new()).unwrap();
            let stored = EntryOptions::default().with_method(ZipMethod::Stored);
            let error = zip_error(zip.add("a", &data[..], &stored));
            assert_eq!(error.code(), code, "{room}: {error}");
            assert!(error.source().is_none());
        }
        // The directory does not fit any more.
        let target = Full { room: 36, kind };
        let mut zip = ZipWriter::stream(target, &ZipOptions::default(), &Job::new()).unwrap();
        let stored = EntryOptions::default().with_method(ZipMethod::Stored);
        zip.add("a", &b"data"[..], &stored).unwrap();
        assert_eq!(zip_error(zip.finish()).code(), code);
    }
}

#[test]
fn options_and_limits_are_checked_and_the_zip_goes_on() {
    let mut file = tempfile::tempfile().unwrap();
    let limits = Limits::default()
        .with_max_output_bytes(300_000)
        .with_max_memory_bytes(20 << 20)
        .with_max_entries(2);
    let job = Job::new().with_limits(limits);
    let target = file.try_clone().unwrap();
    let mut zip = ZipWriter::new(target, &ZipOptions::default(), &job).unwrap();
    for (method, level) in [
        (ZipMethod::Deflate, 0),
        (ZipMethod::Deflate, 10),
        (ZipMethod::Bzip2, 0),
        (ZipMethod::Lzma, 10),
    ] {
        let options = EntryOptions::default()
            .with_method(method)
            .with_level(level);
        let error = zip_error(zip.add("a", &b"data"[..], &options));
        assert_eq!(
            error.code(),
            ErrorCode::InvalidArgument,
            "{method:?} {level}"
        );
    }
    let data = vec![1; 200_000];
    let lzma = EntryOptions::default().with_method(ZipMethod::Lzma);
    let error = zip_error(zip.add("a", &data[..], &lzma));
    assert_eq!(error.code(), ErrorCode::MemoryNeeded, "{error}");
    // The memory is known before the start, and small entries take less.
    zip.add("a", &b"data"[..], &lzma).unwrap();
    let options = EntryOptions::default();
    let error = zip_error(zip.add("b", io::repeat(1), &options));
    assert_eq!(error.code(), ErrorCode::LimitExceeded, "{error}");

    let job = Job::new().with_limits(Limits::default().with_max_entries(2));
    file.set_len(0).unwrap();
    let target = file.try_clone().unwrap();
    let mut zip = ZipWriter::new(target, &ZipOptions::default(), &job).unwrap();
    zip.add("a", &b"a"[..], &options).unwrap();
    zip.add_folder("b", &options).unwrap();
    let error = zip_error(zip.add("c", &b"c"[..], &options));
    assert_eq!(error.code(), ErrorCode::LimitExceeded, "{error}");
    assert_eq!(zip.finish().unwrap().entries, 2);
    assert_eq!(read_back(&contents(&mut file), None).len(), 1);

    let empty = ZipOptions::default().with_password("");
    let error = zip_error(ZipWriter::stream(io::sink(), &empty, &Job::new()));
    assert_eq!(error.code(), ErrorCode::InvalidArgument);
}

/// A file that has something in it, or that was opened in another way, is not
/// written over or left with a damaged ZIP.
#[test]
fn only_an_empty_file_that_can_be_changed_is_a_target() {
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join("a.zip");
    fs::write(&path, b"mine").unwrap();
    let open = |options: &mut fs::OpenOptions| options.open(&path).unwrap();
    let writer = |file| ZipWriter::new(file, &ZipOptions::default(), &Job::new());
    let error = zip_error(writer(open(fs::File::options().write(true))));
    assert!(error.to_string().contains("not empty"), "{error}");
    assert_eq!(fs::read(&path).unwrap(), b"mine");

    fs::write(&path, b"").unwrap();
    for options in [
        fs::File::options().append(true),
        fs::File::options().append(true).read(true),
    ] {
        let error = zip_error(writer(open(options)));
        assert_eq!(error.code(), ErrorCode::InvalidArgument, "{error}");
        assert!(error.to_string().contains("opened to append"), "{error}");
    }
    let mut read_only = writer(open(fs::File::options().read(true))).unwrap();
    let data = Numbers(2).bytes(400_000);
    let error = zip_error(read_only.add("a", &data[..], &EntryOptions::default()));
    assert_eq!(error.code(), ErrorCode::Io, "{error}");
}

/// A clone has the same position as the file. The caller can move it, also in
/// the reader of an entry, and the ZIP is the same.
#[test]
fn a_caller_that_reads_from_the_file_changes_nothing() {
    struct Reading<'a>(&'a fs::File, &'a [u8]);
    impl Read for Reading<'_> {
        fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
            self.0.seek(SeekFrom::Start(3))?;
            let _ = self.0.read(&mut [0; 10])?;
            self.1.read(buffer)
        }
    }
    let stored = EntryOptions::default().with_method(ZipMethod::Stored);
    let entries = [
        ("one", Numbers(1).bytes(300_000)),
        ("two", Numbers(2).bytes(300_000)),
        ("three", Numbers(3).bytes(10)),
    ];
    let write = |file: &fs::File, clone: Option<&fs::File>| {
        let mut zip = file_writer(file);
        for (name, data) in &entries {
            match clone {
                Some(mut clone) => {
                    clone.seek(SeekFrom::Start(0)).unwrap();
                    let _ = clone.read(&mut [0; 10]).unwrap();
                    zip.add(name, Reading(clone, data), &stored).unwrap();
                }
                None => drop(zip.add(name, &data[..], &stored).unwrap()),
            }
        }
        zip.finish().unwrap();
    };
    let mut plain = tempfile::tempfile().unwrap();
    write(&plain, None);
    let mut read = tempfile::tempfile().unwrap();
    let clone = read.try_clone().unwrap();
    write(&read, Some(&clone));
    let bytes = contents(&mut read);
    assert_eq!(read_back(&bytes, None).len(), 3);
    assert!(bytes == contents(&mut plain));
}

/// What something else writes over an entry does not become a ZIP that
/// `finish` calls good. A file that cannot be read is written all the same.
#[test]
fn a_file_that_something_else_wrote_to_is_not_called_a_zip() {
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join("a.zip");
    let stored = EntryOptions::default().with_method(ZipMethod::Stored);
    let data = Numbers(1).bytes(300_000);
    let write = |options: &mut fs::OpenOptions, at: Option<u64>| {
        let file = options.create(true).truncate(true).open(&path).unwrap();
        let mut other = file.try_clone().unwrap();
        let mut zip = file_writer(&file);
        for name in ["one", "two", "three"] {
            zip.add(name, &data[..], &stored).unwrap();
        }
        if let Some(at) = at {
            other.seek(SeekFrom::Start(at)).unwrap();
            other.write_all(b"mine").unwrap();
        }
        zip.finish()
    };
    let both = || {
        let mut options = fs::File::options();
        options.read(true).write(true);
        options
    };
    let length = write(&mut both(), None).unwrap().bytes_written;
    // The header of "one", and the header of "two" with the end of "one".
    let second = 30 + 3 + 20 + 300_000;
    for at in [0, 20, second - 4, second, length + 5] {
        let error = zip_error(write(&mut both(), Some(at)));
        assert_eq!(error.code(), ErrorCode::Io, "{at}");
        assert!(
            error.to_string().contains("something else wrote"),
            "{error}"
        );
    }
    let only_write = &mut fs::File::options();
    write(only_write.write(true), None).unwrap();
    assert_eq!(read_back(&fs::read(&path).unwrap(), None).len(), 3);
}

#[test]
fn an_entry_has_its_time_mode_and_comment() {
    let mut file = tempfile::tempfile().unwrap();
    let mut zip = file_writer(&file);
    let time = SystemTime::UNIX_EPOCH + Duration::from_secs(1_750_000_001);
    let options = EntryOptions::default()
        .with_modified(time)
        .with_unix_mode(0o750)
        .with_comment("überprüft");
    zip.add("run.sh", &b"#!/bin/sh\n"[..], &options).unwrap();
    zip.finish().unwrap();
    let bytes = contents(&mut file);
    // The directory has one record, before the end record of 22 bytes.
    let start = bytes.len() - 22 - (46 + "run.sh".len() + 9 + "überprüft".len());
    let record = &bytes[start..];
    assert_eq!(record[..4], *b"PK\x01\x02");
    // Made by Unix, a regular file.
    assert_eq!(record[5], 3);
    let attributes = u32::from_le_bytes(record[38..42].try_into().unwrap());
    assert_eq!(attributes >> 16, 0o100_750);
    let extra = &record[46 + "run.sh".len()..];
    assert_eq!(extra[..5], *b"UT\x05\0\x01");
    assert_eq!(extra[5..9], 1_750_000_001_u32.to_le_bytes());
    assert!(extra[9..].starts_with("überprüft".as_bytes()));
}

#[test]
fn progress_counts_the_bytes_of_all_entries() {
    let seen = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
    let kept = std::sync::Arc::clone(&seen);
    let job = Job::new().with_progress(move |progress| kept.lock().unwrap().push(progress));
    let mut zip = ZipWriter::stream(io::sink(), &ZipOptions::default(), &job).unwrap();
    for name in ["a", "b"] {
        zip.add(name, io::repeat(5).take(1 << 20), &EntryOptions::default())
            .unwrap();
    }
    zip.finish().unwrap();
    let seen = seen.lock().unwrap();
    assert!(seen.iter().all(|progress| progress.phase == Phase::Writing));
    assert!(
        seen.windows(2)
            .all(|pair| pair[0].bytes_done <= pair[1].bytes_done)
    );
    let last = seen.last().unwrap();
    assert_eq!((last.bytes_done, last.entries_done), (2 << 20, 2));
}

/// A server keeps one for a request, and moves it between threads.
#[test]
fn a_writer_can_go_to_another_thread() {
    fn moves<T: Send>(_: &T) {}
    let mut file = tempfile::tempfile().unwrap();
    let mut zip = file_writer(&file);
    moves(&zip);
    zip.add("a", &b"a"[..], &EntryOptions::default()).unwrap();
    std::thread::spawn(move || {
        zip.add("b", &b"b"[..], &EntryOptions::default()).unwrap();
        zip.finish().unwrap();
    })
    .join()
    .unwrap();
    assert_eq!(read_back(&contents(&mut file), None).len(), 2);
}

/// More entries than the end record can count. The empty ones cost no time.
#[test]
fn more_entries_than_65535_need_zip64() {
    let mut file = tempfile::tempfile().unwrap();
    let mut zip = file_writer(&file);
    for index in 0..65_600_u32 {
        zip.add(&format!("{index}"), io::empty(), &EntryOptions::default())
            .unwrap();
    }
    assert_eq!(zip.finish().unwrap().entries, 65_600);
    let bytes = contents(&mut file);
    assert_eq!(bytes[bytes.len() - 42..][..4], *b"PK\x06\x07");
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join("a.zip");
    fs::write(&path, &bytes).unwrap();
    let job = Job::new();
    let archive = Archive::open(&path, &OpenOptions::default(), &job).unwrap();
    assert_eq!(archive.entries().len(), 65_600);
}
