//! The objects of a PDF (ISO 32000-1, 7.5): the cross-reference tables and
//! streams of all updates, the objects at their offsets and in object
//! streams, and where the data of a stream is. The file is read in parts,
//! as it is needed. When the tables do not lead to the objects, one pass
//! over the file finds them.

use std::collections::hash_map::Entry;
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet, VecDeque};
use std::io::Read;
use std::ops::Deref;
use std::rc::Rc;

use super::crypt::{Cipher, Crypt, FileKey, Method};
use super::filters::{self, MOST_FILTERS, Packed};
use super::syntax::{
    Budget, Cursor, Dict, NULL, NUMBER, Problem, Reference, Value, is_space, quoted,
};
use crate::archive::provider::BudgetReader;
use crate::archive::{ArchiveError, ArchivePassword, PasswordEvidence};

/// What is read of the file at once.
const PAGE: usize = 64 * 1024;
/// Where the header has to be.
const EDGE: usize = 2048;
/// What the reader looks at to see that an object is a stream, in a file
/// without a table.
const SCANNED_VALUE: u64 = 64 * 1024;
/// The same after many objects that could not be read. For each byte of the
/// file, `SCAN_CREDIT` bytes of such objects are read in the longer way.
const SCANNED_START: u64 = 1024;
const SCAN_CREDIT: u64 = 16;
/// The start of an object is found when at least this much is together.
const OVERLAP: usize = 40;
/// Objects that are kept for the next use, and that are read ahead.
const KEPT_OBJECTS: u64 = 8 * 1024 * 1024;
/// References to references.
const MOST_STEPS: usize = 16;
const TABLE_ROW: u64 = 56;
/// What the place where an object starts takes.
const START: u64 = 16;
/// Where the header of an object is found, with room before it.
const HEADER: usize = 40;
/// Keys of a trailer that this reader does not know and that name an object.
const MOST_UNKNOWN: usize = 8;
/// Where the trailer of a table is that lost its keyword.
const TRAILER_ROOM: u64 = 64 * 1024;

/// What is kept of a trailer.
const TRAILER: [&str; 3] = ["Root", "Encrypt", "ID"];
/// The other keys that the trailer of a table or a cross-reference stream
/// has.
const TRAILER_OTHERS: [&str; 14] = [
    "Size",
    "Prev",
    "Info",
    "XRefStm",
    "Type",
    "Index",
    "W",
    "Length",
    "Filter",
    "DecodeParms",
    "DL",
    "DocChecksum",
    "AdditionalStreams",
    "AuthCode",
];
/// The parameters of filters that this reader uses, and those of images that
/// Info shows.
const PARAMETERS: [&str; 15] = [
    "Predictor",
    "Colors",
    "BitsPerComponent",
    "Columns",
    "EarlyChange",
    "Name",
    "K",
    "Rows",
    "EndOfLine",
    "EndOfBlock",
    "EncodedByteAlign",
    "BlackIs1",
    "DamagedRowsBeforeError",
    "ColorTransform",
    "JBIG2Globals",
];
/// The parts of the encryption record.
const ENCRYPTION: [&str; 15] = [
    "Filter",
    "V",
    "R",
    "Length",
    "P",
    "O",
    "U",
    "OE",
    "UE",
    "Perms",
    "CF",
    "StmF",
    "StrF",
    "EFF",
    "EncryptMetadata",
];
/// How the metadata of an object starts when it is not encrypted.
const OPEN_METADATA: &[u8; 9] = b"<?xpacket";

fn damaged(reason: impl Into<String>) -> ArchiveError {
    ArchiveError::InvalidArchive(reason.into())
}

/// Whether the error is about one object, so the others can be read.
pub(super) fn is_local(error: &ArchiveError) -> bool {
    matches!(
        error,
        ArchiveError::InvalidArchive(_) | ArchiveError::Unsupported(_)
    )
}

/// `None` for an error about one object.
pub(super) fn tolerate<T>(result: Result<T, ArchiveError>) -> Result<Option<T>, ArchiveError> {
    match result {
        Ok(value) => Ok(Some(value)),
        Err(error) if is_local(&error) => Ok(None),
        Err(error) => Err(error),
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum Place {
    Free,
    /// The table says that the object is there, and has no place for it.
    /// Some programs write that for objects that are free.
    Nowhere,
    /// At this offset, with this generation.
    At(u64, u16),
    /// In an object stream, at this index.
    In(u32, u32),
}

/// A value after its references: the one that has no reference, or the value
/// of an object, which is not copied.
pub(super) enum Found<'a> {
    Here(&'a Value),
    There(Rc<Object>),
}

impl Deref for Found<'_> {
    type Target = Value;

    fn deref(&self) -> &Value {
        match self {
            Self::Here(value) => value,
            Self::There(object) => &object.value,
        }
    }
}

#[derive(Debug)]
pub(super) struct Object {
    pub key: Reference,
    pub value: Value,
    /// Where the data of a stream starts.
    pub data: Option<u64>,
    /// What is wrong with its text, although there is a value.
    pub odd: Option<&'static str>,
    /// Where the value ends.
    end: u64,
}

impl Object {
    pub fn dict(&self) -> Option<&Dict> {
        self.value.dict()
    }
}

/// How the end of the data of a stream was found.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum Ending {
    /// The end mark is where the length says.
    Stated,
    /// The length is wrong or missing, and the data goes up to its end mark.
    Found,
    /// The same, but the end mark can be a part of the data, as in a PDF
    /// that is stored in this one.
    Unsure,
    /// There is no end mark.
    Missing,
}

/// What a stream is for, which decides how it is encrypted.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum Use {
    Any,
    Attachment,
    /// The metadata of the document itself.
    Metadata,
    OtherMetadata,
    /// Never encrypted.
    Table,
}

/// The filters that only images have.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum ImageCodec {
    Jpeg,
    Jpeg2000,
    Fax,
    Jbig2,
}

/// The first filter of a stream that only images have.
#[derive(Clone, Debug)]
pub(super) struct ImageFilter {
    pub codec: ImageCodec,
    pub parameters: Dict,
}

/// Where the content of a stream is.
#[derive(Debug)]
pub(super) struct Content {
    pub packed: Packed,
    pub image: Option<ImageFilter>,
    pub ending: Ending,
    /// The length that the document states.
    pub stated: Option<u64>,
    /// There is more than the end of a line between the data and its end
    /// mark.
    pub is_loose: bool,
}

/// Where the data of a stream is.
struct Located {
    at: u64,
    length: u64,
    ending: Ending,
    stated: Option<u64>,
    is_loose: bool,
}

impl Content {
    /// Why data that nothing else checks can be cut or too long.
    pub fn doubt(&self) -> Option<String> {
        if !self.packed.filters.is_empty() {
            return None;
        }
        match (self.ending, self.stated) {
            (Ending::Stated, _) => None,
            (Ending::Missing, _) => Some("the end of its data is missing".into()),
            (Ending::Unsure, _) => Some("the document does not say where its data ends".into()),
            (Ending::Found, Some(stated)) if stated > self.packed.length => Some(format!(
                "the document gives its data {stated} bytes, and only {} are there",
                self.packed.length
            )),
            (Ending::Found, _) => None,
        }
    }
}

#[derive(Debug)]
pub(super) struct ObjectStream {
    data: Vec<u8>,
    /// The number of each object and where it is in `data`.
    objects: Vec<(u32, usize)>,
    /// The indexes of the objects, in the order of their numbers.
    by_number: Vec<u32>,
    /// Where the objects start, in order.
    starts: Vec<usize>,
    whole: bool,
}

/// The file, of which a part is in memory.
struct Source {
    reader: BudgetReader,
    held: Vec<u8>,
    at: u64,
}

impl Source {
    /// The bytes from `at` on: at least `want` of them, fewer only when the
    /// file ends.
    fn window(&mut self, at: u64, want: usize) -> Result<&[u8], ArchiveError> {
        let left = self.reader.len().saturating_sub(at);
        let left = usize::try_from(left).unwrap_or(usize::MAX);
        let want = want.min(left);
        let inside = at
            .checked_sub(self.at)
            .and_then(|skip| usize::try_from(skip).ok())
            .filter(|skip| skip.saturating_add(want) <= self.held.len());
        let start = match inside {
            Some(start) => start,
            None => {
                let mut held = std::mem::take(&mut self.held);
                held.clear();
                held.shrink_to(1024 * 1024);
                let size = want.max(PAGE).min(left);
                held.try_reserve(size)
                    .map_err(|_| ArchiveError::LimitExceeded("memory for a PDF object".into()))?;
                held.resize(size, 0);
                self.reader.read_at(at, &mut held)?;
                (self.held, self.at) = (held, at);
                0
            }
        };
        Ok(&self.held[start..])
    }

    /// Fill `bytes` with the bytes at `at` and give how many there are. The
    /// part in memory stays.
    fn peek(&mut self, at: u64, bytes: &mut [u8]) -> Result<usize, ArchiveError> {
        let left = self.reader.len().saturating_sub(at);
        let count = usize::try_from(left).unwrap_or(usize::MAX).min(bytes.len());
        let bytes = &mut bytes[..count];
        let held = at
            .checked_sub(self.at)
            .and_then(|skip| usize::try_from(skip).ok())
            .and_then(|skip| self.held.get(skip..skip.checked_add(count)?));
        match held {
            Some(held) => bytes.copy_from_slice(held),
            None => self.reader.read_at(at, bytes)?,
        }
        Ok(count)
    }
}

/// An object that the pass over the file found.
#[derive(Clone, Copy)]
struct Scanned {
    number: u32,
    generation: u16,
    at: u64,
    kind: Kind,
}

#[derive(Clone, Copy, Eq, PartialEq)]
enum Kind {
    Plain,
    Catalog,
    Container,
    /// Its value cannot be read.
    Broken,
}

/// What the pass over the file found, in the order of the file.
#[derive(Default)]
struct Scan {
    objects: Vec<Scanned>,
    trailers: Vec<(u64, Dict)>,
    /// Streams whose length is another object: where the data starts, the
    /// object with the length, and the stream.
    lengths: Vec<(u64, u32, Scanned)>,
    /// The encryption records, and where they are.
    encryption: Vec<(u64, u32)>,
    /// Streams that go on after the end of the file.
    overrun: Vec<Overrun>,
    /// Where the last object ends.
    end: u64,
}

/// A stream that goes on after the end of the file, if its length is right.
#[derive(Clone, Copy)]
struct Overrun {
    number: u32,
    at: u64,
    /// The objects after its start are in its data.
    has_objects: bool,
}

/// What comes after the last table of the document.
enum Rest {
    Nothing,
    /// Not even the mark of the end.
    NoMark,
    /// Bytes from here on that are no part of a document.
    Other(u64),
    Objects,
}

