//! The objects of a PDF (ISO 32000-1, 7.5): the cross-reference tables and
//! streams of all updates, the objects at their offsets and in object
//! streams, and where the data of a stream is. The file is read in parts,
//! as it is needed. When the tables do not lead to the objects, one pass
//! over the file finds them.

use std::collections::{HashMap, HashSet, VecDeque};
use std::io::Read;
use std::rc::Rc;

use super::crypt::{Cipher, Crypt, FileKey, Method};
use super::filters::{self, MOST_FILTERS, Packed};
use super::syntax::{Budget, Cursor, Dict, Problem, Reference, Value, is_space};
use crate::archive::provider::BudgetReader;
use crate::archive::{ArchiveError, ArchivePassword, PasswordEvidence};

/// What is read of the file at once.
const PAGE: usize = 64 * 1024;
/// Where the header and the offset of the last table have to be.
const EDGE: u64 = 2048;
/// What the reader looks at to see that an object is a stream, in a file
/// without a table.
const SCANNED_VALUE: u64 = 64 * 1024;
/// The start of an object is found when at least this much is together.
const OVERLAP: usize = 40;
/// Unpacked object streams, and objects, that are kept for the next use.
const KEPT_STREAMS: u64 = 32 * 1024 * 1024;
const KEPT_OBJECTS: u64 = 8 * 1024 * 1024;
/// References to references.
const MOST_STEPS: usize = 16;
const TABLE_ROW: u64 = 48;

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
    At(u64),
    /// In an object stream, at this index.
    In(u32, u32),
}

#[derive(Debug)]
pub(super) struct Object {
    pub key: Reference,
    pub value: Value,
    /// Where the data of a stream starts.
    pub data: Option<u64>,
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
    /// The length is wrong, and the data goes up to the first end mark.
    Found,
    /// There is no end mark.
    Missing,
}

/// What a stream is for, which decides how it is encrypted.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum Use {
    Any,
    Attachment,
    Metadata,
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
}

#[derive(Debug)]
struct ObjectStream {
    data: Vec<u8>,
    /// The number of each object and where it is in `data`.
    objects: Vec<(u32, usize)>,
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
}

/// An object that the pass over the file found.
#[derive(Clone, Copy)]
struct Found {
    number: u32,
    at: u64,
    kind: Kind,
}

#[derive(Clone, Copy, Eq, PartialEq)]
enum Kind {
    Plain,
    Catalog,
    Container,
}

/// What the pass over the file found, in the order of the file.
#[derive(Default)]
struct Scan {
    objects: Vec<Found>,
    trailers: Vec<(u64, Dict)>,
    /// Streams whose length is another object, and where their data starts.
    lengths: Vec<(u64, u32)>,
}

