//! Installers for the tests, one for each release of Inno Setup.
//!
//! `records.txt` has the records of the author's structure units, made by
//! `research/installer-fixtures/inno-records.py`. It does not come from the
//! reader's own description of the layouts, so each checks the other. The
//! order of the parts, the chunks and the keys follow the author's compiler.
use std::collections::HashMap;
use std::io::Write as _;

use sha1::Digest as _;

use crate::archive::package::inno_tools::{Arc4, XChaCha20, encode_calls, pbkdf2};

const TABLE: &str = include_str!("../../../../../../tests/fixtures/inno/records.txt");
/// The resource-only program of the 6.0.5 fixtures.
const PROGRAM: &[u8] = include_bytes!("../../../../../../tests/fixtures/inno/zip.bin");
const PROGRAM_BYTES: usize = 1024;
const LOADER: usize = 0x260;

#[derive(Clone, Copy)]
enum Width {
    Text,
    Ansi,
    Bytes(usize),
}

type Fields = Vec<(&'static str, Width)>;

/// The records of one release.
pub(super) struct Records {
    unicode: bool,
    fields: HashMap<&'static str, Fields>,
    bits: HashMap<&'static str, HashMap<&'static str, usize>>,
}

pub(super) enum Value {
    Text(String),
    Raw(Vec<u8>),
    Number(u64),
}

impl From<&str> for Value {
    fn from(text: &str) -> Self {
        Self::Text(text.into())
    }
}
impl From<u64> for Value {
    fn from(number: u64) -> Self {
        Self::Number(number)
    }
}
impl From<Vec<u8>> for Value {
    fn from(bytes: Vec<u8>) -> Self {
        Self::Raw(bytes)
    }
}

fn text(text: &str, unicode: bool) -> Vec<u8> {
    if unicode {
        text.encode_utf16().flat_map(u16::to_le_bytes).collect()
    } else {
        encoding_rs::WINDOWS_1252.encode(text).0.into_owned()
    }
}

fn blob(out: &mut Vec<u8>, bytes: &[u8]) {
    out.extend((bytes.len() as u32).to_le_bytes());
    out.extend(bytes);
}

impl Records {
    fn of(id: &str, unicode: bool) -> Self {
        let name = if unicode {
            id.to_owned()
        } else {
            format!("{id} ANSI")
        };
        let mut records = Self {
            unicode,
            fields: HashMap::new(),
            bits: HashMap::new(),
        };
        records.load(&name);
        records
    }

    /// Read a section after the one it is a change of.
    fn load(&mut self, name: &str) {
        let mut lines = TABLE.lines();
        let head = lines
            .by_ref()
            .filter_map(|line| line.strip_prefix('[')?.strip_suffix(']'))
            .find(|head| head.split(" < ").next() == Some(name))
            .unwrap_or_else(|| panic!("no records of {name}"));
        if let Some((_, parent)) = head.split_once(" < ") {
            self.load(parent);
        }
        for line in lines.take_while(|line| !line.starts_with('[')) {
            let mut words = line.split(' ');
            let record = words.next().unwrap();
            if record.ends_with("Bits") {
                let bits = words.map(|word| {
                    let (name, number) = word.split_once('=').unwrap();
                    (name, number.parse().unwrap())
                });
                self.bits.insert(record, bits.collect());
            } else {
                self.fields.insert(record, words.flat_map(field).collect());
            }
        }
    }

    fn has(&self, record: &str, name: &str) -> bool {
        let fields = self.fields.get(record);
        fields.is_some_and(|fields| fields.iter().any(|(known, _)| *known == name))
    }

    pub(super) fn bit(&self, record: &str, name: &str) -> Option<usize> {
        self.bits[record].get(name).copied()
    }

    fn options(&self, record: &str, names: &[&str]) -> Vec<u8> {
        let mut bytes = vec![0; 8];
        for name in names {
            let bit = self
                .bit(record, name)
                .unwrap_or_else(|| panic!("no {name}"));
            bytes[bit / 8] |= 1 << (bit % 8);
        }
        bytes
    }

    /// Write a record. Fields without a value are empty strings and `fill`.
    fn write(&self, out: &mut Vec<u8>, record: &str, fill: u8, values: Vec<(&'static str, Value)>) {
        let mut values: HashMap<_, _> = values.into_iter().collect();
        for (name, width) in &self.fields[record] {
            let value = values.remove(name).filter(|_| !name.is_empty());
            match (*width, value) {
                (Width::Text, Some(Value::Text(value))) => blob(out, &text(&value, self.unicode)),
                (Width::Text | Width::Ansi, Some(Value::Raw(bytes))) => blob(out, &bytes),
                (Width::Text | Width::Ansi, None) => blob(out, b""),
                (Width::Bytes(width), Some(Value::Number(number))) => {
                    let bytes = number.to_le_bytes();
                    out.extend(&bytes[..width.min(8)]);
                }
                (Width::Bytes(width), Some(Value::Raw(mut bytes))) => {
                    bytes.resize(width, 0);
                    out.extend(bytes);
                }
                (Width::Bytes(width), None) => out.resize(out.len() + width, fill),
                _ => panic!("{record}.{name} has a value of another kind"),
            }
        }
        let left: Vec<_> = values.keys().collect();
        assert!(left.is_empty(), "{record} has no {left:?}");
    }
}

/// `Name:s`, `Name:a` and `Name:4`, or `9s`, `2a` and `+12` without a name.
fn field(word: &'static str) -> Fields {
    if let Some((name, width)) = word.split_once(':') {
        let width = match width {
            "s" => Width::Text,
            "a" => Width::Ansi,
            bytes => Width::Bytes(bytes.parse().unwrap()),
        };
        return vec![(name, width)];
    }
    if let Some(bytes) = word.strip_prefix('+') {
        return vec![("", Width::Bytes(bytes.parse().unwrap()))];
    }
    let (count, kind) = word.split_at(word.len() - 1);
    let width = if kind == "s" {
        Width::Text
    } else {
        Width::Ansi
    };
    vec![("", width); count.parse().unwrap()]
}

/// Where a file's data is.
pub(super) enum Stored {
    /// In this chunk, after the files before it there.
    Chunk(usize),
    /// Where the data of an earlier file is.
    Same(usize),
    /// In no part of the installer.
    Nowhere,
}

pub(super) struct Source {
    pub destination: Value,
    pub data: Vec<u8>,
    pub stored: Stored,
    /// Values of the file record.
    pub fields: Vec<(&'static str, Value)>,
    pub options: Vec<&'static str>,
    pub calls: bool,
    /// A `FILETIME`, and whether it is in UTC.
    pub time: (u64, bool),
    pub version: Option<(u32, u32)>,
}

/// 2026-01-16 12:30:00.
pub(super) const TIME: u64 = (1_768_566_600 + 11_644_473_600) * 10_000_000;

impl Source {
    pub(super) fn new(destination: &str, data: impl Into<Vec<u8>>, chunk: usize) -> Self {
        Self {
            destination: destination.into(),
            data: data.into(),
            stored: Stored::Chunk(chunk),
            fields: Vec::new(),
            options: Vec::new(),
            calls: false,
            time: (TIME, true),
            version: None,
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum Secret {
    /// Setup asks for the password and does not encrypt.
    Asked,
    Files,
    Everything,
}

pub(super) const STORED: u8 = 0;
pub(super) const ZIP: u8 = 1;
pub(super) const BZIP: u8 = 2;
pub(super) const LZMA: u8 = 3;
pub(super) const LZMA2: u8 = 4;

pub(super) struct Installer {
    pub id: &'static str,
    pub unicode: bool,
    pub codec: u8,
    pub dictionary: u32,
    pub files: Vec<Source>,
    pub password: Option<(&'static str, Secret)>,
    /// Chunks that are not encrypted when the others are.
    pub open_chunks: Vec<usize>,
    /// The most bytes of a data file, and how many each disk has.
    pub slices: Option<(usize, u32)>,
    /// Two records of every other kind.
    pub others: bool,
    pub script: bool,
    /// The bytes of fields that the tests do not use.
    pub fill: u8,
    /// The tables are compressed.
    pub packed: bool,
    /// 5.5.7 with the lists of images that 5.6 has.
    pub image_lists: bool,
    /// What comes after the last record besides what is due.
    pub extra: Vec<u8>,
    pub lead_bytes: Vec<u8>,
    /// The numbers and code pages of the languages, in place of those that
    /// `others` makes.
    pub languages: Vec<(u64, u64)>,
    /// The first Windows version that setup runs on. The compiler writes it
    /// into each entry that names no other one.
    pub windows: [u8; 10],
}

pub(super) struct Made {
    pub program: Vec<u8>,
    pub slices: Vec<Vec<u8>>,
}

fn release(id: &str) -> Vec<u32> {
    id.split('.').map(|part| part.parse().unwrap()).collect()
}

/// The data of the installer, in one piece or in data files.
struct Output {
    files: Vec<Vec<u8>>,
    header: usize,
    limit: Option<usize>,
}

impl Output {
    fn new(limit: Option<usize>, header: usize) -> Self {
        let first = if limit.is_some() { header } else { 0 };
        Self {
            files: vec![vec![0; first]],
            header,
            limit,
        }
    }
    fn left(&self) -> usize {
        self.limit
            .map_or(usize::MAX, |limit| limit - self.files.last().unwrap().len())
    }
    fn next(&mut self) {
        self.files.push(vec![0; self.header]);
    }
    /// The place of a chunk that starts here.
    fn begin(&mut self, front: usize) -> (usize, usize) {
        if self.left() < front + 1 {
            self.next();
        }
        (self.files.len() - 1, self.files.last().unwrap().len())
    }
    fn write(&mut self, mut bytes: &[u8]) {
        while !bytes.is_empty() {
            if self.left() == 0 {
                self.next();
            }
            let (now, later) = bytes.split_at(bytes.len().min(self.left()));
            self.files.last_mut().unwrap().extend(now);
            bytes = later;
        }
    }
}

fn lzma(data: &[u8], dictionary: u32) -> Vec<u8> {
    let mut options = lzma_rust2::LzmaOptions::with_preset(1);
    options.dict_size = dictionary;
    let mut stream = Vec::new();
    let mut encoder = lzma_rust2::LzmaWriter::new(&mut stream, &options, true, true, None).unwrap();
    encoder.write_all(data).unwrap();
    encoder.finish().unwrap();
    stream.drain(5..13);
    stream
}

fn compress(data: &[u8], codec: u8, dictionary: u32) -> Vec<u8> {
    match codec {
        STORED => data.to_vec(),
        ZIP => {
            let level = flate2::Compression::default();
            let mut encoder = flate2::write::ZlibEncoder::new(Vec::new(), level);
            encoder.write_all(data).unwrap();
            encoder.finish().unwrap()
        }
        BZIP => {
            let level = bzip2::Compression::best();
            let mut encoder = bzip2::write::BzEncoder::new(Vec::new(), level);
            encoder.write_all(data).unwrap();
            encoder.finish().unwrap()
        }
        LZMA => lzma(data, dictionary),
        LZMA2 => {
            // The first property byte whose dictionary is large enough.
            let size = |byte: u8| u64::from(2 | byte & 1) << (byte / 2 + 11);
            let property = (0..40)
                .find(|byte| size(*byte) >= u64::from(dictionary))
                .unwrap();
            let options = lzma_rust2::Lzma2Options {
                lzma_options: lzma_rust2::LzmaOptions::with_preset(1),
                ..Default::default()
            };
            let mut encoder = lzma_rust2::Lzma2Writer::new(vec![property], options);
            encoder.write_all(data).unwrap();
            encoder.finish().unwrap()
        }
        _ => panic!("unknown codec"),
    }
}

/// The values in the header that a password is checked with, and the keys.
struct Lock {
    unicode: bool,
    text: Vec<u8>,
    derived: [u8; 32],
}

const SALT: [u8; 16] = *b"salt for a test!";
const NONCE: [u8; 24] = *b"base nonce, used for all";
const ITERATIONS: u32 = 7;

impl Lock {
    fn new(password: &str, unicode: bool) -> Self {
        let wide = text(password, true);
        let mut go = || Ok::<_, std::convert::Infallible>(());
        let Ok(derived) = pbkdf2(&wide, &SALT, ITERATIONS, &mut go);
        Self {
            unicode,
            text: text(password, unicode),
            derived: *derived,
        }
    }

    fn sha1(&self, parts: &[&[u8]]) -> Vec<u8> {
        assert!(self.unicode || !self.text.is_empty());
        let mut hash = sha1::Sha1::new();
        for part in parts {
            hash.update(part);
        }
        hash.update(&self.text);
        hash.finalize().to_vec()
    }

    fn stream(&self, data: &mut [u8], start: u64, first: i32) {
        let mut nonce = NONCE;
        let start = u64::from_le_bytes(nonce[..8].try_into().unwrap()) ^ start;
        nonce[..8].copy_from_slice(&start.to_le_bytes());
        let first = i32::from_le_bytes(nonce[8..12].try_into().unwrap()) ^ first;
        nonce[8..12].copy_from_slice(&first.to_le_bytes());
        XChaCha20::new(&self.derived, &nonce).apply(data);
    }

    fn test(&self) -> Vec<u8> {
        let mut test = [0; 4];
        self.stream(&mut test, 0, -1);
        test.to_vec()
    }
}

fn sealed(bytes: &[u8]) -> Vec<u8> {
    [&crc32fast::hash(bytes).to_le_bytes(), bytes].concat()
}

impl Installer {
    pub(super) fn new(id: &'static str, codec: u8, files: Vec<Source>) -> Self {
        Self {
            id,
            unicode: true,
            codec,
            dictionary: 1 << 20,
            files,
            password: None,
            open_chunks: Vec::new(),
            slices: None,
            others: false,
            script: false,
            fill: 0,
            packed: true,
            image_lists: false,
            extra: Vec::new(),
            lead_bytes: Vec::new(),
            languages: Vec::new(),
            windows: [0; 10],
        }
    }

    fn since(&self, id: &str) -> bool {
        release(self.id) >= release(id)
    }

    pub(super) fn records(&self) -> Records {
        Records::of(self.id, self.unicode)
    }

    fn encrypts(&self) -> bool {
        matches!(self.password, Some((_, Secret::Files | Secret::Everything)))
    }

    /// Write a table in checked packets, as `TCompressedBlockWriter` does.
    fn table(&self, data: &[u8], lock: Option<(&Lock, i32)>) -> Vec<u8> {
        let mut data = if self.packed {
            lzma(data, 1 << 20)
        } else {
            data.to_vec()
        };
        if let Some((lock, number)) = lock {
            lock.stream(&mut data, 0, number);
        }
        let packets: Vec<u8> = data.chunks(4096).flat_map(sealed).collect();
        let mut head = (packets.len() as u64).to_le_bytes()[..4].to_vec();
        if self.since("6.7.0") {
            head.extend([0; 4]);
        }
        head.push(u8::from(self.packed));
        [sealed(&head), packets].concat()
    }

    pub(super) fn make(&self) -> Made {
        let records = self.records();
        let lock = self
            .password
            .map(|(password, _)| Lock::new(password, self.unicode));
        let old_cipher = !self.since("6.4.0.1");
        let (signature, slice_header): (&[u8; 8], usize) = if self.since("6.5.2") {
            (b"idskb32\x1a", 16)
        } else {
            (b"idska32\x1a", 12)
        };

        // The chunks.
        let chunk_of = |file: &Source| match file.stored {
            Stored::Chunk(chunk) => Some(chunk),
            _ => None,
        };
        let chunks = self.files.iter().filter_map(chunk_of).max();
        let mut output = Output::new(self.slices.map(|(size, _)| size), slice_header);
        let mut locations = Vec::new();
        let mut location_of = vec![None; self.files.len()];
        let mut count = 0_u64;
        for chunk in 0..chunks.map_or(0, |last| last + 1) {
            let files: Vec<usize> = (0..self.files.len())
                .filter(|index| chunk_of(&self.files[*index]) == Some(chunk))
                .collect();
            let mut content = Vec::new();
            for index in &files {
                let file = &self.files[*index];
                if file.calls {
                    content.extend(encode_calls(&file.data));
                } else {
                    content.extend(&file.data);
                }
            }
            let mut data = compress(&content, self.codec, self.dictionary);
            let packed = data.len() as u64;
            let encrypted = self.encrypts() && !self.open_chunks.contains(&chunk);
            let salt = [chunk as u8 + 1; 8];
            let front = if encrypted && old_cipher { 12 } else { 4 };
            let (first, start) = output.begin(front);
            output.write(b"zlb\x1a");
            if let Some(lock) = lock.as_ref().filter(|_| encrypted) {
                if old_cipher {
                    output.write(&salt);
                    let mut cipher = Arc4::new(&lock.sha1(&[&salt]));
                    cipher.apply(&mut [0; 1000]);
                    cipher.apply(&mut data);
                } else {
                    lock.stream(&mut data, start as u64, first as i32);
                }
            }
            output.write(&data);
            let last = output.files.len() - 1;
            let mut offset = 0;
            for index in files {
                let file = &self.files[index];
                let size = file.data.len() as u64;
                let mut flags = Vec::new();
                for (set, name) in [
                    (file.version.is_some(), "VersionInfoValid"),
                    (file.time.1, "TimeStampInUTC"),
                    (file.calls, "CallInstructionOptimized"),
                    (encrypted, "ChunkEncrypted"),
                    (self.codec != STORED, "ChunkCompressed"),
                ] {
                    if set {
                        flags.push(name);
                    }
                }
                let (high, low) = file.version.unwrap_or_default();
                let digest = if old_cipher {
                    ("SHA1Sum", sha1::Sha1::digest(&file.data).to_vec().into())
                } else {
                    (
                        "SHA256Sum",
                        <sha2::Sha256 as sha2::Digest>::digest(&file.data)
                            .to_vec()
                            .into(),
                    )
                };
                let values = vec![
                    ("FirstSlice", (first as u64).into()),
                    ("LastSlice", (last as u64).into()),
                    ("StartOffset", (start as u64).into()),
                    ("ChunkSuboffset", offset.into()),
                    ("OriginalSize", size.into()),
                    ("ChunkCompressedSize", packed.into()),
                    digest,
                    ("TimeStamp", file.time.0.into()),
                    ("FileVersionMS", u64::from(high).into()),
                    ("FileVersionLS", u64::from(low).into()),
                    ("Flags", records.options("LocationBits", &flags).into()),
                ];
                records.write(&mut locations, "FileLocationEntry", 0, values);
                location_of[index] = Some(count);
                count += 1;
                offset += size;
            }
        }
        for index in 0..self.files.len() {
            if let Stored::Same(other) = self.files[index].stored {
                location_of[index] = location_of[other];
            }
        }

        let table = self.settings(&records, lock.as_ref(), &location_of, count);
        let everything = matches!(self.password, Some((_, Secret::Everything)));
        let whole = |number| lock.as_ref().filter(|_| everything).map(|l| (l, number));
        let mut id = format!("Inno Setup Setup Data ({})", self.id).into_bytes();
        if self.unicode && !self.since("6.3.0") {
            id.extend(b" (u)");
        }
        id.resize(64, 0);
        let mut tables = id;
        if self.since("6.5.0") {
            let usage = match self.password {
                Some((_, Secret::Files)) => 1,
                Some((_, Secret::Everything)) => 2,
                _ => 0,
            };
            let mut record = vec![usage];
            record.extend(self.derivation());
            record.extend(lock.as_ref().map_or(vec![0; 4], Lock::test));
            assert_eq!(record.len(), 49);
            tables.extend(sealed(&record));
        }
        tables.extend(self.table(&table, whole(-2)));
        tables.extend(self.table(&locations, whole(-3)));

        let mut slices = output.files;
        let data = if self.slices.is_none() {
            slices.pop().unwrap()
        } else {
            for slice in &mut slices {
                let length = (slice.len() as u64).to_le_bytes();
                slice[..8].copy_from_slice(signature);
                slice[8..slice_header].copy_from_slice(&length[..slice_header - 8]);
            }
            Vec::new()
        };
        let mut program = PROGRAM[..PROGRAM_BYTES].to_vec();
        let setup = PROGRAM_BYTES + data.len();
        let base = if self.slices.is_none() {
            PROGRAM_BYTES
        } else {
            0
        };
        let total = setup + tables.len();
        let mut loader = b"rDlPtS\xcd\xe6\xd7{\x0b*".to_vec();
        if self.since("6.5.0") {
            loader.extend(2_u32.to_le_bytes());
            for offset in [total, total] {
                loader.extend((offset as u64).to_le_bytes());
            }
            loader.extend([0; 8]);
            for offset in [setup, base] {
                loader.extend((offset as u64).to_le_bytes());
            }
            loader.extend([0; 4]);
            // The sizes of the resource, its folder and the section.
            program[0x24c] = 64;
            program[0x104] = 0xa0;
            program[0x178] = 0xa0;
        } else {
            for value in [1, total, total, 0, 0, setup, base] {
                loader.extend((value as u32).to_le_bytes());
            }
        }
        loader.extend(crc32fast::hash(&loader).to_le_bytes());
        program[LOADER..LOADER + loader.len()].copy_from_slice(&loader);
        program.extend(data);
        program.extend(tables);
        Made { program, slices }
    }

    fn derivation(&self) -> Vec<u8> {
        if self.password.is_none() {
            return vec![0; 44];
        }
        [&SALT[..], &ITERATIONS.to_le_bytes(), &NONCE].concat()
    }

    /// The first table: the header, the records and the images.
    fn settings(
        &self,
        records: &Records,
        lock: Option<&Lock>,
        locations: &[Option<u64>],
        location_count: u64,
    ) -> Vec<u8> {
        const SECTIONS: [(&str, &str); 17] = [
            ("NumLanguageEntries", "LanguageEntry"),
            ("NumCustomMessageEntries", "CustomMessageEntry"),
            ("NumPermissionEntries", "PermissionEntry"),
            ("NumTypeEntries", "TypeEntry"),
            ("NumComponentEntries", "ComponentEntry"),
            ("NumTaskEntries", "TaskEntry"),
            ("NumDirEntries", "DirEntry"),
            ("NumISSigKeyEntries", "ISSigKeyEntry"),
            ("NumFileEntries", "FileEntry"),
            ("NumFileLocationEntries", ""),
            ("NumIconEntries", "IconEntry"),
            ("NumIniEntries", "IniEntry"),
            ("NumRegistryEntries", "RegistryEntry"),
            ("NumInstallDeleteEntries", "DeleteEntry"),
            ("NumUninstallDeleteEntries", "DeleteEntry"),
            ("NumRunEntries", "RunEntry"),
            ("NumUninstallRunEntries", "RunEntry"),
        ];
        let sections = SECTIONS
            .into_iter()
            .filter(|(count, _)| records.has("Header", count));
        let others = if self.others { 2 } else { 0 };
        let mut options = Vec::new();
        if self.password.is_some() {
            options.push("shPassword");
        }
        if self.encrypts() && !self.since("6.5.0") {
            options.push("shEncryptionUsed");
        }
        let mut values = vec![
            ("AppName", "Field Guide".into()),
            ("AppVersion", "2.5".into()),
            (
                "SlicesPerDisk",
                self.slices.map_or(1, |(_, n)| u64::from(n)).into(),
            ),
            ("CompressMethod", u64::from(self.codec).into()),
            ("Options", records.options("HeaderBits", &options).into()),
            ("MinVersion", self.windows.to_vec().into()),
            ("OnlyBelowVersion", vec![0; 10].into()),
        ];
        if self.script {
            values.push(("CompiledCodeText", b"IFPS".to_vec().into()));
        }
        if !self.unicode {
            values.push(("LeadBytes", self.lead_bytes.clone().into()));
        }
        for (count, record) in sections.clone() {
            let number = match record {
                "" => location_count,
                "FileEntry" => self.files.len() as u64,
                "LanguageEntry" if !self.languages.is_empty() => self.languages.len() as u64,
                _ => others,
            };
            values.push((count, number.into()));
        }
        if records.has("Header", "PasswordHash") {
            let salt = &SALT[..8];
            let hash = lock.map_or(vec![0; 20], |l| l.sha1(&[b"PasswordCheckHash", salt]));
            values.push(("PasswordHash", hash.into()));
            values.push(("PasswordSalt", salt.to_vec().into()));
        }
        if records.has("Header", "PasswordTest") {
            let derivation = self.derivation();
            values.extend([
                ("PasswordTest", lock.map_or(vec![0; 4], Lock::test).into()),
                ("EncryptionKDFSalt", derivation[..16].to_vec().into()),
                (
                    "EncryptionKDFIterations",
                    derivation[16..20].to_vec().into(),
                ),
                ("EncryptionBaseNonce", derivation[20..].to_vec().into()),
            ]);
        }
        let library = records.has("Header", "SevenZipLibraryName") && self.others;
        if library {
            values.push(("SevenZipLibraryName", "is7z.dll".into()));
        }
        let mut out = Vec::new();
        records.write(&mut out, "Header", self.fill, values);
        for (_, record) in sections.filter(|(_, record)| !record.is_empty()) {
            if record == "FileEntry" {
                for (file, location) in self.files.iter().zip(locations) {
                    self.file(records, &mut out, file, *location);
                }
                continue;
            }
            if record == "LanguageEntry" && !self.languages.is_empty() {
                for (language, page) in &self.languages {
                    let mut values = vec![("LanguageID", (*language).into())];
                    if !self.unicode {
                        values.push(("LanguageCodePage", (*page).into()));
                    }
                    records.write(&mut out, record, self.fill, values);
                }
                continue;
            }
            for number in 0..others {
                let mut values = Vec::new();
                for name in ["Components", "Languages", "Check"] {
                    if records.has(record, name) {
                        values.push((name, format!("not {name}{number}").as_str().into()));
                    }
                }
                records.write(&mut out, record, self.fill, values);
            }
        }

        let lists = match () {
            () if self.since("6.7.0") => 6,
            () if self.since("6.6.0") => 4,
            () if self.since("6.0.0") || self.image_lists => 2,
            () => 0,
        };
        if lists == 0 {
            blob(&mut out, b"BM wizard");
            blob(&mut out, b"BM small");
        }
        for list in 0..lists {
            if list >= 2 && self.since("6.6.1") {
                out.extend((-1_i32).to_le_bytes());
                continue;
            }
            out.extend(2_u32.to_le_bytes());
            blob(&mut out, b"BM one");
            blob(&mut out, b"BM another");
        }
        if matches!(self.codec, ZIP | BZIP) {
            blob(&mut out, b"MZ decompressor");
        }
        if self.encrypts() && !self.since("6.4.0.1") {
            blob(&mut out, b"MZ decryptor");
        }
        if library {
            blob(&mut out, b"MZ 7-Zip");
        }
        out.extend(&self.extra);
        out
    }

    fn file(&self, records: &Records, out: &mut Vec<u8>, file: &Source, location: Option<u64>) {
        let copy = |value: &Value| match value {
            Value::Text(text) => Value::Text(text.clone()),
            Value::Raw(bytes) => Value::Raw(bytes.clone()),
            Value::Number(number) => Value::Number(*number),
        };
        let mut values = vec![
            ("DestName", copy(&file.destination)),
            ("LocationEntry", location.unwrap_or(u64::MAX).into()),
            ("Options", records.options("FileBits", &file.options).into()),
            ("FileType", 0.into()),
            ("MinVersion", self.windows.to_vec().into()),
            ("OnlyBelowVersion", vec![0; 10].into()),
        ];
        if location.is_none() {
            values.push(("SourceFilename", r"{src}\outside.txt".into()));
        }
        if records.has("FileEntry", "Bitness") {
            values.push(("Bitness", 0.into()));
        }
        for (name, value) in &file.fields {
            values.push((name, copy(value)));
        }
        records.write(out, "FileEntry", self.fill, values);
    }
}