pub(super) struct Document {
    source: Source,
    pub budget: Budget,
    table: HashMap<u32, Place>,
    /// Where objects start, as the table says. An object ends before the
    /// next one.
    starts: BTreeSet<u64>,
    /// Rows for free objects that say what the row of an object in an object
    /// stream says: the number, the stream and the index.
    doubtful: Vec<(u32, u32, u32)>,
    /// The parts of the newest trailer that has them.
    trailer: Vec<(&'static str, Value)>,
    /// The catalog of a trailer that has it in itself.
    direct_root: Option<Rc<Object>>,
    /// Objects that a trailer names under a key that this reader does not
    /// know.
    unknown: Vec<Reference>,
    /// The offsets of the document count from here.
    base: u64,
    /// Where the last `startxref` of the file is.
    mark: Option<u64>,
    pub crypt: Option<Crypt>,
    /// `None` while the document needs a password for some of its data.
    pub key: Option<FileKey>,
    encrypt_object: Option<u32>,
    objects: HashMap<u32, (Rc<Object>, u64)>,
    object_order: VecDeque<u32>,
    objects_held: u64,
    /// Object streams that could not be read, so that nobody tries again
    /// for each object of them.
    broken: HashMap<u32, String>,
    /// Object streams of which only a part could be read.
    pub partial: BTreeMap<u32, String>,
    /// An object stream is being read. No other one is read for it.
    unpacking: bool,
    /// Object streams that the pass over the file found and that cannot be
    /// read. No table says which objects are in them.
    unread: BTreeMap<u32, String>,
    /// Objects that are not where the table says, and numbers in references
    /// that no table has.
    lost: HashSet<u32>,
    /// Objects that are not where the table says, and nowhere else.
    pub absent: HashSet<u32>,
    /// Objects whose newest version cannot be read. An older one is used.
    pub outdated: Vec<(u32, u64)>,
    scanned: bool,
    /// How many tables the document has: one more than its updates.
    pub tables: u64,
    /// Why the tables could not be read.
    pub repaired: Option<String>,
    /// Why files can be missing at the end of the document.
    pub cut: Option<String>,
    /// Bytes after the document that are no part of it: where they start and
    /// how many they are.
    pub after: Option<(u64, u64)>,
    /// The mark of the end is missing, and nothing else.
    pub is_unmarked: bool,
    /// How many objects were not where the tables say, and were found.
    pub mended: usize,
    pub version: String,
}

impl Document {
    pub fn open(
        reader: BudgetReader,
        budget: Budget,
        password: Option<&ArchivePassword>,
    ) -> Result<Self, ArchiveError> {
        let mut document = Self {
            source: Source {
                reader,
                held: Vec::new(),
                at: 0,
            },
            budget,
            table: HashMap::new(),
            starts: BTreeSet::new(),
            doubtful: Vec::new(),
            trailer: Vec::new(),
            direct_root: None,
            unknown: Vec::new(),
            base: 0,
            mark: None,
            crypt: None,
            key: None,
            encrypt_object: None,
            objects: HashMap::new(),
            object_order: VecDeque::new(),
            objects_held: 0,
            broken: HashMap::new(),
            partial: BTreeMap::new(),
            unpacking: false,
            unread: BTreeMap::new(),
            lost: HashSet::new(),
            absent: HashSet::new(),
            outdated: Vec::new(),
            scanned: false,
            tables: 0,
            repaired: None,
            cut: None,
            after: None,
            is_unmarked: false,
            mended: 0,
            version: String::new(),
        };
        let header = document.header()?;
        let start = document.last_table()?;
        let mut result = match start {
            Some(start) => document.read_tables(start),
            None => Err(damaged("the PDF does not say where its table is")),
        };
        if let Some(start) = start.filter(|_| header > 0)
            && result.as_ref().is_err_and(is_local)
        {
            document.forget_tables();
            document.base = header;
            result = document.read_tables(start);
        }
        let mut scan = None;
        if let Err(error) = result {
            let (ArchiveError::InvalidArchive(reason) | ArchiveError::Unsupported(reason)) = error
            else {
                return Err(error);
            };
            document.forget_tables();
            document.base = 0;
            document.repaired = Some(reason);
            scan = Some(document.scan()?);
        }
        let mut encryption = None;
        if let Some(scan) = &scan {
            encryption = document.enter_scan(scan)?;
            document.find_cut(header, scan)?;
        }
        document.order()?;
        document.set_crypt(password, encryption)?;
        if let Some(scan) = &scan {
            document.enter_containers(scan)?;
            document.order()?;
        }
        if document.table.is_empty() {
            return Err(damaged("the PDF has no object that ArcForge can read"));
        }
        Ok(document)
    }

    /// Where the document starts. Some files have something before it.
    fn header(&mut self) -> Result<u64, ArchiveError> {
        let start = self.source.window(0, EDGE)?;
        let start = &start[..start.len().min(EDGE)];
        let at = start
            .windows(5)
            .position(|bytes| bytes == b"%PDF-")
            .ok_or_else(|| ArchiveError::Unsupported("PDF header required.".into()))?;
        self.version = start[at + 5..]
            .iter()
            .take_while(|byte| byte.is_ascii_digit() || **byte == b'.')
            .take(8)
            .map(|&byte| char::from(byte))
            .collect();
        Ok(at as u64)
    }

    fn len(&self) -> u64 {
        self.source.reader.len()
    }

    pub fn bytes_read(&self) -> u64 {
        self.source.reader.bytes_read()
    }

    // The tables.

    fn forget_tables(&mut self) {
        self.budget.give_back(
            self.table.len() as u64 * TABLE_ROW
                + self.starts.len() as u64 * START
                + self.doubtful.len() as u64 * NUMBER,
        );
        self.table = HashMap::new();
        self.starts = BTreeSet::new();
        self.doubtful = Vec::new();
        self.mended = 0;
        self.trailer = Vec::new();
        self.direct_root = None;
        self.unknown = Vec::new();
        self.tables = 0;
        self.forget_objects();
    }

    fn forget_objects(&mut self) {
        self.budget.give_back(self.objects_held);
        self.objects_held = 0;
        self.objects.clear();
        self.object_order.clear();
        self.budget.forget_streams();
        self.broken.clear();
        self.partial.clear();
        self.lost.clear();
    }

    /// Read one token at `at` and go past it.
    fn token<T>(
        &mut self,
        at: &mut u64,
        read: impl Fn(&mut Cursor<'_>) -> Result<T, Problem>,
    ) -> Result<T, ArchiveError> {
        for want in [64, PAGE] {
            let left = self.len().saturating_sub(*at);
            let window = self.source.window(*at, want)?;
            let last = window.len() as u64 == left;
            let mut cursor = Cursor::new(window, last);
            match read(&mut cursor) {
                Err(Problem::Short) if !last => {}
                result => {
                    *at += (window.len() - cursor.rest.len()) as u64;
                    return Ok(result?);
                }
            }
        }
        Err(damaged("the cross-reference table of the PDF is damaged"))
    }

    /// The offset that the end of the document gives for its last table. It
    /// is `None` when the end is missing, and `cut` and `after` say what else
    /// is there.
    fn last_table(&mut self) -> Result<Option<u64>, ArchiveError> {
        let mark = b"startxref";
        let mut end = self.len();
        let mut found = None;
        while end > 0 && found.is_none() {
            let start = end.saturating_sub(PAGE as u64);
            let window = self.source.window(start, (end - start) as usize)?;
            let window = &window[..(end - start) as usize];
            found = window
                .windows(mark.len())
                .rposition(|bytes| bytes == mark)
                .map(|at| start + (at + mark.len()) as u64);
            // The mark can be on both sides of the start.
            end = if start == 0 {
                0
            } else {
                start + mark.len() as u64 - 1
            };
        }
        let Some(mut at) = found else {
            return Ok(None);
        };
        self.mark = Some(at - mark.len() as u64);
        let start = tolerate(self.token(&mut at, |cursor| cursor.count()))?;
        match self.rest(at)? {
            Rest::Nothing => {}
            Rest::NoMark => self.is_unmarked = true,
            Rest::Other(from) => {
                self.after = start.map(|_| (from, self.len() - from));
            }
            Rest::Objects => {
                self.cut = Some(
                    "the last change of the document ends without its table, so files of it can be missing"
                        .into(),
                );
                return Ok(None);
            }
        }
        Ok(start)
    }

    /// Look at what follows the offset of the last table.
    fn rest(&mut self, mut at: u64) -> Result<Rest, ArchiveError> {
        let mut start = [0; 64];
        let count = self.source.peek(at, &mut start)?;
        let spaces = start[..count]
            .iter()
            .take_while(|&&byte| is_space(byte))
            .count();
        let has_mark = start[spaces..count].starts_with(b"%%EOF");
        if has_mark {
            at += spaces as u64 + 5;
        }
        // Programs and media fill the end of a file with these.
        let is_padding = |byte: u8| is_space(byte) || byte == 0x1a;
        let length = self.len();
        let mut other = None;
        while at < length {
            let window = self.source.window(at, 256)?;
            let first = window.iter().position(|&byte| !is_padding(byte));
            if other.is_none() {
                other = first.map(|first| at + first as u64);
            }
            if other.is_some() && matches!(next_mark(window), Some(Mark::Object { .. })) {
                return Ok(Rest::Objects);
            }
            let size = window.len() as u64;
            if at + size >= length {
                break;
            }
            at += if other.is_some() && size > OVERLAP as u64 {
                size - OVERLAP as u64
            } else {
                size
            };
        }
        let Some(from) = other else {
            return Ok(if has_mark {
                Rest::Nothing
            } else {
                Rest::NoMark
            });
        };
        // The file can end inside the header of the next object. A number on
        // a line of its own is none.
        let count = self.source.peek(from, &mut start)?;
        let start = &start[..count];
        let is_line = start.trim_ascii().iter().all(u8::is_ascii_digit)
            && start.iter().any(|byte| matches!(byte, b'\r' | b'\n'));
        if count < HEADER && !is_line && is_header_start(start) {
            return Ok(Rest::Objects);
        }
        Ok(Rest::Other(from))
    }

    fn read_tables(&mut self, start: u64) -> Result<(), ArchiveError> {
        let mut todo = vec![start];
        let mut seen = HashSet::new();
        while let Some(start) = todo.pop() {
            if !seen.insert(start) {
                continue;
            }
            self.budget.take(TABLE_ROW)?;
            let mut freed = Vec::new();
            let (before, hybrid) = self.enter_table(start, &mut freed)?;
            todo.extend(before);
            if let Some(start) = hybrid
                && seen.insert(start)
            {
                // The table says for old readers that the objects in this
                // stream are free.
                for number in &freed {
                    self.table.remove(number);
                }
                self.budget.give_back(freed.len() as u64 * TABLE_ROW);
                let (before, _) = self.enter_table(start, &mut Vec::new())?;
                todo.extend(before);
                for number in freed {
                    Self::enter(&mut self.table, &mut self.budget, number, Place::Free)?;
                }
            }
        }
        if self.trailer.iter().all(|(key, _)| *key != "Root") {
            return Err(damaged("the PDF does not say where its catalog is"));
        }
        Ok(())
    }

    /// Add the table at `start` to the ones that were read. Gives the places
    /// of the table before it and of the stream that adds to it. `freed` gets
    /// the numbers that only this table has, as free ones.
    fn enter_table(
        &mut self,
        start: u64,
        freed: &mut Vec<u32>,
    ) -> Result<(Option<u64>, Option<u64>), ArchiveError> {
        let length = self.len();
        let at = start
            .checked_add(self.base)
            .filter(|&at| at < length)
            .ok_or_else(|| damaged("a cross-reference table of the PDF is outside the file"))?;
        let held = self.budget.held();
        let rows = self.table.len() as u64;
        let trailer = self.read_table(at, freed)?;
        // The trailer goes away. The rows stay.
        let rows = self.table.len() as u64 - rows;
        self.budget
            .back_to(held + rows * TABLE_ROW + self.doubtful.len() as u64 * NUMBER);
        self.keep_trailer(&trailer)?;
        self.tables += 1;
        let place = |key: &str| match trailer.get(key).and_then(Value::integer) {
            Some(place) if place >= 0 => Ok(Some(place as u64)),
            None if !trailer.names(key) => Ok(None),
            _ => Err(damaged(format!(
                "the trailer of the PDF has no place for the table under {key}"
            ))),
        };
        let places = (place("Prev")?, place("XRefStm")?);
        for (key, value) in trailer.iter() {
            if !is_trailer_key(key) && *value == Value::Null {
                return Err(damaged(format!(
                    "the trailer of the PDF has nothing under the unknown key “{}”",
                    quoted(key)
                )));
            }
            if !is_trailer_key(key)
                && let Some(place) = value.integer().and_then(|place| place.try_into().ok())
                && self.is_table(place)?
            {
                return Err(damaged(format!(
                    "the trailer of the PDF names a table under the unknown key “{}”",
                    quoted(key)
                )));
            }
        }
        Ok(places)
    }

    /// Whether there is a cross-reference table or stream at this offset.
    fn is_table(&mut self, place: u64) -> Result<bool, ArchiveError> {
        let Some(at) = self.base.checked_add(place).filter(|&at| at < self.len()) else {
            return Ok(false);
        };
        let mut start = [0; HEADER];
        let count = self.source.peek(at, &mut start)?;
        let mut start = Cursor::new(&start[..count], true);
        if start.takes(b"xref") {
            return Ok(true);
        }
        if object_key(&mut start).is_err() {
            return Ok(false);
        }
        let held = self.budget.held();
        let object = self.parse(at, at.saturating_add(SCANNED_VALUE), None);
        self.budget.back_to(held);
        let object = tolerate(object.map_err(ArchiveError::from))?;
        Ok(object.is_some_and(|object| object.dict().is_some_and(|dict| dict.is("Type", "XRef"))))
    }

    /// Keep what a newer trailer does not have.
    fn keep_trailer(&mut self, trailer: &Dict) -> Result<(), ArchiveError> {
        for key in TRAILER {
            if let Some(value) = trailer.get(key)
                && self.trailer.iter().all(|(found, _)| *found != key)
            {
                self.trailer.push((key, self.budget.copy(value)?));
            }
        }
        for (key, value) in trailer.iter() {
            if self.unknown.len() < MOST_UNKNOWN
                && let Some(reference) = value.reference()
                && !is_trailer_key(key)
            {
                self.unknown.push(reference);
            }
        }
        Ok(())
    }

    /// Take a part out of the trailer.
    fn take_trailer(&mut self, key: &str) -> Value {
        let found = self.trailer.iter_mut().find(|(found, _)| *found == key);
        found.map_or(Value::Null, |(_, value)| std::mem::take(value))
    }

    pub fn root_place(&self) -> Option<Reference> {
        let (_, root) = self.trailer.iter().find(|(key, _)| *key == "Root")?;
        root.reference()
    }

    /// The catalog of the document, or null.
    pub fn root(&mut self) -> Result<Found<'static>, ArchiveError> {
        if let Some(root) = self.root_place() {
            return Ok(match self.follow(root)? {
                Some(object) => Found::There(object),
                None => Found::Here(&NULL),
            });
        }
        if self.direct_root.is_none() {
            let value = self.take_trailer("Root");
            self.direct_root = Some(Rc::new(Object {
                key: (0, 0),
                value,
                data: None,
                odd: None,
                end: 0,
            }));
        }
        Ok(match &self.direct_root {
            Some(root) => Found::There(Rc::clone(root)),
            None => Found::Here(&NULL),
        })
    }