pub(super) struct Document {
    source: Source,
    pub budget: Budget,
    table: HashMap<u32, Place>,
    /// Where something starts, in order. An object ends before the next one.
    starts: Vec<u64>,
    /// `Root`, `Encrypt`, `ID` and `Info` of the newest trailer that has
    /// them.
    trailer: Vec<(&'static str, Value)>,
    /// The offsets of the document count from here.
    base: u64,
    pub crypt: Option<Crypt>,
    /// `None` while the document needs a password for some of its data.
    pub key: Option<FileKey>,
    encrypt_object: Option<u32>,
    objects: HashMap<u32, (Rc<Object>, u64)>,
    object_order: VecDeque<u32>,
    objects_held: u64,
    streams: HashMap<u32, Rc<ObjectStream>>,
    stream_order: VecDeque<u32>,
    streams_held: u64,
    /// Object streams that could not be read, so that nobody tries again
    /// for each object of them.
    broken: HashMap<u32, String>,
    /// Objects that are not where the table says.
    lost: HashSet<u32>,
    scanned: bool,
    /// How many tables the document has: one more than its updates.
    pub tables: u64,
    /// Why the tables could not be read.
    pub repaired: Option<String>,
    cut: bool,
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
            starts: Vec::new(),
            trailer: Vec::new(),
            base: 0,
            crypt: None,
            key: None,
            encrypt_object: None,
            objects: HashMap::new(),
            object_order: VecDeque::new(),
            objects_held: 0,
            streams: HashMap::new(),
            stream_order: VecDeque::new(),
            streams_held: 0,
            broken: HashMap::new(),
            lost: HashSet::new(),
            scanned: false,
            tables: 0,
            repaired: None,
            cut: false,
            mended: 0,
            version: String::new(),
        };
        let header = document.header()?;
        let mut result = document.read_tables();
        if header > 0 && result.as_ref().is_err_and(is_local) {
            document.forget_tables();
            document.base = header;
            result = document.read_tables();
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
        if let Some(scan) = &scan {
            document.enter_scan(scan)?;
        }
        document.order()?;
        document.set_crypt(password)?;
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
        let start = self.source.window(0, EDGE as usize)?;
        let start = &start[..start.len().min(EDGE as usize)];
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

    /// The document ends before the offset of its last table.
    pub fn is_cut(&self) -> bool {
        self.cut
    }

    pub fn bytes_read(&self) -> u64 {
        self.source.reader.bytes_read()
    }

    // The tables.

    fn forget_tables(&mut self) {
        self.budget
            .give_back(self.table.len() as u64 * TABLE_ROW + self.starts.len() as u64 * 8);
        self.table = HashMap::new();
        self.starts = Vec::new();
        self.trailer = Vec::new();
        self.tables = 0;
        self.forget_objects();
    }

    fn forget_objects(&mut self) {
        self.budget.give_back(self.objects_held);
        self.objects_held = 0;
        self.objects.clear();
        self.object_order.clear();
        self.drop_streams(0);
        self.broken.clear();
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
            let mut cursor = Cursor { rest: window, last };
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

    fn read_tables(&mut self) -> Result<(), ArchiveError> {
        let length = self.len();
        let from = length.saturating_sub(EDGE);
        let tail = self.source.window(from, EDGE as usize)?;
        let mark = b"startxref";
        let at = tail.windows(mark.len()).rposition(|bytes| bytes == mark);
        self.cut = at.is_none();
        let at = at.ok_or_else(|| damaged("the end of the PDF is missing"))?;
        let mut at = from + (at + mark.len()) as u64;
        let start = self.token(&mut at, |cursor| cursor.count())?;
        let mut todo = vec![start];
        let mut seen = HashSet::new();
        while let Some(start) = todo.pop() {
            if !seen.insert(start) {
                continue;
            }
            self.budget.take(TABLE_ROW)?;
            let at = start
                .checked_add(self.base)
                .filter(|&at| at < length)
                .ok_or_else(|| damaged("a cross-reference table of the PDF is outside the file"))?;
            let trailer = self.read_table(at)?;
            let offset = |key| {
                let offset = trailer.get(key).and_then(Value::integer)?;
                u64::try_from(offset).ok()
            };
            // The stream of a hybrid file adds to the table that names it.
            todo.extend(offset("Prev"));
            todo.extend(offset("XRefStm"));
            self.keep_trailer(&trailer)?;
            self.tables += 1;
        }
        if self.trailer.iter().all(|(key, _)| *key != "Root") {
            return Err(damaged("the PDF does not say where its catalog is"));
        }
        Ok(())
    }

    /// Keep what a newer trailer does not have.
    fn keep_trailer(&mut self, trailer: &Dict) -> Result<(), ArchiveError> {
        for key in ["Root", "Encrypt", "ID", "Info"] {
            if let Some(value) = trailer.get(key)
                && self.trailer.iter().all(|(found, _)| *found != key)
            {
                self.trailer.push((key, value.clone()));
            }
        }
        Ok(())
    }

    fn trailer(&self, key: &str) -> Value {
        let found = self.trailer.iter().find(|(found, _)| *found == key);
        found.map_or(Value::Null, |(_, value)| value.clone())
    }

    pub fn root(&self) -> Value {
        self.trailer("Root")
    }

    fn enter(
        table: &mut HashMap<u32, Place>,
        budget: &mut Budget,
        number: u64,
        place: Place,
    ) -> Result<(), ArchiveError> {
        if let Ok(number) = u32::try_from(number)
            && let std::collections::hash_map::Entry::Vacant(row) = table.entry(number)
        {
            budget.take(TABLE_ROW)?;
            row.insert(place);
        }
        Ok(())
    }

    /// Read the table at `at` and give its trailer.
    fn read_table(&mut self, at: u64) -> Result<Dict, ArchiveError> {
        let mut next = at;
        if self
            .token(&mut next, |cursor| Ok(cursor.takes(b"xref")))
            .is_ok_and(|found| found)
        {
            return self.read_rows(next);
        }
        let held = self.budget.held();
        let object = self.parse(at, u64::MAX)?;
        self.budget.back_to(held);
        match object.dict() {
            Some(dict) if dict.is("Type", "XRef") && object.data.is_some() => {
                self.read_packed_rows(&object)?;
                Ok(dict.clone())
            }
            _ => Err(damaged(
                "the PDF has no cross-reference table where it says",
            )),
        }
    }

    fn read_rows(&mut self, mut at: u64) -> Result<Dict, ArchiveError> {
        loop {
            let first = self.token(&mut at, |cursor| {
                if cursor.takes(b"trailer") {
                    return Ok(None);
                }
                Ok(Some((cursor.count()?, cursor.count()?)))
            })?;
            let Some((first, count)) = first else {
                let held = self.budget.held();
                let (value, _) =
                    self.read_value(at, u64::MAX, |cursor, budget| cursor.value(budget))?;
                self.budget.back_to(held);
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
                let place = match self.base.checked_add(offset) {
                    Some(at) if used && offset > 0 => Place::At(at),
                    _ => Place::Free,
                };
                let number = first.saturating_add(index);
                Self::enter(&mut self.table, &mut self.budget, number, place)?;
            }
        }
    }

    /// Read the rows of a cross-reference stream.
    fn read_packed_rows(&mut self, object: &Object) -> Result<(), ArchiveError> {
        let wrong = || damaged("the cross-reference stream of the PDF is damaged");
        let dict = object.dict().ok_or_else(wrong)?;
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
                        Some(at) if second > 0 => Place::At(at),
                        _ => Place::Free,
                    },
                    2 => match (u32::try_from(second), u32::try_from(third)) {
                        (Ok(stream), Ok(index)) => Place::In(stream, index),
                        _ => Place::Free,
                    },
                    // A kind that is not known stands for no object.
                    _ => Place::Free,
                };
                Self::enter(table, budget, first.saturating_add(index), place)?;
            }
        }
        budget.give_back(memory);
        Ok(())
    }

    /// Note where the objects start.
    fn order(&mut self) -> Result<(), ArchiveError> {
        self.budget.give_back(self.starts.len() as u64 * 8);
        let length = self.len();
        self.budget.take(self.table.len() as u64 * 8)?;
        let mut starts: Vec<u64> = self
            .table
            .values()
            .filter_map(|place| match place {
                Place::At(at) if *at < length => Some(*at),
                _ => None,
            })
            .collect();
        starts.sort_unstable();
        starts.dedup();
        self.budget
            .give_back((self.table.len() - starts.len()) as u64 * 8);
        self.starts = starts;
        Ok(())
    }

    /// Where the thing that starts at `at` has to end.
    fn end_of(&self, at: u64) -> u64 {
        let next = self.starts.partition_point(|&start| start <= at);
        self.starts.get(next).copied().unwrap_or(self.len())
    }

    /// The numbers of all objects, in the order in which they are quick to
    /// read.
    pub fn numbers(&mut self) -> Result<Vec<u32>, ArchiveError> {
        self.budget.take(self.table.len() as u64 * 4)?;
        let mut numbers: Vec<u32> = self
            .table
            .iter()
            .filter(|(_, place)| **place != Place::Free)
            .map(|(number, _)| *number)
            .collect();
        numbers.sort_unstable_by_key(|number| match self.table[number] {
            Place::In(stream, index) => (1, u64::from(stream), index, *number),
            Place::At(at) => (0, at, 0, *number),
            Place::Free => (2, 0, 0, *number),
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
    ) -> Result<(T, u64), ArchiveError> {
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
            let mut cursor = Cursor { rest: window, last };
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

    /// The object whose header is at `at`.
    fn parse(&mut self, at: u64, end: u64) -> Result<Object, ArchiveError> {
        let ((key, value, data), end) = self.read_value(at, end, |cursor, budget| {
            let number = cursor.count()?;
            let generation = cursor.count()?;
            let word = cursor.word()?;
            let (Ok(number), Ok(generation), b"obj") =
                (u32::try_from(number), u16::try_from(generation), word)
            else {
                return Err(Problem::Damaged(
                    "a PDF object is not where the table says".into(),
                ));
            };
            let value = if cursor.takes(b"endobj") {
                Value::Null
            } else {
                cursor.value(budget)?
            };
            let data = match &value {
                Value::Dict(_) => stream_start(cursor)?,
                _ => None,
            };
            let left = data.map(|left| left as u64);
            Ok(((number, generation), value, left))
        })?;
        Ok(Object {
            key,
            value,
            data: data.map(|skip| end + skip),
            end,
        })
    }

    fn read_object(&mut self, number: u32) -> Result<Object, ArchiveError> {
        let nothing = Object {
            key: (number, 0),
            value: Value::Null,
            data: None,
            end: 0,
        };
        match self.table.get(&number).copied().unwrap_or(Place::Free) {
            Place::Free => Ok(nothing),
            Place::At(at) => {
                let mut result = self.parse(at, self.end_of(at));
                if result.as_ref().is_ok_and(|object| object.key.0 != number) {
                    result = Err(damaged("a PDF object is not where the table says"));
                }
                let mut object = match result {
                    Ok(object) => object,
                    Err(error) => {
                        if is_local(&error) {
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
                Ok(object)
            }
            Place::In(stream, index) => {
                let stream = self.object_stream(stream)?;
                let found = stream
                    .objects
                    .get(index as usize)
                    .filter(|(found, _)| *found == number)
                    .or_else(|| stream.objects.iter().find(|(found, _)| *found == number));
                let Some(&(_, start)) = found else {
                    return Err(damaged("an object stream lacks an object of the PDF"));
                };
                let next = stream.starts.partition_point(|&other| other <= start);
                let next = stream.starts.get(next).copied();
                let end = next.unwrap_or(stream.data.len());
                let mut cursor = Cursor {
                    rest: stream.data.get(start..end).unwrap_or_default(),
                    last: stream.whole || next.is_some(),
                };
                Ok(Object {
                    value: cursor.value(&mut self.budget)?,
                    ..nothing
                })
            }
        }
    }

    /// The object `number`, which is null when the document has none.
    pub fn load(&mut self, number: u32) -> Result<Rc<Object>, ArchiveError> {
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
        while (self.objects_held > KEPT_OBJECTS || self.object_order.len() > 1024)
            && self.object_order.len() > 1
        {
            let oldest = self.object_order.pop_front().unwrap_or_default();
            if let Some((_, cost)) = self.objects.remove(&oldest) {
                self.objects_held -= cost;
                self.budget.give_back(cost);
            }
        }
        Ok(object)
    }

    /// What is in memory besides the objects and object streams that are
    /// kept for the next use.
    fn others(&self) -> u64 {
        self.budget
            .held()
            .saturating_sub(self.objects_held + self.streams_held)
    }

    /// Give back what was taken since `others` was what it says.
    fn settle(&mut self, others: u64) {
        self.budget
            .back_to(others + self.objects_held + self.streams_held);
    }

    /// Drop the oldest object streams until at most `most` bytes are kept.
    fn drop_streams(&mut self, most: u64) {
        while self.streams_held > most || (most == 0 && !self.streams.is_empty()) {
            let Some(oldest) = self.stream_order.pop_front() else {
                return;
            };
            if let Some(stream) = self.streams.remove(&oldest) {
                self.streams_held -= stream.cost();
                self.budget.give_back(stream.cost());
            }
        }
    }

    fn object_stream(&mut self, number: u32) -> Result<Rc<ObjectStream>, ArchiveError> {
        if let Some(stream) = self.streams.get(&number) {
            return Ok(Rc::clone(stream));
        }
        if let Some(reason) = self.broken.get(&number) {
            return Err(damaged(reason.clone()));
        }
        self.drop_streams(KEPT_STREAMS);
        let others = self.others();
        match self.read_object_stream(number) {
            Ok(stream) => {
                let stream = Rc::new(stream);
                self.streams_held += stream.cost();
                self.stream_order.push_back(number);
                self.streams.insert(number, Rc::clone(&stream));
                self.settle(others);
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
        if !matches!(self.table.get(&number), Some(Place::At(_))) {
            return Err(wrong());
        }
        let object = self.load(number)?;
        let dict = object.dict().ok_or_else(wrong)?;
        let integer = |value: Option<i64>| value.and_then(|value| usize::try_from(value).ok());
        let count = integer(self.integer(dict, "N")?).ok_or_else(wrong)?;
        let first = integer(self.integer(dict, "First")?).ok_or_else(wrong)?;
        let content = self.content_of(&object, Use::Any)?;
        let mut data = Vec::new();
        let whole = match self.read_into(&content.packed, u64::MAX, &mut data) {
            Ok(()) => true,
            // The objects before the damage can still be read.
            Err(error) if is_local(&error) && !data.is_empty() => false,
            Err(error) => return Err(error),
        };
        let mut objects = Vec::new();
        let mut header = Cursor {
            rest: data.get(..first).unwrap_or(&data),
            last: first <= data.len(),
        };
        for _ in 0..count {
            let pair = header
                .count()
                .and_then(|number| Ok((number, header.count()?)));
            let Ok((number, offset)) = pair else {
                break;
            };
            let start = usize::try_from(offset)
                .ok()
                .and_then(|offset| offset.checked_add(first))
                .filter(|&start| start < data.len());
            if let (Ok(number), Some(start)) = (u32::try_from(number), start) {
                self.budget.take(ObjectStream::ROW)?;
                objects.push((number, start));
            }
        }
        let mut starts: Vec<usize> = objects.iter().map(|&(_, start)| start).collect();
        starts.sort_unstable();
        Ok(ObjectStream {
            data,
            objects,
            starts,
            whole,
        })
    }

    /// The value, after its references. A reference to nothing, in a circle
    /// or to a damaged object gives null.
    pub fn resolve(&mut self, value: &Value) -> Result<Value, ArchiveError> {
        let Value::Reference((number, _)) = value else {
            return Ok(value.clone());
        };
        Ok(match self.follow(*number)? {
            Some(object) => object.value.clone(),
            None => Value::Null,
        })
    }

    /// The object that a reference leads to in the end.
    pub fn follow(&mut self, mut number: u32) -> Result<Option<Rc<Object>>, ArchiveError> {
        for _ in 0..MOST_STEPS {
            let Some(object) = tolerate(self.load(number))? else {
                return Ok(None);
            };
            match object.value {
                Value::Reference((next, _)) => number = next,
                _ => return Ok(Some(object)),
            }
        }
        Ok(None)
    }

    pub fn get(&mut self, dict: &Dict, key: &str) -> Result<Value, ArchiveError> {
        dict.get(key)
            .map_or(Ok(Value::Null), |value| self.resolve(value))
    }

    pub fn integer(&mut self, dict: &Dict, key: &str) -> Result<Option<i64>, ArchiveError> {
        Ok(self.get(dict, key)?.integer())
    }

    /// The dictionary, with no reference in it or in the dictionaries and
    /// lists `depth` levels in it.
    pub fn flat(&mut self, value: &Value, depth: usize) -> Result<Value, ArchiveError> {
        let mut value = self.resolve(value)?;
        if depth > 0 {
            match &mut value {
                Value::Dict(dict) => {
                    for value in dict.values_mut() {
                        *value = self.flat(value, depth - 1)?;
                    }
                }
                Value::Array(items) => {
                    for item in items {
                        *item = self.flat(item, depth - 1)?;
                    }
                }
                _ => {}
            }
        }
        Ok(value)
    }

    // The streams.

    /// Whether the end mark of a stream is at `at`.
    fn ends_at(&mut self, at: u64) -> Result<bool, ArchiveError> {
        if at > self.len() {
            return Ok(false);
        }
        let window = self.source.window(at, 32)?;
        let spaces = window.iter().take_while(|&&byte| is_space(byte)).count();
        let rest = &window[spaces..];
        Ok(rest.starts_with(b"endstream") || rest.starts_with(b"endobj"))
    }

    /// Where the data of the stream `object` is.
    fn locate(&mut self, object: &Object) -> Result<(u64, u64, Ending), ArchiveError> {
        let (Some(at), Some(dict)) = (object.data, object.dict()) else {
            return Err(damaged("a PDF object is not the stream that it should be"));
        };
        let stated = self.integer(dict, "Length")?;
        if let Some(length) = stated.and_then(|length| u64::try_from(length).ok())
            && let Some(end) = at.checked_add(length)
            && self.ends_at(end)?
        {
            return Ok((at, length, Ending::Stated));
        }
        let bound = self.end_of(at);
        let mark = b"endstream";
        let mut from = at;
        while from < bound {
            let window = self.source.window(from, 4096)?;
            let size = usize::try_from(bound - from).unwrap_or(usize::MAX);
            let window = &window[..window.len().min(size)];
            if let Some(found) = window.windows(mark.len()).position(|bytes| bytes == mark) {
                let mut end = from + found as u64;
                let before = end.saturating_sub(2).max(at);
                let line = self.source.window(before, 2)?;
                let line = &line[..(end - before) as usize];
                end -= match line {
                    [b'\r', b'\n'] => 2,
                    [.., b'\r' | b'\n'] => 1,
                    _ => 0,
                };
                return Ok((at, end - at, Ending::Found));
            }
            if window.len() as u64 >= bound - from {
                break;
            }
            from += (window.len() - (mark.len() - 1)) as u64;
        }
        Ok((at, bound.saturating_sub(at), Ending::Missing))
    }

    /// Where the content of a stream is, and what gives it.
    pub fn content_of(&mut self, object: &Object, purpose: Use) -> Result<Content, ArchiveError> {
        let (at, length, ending) = self.locate(object)?;
        let dict = object
            .dict()
            .ok_or_else(|| damaged("a PDF object is not the stream that it should be"))?;
        if let Some(file) = dict.get("F") {
            let file = self.resolve(file)?;
            let name = match &file {
                Value::String(name) => super::syntax::text(name),
                Value::Dict(file) => match file.first(&["UF", "F"]) {
                    Some(name) => {
                        let name = self.resolve(name)?;
                        super::syntax::text(name.string().unwrap_or_default())
                    }
                    None => String::new(),
                },
                _ => String::new(),
            };
            return Err(ArchiveError::Unsupported(format!(
                "its data is in another file, “{}”, which ArcForge does not open",
                name.escape_debug()
            )));
        }
        let list = |value: Value| match value {
            Value::Array(items) => items,
            Value::Null => Vec::new(),
            value => vec![value],
        };
        let names = list(match dict.get("Filter") {
            Some(names) => self.flat(names, 1)?,
            None => Value::Null,
        });
        let parameters = list(match dict.first(&["DecodeParms", "DP"]) {
            // JBIG2 names a stream here, which stays a reference.
            Some(parameters) => self.resolve(parameters)?,
            None => Value::Null,
        });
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
        for (index, name) in names.iter().enumerate() {
            let name = name
                .name()
                .ok_or_else(|| damaged("the filter of a PDF stream has no name"))?;
            if index >= MOST_FILTERS {
                return Err(ArchiveError::Unsupported(format!(
                    "its data has more than {MOST_FILTERS} filters"
                )));
            }
            let parameters = match parameters.get(index) {
                Some(parameters) => self.resolve(parameters)?,
                None => Value::Null,
            };
            let mut parameters = match parameters {
                Value::Dict(parameters) => Some(parameters),
                _ => None,
            };
            for value in parameters.iter_mut().flat_map(Dict::values_mut) {
                let found = self.resolve(value)?;
                if !matches!(found, Value::Dict(_) | Value::Null) {
                    *value = found;
                }
            }
            if name == b"Crypt" {
                let filter = parameters.as_ref().and_then(|value| value.get("Name"));
                let filter = filter.and_then(Value::name).unwrap_or(b"Identity");
                if let Some(crypt) = &self.crypt {
                    method = crypt.named(filter)?;
                }
                continue;
            }
            if let Some(filter) = filters::filter(name, parameters.as_ref())? {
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
                        String::from_utf8_lossy(name).escape_debug()
                    )));
                }
            };
            image = Some(ImageFilter {
                codec,
                parameters: parameters.unwrap_or_default(),
            });
            break;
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

    fn set_crypt(&mut self, password: Option<&ArchivePassword>) -> Result<(), ArchiveError> {
        let record = self.trailer("Encrypt");
        if record == Value::Null {
            return Ok(());
        }
        self.encrypt_object = record.reference().map(|(number, _)| number);
        let Value::Dict(record) = self.flat(&record, 3)? else {
            return Err(damaged("the encryption record of the PDF is damaged"));
        };
        let id = self.trailer("ID");
        let id = self.flat(&id, 1)?;
        let id = id.array().and_then(|parts| parts.first()?.string());
        let crypt = Crypt::new(&record, id.unwrap_or_default().to_vec())?;
        self.key = crypt.unlock(b"");
        if self.key.is_none() && crypt.locks_document() {
            let password = password.ok_or(ArchiveError::PasswordRequired { entry_id: None })?;
            let key = crypt.unlock(password.expose());
            self.key = Some(key.ok_or(ArchiveError::WrongPassword {
                entry_id: None,
                evidence: PasswordEvidence::CheckValue,
            })?);
        }
        self.crypt = Some(crypt);
        // Their strings were read as they are.
        self.forget_objects();
        Ok(())
    }

    // The repair.

    /// Look for the objects that are not where the table says. Whether one
    /// was found somewhere else.
    pub fn mend(&mut self) -> Result<bool, ArchiveError> {
        if self.scanned || self.lost.is_empty() {
            return Ok(false);
        }
        let lost = std::mem::take(&mut self.lost);
        let scan = self.scan()?;
        let table = std::mem::take(&mut self.table);
        self.enter_scan(&scan)?;
        self.order()?;
        self.forget_objects();
        self.enter_containers(&scan)?;
        let found = std::mem::replace(&mut self.table, table);
        self.budget.give_back(found.len() as u64 * TABLE_ROW);
        for number in lost {
            let place = found.get(&number).copied().unwrap_or(Place::Free);
            if place != Place::Free && self.table.insert(number, place) != Some(place) {
                self.mended += 1;
            }
        }
        self.order()?;
        self.forget_objects();
        Ok(self.mended > 0)
    }

    /// Look through the file for objects and trailers.
    fn scan(&mut self) -> Result<Scan, ArchiveError> {
        self.scanned = true;
        let length = self.len();
        let mut scan = Scan::default();
        let mut at = 0;
        while at < length {
            let window = self.source.window(at, 256)?;
            let size = window.len();
            match next_mark(window) {
                Some(Mark::Object {
                    number,
                    start,
                    after,
                }) => {
                    let start = at + start as u64;
                    at += after as u64;
                    self.budget.take(TABLE_ROW)?;
                    let held = self.budget.held();
                    let end = start.saturating_add(SCANNED_VALUE);
                    let object = tolerate(self.parse(start, end))?;
                    self.budget.back_to(held);
                    let mut found = Found {
                        number,
                        at: start,
                        kind: Kind::Plain,
                    };
                    if let Some(object) = object {
                        at = at.max(object.data.unwrap_or(object.end));
                        self.note_scanned(&object, &mut found, &mut at, &mut scan)?;
                    }
                    scan.objects.push(found);
                }
                Some(Mark::Trailer { after }) => {
                    at += after as u64;
                    let held = self.budget.held();
                    let end = at.saturating_add(SCANNED_VALUE);
                    let trailer = self.read_value(at, end, |cursor, budget| cursor.value(budget));
                    let trailer = tolerate(trailer)?;
                    self.budget.back_to(held);
                    if let Some((Value::Dict(trailer), _)) = trailer {
                        self.budget.take(1024)?;
                        scan.trailers.push((at, trailer));
                    }
                }
                None if at + size as u64 >= length => break,
                None => at += size.saturating_sub(OVERLAP).max(1) as u64,
            }
        }
        self.drop_inner(&mut scan)?;
        Ok(scan)
    }

    /// Note what kind of object was found, and go past the data of a
    /// stream: a PDF in it has objects that are not of this document.
    fn note_scanned(
        &mut self,
        object: &Object,
        found: &mut Found,
        at: &mut u64,
        scan: &mut Scan,
    ) -> Result<(), ArchiveError> {
        let Some(dict) = object.dict() else {
            return Ok(());
        };
        if dict.is("Type", "Catalog") {
            found.kind = Kind::Catalog;
        }
        let Some(data) = object.data else {
            return Ok(());
        };
        if dict.is("Type", "ObjStm") {
            found.kind = Kind::Container;
        } else if dict.is("Type", "XRef") {
            self.budget.take(1024)?;
            scan.trailers.push((found.at, dict.clone()));
        }
        match dict.get("Length") {
            Some(Value::Reference((number, _))) => {
                self.budget.take(TABLE_ROW)?;
                scan.lengths.push((data, *number));
            }
            Some(length) => {
                let end = length
                    .integer()
                    .and_then(|length| data.checked_add_signed(length).filter(|end| *end >= data));
                if let Some(end) = end
                    && self.ends_at(end)?
                {
                    *at = end;
                }
            }
            None => {}
        }
        Ok(())
    }

    /// Leave out what was found in the data of a stream whose length is in
    /// another object.
    fn drop_inner(&mut self, scan: &mut Scan) -> Result<(), ArchiveError> {
        let mut places: HashMap<u32, Vec<u64>> = HashMap::new();
        for (_, number) in &scan.lengths {
            places.entry(*number).or_default();
        }
        for found in &scan.objects {
            if let Some(places) = places.get_mut(&found.number) {
                places.push(found.at);
            }
        }
        let mut inner: Vec<(u64, u64)> = Vec::new();
        for &(data, number) in &scan.lengths {
            if inner.last().is_some_and(|&(_, end)| data < end) {
                continue;
            }
            // The newest object of the number that gives the right length.
            for &at in places.get(&number).into_iter().flatten().rev().take(4) {
                let held = self.budget.held();
                let length = tolerate(self.parse(at, at.saturating_add(256)))?;
                self.budget.back_to(held);
                let end = length
                    .and_then(|object| object.value.integer())
                    .and_then(|length| data.checked_add_signed(length).filter(|end| *end >= data));
                if let Some(end) = end
                    && self.ends_at(end)?
                {
                    inner.push((data, end));
                    break;
                }
            }
        }
        let is_inner = |at: u64| {
            let next = inner.partition_point(|&(start, _)| start <= at);
            next > 0 && at < inner[next - 1].1
        };
        scan.objects.retain(|found| !is_inner(found.at));
        scan.trailers.retain(|(at, _)| !is_inner(*at));
        Ok(())
    }

    /// Make the table from what the pass over the file found. The last
    /// object of a number counts.
    fn enter_scan(&mut self, scan: &Scan) -> Result<(), ArchiveError> {
        for found in &scan.objects {
            if self
                .table
                .insert(found.number, Place::At(found.at))
                .is_none()
            {
                self.budget.take(TABLE_ROW)?;
            }
        }
        for (_, trailer) in scan.trailers.iter().rev() {
            self.keep_trailer(trailer)?;
        }
        if self.root() == Value::Null
            && let Some(found) = scan
                .objects
                .iter()
                .rev()
                .find(|found| found.kind == Kind::Catalog)
        {
            let root = Value::Reference((found.number, 0));
            self.trailer.push(("Root", root));
        }
        Ok(())
    }

    /// Add the objects of the object streams, which need the key of an
    /// encrypted document.
    fn enter_containers(&mut self, scan: &Scan) -> Result<(), ArchiveError> {
        // Where each object is that is in the table by now.
        let mut newest: HashMap<u32, u64> = HashMap::new();
        for found in &scan.objects {
            self.budget.cancel.check()?;
            newest.insert(found.number, found.at);
        }
        for found in scan
            .objects
            .iter()
            .filter(|found| found.kind == Kind::Container)
        {
            // A later object of the same number took its place.
            if self.table.get(&found.number) != Some(&Place::At(found.at)) {
                continue;
            }
            let Some(stream) = tolerate(self.object_stream(found.number))? else {
                continue;
            };
            for (index, &(number, _)) in stream.objects.iter().enumerate() {
                if newest.get(&number).is_some_and(|&at| at > found.at) {
                    continue;
                }
                newest.insert(number, found.at);
                let place = Place::In(found.number, index as u32);
                if self.table.insert(number, place).is_none() {
                    self.budget.take(TABLE_ROW)?;
                }
            }
        }
        Ok(())
    }
}

impl ObjectStream {
    /// What the number and the place of an object take.
    const ROW: u64 = 32;

    fn cost(&self) -> u64 {
        self.data.capacity() as u64 + self.objects.len() as u64 * Self::ROW
    }
}

/// How far the data of a stream is from the end of its dictionary, when the
/// object is one.
fn stream_start(cursor: &Cursor<'_>) -> Result<Option<usize>, Problem> {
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
    let _ = ahead.take(b"\r\n") || ahead.take(b"\n") || ahead.take(b"\r");
    Ok(Some(cursor.rest.len() - ahead.rest.len()))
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

/// What the pass over the file looks for.
enum Mark {
    Object {
        number: u32,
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
            && let Some((number, start)) = object_header(&window[..found - 2])
        {
            return Some(Mark::Object {
                number,
                start,
                after: at,
            });
        }
    }
    None
}

/// The number of the object whose header ends where `before` does, and
/// where the header starts.
fn object_header(before: &[u8]) -> Option<(u32, usize)> {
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
    let number = u32::try_from(number).ok()?;
    (generation <= u64::from(u16::MAX)).then_some((number, start))
}