    /// Whether the header of an object with this number and generation is at
    /// `at`.
    fn starts_object(&mut self, at: u64, key: Reference) -> Result<bool, ArchiveError> {
        let mut start = [0; HEADER];
        let count = self.source.peek(at, &mut start)?;
        let found = object_key(&mut Cursor::new(&start[..count], true));
        Ok(found.is_ok_and(|found| found == key))
    }

    /// The row says that the object is free, and gives its place. In a row
    /// that is right, that is the number of the next free object.
    fn is_misread(&mut self, number: u32, at: u64, generation: u16) -> Result<bool, ArchiveError> {
        Ok(at > 0
            && self.table.get(&number) == Some(&Place::Free)
            && self.starts_object(at, (number, generation))?)
    }

    /// Add a row to the table. Whether no newer table has it.
    fn enter(
        table: &mut HashMap<u32, Place>,
        budget: &mut Budget,
        number: u32,
        place: Place,
    ) -> Result<bool, ArchiveError> {
        let Entry::Vacant(row) = table.entry(number) else {
            return Ok(false);
        };
        budget.take(TABLE_ROW)?;
        row.insert(place);
        Ok(true)
    }

    /// Read the table at `at` and give its trailer.
    fn read_table(&mut self, at: u64, freed: &mut Vec<u32>) -> Result<Dict, ArchiveError> {
        let mut next = at;
        if self
            .token(&mut next, |cursor| Ok(cursor.takes(b"xref")))
            .is_ok_and(|found| found)
        {
            return self.read_rows(next, freed);
        }
        let object = self.parse(at, u64::MAX, None)?;
        match object.dict() {
            Some(dict) if dict.is("Type", "XRef") && object.data.is_some() => {
                self.read_packed_rows(&object, dict)?;
            }
            _ => {
                return Err(damaged(
                    "the PDF has no cross-reference table where it says",
                ));
            }
        }
        match object.value {
            Value::Dict(trailer) => Ok(trailer),
            _ => Ok(Dict::default()),
        }
    }

    fn read_rows(&mut self, mut at: u64, freed: &mut Vec<u32>) -> Result<Dict, ArchiveError> {
        loop {
            let first = self.token(&mut at, |cursor| {
                if cursor.takes(b"trailer") {
                    return Ok(None);
                }
                Ok(Some((cursor.count()?, cursor.count()?)))
            })?;
            let Some((first, count)) = first else {
                let (value, _) =
                    self.read_value(at, u64::MAX, |cursor, budget| cursor.value(budget))?;
                return match value {
                    Value::Dict(trailer) => Ok(trailer),
                    _ => Err(damaged("the trailer of the PDF is damaged")),
                };
            };
            let mut first = first;
            for index in 0..count {
                let (offset, generation, used) = self.token(&mut at, |cursor| {
                    let offset = cursor.count()?;
                    let generation = cursor.count()?;
                    match cursor.word()? {
                        b"n" => Ok((offset, generation, true)),
                        b"f" => Ok((offset, generation, false)),
                        _ => Err(Problem::Damaged(
                            "a row of the cross-reference table is damaged".into(),
                        )),
                    }
                })?;
                // The row of object 0 is the only one like this. Some
                // programs number it 1, and all rows after it too.
                if (first, index, offset, generation, used) == (1, 0, 0, 65535, false) {
                    first = 0;
                }
                let at = self.base.saturating_add(offset);
                let generation = generation_of(generation);
                let place = match (used, offset, first.saturating_add(index)) {
                    (false, ..) | (_, _, 0) => Place::Free,
                    (true, 0, _) => Place::Nowhere,
                    _ => Place::At(at, generation),
                };
                let Ok(number) = u32::try_from(first.saturating_add(index)) else {
                    continue;
                };
                if !Self::enter(&mut self.table, &mut self.budget, number, place)?
                    || matches!(place, Place::At(..))
                {
                    continue;
                }
                if !used && offset > 0 && self.is_misread(number, at, generation)? {
                    self.table.insert(number, Place::At(at, generation));
                    self.mended += 1;
                } else {
                    freed.push(number);
                }
            }
        }
    }

    /// Read the rows of a cross-reference stream.
    fn read_packed_rows(&mut self, object: &Object, dict: &Dict) -> Result<(), ArchiveError> {
        let wrong = || damaged("the cross-reference stream of the PDF is damaged");
        let integers = |key| -> Option<Vec<u64>> {
            dict.get(key)?
                .array()?
                .iter()
                .map(|value| value.integer().and_then(|value| value.try_into().ok()))
                .collect()
        };
        let widths = integers("W").ok_or_else(wrong)?;
        let &[kind, second, third] = widths.get(..3).ok_or_else(wrong)? else {
            return Err(wrong());
        };
        let width = kind.saturating_add(second).saturating_add(third);
        if width == 0 || [kind, second, third].iter().any(|&width| width > 8) {
            return Err(wrong());
        }
        let sections = match integers("Index") {
            Some(sections) => sections,
            None => vec![
                0,
                dict.get("Size")
                    .and_then(Value::integer)
                    .and_then(|size| size.try_into().ok())
                    .ok_or_else(wrong)?,
            ],
        };
        let content = self.content_of(object, Use::Table)?;
        let base = self.base;
        let Self {
            source,
            table,
            budget,
            ..
        } = self;
        let memory = content.packed.memory();
        budget.take(memory)?;
        let mut rows = std::io::BufReader::new(content.packed.open(None, &mut source.reader)?);
        let field = |bytes: &[u8]| {
            bytes
                .iter()
                .fold(0_u64, |sum, &byte| sum << 8 | u64::from(byte))
        };
        let mut row = [0; 24];
        let row = &mut row[..width as usize];
        // The free objects whose rows have something else than zeros.
        let mut free = Vec::new();
        let (sections, _) = sections.as_chunks::<2>();
        'sections: for &[first, count] in sections {
            for index in 0..count {
                if let Err(error) = rows.read_exact(row) {
                    // Some programs state more rows than there are.
                    if error.kind() == std::io::ErrorKind::UnexpectedEof {
                        break 'sections;
                    }
                    return Err(error.into());
                }
                let (first_field, rest) = row.split_at(kind as usize);
                let (second_field, third_field) = rest.split_at(second as usize);
                let (second, third) = (field(second_field), field(third_field));
                let place = match if kind == 0 { 1 } else { field(first_field) } {
                    0 => Place::Free,
                    1 => match base.checked_add(second) {
                        Some(at) if second > 0 => Place::At(at, generation_of(third)),
                        _ if first.saturating_add(index) > 0 => Place::Nowhere,
                        _ => Place::Free,
                    },
                    2 => match (u32::try_from(second), u32::try_from(third)) {
                        (Ok(stream), Ok(index)) => Place::In(stream, index),
                        _ => NO_PLACE,
                    },
                    // A kind that is not known stands for no object, or the
                    // row is damaged.
                    _ => NO_PLACE,
                };
                if let Ok(number) = u32::try_from(first.saturating_add(index))
                    && Self::enter(table, budget, number, place)?
                    && place == Place::Free
                    && second > 0
                {
                    budget.take(TABLE_ROW)?;
                    free.push((number, second, third));
                }
            }
        }
        drop(rows);
        budget.give_back(memory + free.len() as u64 * TABLE_ROW);
        for (number, second, third) in free {
            let (at, generation) = (base.saturating_add(second), generation_of(third));
            if self.is_misread(number, at, generation)? {
                self.table.insert(number, Place::At(at, generation));
                self.mended += 1;
            } else if let (Ok(stream), Ok(index)) = (second.try_into(), third.try_into()) {
                self.budget.take(NUMBER)?;
                self.doubtful.push((number, stream, index));
            }
        }
        Ok(())
    }

    /// Note where the objects start.
    fn order(&mut self) -> Result<(), ArchiveError> {
        self.budget.give_back(self.starts.len() as u64 * START);
        let length = self.len();
        self.budget.take(self.table.len() as u64 * START)?;
        let starts = self.table.values().filter_map(|place| match place {
            Place::At(at, _) if *at < length => Some(*at),
            _ => None,
        });
        self.starts = starts.collect();
        self.budget
            .give_back((self.table.len() - self.starts.len()) as u64 * START);
        Ok(())
    }

    /// Where the thing that starts at `at` has to end: where the next object
    /// is. A row whose object is not there ends nothing.
    fn end_of(&mut self, at: u64) -> Result<u64, ArchiveError> {
        while let Some(&next) = self.starts.range(at.saturating_add(1)..).next() {
            let mut start = [0; HEADER];
            let count = self.source.peek(next, &mut start)?;
            let found = object_key(&mut Cursor::new(&start[..count], true));
            if let Ok((number, _)) = found
                && matches!(self.table.get(&number), Some(Place::At(at, _)) if *at == next)
            {
                return Ok(next);
            }
            self.starts.remove(&next);
            self.budget.give_back(START);
        }
        Ok(self.len())
    }

    /// The numbers of all objects, in the order in which they are quick to
    /// read.
    pub fn numbers(&mut self) -> Result<Vec<u32>, ArchiveError> {
        self.budget.take(self.table.len() as u64 * 4)?;
        let mut numbers: Vec<u32> = self
            .table
            .iter()
            .filter(|(_, place)| !matches!(place, Place::Free | Place::Nowhere))
            .map(|(number, _)| *number)
            .collect();
        numbers.sort_unstable_by_key(|number| match self.table[number] {
            Place::In(stream, index) => (1, u64::from(stream), index, *number),
            Place::At(at, _) => (0, at, 0, *number),
            Place::Free | Place::Nowhere => (2, 0, 0, *number),
        });
        Ok(numbers)
    }

    // The objects.

    /// Read something at `at` that ends before `end`.
    #[allow(clippy::type_complexity)]
    fn read_value<T>(
        &mut self,
        at: u64,
        end: u64,
        read: impl Fn(&mut Cursor<'_>, &mut Budget) -> Result<T, Problem>,
    ) -> Result<(T, u64), Problem> {
        let most = end.min(self.len()).saturating_sub(at);
        let most = usize::try_from(most).unwrap_or(usize::MAX);
        let held = self.budget.held();
        let mut want = 1024_usize;
        loop {
            want = want.min(most);
            // What is more than the usual page counts while it is there.
            let extra = want.saturating_sub(PAGE) as u64;
            self.budget.take(extra)?;
            let window = self.source.window(at, want)?;
            let window = &window[..window.len().min(most)];
            let last = window.len() == most;
            let mut cursor = Cursor::new(window, last);
            match read(&mut cursor, &mut self.budget) {
                Err(Problem::Short) if !last => {
                    want = window.len().saturating_mul(4);
                    self.budget.back_to(held);
                }
                result => {
                    let read = (window.len() - cursor.rest.len()) as u64;
                    self.budget.give_back(extra);
                    return Ok((result?, at + read));
                }
            }
        }
    }

    /// The object whose header is at `at`. When the table names it, its number
    /// is `expected`.
    fn parse(&mut self, at: u64, end: u64, expected: Option<u32>) -> Result<Object, Problem> {
        let ((key, value, data, odd), end) = self.read_value(at, end, |cursor, budget| {
            let key = object_key(cursor)?;
            if expected.is_some_and(|number| number != key.0) {
                return Err(not_there());
            }
            if cursor.takes(b"endobj") {
                return Ok((key, Value::Null, None, None));
            }
            let value = cursor.value(budget)?;
            let mut odd = cursor.odd.then_some(ODD_WORD);
            let data = match after_value(cursor, matches!(value, Value::Dict(_)))? {
                After::End => None,
                After::Data { skip, is_line } => {
                    if !is_line {
                        odd = odd.or(Some(ODD_START));
                    }
                    Some(skip as u64)
                }
                After::Other => {
                    // The value of a list or a text has an end of its own.
                    if !matches!(value, Value::Dict(_) | Value::Array(_) | Value::String(_)) {
                        return Err(Problem::Damaged(ODD_END.into()));
                    }
                    odd = Some(ODD_END);
                    None
                }
            };
            Ok((key, value, data, odd))
        })?;
        Ok(Object {
            key,
            value,
            data: data.map(|skip| end + skip),
            odd,
            end,
        })
    }

    /// Whether the header of the object `number` is at `at`.
    fn has_header(&mut self, at: u64, number: u32) -> Result<bool, ArchiveError> {
        let mut at = at;
        let key = tolerate(self.token(&mut at, object_key))?;
        Ok(key.is_some_and(|(found, _)| found == number))
    }

    fn read_object(&mut self, number: u32) -> Result<Object, ArchiveError> {
        let nothing = Object {
            key: (number, 0),
            value: Value::Null,
            data: None,
            odd: None,
            end: 0,
        };
        match self.table.get(&number).copied().unwrap_or(Place::Free) {
            Place::Free | Place::Nowhere => Ok(nothing),
            Place::At(at, generation) => {
                let end = self.end_of(at)?;
                let mut object = match self.parse(at, end, Some(number)) {
                    Ok(object) => object,
                    Err(problem) => {
                        let error = ArchiveError::from(problem);
                        if is_local(&error) && !self.has_header(at, number)? {
                            self.lost.insert(number);
                        }
                        return Err(error);
                    }
                };
                if let (Some(crypt), Some(key)) = (&self.crypt, &self.key)
                    && crypt.strings != Method::Identity
                    && self.encrypt_object != Some(number)
                {
                    let cipher = Cipher {
                        method: crypt.strings,
                        object: object.key,
                    };
                    decrypt_strings(&mut object.value, cipher, key);
                }
                // The key of its data is made of it.
                if self.crypt.is_some() && object.key.1 != generation {
                    object.odd = object.odd.or(Some(ODD_KEY));
                }
                Ok(object)
            }
            Place::In(container, index) => {
                let stream = self.object_stream(container)?;
                let Some(start) = stream.find(number, index) else {
                    // It can be in the part that is damaged.
                    return Err(damaged(match self.partial.get(&container) {
                        Some(reason) => reason.clone(),
                        None => format!("object stream {container} lacks it"),
                    }));
                };
                let next = stream.starts.partition_point(|&other| other <= start);
                let next = stream.starts.get(next).copied();
                let end = next.unwrap_or(stream.data.len());
                let mut cursor = Cursor::new(
                    stream.data.get(start..end).unwrap_or_default(),
                    stream.whole || next.is_some(),
                );
                let value = cursor.value(&mut self.budget)?;
                cursor.skip();
                let odd = if cursor.odd {
                    Some(ODD_WORD)
                } else {
                    (!cursor.rest.is_empty()).then_some(ODD_END)
                };
                Ok(Object {
                    value,
                    odd,
                    ..nothing
                })
            }
        }
    }

    /// Where the object `number` is, for a message.
    pub fn describe(&self, number: u32) -> String {
        match self.table.get(&number) {
            Some(Place::At(at, _)) => format!("object {number} at byte {at}"),
            Some(Place::In(container, _)) => {
                format!("object {number} in {}", self.describe_container(*container))
            }
            _ => format!("object {number}"),
        }
    }

    fn describe_container(&self, number: u32) -> String {
        match self.table.get(&number) {
            Some(Place::At(at, _)) => format!("object stream {number} at byte {at}"),
            _ => format!("object stream {number}"),
        }
    }

    /// The object stream that `number` is in, when nothing of it can be read,
    /// with the reason.
    pub fn broken_container(&self, number: u32) -> Option<(u32, String)> {
        let Some(Place::In(container, _)) = self.table.get(&number) else {
            return None;
        };
        let reason = self.broken.get(container)?;
        Some((
            *container,
            format!(
                "{} cannot be read ({reason})",
                self.describe_container(*container)
            ),
        ))
    }

    /// Whether `number` is in an object stream that is read in part.
    pub fn is_in_partial(&self, number: u32) -> bool {
        match self.table.get(&number) {
            Some(Place::In(container, _)) => self.partial.contains_key(container),
            _ => false,
        }
    }

    /// What is wrong with each object stream whose objects nobody knows.
    pub fn unread_containers(&self) -> impl Iterator<Item = &String> {
        self.unread.values()
    }

    /// What is wrong with each object stream that is read in part.
    pub fn partial_containers(&self) -> impl Iterator<Item = String> {
        self.partial.iter().map(|(number, reason)| {
            format!(
                "{} is damaged ({reason}), and objects in it can be missing or wrong",
                self.describe_container(*number)
            )
        })
    }

    /// The object `number`, which is null when the document has none.
    pub fn load(&mut self, number: u32) -> Result<Rc<Object>, ArchiveError> {
        // What says how to read an object stream cannot be in one. This is
        // the only place where the reader could come back to itself.
        if self.unpacking && matches!(self.table.get(&number), Some(Place::In(..))) {
            return Err(damaged(
                "an object stream of the PDF needs an object that is in an object stream itself",
            ));
        }
        if let Some((object, _)) = self.objects.get(&number) {
            return Ok(Rc::clone(object));
        }
        let others = self.others();
        let object = match self.read_object(number) {
            Ok(object) => Rc::new(object),
            Err(error) => {
                self.settle(others);
                return Err(error);
            }
        };
        let cost = self.others().saturating_sub(others);
        self.objects_held += cost;
        self.objects.insert(number, (Rc::clone(&object), cost));
        self.object_order.push_back(number);
        for _ in 1..self.object_order.len() {
            if self.objects_held <= KEPT_OBJECTS && self.object_order.len() <= 1024 {
                break;
            }
            let oldest = self.object_order.pop_front().unwrap_or_default();
            // One that is in use would not go away.
            let in_use =
                (self.objects.get(&oldest)).is_some_and(|(object, _)| Rc::strong_count(object) > 1);
            if in_use {
                self.object_order.push_back(oldest);
            } else if let Some((_, cost)) = self.objects.remove(&oldest) {
                self.objects_held -= cost;
                self.budget.give_back(cost);
            }
        }
        Ok(object)
    }

    /// What is in memory besides the objects that are kept for the next use.
    fn others(&self) -> u64 {
        self.budget.held().saturating_sub(self.objects_held)
    }

    /// Give back what was taken since `others` was what it says.
    fn settle(&mut self, others: u64) {
        self.budget.back_to(others + self.objects_held);
    }

    /// Load the objects that these references name, in the order in which
    /// they are quick to read. They stay in memory as long as the result.
    /// Objects of large object streams that take turns would be slow to read
    /// one by one.
    pub fn load_ahead<'a>(
        &mut self,
        values: impl Iterator<Item = &'a Value>,
    ) -> Result<Vec<Rc<Object>>, ArchiveError> {
        let mut numbers: Vec<u32> = values
            .filter_map(Value::reference)
            .map(|(number, _)| number)
            .filter(|number| matches!(self.table.get(number), Some(Place::In(..))))
            .collect();
        numbers.sort_unstable_by_key(|number| match self.table[number] {
            Place::In(stream, index) => (stream, index),
            _ => (u32::MAX, *number),
        });
        let mut loaded = Vec::new();
        for number in numbers {
            if self.objects_held > KEPT_OBJECTS {
                break;
            }
            loaded.extend(tolerate(self.load(number))?);
        }
        Ok(loaded)
    }

    fn object_stream(&mut self, number: u32) -> Result<Rc<ObjectStream>, ArchiveError> {
        if let Some(stream) = self.budget.stream(number) {
            return Ok(stream);
        }
        if let Some(reason) = self.broken.get(&number) {
            return Err(damaged(reason.clone()));
        }
        self.budget.before_stream(number)?;
        let others = self.others();
        self.unpacking = true;
        let result = self.read_object_stream(number);
        self.unpacking = false;
        match result {
            Ok(stream) => {
                let stream = Rc::new(stream);
                self.settle(others);
                self.budget.keep_stream(number, &stream);
                Ok(stream)
            }
            Err(error) => {
                self.settle(others);
                if let ArchiveError::InvalidArchive(reason) | ArchiveError::Unsupported(reason) =
                    &error
                {
                    self.broken.insert(number, reason.clone());
                }
                Err(error)
            }
        }
    }

    fn read_object_stream(&mut self, number: u32) -> Result<ObjectStream, ArchiveError> {
        let wrong = || damaged("an object stream of the PDF is damaged");
        // An object stream is never inside another one.
        if !matches!(self.table.get(&number), Some(Place::At(..))) {
            return Err(wrong());
        }
        let object = self.load(number)?;
        let dict = object.dict().ok_or_else(wrong)?;
        let integer = |value: Option<i64>| value.and_then(|value| usize::try_from(value).ok());
        let count = integer(self.integer(dict, "N")?).ok_or_else(wrong)?;
        let first = integer(self.integer(dict, "First")?).ok_or_else(wrong)?;
        let content = self.content_of(&object, Use::Any)?;
        let mut data = Vec::new();
        let mut damage = None;
        match self.read_into(&content.packed, u64::MAX, &mut data) {
            Ok(()) => {}
            // The objects before the damage can still be read.
            Err(ArchiveError::InvalidArchive(reason) | ArchiveError::Unsupported(reason))
                if !data.is_empty() =>
            {
                damage = Some(reason);
            }
            Err(error) => return Err(error),
        }
        data.shrink_to_fit();
        let whole = damage.is_none();
        if damage.is_none() {
            damage = content.doubt();
        }
        let mut objects = Vec::new();
        let mut header = Cursor::new(data.get(..first).unwrap_or(&data), first <= data.len());
        for index in 0..count {
            let pair = header
                .count()
                .and_then(|number| Ok((number, header.count()?)));
            let start = pair.as_ref().ok().and_then(|(_, offset)| {
                let start = usize::try_from(*offset).ok()?.checked_add(first)?;
                (start < data.len()).then_some(start)
            });
            if start.is_none() && damage.is_none() {
                damage = Some(match pair {
                    Ok(_) => format!("the object at index {index} of it is outside its data"),
                    Err(_) => format!("it has {index} objects and should have {count}"),
                });
            }
            let Ok((number, _)) = pair else {
                break;
            };
            // An object that is not there keeps its index.
            self.budget.take(ObjectStream::ROW)?;
            let number = u32::try_from(number).ok().zip(start);
            objects.push(number.unwrap_or((u32::MAX, usize::MAX)));
        }
        objects.shrink_to_fit();
        let mut starts: Vec<usize> = objects.iter().map(|&(_, start)| start).collect();
        starts.retain(|&start| start != usize::MAX);
        starts.sort_unstable();
        starts.dedup();
        let mut by_number: Vec<u32> = (0..objects.len() as u32).collect();
        by_number.sort_by_key(|&index| objects[index as usize].0);
        if let Some(reason) = damage {
            self.partial.insert(number, reason);
        }
        Ok(ObjectStream {
            data,
            objects,
            by_number,
            starts,
            whole,
        })
    }

    /// Whether the document still has the object that a reference means. A
    /// number that is used again has a higher generation.
    fn is_current(&mut self, (number, generation): Reference) -> Result<bool, ArchiveError> {
        match self.table.get(&number) {
            // The table can be wrong, and the object says it too.
            Some(Place::At(_, current)) if generation < *current => {
                let object = tolerate(self.load(number))?;
                Ok(object.is_none_or(|object| object.key.1 == generation))
            }
            _ => Ok(true),
        }
    }

    /// Look in the whole file for an object that the document names, when no
    /// table has its number.
    pub fn look_for(&mut self, number: u32) -> Result<(), ArchiveError> {
        let place = self.table.get(&number);
        if matches!(place, None | Some(Place::Nowhere)) && self.lost.insert(number) {
            self.budget.take(NUMBER)?;
        }
        Ok(())
    }

    /// Whether the table says that an object is there, and not where.
    pub fn is_nowhere(&self, number: u32) -> bool {
        self.table.get(&number) == Some(&Place::Nowhere)
    }

    /// Whether an update took the object of a reference out of the document.
    pub fn is_removed(&mut self, reference: Reference) -> Result<bool, ArchiveError> {
        Ok(self.table.get(&reference.0) == Some(&Place::Free) || !self.is_current(reference)?)
    }

    /// The number of the object that a reference means, when the document
    /// still has it.
    pub fn current(&mut self, reference: Reference) -> Result<Option<u32>, ArchiveError> {
        Ok(self.is_current(reference)?.then_some(reference.0))
    }

    /// The value, after its references. A reference to nothing, in a circle
    /// or to a damaged object gives null.
    pub fn resolve<'a>(&mut self, value: &'a Value) -> Result<Found<'a>, ArchiveError> {
        let Value::Reference(reference) = value else {
            return Ok(Found::Here(value));
        };
        Ok(match self.follow(*reference)? {
            Some(object) => Found::There(object),
            None => Found::Here(&NULL),
        })
    }

    /// The object that a reference leads to in the end.
    pub fn follow(&mut self, mut reference: Reference) -> Result<Option<Rc<Object>>, ArchiveError> {
        for _ in 0..MOST_STEPS {
            if !self.is_current(reference)? {
                return Ok(None);
            }
            let Some(object) = tolerate(self.load(reference.0))? else {
                return Ok(None);
            };
            match object.value {
                Value::Reference(next) => reference = next,
                _ => return Ok(Some(object)),
            }
        }
        Ok(None)
    }

    pub fn get<'a>(&mut self, dict: &'a Dict, key: &str) -> Result<Found<'a>, ArchiveError> {
        self.resolve(dict.get(key).unwrap_or(&NULL))
    }

    pub fn integer(&mut self, dict: &Dict, key: &str) -> Result<Option<i64>, ArchiveError> {
        Ok(self.get(dict, key)?.integer())
    }

    /// A copy of a value with no reference in it, or in the dictionaries and
    /// lists `depth` levels in it. All of it counts.
    fn flat(&mut self, value: &Value, depth: usize) -> Result<Value, ArchiveError> {
        let value = self.resolve(value)?;
        if depth == 0 {
            return self.budget.copy(&value);
        }
        Ok(match &*value {
            Value::Dict(dict) => {
                let mut copy = Dict::default();
                self.budget.value(&NULL)?;
                for (key, value) in dict.iter() {
                    self.budget.key(key)?;
                    copy.set(key, self.flat(value, depth - 1)?);
                }
                Value::Dict(copy)
            }
            Value::Array(items) => {
                self.budget.value(&NULL)?;
                let mut copy = Vec::new();
                for item in items {
                    copy.push(self.flat(item, depth - 1)?);
                }
                Value::Array(copy)
            }
            value => self.budget.copy(value)?,
        })
    }

    // The streams.

    /// Whether the data of a stream that starts at `start` ends at `at`, and
    /// whether there is more than the end of a line before its mark.
    fn ends_at(&mut self, start: u64, at: u64) -> Result<Option<bool>, ArchiveError> {
        const MARK: &[u8] = b"endstream";
        if at > self.len() {
            return Ok(None);
        }
        let mut bytes = [0; 32];
        let count = self.source.peek(at, &mut bytes)?;
        let spaces = bytes[..count]
            .iter()
            .take_while(|&&byte| is_space(byte))
            .count();
        let rest = &bytes[spaces..count];
        let is_loose = !matches!(&bytes[..spaces], b"" | b"\n" | b"\r" | b"\r\n");
        if rest.starts_with(MARK) {
            return Ok(Some(is_loose));
        }
        if !rest.starts_with(b"endobj") {
            return Ok(None);
        }
        // Some programs leave the mark out. A length that is too large can
        // lead here too, past the mark.
        let before = at.saturating_sub(bytes.len() as u64).max(start);
        let count = self
            .source
            .peek(before, &mut bytes[..(at - before) as usize])?;
        let mut words = bytes[..count].windows(MARK.len());
        Ok((!words.any(|bytes| bytes == MARK)).then_some(is_loose))
    }

    /// Whether an object ends at `at`, which is after its value.
    fn ends_object(&mut self, at: u64) -> Result<bool, ArchiveError> {
        let mut bytes = [0; 2 * HEADER];
        let count = self.source.peek(at, &mut bytes)?;
        let after = after_value(&Cursor::new(&bytes[..count], true), false);
        Ok(matches!(after, Ok(After::End)))
    }

    /// Where the data of the stream `object` is, and the length that the
    /// document states.
    fn locate(&mut self, object: &Object) -> Result<Located, ArchiveError> {
        let (Some(at), Some(dict)) = (object.data, object.dict()) else {
            return Err(damaged("a PDF object is not the stream that it should be"));
        };
        let stated = self.integer(dict, "Length")?;
        let stated = stated.and_then(|length| u64::try_from(length).ok());
        if let Some(length) = stated
            && let Some(end) = at.checked_add(length)
            && let Some(is_loose) = self.ends_at(at, end)?
        {
            return Ok(Located {
                at,
                length,
                ending: Ending::Stated,
                stated,
                is_loose,
            });
        }
        let bound = self.end_of(at)?;
        let mark = b"endstream";
        let mut from = at;
        let mut ending = Ending::Found;
        while from < bound {
            let window = self.source.window(from, 4096)?;
            let size = usize::try_from(bound - from).unwrap_or(usize::MAX);
            let window = &window[..window.len().min(size)];
            let found = window.windows(mark.len()).position(|bytes| bytes == mark);
            // An object in the data has an end mark of its own.
            if next_mark(&window[..found.unwrap_or(window.len())]).is_some() {
                ending = Ending::Unsure;
            }
            if let Some(found) = found {
                let mut end = from + found as u64;
                if !self.ends_object(end + mark.len() as u64)? {
                    ending = Ending::Unsure;
                }
                let before = end.saturating_sub(2).max(at);
                let mut line = [0; 2];
                let count = self
                    .source
                    .peek(before, &mut line[..(end - before) as usize])?;
                end -= match &line[..count] {
                    [b'\r', b'\n'] => 2,
                    [.., b'\r' | b'\n'] => 1,
                    _ => 0,
                };
                return Ok(Located {
                    at,
                    length: end - at,
                    ending,
                    stated,
                    is_loose: false,
                });
            }
            if window.len() as u64 >= bound - from {
                break;
            }
            from += (window.len() - OVERLAP) as u64;
        }
        Ok(Located {
            at,
            length: bound.saturating_sub(at),
            ending: Ending::Missing,
            stated,
            is_loose: false,
        })
    }

    /// The parameters of a filter that this reader uses. None of them is
    /// large.
    fn parameters(&mut self, value: &Value) -> Result<Dict, ArchiveError> {
        let mut parameters = Dict::default();
        let found = self.resolve(value)?;
        for (key, value) in PARAMETERS
            .iter()
            .filter_map(|key| Some((*key, found.dict()?.get(key)?)))
        {
            // JBIG2 names a stream here, which stays a reference.
            let value = if key == "JBIG2Globals" {
                value.reference().map(Value::Reference)
            } else {
                match &*self.resolve(value)? {
                    Value::Name(name) if name.len() > 127 => None,
                    value @ (Value::Bool(_)
                    | Value::Integer(_)
                    | Value::Real(_)
                    | Value::Name(_)) => Some(value.clone()),
                    _ => None,
                }
            };
            if let Some(value) = value {
                parameters.set(key.as_bytes(), value);
            }
        }
        Ok(parameters)
    }

    /// The name of the file that has the data of a stream.
    fn outside_name(&mut self, file: &Value) -> Result<String, ArchiveError> {
        let file = self.resolve(file)?;
        if let Some(name) = file.string() {
            return Ok(quoted(name));
        }
        let name = file.dict().and_then(|file| file.first(&["UF", "F"]));
        let name = self.resolve(name.unwrap_or(&NULL))?;
        Ok(quoted(name.string().unwrap_or_default()))
    }

    /// Where the content of a stream is, and what gives it.
    pub fn content_of(&mut self, object: &Object, purpose: Use) -> Result<Content, ArchiveError> {
        let Located {
            at,
            length,
            ending,
            stated,
            is_loose,
        } = self.locate(object)?;
        let dict = object
            .dict()
            .ok_or_else(|| damaged("a PDF object is not the stream that it should be"))?;
        if let Some(file) = dict.get("F") {
            return Err(ArchiveError::Unsupported(format!(
                "its data is in another file, “{}”, which ArcForge does not open",
                self.outside_name(file)?
            )));
        }
        let mut method = match (&self.crypt, purpose) {
            (None, _) | (_, Use::Table) => Method::Identity,
            (Some(crypt), Use::Metadata) if !crypt.metadata => Method::Identity,
            (Some(crypt), Use::Attachment) => crypt.files,
            (Some(crypt), _) => crypt.streams,
        };
        let mut packed = Packed {
            at,
            length,
            whole: ending == Ending::Stated,
            cipher: None,
            filters: Vec::new(),
        };
        let mut image = None;
        // One name, or a list of names. The parameters are the same.
        let names = self.get(dict, "Filter")?;
        let names = match &*names {
            Value::Null if dict.has("Filter") => {
                return Err(damaged("the filter of a PDF stream is missing"));
            }
            Value::Null => &[],
            Value::Array(names) => names.as_slice(),
            name => std::slice::from_ref(name),
        };
        if names.len() > MOST_FILTERS {
            return Err(ArchiveError::Unsupported(format!(
                "its data has more than {MOST_FILTERS} filters"
            )));
        }
        let place = dict.first(&["DecodeParms", "DP"]);
        let parameters = self.resolve(place.unwrap_or(&NULL))?;
        let parameters = match &*parameters {
            Value::Array(parameters) => parameters.as_slice(),
            Value::Dict(_) => std::slice::from_ref(&*parameters),
            Value::Null if place.is_none() => &[],
            _ => return Err(damaged("the parameters of a PDF stream are missing")),
        };
        for (index, name) in names.iter().enumerate() {
            let name = self.resolve(name)?;
            let name = name
                .name()
                .ok_or_else(|| damaged("the filter of a PDF stream has no name"))?;
            let parameters = self.parameters(parameters.get(index).unwrap_or(&NULL))?;
            if name == b"Crypt" {
                let filter = parameters.get("Name").and_then(Value::name);
                if let Some(crypt) = &self.crypt {
                    method = crypt.named(filter.unwrap_or(b"Identity"))?;
                }
                continue;
            }
            if let Some(filter) = filters::filter(name, Some(&parameters))? {
                packed.filters.push(filter);
                continue;
            }
            let codec = match name {
                b"DCTDecode" | b"DCT" => ImageCodec::Jpeg,
                b"JPXDecode" => ImageCodec::Jpeg2000,
                b"CCITTFaxDecode" | b"CCF" => ImageCodec::Fax,
                b"JBIG2Decode" => ImageCodec::Jbig2,
                name => {
                    return Err(ArchiveError::Unsupported(format!(
                        "its data has the filter “{}”, which ArcForge does not know",
                        quoted(name)
                    )));
                }
            };
            image = Some(ImageFilter { codec, parameters });
            break;
        }
        if purpose == Use::OtherMetadata && packed.filters.is_empty() {
            // Only the metadata of the document itself is open, but some
            // programs leave all of it open.
            let mut start = [0; OPEN_METADATA.len()];
            self.source.peek(at, &mut start)?;
            if start == *OPEN_METADATA && self.crypt.as_ref().is_some_and(|crypt| !crypt.metadata) {
                method = Method::Identity;
            }
        }
        if method != Method::Identity {
            packed.cipher = Some(Cipher {
                method,
                object: object.key,
            });
        }
        Ok(Content {
            packed,
            image,
            ending,
            stated,
            is_loose,
        })
    }

    /// Add the content of a stream to `data`, whose memory stays counted.
    /// At most `most` bytes are read.
    pub fn read_into(
        &mut self,
        packed: &Packed,
        most: u64,
        data: &mut Vec<u8>,
    ) -> Result<(), ArchiveError> {
        let memory = packed.memory();
        self.budget.take(memory)?;
        let mut content = packed
            .open(self.key.as_ref(), &mut self.source.reader)?
            .take(most);
        let mut buffer = vec![0; PAGE];
        loop {
            let count = match content.read(&mut buffer) {
                Ok(0) => break,
                Ok(count) => count,
                Err(error) if error.kind() == std::io::ErrorKind::Interrupted => continue,
                Err(error) => return Err(error.into()),
            };
            self.budget.cancel.check()?;
            if data.capacity() - data.len() < count {
                let more = data.capacity().max(count);
                self.budget.take(more as u64)?;
                data.try_reserve_exact(more)
                    .map_err(|_| ArchiveError::LimitExceeded("memory for a PDF stream".into()))?;
            }
            data.extend_from_slice(&buffer[..count]);
        }
        self.budget.give_back(memory);
        Ok(())
    }

    /// The first bytes of a content that can be read now.
    pub fn start_of(&mut self, packed: &Packed, count: u64) -> Result<Vec<u8>, ArchiveError> {
        if packed.is_encrypted() && self.key.is_none() {
            return Ok(Vec::new());
        }
        let held = self.budget.held();
        let mut start = Vec::new();
        let result = self.read_into(packed, count, &mut start);
        self.budget.back_to(held);
        tolerate(result)?;
        Ok(start)
    }

    // The encryption.

    /// Read the encryption record. `scanned` is the one that the pass over
    /// the file found, when the trailer that names it is lost.
    fn set_crypt(
        &mut self,
        password: Option<&ArchivePassword>,
        scanned: Option<u32>,
    ) -> Result<(), ArchiveError> {
        let mut record = self.take_trailer("Encrypt");
        if record == Value::Null {
            // The key under which a trailer names it can be damaged.
            for reference in std::mem::take(&mut self.unknown) {
                let object = self.follow(reference)?;
                if object.is_some_and(|object| object.dict().is_some_and(is_encryption)) {
                    record = Value::Reference(reference);
                    break;
                }
            }
        }
        let mut without_id = false;
        if let (Value::Null, Some(number)) = (&record, scanned) {
            record = Value::Reference((number, u16::MAX));
            without_id = true;
        }
        if record == Value::Null {
            return Ok(());
        }
        self.encrypt_object = record.reference().map(|(number, _)| number);
        let mut parts = Dict::default();
        let found = self.resolve(&record)?;
        let Some(dict) = found.dict() else {
            return Err(damaged("the encryption record of the PDF is damaged"));
        };
        for (key, value) in ENCRYPTION
            .iter()
            .filter_map(|key| Some((*key, dict.get(key)?)))
        {
            parts.set(key.as_bytes(), self.flat(value, 2)?);
        }
        for (key, _) in dict.iter() {
            if let Some(known) = dict.damaged_key(key, &ENCRYPTION) {
                return Err(damaged(format!(
                    "the encryption record of the PDF has “{}”, which can be a damaged “{known}”",
                    quoted(key)
                )));
            }
        }
        drop(found);
        let id = self.take_trailer("ID");
        let id = self.resolve(&id)?;
        let id = id.array().and_then(<[Value]>::first).unwrap_or(&NULL);
        let id = self.resolve(id)?;
        without_id &= id.string().is_none();
        if id.string().is_some_and(|id| id.len() > PAGE) {
            return Err(damaged("the identifier of the PDF is damaged"));
        }
        let crypt = Crypt::new(&parts, id.string().unwrap_or_default().to_vec())?;
        self.key = crypt.unlock(b"");
        if self.key.is_none() && crypt.locks_document() {
            let key = password.and_then(|password| crypt.unlock(password.expose()));
            self.key = match key {
                Some(key) => Some(key),
                None if without_id && crypt.needs_id() => {
                    return Err(damaged(
                        "the PDF is encrypted, and the part at its end is missing that its key needs",
                    ));
                }
                None if password.is_none() => {
                    return Err(ArchiveError::PasswordRequired { entry_id: None });
                }
                None => {
                    return Err(ArchiveError::WrongPassword {
                        entry_id: None,
                        evidence: PasswordEvidence::CheckValue,
                    });
                }
            };
        }
        self.crypt = Some(crypt);
        // Their strings were read as they are.
        self.forget_objects();
        Ok(())
    }

    // The repair.

    /// Look for the objects that are not where the table says, and for those
    /// that it lacks. Whether more is known about them now.
    pub fn mend(&mut self) -> Result<bool, ArchiveError> {
        if self.scanned {
            return Ok(false);
        }
        let known = self.mended;
        self.check_free()?;
        let has_catalog = self.root()?.dict().is_some_and(is_catalog);
        if !has_catalog {
            self.lost
                .extend(self.root_place().map(|(number, _)| number));
        }
        if self.lost.is_empty() {
            return Ok(self.mended > known);
        }
        let mut seen = std::mem::take(&mut self.lost);
        let scan = self.scan()?;
        let table = std::mem::take(&mut self.table);
        self.enter_scan(&scan)?;
        self.order()?;
        self.forget_objects();
        self.enter_containers(&scan)?;
        if !has_catalog && !self.root()?.dict().is_some_and(is_catalog) {
            seen.extend(self.find_catalog(&scan)?);
        }
        // What an object that was found names can be missing too.
        let mut todo: Vec<u32> = seen.iter().copied().collect();
        let mut places = Vec::new();
        let mut taken = 0;
        while let Some(number) = todo.pop() {
            self.budget.cancel.check()?;
            let place = self.table.get(&number).copied();
            let Some(place) = place.filter(|place| *place != Place::Free) else {
                if matches!(table.get(&number), Some(Place::At(..) | Place::Nowhere)) {
                    self.absent.insert(number);
                }
                continue;
            };
            self.budget.take(TABLE_ROW)?;
            taken += TABLE_ROW;
            places.push((number, place));
            let mut add = |number| {
                if !table.contains_key(&number) && seen.insert(number) {
                    todo.push(number);
                }
            };
            if let Place::In(container, _) = place {
                add(container);
            }
            if let Some(object) = tolerate(self.load(number))? {
                object.value.references(&mut |(number, _)| add(number));
            }
        }
        let found = std::mem::replace(&mut self.table, table);
        // The table says for the others which objects are in them.
        for place in self.table.values() {
            if let Place::In(container, _) = place {
                self.unread.remove(container);
            }
        }
        self.budget
            .give_back(found.len() as u64 * TABLE_ROW + taken);
        self.outdated.retain(|(number, _)| seen.contains(number));
        for (number, place) in places {
            let before = self.table.insert(number, place);
            if before.is_none() {
                self.budget.take(TABLE_ROW)?;
            }
            if before != Some(place) {
                self.mended += 1;
            }
        }
        self.order()?;
        self.forget_objects();
        Ok(self.mended > known || !self.absent.is_empty())
    }

    /// Take another object as the catalog when the trailer names one that is
    /// none. Gives its number.
    fn find_catalog(&mut self, scan: &Scan) -> Result<Option<u32>, ArchiveError> {
        let Some((named, _)) = self.root_place() else {
            return Ok(None);
        };
        let plain = scan.objects.iter().rev();
        let mut found = plain
            .filter(|found| found.kind == Kind::Catalog)
            .map(|found| (found.number, found.generation))
            .next();
        if found.is_none() {
            let held = self.budget.held();
            for number in self.numbers()? {
                self.budget.cancel.check()?;
                if matches!(self.table.get(&number), Some(Place::In(..)))
                    && let Some(object) = tolerate(self.load(number))?
                    && object.dict().is_some_and(|dict| dict.is("Type", "Catalog"))
                {
                    found = Some((number, 0));
                }
            }
            self.budget.back_to(held);
        }
        let Some(found) = found else {
            return Ok(None);
        };
        self.trailer.retain(|(key, _)| *key != "Root");
        self.trailer.push(("Root", Value::Reference(found)));
        self.repaired.get_or_insert_with(|| {
            format!("its trailer names object {named} as the catalog, which it is not")
        });
        self.mended += 1;
        Ok(Some(found.0))
    }

    /// Look at the free objects whose rows name an object stream. The stream
    /// can have them, and then the rows are damaged.
    fn check_free(&mut self) -> Result<(), ArchiveError> {
        let doubtful = std::mem::take(&mut self.doubtful);
        self.budget.give_back(doubtful.len() as u64 * NUMBER);
        for (number, container, index) in doubtful {
            if self.table.get(&number) != Some(&Place::Free)
                || !matches!(self.table.get(&container), Some(Place::At(..)))
            {
                continue;
            }
            let is_packed = tolerate(self.load(container))?
                .is_some_and(|object| object.dict().is_some_and(|dict| dict.is("Type", "ObjStm")));
            if is_packed
                && let Some(stream) = tolerate(self.object_stream(container))?
                && (stream.objects.get(index as usize)).is_some_and(|found| found.0 == number)
            {
                self.table.insert(number, Place::In(container, index));
                self.objects.remove(&number);
                self.mended += 1;
            }
        }
        Ok(())
    }

    /// Look through the file for objects and trailers.
    fn scan(&mut self) -> Result<Scan, ArchiveError> {
        self.scanned = true;
        let length = self.len();
        let mut scan = Scan::default();
        let mut at = 0;
        // What the objects that cannot be read have cost.
        let mut spent = 0;
        while at < length {
            let window = self.source.window(at, 256)?;
            let size = window.len();
            match next_mark(window) {
                Some(Mark::Object {
                    number,
                    generation,
                    start,
                    after,
                }) => {
                    let start = at + start as u64;
                    at += after as u64;
                    self.budget.take(TABLE_ROW)?;
                    let room = room(spent, start);
                    let end = start.saturating_add(room);
                    let held = self.budget.held();
                    let object = self.parse(start, end, None);
                    self.budget.back_to(held);
                    let mut found = Scanned {
                        number,
                        generation,
                        at: start,
                        kind: Kind::Plain,
                    };
                    match object {
                        Ok(object) => {
                            at = at.max(object.data.unwrap_or(object.end));
                            self.note_scanned(&object, &mut found, &mut at, &mut scan)?;
                        }
                        // It can be longer than what was read of it.
                        Err(Problem::Short) if end < length => spent += room,
                        Err(problem) => {
                            let error = ArchiveError::from(problem);
                            if !is_local(&error) {
                                return Err(error);
                            }
                            spent += room;
                            found.kind = Kind::Broken;
                        }
                    }
                    scan.end = at;
                    scan.objects.push(found);
                }
                Some(Mark::Trailer { after }) => {
                    at += after as u64;
                    let room = room(spent, at);
                    let held = self.budget.held();
                    let trailer = self.read_value(at, at.saturating_add(room), |cursor, budget| {
                        cursor.skip();
                        if cursor.rest.len() < 2 && !cursor.last {
                            return Err(Problem::Short);
                        }
                        if !cursor.rest.starts_with(b"<<") {
                            return Ok(None);
                        }
                        cursor.value(budget).map(Some)
                    });
                    let trailer = tolerate(trailer.map_err(ArchiveError::from))?;
                    self.budget.back_to(held);
                    match trailer {
                        Some((Some(Value::Dict(trailer)), end)) => {
                            self.note_trailer(at, &trailer, &mut scan)?;
                            at = end;
                        }
                        Some(_) => {}
                        None => spent += room,
                    }
                }
                None if at + size as u64 >= length => break,
                None => at += size.saturating_sub(OVERLAP).max(1) as u64,
            }
        }
        scan.end = scan.end.min(length);
        self.drop_inner(&mut scan)?;
        if scan
            .trailers
            .iter()
            .all(|(_, trailer)| !trailer.has("Root"))
        {
            self.find_trailer(&mut scan)?;
        }
        Ok(scan)
    }

    /// Keep the parts of a trailer that are of use, and names of objects that
    /// it has under a key that this reader does not know.
    fn note_trailer(
        &mut self,
        at: u64,
        trailer: &Dict,
        scan: &mut Scan,
    ) -> Result<(), ArchiveError> {
        self.budget.take(TABLE_ROW)?;
        let mut kept = Dict::default();
        let mut unknown = 0;
        for (key, value) in trailer.iter() {
            let is_part = TRAILER.iter().any(|part| part.as_bytes() == key);
            if !is_part {
                if unknown == MOST_UNKNOWN || value.reference().is_none() {
                    continue;
                }
                unknown += 1;
            }
            self.budget.key(key)?;
            kept.set(key, self.budget.copy(value)?);
        }
        scan.trailers.push((at, kept));
        Ok(())
    }

    /// Look for a trailer without its keyword before the last mark of the
    /// document: the dictionary that ends there.
    fn find_trailer(&mut self, scan: &mut Scan) -> Result<(), ArchiveError> {
        const MARK: &[u8] = b"startxref";
        let end = self.len();
        let from = end.saturating_sub(TRAILER_ROOM);
        let size = (end - from) as usize;
        let tail = self.source.window(from, size)?;
        let Some(mark) = tail.windows(MARK.len()).rposition(|bytes| bytes == MARK) else {
            return Ok(());
        };
        let starts: Vec<u64> = (0..mark)
            .rev()
            .filter(|&at| tail[at..].starts_with(b"<<"))
            .take(64)
            .map(|at| from + at as u64)
            .collect();
        for at in starts {
            let held = self.budget.held();
            let end = from + mark as u64;
            let value = self.read_value(at, end, |cursor, budget| {
                let value = cursor.value(budget)?;
                cursor.skip();
                Ok(cursor.rest.is_empty().then_some(value))
            });
            let value = tolerate(value.map_err(ArchiveError::from))?;
            self.budget.back_to(held);
            if let Some((Some(Value::Dict(trailer)), _)) = value
                && trailer.has("Root")
            {
                return self.note_trailer(at, &trailer, scan);
            }
        }
        Ok(())
    }

    /// Note what kind of object was found, and go past the data of a
    /// stream: a PDF in it has objects that are not of this document.
    fn note_scanned(
        &mut self,
        object: &Object,
        found: &mut Scanned,
        at: &mut u64,
        scan: &mut Scan,
    ) -> Result<(), ArchiveError> {
        let Some(dict) = object.dict() else {
            return Ok(());
        };
        if dict.is("Type", "Catalog") {
            found.kind = Kind::Catalog;
        }
        if is_encryption(dict) {
            self.budget.take(NUMBER)?;
            scan.encryption.push((found.at, found.number));
        }
        let Some(data) = object.data else {
            return Ok(());
        };
        if dict.is("Type", "ObjStm") {
            found.kind = Kind::Container;
        } else if dict.is("Type", "XRef") {
            self.note_trailer(found.at, dict, scan)?;
        }
        if let Some(Value::Reference((number, _))) = dict.get("Length") {
            self.budget.take(TABLE_ROW)?;
            scan.lengths.push((data, *number, *found));
            return Ok(());
        }
        let length = dict.get("Length").and_then(Value::integer);
        let end = length.and_then(|length| data.checked_add_signed(length));
        if let Some(end) = end.filter(|end| *end >= data) {
            if self.ends_at(data, end)?.is_some() {
                *at = end;
                return Ok(());
            }
            if self.is_cut_before(end)? {
                self.budget.take(TABLE_ROW)?;
                scan.overrun.push(Overrun {
                    number: found.number,
                    at: found.at,
                    has_objects: self.has_objects(data)?,
                });
            }
        }
        if let Some(end) = self.inner_end(data)? {
            *at = end;
            if end == self.len() {
                self.note_open(found, scan)?;
            }
        }
        Ok(())
    }

    /// Note a stream that has a PDF without an end.
    fn note_open(&mut self, found: &Scanned, scan: &mut Scan) -> Result<(), ArchiveError> {
        self.budget.take(TABLE_ROW)?;
        scan.overrun.push(Overrun {
            number: found.number,
            at: found.at,
            has_objects: true,
        });
        Ok(())
    }

    /// Whether the file ends before the mark for the end of the data that
    /// ends at `end`.
    fn is_cut_before(&mut self, end: u64) -> Result<bool, ArchiveError> {
        if end >= self.len() {
            return Ok(true);
        }
        let mut bytes = [0; HEADER];
        let count = self.source.peek(end, &mut bytes)?;
        let rest = bytes[..count].trim_ascii_start();
        Ok(count < HEADER && b"endstream".starts_with(rest))
    }

    /// Whether the header of an object comes before the next end mark.
    fn has_objects(&mut self, data: u64) -> Result<bool, ArchiveError> {
        let length = self.len();
        let mut at = data;
        while at < length {
            let window = self.source.window(at, 4096)?;
            let mark = b"endstream";
            let end = window.windows(mark.len()).position(|bytes| bytes == mark);
            if next_mark(&window[..end.unwrap_or(window.len())]).is_some() {
                return Ok(true);
            }
            if end.is_some() || at + window.len() as u64 >= length {
                break;
            }
            at += (window.len() - OVERLAP) as u64;
        }
        Ok(false)
    }

    /// Where a PDF ends that is the data of a stream without a length that
    /// is right: at the first end mark that comes after the end of a PDF, or
    /// at the end of the file. `None` when the data is no PDF.
    fn inner_end(&mut self, data: u64) -> Result<Option<u64>, ArchiveError> {
        const END: &[u8] = b"%%EOF";
        let mut start = [0; 1024];
        let count = self.source.peek(data, &mut start)?;
        let start = &start[..count];
        // A PDF after the end mark is not in the data.
        let mark = start.windows(9).position(|bytes| bytes == b"endstream");
        let start = &start[..mark.unwrap_or(count)];
        if !start.windows(5).any(|bytes| bytes == b"%PDF-") {
            return Ok(None);
        }
        let length = self.len();
        let mut at = data;
        while at < length {
            let window = self.source.window(at, 4096)?;
            let size = window.len();
            let mut from = 0;
            while let Some(found) = window[from..].windows(END.len()).position(|it| it == END) {
                from += found + END.len();
                let rest = &window[from..];
                let spaces = rest.iter().take_while(|&&byte| is_space(byte)).count();
                if rest[spaces..].starts_with(b"endstream") {
                    return Ok(Some(at + from as u64));
                }
            }
            if at + size as u64 >= length {
                break;
            }
            at += (size - OVERLAP) as u64;
        }
        Ok(Some(length))
    }

    /// Leave out what was found in the data of a stream whose length is in
    /// another object.
    fn drop_inner(&mut self, scan: &mut Scan) -> Result<(), ArchiveError> {
        let held = self.budget.held();
        self.budget
            .take((scan.lengths.len() + scan.objects.len()) as u64 * TABLE_ROW)?;
        let mut places: HashMap<u32, Vec<u64>> = HashMap::new();
        for (_, number, _) in &scan.lengths {
            places.entry(*number).or_default();
        }
        for found in &scan.objects {
            if let Some(places) = places.get_mut(&found.number) {
                places.push(found.at);
            }
        }
        let mut inner: Vec<(u64, u64)> = Vec::new();
        for (data, number, stream) in std::mem::take(&mut scan.lengths) {
            if inner.last().is_some_and(|&(_, end)| data < end) {
                continue;
            }
            let mut found = None;
            // The newest object of the number that gives the right length.
            for &at in places.get(&number).into_iter().flatten().rev().take(4) {
                let held = self.budget.held();
                let length = self.parse(at, at.saturating_add(256), Some(number));
                let length = tolerate(length.map_err(ArchiveError::from))?;
                self.budget.back_to(held);
                let end = length
                    .and_then(|object| object.value.integer())
                    .and_then(|length| data.checked_add_signed(length).filter(|end| *end >= data));
                if let Some(end) = end
                    && self.ends_at(data, end)?.is_some()
                {
                    found = Some(end);
                    break;
                }
            }
            if found.is_none() {
                found = self.inner_end(data)?;
                if found == Some(self.len()) {
                    self.note_open(&stream, scan)?;
                }
            }
            if let Some(end) = found {
                inner.push((data, end));
                scan.end = scan.end.max(end);
            }
        }
        let is_inner = |at: u64| {
            let next = inner.partition_point(|&(start, _)| start <= at);
            next > 0 && at < inner[next - 1].1
        };
        scan.objects.retain(|found| !is_inner(found.at));
        scan.trailers.retain(|(at, _)| !is_inner(*at));
        scan.encryption.retain(|(at, _)| !is_inner(*at));
        scan.overrun.retain(|stream| !is_inner(stream.at));
        self.budget.back_to(held);
        Ok(())
    }

    /// Make the table from what the pass over the file found. The last
    /// object of a number counts, when it can be read. Gives the encryption
    /// record that was found when no trailer says whether there is one.
    fn enter_scan(&mut self, scan: &Scan) -> Result<Option<u32>, ArchiveError> {
        // The newest objects that cannot be read, when there is an older one.
        let mut broken: HashMap<u32, u64> = HashMap::new();
        for found in &scan.objects {
            let place = Place::At(found.at, found.generation);
            if found.kind == Kind::Broken && self.table.contains_key(&found.number) {
                if broken.insert(found.number, found.at).is_none() {
                    self.budget.take(TABLE_ROW)?;
                }
                continue;
            }
            broken.remove(&found.number);
            if self.table.insert(found.number, place).is_none() {
                self.budget.take(TABLE_ROW)?;
            }
        }
        self.outdated = broken.into_iter().collect();
        self.outdated.sort_unstable_by_key(|&(_, at)| at);
        for (_, trailer) in scan.trailers.iter().rev() {
            self.keep_trailer(trailer)?;
        }
        if self.trailer.iter().any(|(key, _)| *key == "Root") {
            return Ok(None);
        }
        if let Some(found) = scan
            .objects
            .iter()
            .rev()
            .find(|found| found.kind == Kind::Catalog)
        {
            let root = Value::Reference((found.number, found.generation));
            self.trailer.push(("Root", root));
        }
        Ok(scan.encryption.last().map(|&(_, number)| number))
    }

    /// See whether the end of a document without a table is missing.
    fn find_cut(&mut self, header: u64, scan: &Scan) -> Result<(), ArchiveError> {
        if let Some(open) = scan.overrun.iter().find(|stream| stream.has_objects) {
            self.after = None;
            self.cut = Some(open.reason());
            return Ok(());
        }
        // A trailer after all objects says that all of them are there.
        let last = scan.objects.last().map(|found| found.at);
        let trailer = scan.trailers.last().map(|(at, _)| *at);
        let is_whole = trailer > last;
        // The mark can be the one of a PDF that is stored in this one.
        let has_end = self.mark.is_some_and(|mark| mark >= scan.end);
        if !has_end {
            self.after = None;
            self.is_unmarked = false;
            if is_whole {
                self.cut = None;
            }
        }
        if self.cut.is_some() {
            return Ok(());
        }
        if !has_end && !is_whole {
            self.cut = Some(
                "the end of the document is missing, so files that come after it are not listed"
                    .into(),
            );
            return Ok(());
        }
        let left = self.len().saturating_sub(header);
        // One with objects or a trailer after it only has a wrong length.
        let mut overrun = scan.overrun.iter();
        if let Some(open) = overrun.find(|open| last == Some(open.at) && !is_whole) {
            self.cut = Some(open.reason());
        } else if let Some(length) = self.linear_length(scan)?
            && length > left
        {
            self.cut = Some(format!(
                "the document should have {length} bytes and has {left}, so files can be missing"
            ));
        }
        Ok(())
    }

    /// The length that a document made for the web gives in its first object.
    fn linear_length(&mut self, scan: &Scan) -> Result<Option<u64>, ArchiveError> {
        let Some(first) = scan.objects.first().copied() else {
            return Ok(None);
        };
        let held = self.budget.held();
        let end = first.at.saturating_add(SCANNED_START);
        let object = self.parse(first.at, end, None);
        let object = tolerate(object.map_err(ArchiveError::from))?;
        self.budget.back_to(held);
        let length = object.as_ref().and_then(|object| {
            let dict = object.dict().filter(|dict| dict.has("Linearized"))?;
            dict.get("L")?.integer()
        });
        Ok(length.and_then(|length| u64::try_from(length).ok()))
    }

    /// Add the objects of the object streams, which need the key of an
    /// encrypted document.
    fn enter_containers(&mut self, scan: &Scan) -> Result<(), ArchiveError> {
        let held = scan.objects.len() as u64 * TABLE_ROW;
        self.budget.take(held)?;
        // Where each object is that is in the table by now.
        let mut newest: HashMap<u32, u64> = HashMap::new();
        for (count, found) in scan.objects.iter().enumerate() {
            if count % 1024 == 0 {
                self.budget.cancel.check()?;
            }
            if found.kind != Kind::Broken {
                newest.insert(found.number, found.at);
            }
        }
        for found in scan
            .objects
            .iter()
            .filter(|found| found.kind == Kind::Container)
        {
            // A later object of the same number took its place.
            if self.table.get(&found.number) != Some(&Place::At(found.at, found.generation)) {
                continue;
            }
            let stream = match self.object_stream(found.number) {
                Ok(stream) => stream,
                Err(ArchiveError::InvalidArchive(reason) | ArchiveError::Unsupported(reason)) => {
                    self.budget.take(TABLE_ROW + reason.len() as u64)?;
                    let place = self.describe_container(found.number);
                    self.unread
                        .insert(found.number, format!("{place} cannot be read ({reason})"));
                    continue;
                }
                Err(error) => return Err(error),
            };
            for (index, &(number, start)) in stream.objects.iter().enumerate() {
                if start == usize::MAX || newest.get(&number).is_some_and(|&at| at > found.at) {
                    continue;
                }
                newest.insert(number, found.at);
                let place = Place::In(found.number, index as u32);
                if self.table.insert(number, place).is_none() {
                    self.budget.take(TABLE_ROW)?;
                }
            }
        }
        self.budget.give_back(held);
        Ok(())
    }
}

impl Overrun {
    fn reason(&self) -> String {
        let Self { number, at, .. } = self;
        format!(
            "the data of object {number} at byte {at} goes on after the end of the file, so files can be missing"
        )
    }
}

impl ObjectStream {
    /// What the number and the place of an object take.
    const ROW: u64 = 48;

    /// Where the object `number` starts, which should be at `index`.
    fn find(&self, number: u32, index: u32) -> Option<usize> {
        let of = |index: u32| self.objects.get(index as usize).copied();
        let found = of(index).filter(|(found, _)| *found == number).or_else(|| {
            let first = self
                .by_number
                .partition_point(|&index| of(index).is_some_and(|(found, _)| found < number));
            of(*self.by_number.get(first)?).filter(|(found, _)| *found == number)
        });
        found
            .map(|(_, start)| start)
            .filter(|start| *start != usize::MAX)
    }

    pub fn cost(&self) -> u64 {
        self.data.capacity() as u64 + self.objects.len() as u64 * Self::ROW
    }
}

/// Whether a dictionary is the record of the standard encryption.
fn is_encryption(dict: &Dict) -> bool {
    dict.is("Filter", "Standard") && ["V", "R", "O", "U"].iter().all(|key| dict.has(key))
}

/// Whether a dictionary can be the catalog of a document.
pub(super) fn is_catalog(dict: &Dict) -> bool {
    // A list of names is a part of a tree with names.
    let names = dict.get("Names").filter(|names| names.array().is_none());
    let has_part = names.is_some() || dict.has("AcroForm");
    dict.is("Type", "Catalog") || dict.has("Pages") || (has_part && !dict.has("Type"))
}

/// Whether a trailer has something of its own under this key.
fn is_trailer_key(key: &[u8]) -> bool {
    let mut known = TRAILER.iter().chain(&TRAILER_OTHERS);
    known.any(|known| known.as_bytes() == key)
}

fn generation_of(recorded: u64) -> u16 {
    u16::try_from(recorded).unwrap_or(u16::MAX)
}

fn not_there() -> Problem {
    Problem::Damaged("it is not where the table says".into())
}

/// The number and the generation in the header of an object.
fn object_key(cursor: &mut Cursor<'_>) -> Result<Reference, Problem> {
    let number = cursor.count()?;
    let generation = cursor.count()?;
    let word = cursor.word()?;
    match (u32::try_from(number), u16::try_from(generation), word) {
        (Ok(number), Ok(generation), b"obj") => Ok((number, generation)),
        _ => Err(not_there()),
    }
}

/// The place of an object that is not in the file.
const NO_PLACE: Place = Place::At(u64::MAX, 0);

const ODD_START: &str = "its data does not start on a new line";
const ODD_KEY: &str = "the table has another generation for it";
const ODD_WORD: &str = "a word in it is no value";
const ODD_END: &str = "something else follows its value";

/// What comes after the value of an object.
enum After {
    /// Its end, or the next thing of the file.
    End,
    /// The data of a stream, so many bytes further, and whether it starts on
    /// a line of its own.
    Data {
        skip: usize,
        is_line: bool,
    },
    Other,
}

/// Look at what comes after the value of an object, which is a dictionary or
/// not. Many programs leave the mark of the end out.
fn after_value(cursor: &Cursor<'_>, is_dict: bool) -> Result<After, Problem> {
    if is_dict && let Some((skip, is_line)) = stream_start(cursor)? {
        return Ok(After::Data { skip, is_line });
    }
    let mut ahead = *cursor;
    ahead.skip();
    if is_dict && ahead.take(b">>") {
        // Its end is there twice.
        ahead.skip();
    }
    if ahead.rest.len() < HEADER && !ahead.last {
        return Err(Problem::Short);
    }
    let start = &ahead.rest[..ahead.rest.len().min(HEADER)];
    let words: [&[u8]; 4] = [b"endobj", b"xref", b"trailer", b"startxref"];
    let ends = words
        .iter()
        .any(|word| start.starts_with(word) || word.starts_with(start))
        || (is_dict && b"stream".starts_with(start))
        || object_key(&mut Cursor::new(start, true)).is_ok()
        || (start.len() < HEADER && is_header_start(start));
    Ok(if ends { After::End } else { After::Other })
}

/// How far the data of a stream is from the end of its dictionary, when the
/// object is one, and whether it starts on a line of its own.
fn stream_start(cursor: &Cursor<'_>) -> Result<Option<(usize, bool)>, Problem> {
    let mut ahead = *cursor;
    ahead.skip();
    // The keyword and the end of its line.
    if ahead.rest.len() < 16 && !ahead.last {
        return Err(Problem::Short);
    }
    if !ahead.take(b"stream") {
        return Ok(None);
    }
    let spaces = ahead
        .rest
        .iter()
        .take_while(|&&byte| matches!(byte, b' ' | b'\t'))
        .count();
    if matches!(ahead.rest.get(spaces), Some(b'\r' | b'\n')) {
        ahead.rest = &ahead.rest[spaces..];
    }
    let is_line = ahead.take(b"\r\n") || ahead.take(b"\n") || ahead.take(b"\r");
    Ok(Some((cursor.rest.len() - ahead.rest.len(), is_line)))
}

fn decrypt_strings(value: &mut Value, cipher: Cipher, key: &FileKey) {
    match value {
        Value::String(bytes) => {
            // A string that is no whole block was not encrypted.
            let _ = cipher.string(key, bytes);
        }
        Value::Array(items) => {
            for item in items {
                decrypt_strings(item, cipher, key);
            }
        }
        Value::Dict(dict) => {
            for value in dict.values_mut() {
                decrypt_strings(value, cipher, key);
            }
        }
        _ => {}
    }
}

/// How much is read of an object in the pass over the file, when `spent`
/// bytes were read for objects that have no end, up to `at`.
fn room(spent: u64, at: u64) -> u64 {
    if spent > SCANNED_VALUE + at * SCAN_CREDIT {
        SCANNED_START
    } else {
        SCANNED_VALUE
    }
}

/// What the pass over the file looks for.
enum Mark {
    Object {
        number: u32,
        generation: u16,
        /// Where the header of the object starts and ends.
        start: usize,
        after: usize,
    },
    Trailer {
        after: usize,
    },
}

fn next_mark(window: &[u8]) -> Option<Mark> {
    const TRAILER: &[u8] = b"trailer";
    let mut at = 0;
    while let Some(skip) = window[at..]
        .iter()
        .position(|&byte| byte == b'j' || byte == b'l')
    {
        let found = at + skip;
        at = found + 1;
        if window[found] == b'l' {
            let start = found.saturating_sub(4);
            if window[start..].starts_with(TRAILER) {
                return Some(Mark::Trailer {
                    after: start + TRAILER.len(),
                });
            }
            continue;
        }
        if window[..=found].ends_with(b"obj")
            && window
                .get(at)
                .is_none_or(|next| !next.is_ascii_alphanumeric())
            && let Some(((number, generation), start)) = object_header(&window[..found - 2])
        {
            return Some(Mark::Object {
                number,
                generation,
                start,
                after: at,
            });
        }
    }
    None
}

/// Whether `bytes` are the start of the header of an object and nothing else.
fn is_header_start(bytes: &[u8]) -> bool {
    let mut parts = bytes
        .split(|&byte| is_space(byte))
        .filter(|part| !part.is_empty());
    let mut is_number = || {
        let part = parts.next();
        part.map(|part| part.iter().all(u8::is_ascii_digit))
    };
    match (is_number(), is_number()) {
        (Some(true), None) => true,
        (Some(true), Some(true)) => match parts.next() {
            None => true,
            Some(word) => b"obj".starts_with(word) && parts.next().is_none(),
        },
        _ => false,
    }
}

/// The number and the generation of the object whose header ends where
/// `before` does, and where the header starts.
fn object_header(before: &[u8]) -> Option<(Reference, usize)> {
    let spaces = |end: usize| {
        let count = before[..end]
            .iter()
            .rev()
            .take(OVERLAP / 4)
            .take_while(|&&byte| is_space(byte))
            .count();
        (count > 0).then(|| end - count)
    };
    let digits = |end: usize| {
        let count = before[..end]
            .iter()
            .rev()
            .take(10)
            .take_while(|byte| byte.is_ascii_digit())
            .count();
        let text = std::str::from_utf8(&before[end - count..end]).ok()?;
        Some((text.parse::<u64>().ok()?, end - count))
    };
    let (generation, start) = digits(spaces(before.len())?)?;
    let (number, start) = digits(spaces(start)?)?;
    let key = (u32::try_from(number).ok()?, u16::try_from(generation).ok()?);
    Some((key, start))
}
