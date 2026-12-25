//! What a document holds besides its pages. One pass over all objects finds
//! attachments, scripts, metadata, images, sounds and models, wherever the
//! document names them; the name trees and the pages only add names and an
//! order. Nothing is run, and no address is opened.

use std::cell::Cell;
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::rc::Rc;

use sha2::{Digest, Sha256};

use super::super::mail::{self, Names};
use super::document::{
    Content, Document, Ending, Found, ImageCodec, Object, Use, is_catalog, tolerate,
};
use super::filters::Packed;
use super::syntax::{Dict, NO_DICT, NULL, Value, is_damaged, quoted, text};
use crate::archive::members::hex;
use crate::archive::{
    ArchiveError, ArchiveLimits, FormatDetail, ModifiedTime, OpenPhase, OpenProgress,
    OpenProgressSink,
};

/// Addresses that Info shows. A document can have one for each word.
const MOST_ADDRESSES: usize = 200;
/// The other names of an attachment that Info shows.
const MOST_NAMES: usize = 20;
/// The longest text that Info shows.
const MOST_TEXT: usize = 2048;
/// The most that is kept of a name. No file system takes a name as long.
const MOST_NAME: usize = 4096;
/// What a thing that was found takes in memory besides its texts.
const FOUND: u64 = 512;
/// What one of its names takes besides its bytes.
const NAME: u64 = 24;
/// The names of a list for which the objects are read ahead.
const AHEAD: usize = 1024;
/// What an entry takes besides its texts, and what one line of Info takes.
const ENTRY: u64 = 512;
const DETAIL: u64 = 96;
/// The numbers of an attachment for each system.
const SYSTEMS: [&str; 5] = ["UF", "F", "Unix", "Mac", "DOS"];

/// Why an entry cannot be read.
#[derive(Debug)]
pub(super) struct Unread {
    pub reason: String,
    /// Its data is damaged. Otherwise ArcForge does not read this kind.
    pub damaged: bool,
}

/// Where the bytes of an entry come from.
#[derive(Debug)]
pub(super) enum Data {
    /// Text that the document has in a string.
    Text(Vec<u8>),
    Stream(Stream),
}

#[derive(Debug)]
pub(super) struct Stream {
    pub packed: Packed,
    pub size: Option<u64>,
    pub md5: Option<[u8; 16]>,
}

#[derive(Debug)]
pub(super) struct Item {
    pub path: String,
    /// The name as the document has it.
    pub raw: Vec<u8>,
    /// Where the object is in the file, or 0 when it is in an object stream.
    pub at: u64,
    pub data: Data,
    pub codec: &'static str,
    pub modified: Option<String>,
    pub modified_time: ModifiedTime,
    pub details: Vec<FormatDetail>,
    pub warnings: Vec<String>,
    pub unread: Option<Unread>,
}

/// The files of a document and what else is known about it.
#[derive(Debug, Default)]
pub(super) struct Contents {
    pub items: Vec<Item>,
    pub facts: Vec<FormatDetail>,
    /// What of the document could not be read, so that files can be missing.
    pub damage: Option<String>,
    /// The same as a sentence.
    pub warning: Option<String>,
    /// What else is wrong with the document, as sentences. No file is missing
    /// for it.
    pub notes: Vec<String>,
}

#[derive(Default)]
struct Attachment {
    /// The number of its stream, or none when the document names none.
    stream: Option<u32>,
    /// An update took its data out of the document.
    removed: bool,
    names: Vec<Vec<u8>>,
    more_names: u64,
    places: BTreeSet<&'static str>,
    description: Option<String>,
    relationship: Option<String>,
    /// What it takes in memory.
    cost: u64,
}

enum Code {
    Stream(u32),
    Text(Vec<u8>),
}

struct Script {
    code: Code,
    /// Its name in the list of scripts.
    label: Option<Vec<u8>>,
    object: u32,
    /// How many actions have it.
    uses: u64,
}

/// Texts without repetitions, up to a number of them.
#[derive(Default)]
struct Addresses {
    shown: BTreeSet<String>,
    more: bool,
}

impl Addresses {
    fn add(&mut self, raw: &[u8]) {
        let address = shown(raw);
        if address.is_empty() || self.shown.contains(&address) {
            return;
        }
        if self.shown.len() < MOST_ADDRESSES {
            self.shown.insert(address);
        } else {
            self.more = true;
        }
    }

    fn detail(self, label: &'static str) -> Option<FormatDetail> {
        if self.shown.is_empty() {
            return None;
        }
        let mut items: Vec<String> = self.shown.into_iter().collect();
        if self.more {
            items.push("and more, which are not shown".into());
        }
        Some(FormatDetail::list(label, items))
    }
}

/// Text from the document for one line of Info.
fn shown(raw: &[u8]) -> String {
    let mut line: String = text(&raw[..raw.len().min(4 * MOST_TEXT)])
        .chars()
        .map(|letter| if letter.is_control() { ' ' } else { letter })
        .collect();
    if line.len() > MOST_TEXT {
        line.truncate(line.floor_char_boundary(MOST_TEXT));
        line.push('…');
    }
    line.trim().to_owned()
}

#[derive(Default)]
struct Finder {
    most: u64,
    attachments: Vec<Attachment>,
    by_stream: HashMap<u32, usize>,
    /// The attachments of each file specification that is an object.
    by_object: HashMap<u32, Vec<usize>>,
    /// File specifications of page notes and of associated files.
    noted: Vec<u32>,
    associated: Vec<u32>,
    scripts: Vec<Script>,
    script_streams: HashMap<u32, usize>,
    script_texts: HashMap<[u8; 32], usize>,
    /// Actions that the list of scripts has named.
    named_actions: HashSet<u32>,
    metadata: Vec<u32>,
    images: Vec<u32>,
    sounds: BTreeSet<u32>,
    models: Vec<u32>,
    links: Addresses,
    outside: Addresses,
    /// Records without data that are values in the list of attachments. The
    /// pass over all objects comes to them again.
    direct: HashMap<Vec<Vec<u8>>, u64>,
    /// Scripts and lists of associated files that several objects name.
    script_objects: HashMap<u32, Option<usize>>,
    associated_lists: HashSet<u32>,
    faults: Faults,
    /// Objects that are nowhere in the file, why, and which of them the
    /// document names.
    absent: BTreeMap<u32, String>,
    wanted: HashSet<u32>,
    /// The streams of attachments. A record has to name each of them.
    embedded: Vec<u32>,
    /// The streams with what pages show.
    page_contents: HashSet<u32>,
    /// The streams that a form is made of. They are embedded files too.
    form_parts: HashSet<u32>,
    /// How many records name more than one stream, one for each system.
    with_several: usize,
    /// Objects with an action for a script that has none.
    without_script: HashSet<u32>,
}

/// The parts of the document that could not be read. The first ones are
/// named.
#[derive(Default)]
struct Faults {
    named: Vec<String>,
    more: u64,
    /// The object streams among them.
    containers: HashSet<u32>,
}

impl Faults {
    const NAMED: usize = 3;

    fn add(&mut self, fault: impl FnOnce() -> String) {
        if self.named.len() < Self::NAMED {
            // The same record can be read twice.
            let fault = fault();
            if !self.named.contains(&fault) {
                self.named.push(fault);
            }
        } else {
            self.more += 1;
        }
    }

    /// Note an object that could not be loaded.
    fn object(&mut self, document: &Document, number: u32, reason: &str) {
        if let Some((container, fault)) = document.broken_container(number) {
            if self.containers.insert(container) {
                self.add(|| fault);
            }
        } else if !document.is_in_partial(number) {
            self.add(|| format!("{} cannot be read ({reason})", document.describe(number)));
        }
    }

    /// Note a key that can be one of `keys`, with a damaged letter.
    fn key(
        &mut self,
        document: &Document,
        number: u32,
        dict: &Dict,
        key: &[u8],
        keys: &[&'static str],
    ) {
        if let Some(known) = dict.damaged_key(key, keys) {
            self.near(document, number, key, known);
        }
    }

    /// Note a name that can be a damaged `known`.
    fn near(&mut self, document: &Document, number: u32, name: &[u8], known: &str) {
        self.add(|| {
            format!(
                "{} has the unknown name “{}”, which can be a damaged “{known}”",
                document.describe(number),
                quoted(name)
            )
        });
    }

    fn text(self) -> Option<String> {
        if self.named.is_empty() {
            return None;
        }
        let mut text = self.named.join("; ");
        if self.more > 0 {
            text.push_str(&format!("; and {} more", self.more));
        }
        Some(text)
    }
}

/// The nodes of a tree that are still to be looked at, with what the copies
/// of them take.
#[derive(Default)]
struct Tree {
    todo: Vec<(Value, u64)>,
    /// The objects that were looked at: nodes and lists of nodes.
    seen: HashSet<u32>,
}

impl Tree {
    /// Whether a value is a reference to an object that was looked at. A
    /// document can have a circle, through nodes that are no objects too.
    fn knows(&mut self, document: &mut Document, value: &Value) -> Result<bool, ArchiveError> {
        let Some((number, _)) = value.reference() else {
            return Ok(false);
        };
        if !self.seen.insert(number) {
            return Ok(true);
        }
        document.budget.take(SEEN)?;
        Ok(false)
    }

    /// Add the nodes in the list `kids`, the first one to be the next.
    fn add(&mut self, document: &mut Document, kids: &Value) -> Result<(), ArchiveError> {
        if self.knows(document, kids)? {
            return Ok(());
        }
        let kids = document.resolve(kids)?;
        for kid in kids.array().unwrap_or_default().iter().rev() {
            self.push(document, kid)?;
        }
        Ok(())
    }

    fn push(&mut self, document: &mut Document, node: &Value) -> Result<(), ArchiveError> {
        let held = document.budget.held();
        let node = document.budget.copy(node)?;
        self.todo.push((node, document.budget.held() - held));
        Ok(())
    }

    /// The next node that was not looked at.
    fn next(&mut self, document: &mut Document) -> Result<Option<Value>, ArchiveError> {
        while let Some((node, cost)) = self.todo.pop() {
            document.budget.cancel.check()?;
            document.budget.give_back(cost);
            if !self.knows(document, &node)? {
                return Ok(Some(node));
            }
        }
        Ok(None)
    }
}

/// What the number of an object takes in a set.
const SEEN: u64 = 16;

/// The names of the keys that lead to files, or say how to read them.
const KEYS: [&str; 22] = [
    "Names",
    "Kids",
    "Pages",
    "EmbeddedFiles",
    "JavaScript",
    "Metadata",
    "Resources",
    "XObject",
    "Filter",
    "DecodeParms",
    "SMask",
    "Sound",
    "OnInstantiate",
    "Predictor",
    "Colors",
    "Columns",
    "BitsPerComponent",
    "EarlyChange",
    "Width",
    "Height",
    "ColorSpace",
    "JBIG2Globals",
];
/// The names of the keys that say what is in a stream.
const KIND_KEYS: [&str; 2] = ["Type", "Subtype"];
/// The kinds of streams that become entries, and the keys that have them.
const KINDS: [(&str, &[&str]); 2] = [
    ("Type", &["Metadata", "EmbeddedFile", "Sound"]),
    ("Subtype", &["Image"]),
];
/// The types of streams. One of them is not another one.
const TYPES: [&str; 7] = [
    "EmbeddedFile",
    "Metadata",
    "XObject",
    "Sound",
    "3D",
    "ObjStm",
    "XRef",
];

const ATTACHMENT_LIST: &str = "the list of attachments";
const PAGE_NOTE: &str = "a note on a page";
const ASSOCIATED: &str = "an associated file";

impl Contents {
    pub fn read(
        document: &mut Document,
        limits: &ArchiveLimits,
        progress: &OpenProgressSink,
    ) -> Result<Self, ArchiveError> {
        let held = document.budget.held();
        let mut finder = Finder::look(document, limits, progress)?;
        if document.mend()? {
            document.budget.back_to(held);
            finder = Finder::look(document, limits, progress)?;
        }
        finder.finish(document)
    }
}

impl Finder {
    fn look(
        document: &mut Document,
        limits: &ArchiveLimits,
        progress: &OpenProgressSink,
    ) -> Result<Self, ArchiveError> {
        let mut finder = Self {
            most: limits.max_entries,
            ..Self::default()
        };
        finder.name_trees(document)?;
        let numbers = document.numbers()?;
        let total = numbers.len() as u64;
        for (done, number) in (0_u64..).zip(numbers) {
            if done.is_multiple_of(256) {
                document.budget.cancel.check()?;
                progress.report(OpenProgress::entries(OpenPhase::Reading, done, Some(total)));
            }
            match document.load(number) {
                Ok(object) => {
                    if let Some(odd) = object.odd {
                        finder
                            .faults
                            .add(|| format!("{} is damaged ({odd})", document.describe(number)));
                    }
                    finder.object(document, number, &object)?;
                }
                Err(ArchiveError::InvalidArchive(reason)) if document.absent.contains(&number) => {
                    finder.absent.insert(number, reason);
                }
                Err(ArchiveError::InvalidArchive(reason) | ArchiveError::Unsupported(reason)) => {
                    finder.faults.object(document, number, &reason);
                }
                Err(error) => return Err(error),
            }
        }
        let root = document.root()?;
        if document.root_place().is_none() {
            finder.visit(document, &root, 0, false)?;
        }
        // The table has a row for them. That is damage only when the document
        // names one.
        finder
            .wanted
            .extend(document.root_place().map(|root| root.0));
        let absent = std::mem::take(&mut finder.absent);
        for (number, reason) in absent {
            if finder.wanted.contains(&number) {
                finder.faults.object(document, number, &reason);
            } else {
                finder.absent.insert(number, reason);
            }
        }
        Ok(finder)
    }

    /// Count one more thing that becomes an entry.
    fn found(&self, document: &mut Document, texts: usize) -> Result<(), ArchiveError> {
        let count = self.attachments.len()
            + self.scripts.len()
            + self.metadata.len()
            + self.images.len()
            + self.sounds.len()
            + self.models.len();
        if count as u64 >= self.most {
            return Err(ArchiveError::LimitExceeded("PDF entry count".into()));
        }
        document.budget.take(FOUND + texts as u64)
    }

    /// Read the lists of attachments and scripts, which have names.
    fn name_trees(&mut self, document: &mut Document) -> Result<(), ArchiveError> {
        let root = document.root()?;
        if !root.dict().is_some_and(is_catalog) {
            self.faults
                .add(|| "the document has no catalog, which names its files".into());
        }
        let metadata = root.dict().and_then(|root| root.get("Metadata"));
        if let Some(metadata) = metadata.and_then(Value::reference)
            && let Some(object) = tolerate(document.load(metadata.0))?
        {
            let catalog = document.root_place().map_or(metadata.0, |root| root.0);
            self.check_type(document, catalog, &object, "metadata", "Metadata");
        }
        let place = root.dict().and_then(|root| root.get("Names"));
        let names = document.resolve(place.unwrap_or(&NULL))?;
        let names = names.dict().unwrap_or(&NO_DICT);
        // Some programs give them a type of their own.
        let others = ["Catalog", "Pages", "Page", "Filespec", "Annot"];
        if others.iter().any(|other| names.is("Type", other)) {
            self.faults
                .add(|| "the catalog has another object in the place of its names".into());
        }
        for (key, list) in [
            ("EmbeddedFiles", ATTACHMENT_LIST),
            ("JavaScript", "the list of scripts"),
        ] {
            let mut tree = Tree::default();
            tree.push(document, names.get(key).unwrap_or(&NULL))?;
            while let Some(place) = tree.next(document)? {
                let node = document.resolve(&place)?;
                let Some(node) = node.dict() else {
                    if *node != Value::Null {
                        (self.faults).add(|| format!("a part of {list} is something else"));
                    }
                    continue;
                };
                if !(node.has("Kids") || node.has("Names")) && node.iter().next().is_some() {
                    self.faults.add(|| format!("a part of {list} has no names"));
                }
                if let Some(kids) = node.get("Kids") {
                    tree.add(document, kids)?;
                }
                let pairs = node.get("Names").unwrap_or(&NULL);
                if tree.knows(document, pairs)? {
                    continue;
                }
                let pairs = document.resolve(pairs)?;
                let (pairs, rest) = match &*pairs {
                    Value::Array(pairs) => pairs.as_chunks::<2>(),
                    Value::Null => (&[][..], &[][..]),
                    other => (&[][..], std::slice::from_ref(other)),
                };
                if !rest.is_empty() {
                    self.faults
                        .add(|| format!("{list} has a name without a value"));
                }
                for pairs in pairs.chunks(AHEAD) {
                    document.budget.cancel.check()?;
                    let _kept = document.load_ahead(pairs.iter().flatten())?;
                    for [label, value] in pairs {
                        let label = document.resolve(label)?;
                        self.named(document, key, label.string(), value)?;
                    }
                }
            }
        }
        Ok(())
    }

    /// Read one pair of a list with names.
    fn named(
        &mut self,
        document: &mut Document,
        list: &str,
        label: Option<&[u8]>,
        value: &Value,
    ) -> Result<(), ArchiveError> {
        let object = match value.reference() {
            Some(reference) => document.current(reference)?,
            None => None,
        };
        let value = document.resolve(value)?;
        let dict = value.dict();
        if list == "JavaScript" {
            if let Some(dict) = dict {
                if !dict.has("JS") {
                    self.lacks_script(document, object.unwrap_or_default())?;
                }
                self.named_actions.extend(object);
                self.script(document, dict, object.unwrap_or_default(), label)?;
            }
            return Ok(());
        }
        let is_outside = dict.is_some_and(|dict| dict.is("FS", "URL"));
        if !is_outside {
            // The list says that the file is there, also when its record
            // cannot be read.
            let dict = dict.unwrap_or(&NO_DICT);
            self.attachment(document, dict, object, label, Some(ATTACHMENT_LIST))?;
        }
        Ok(())
    }

    fn object(
        &mut self,
        document: &mut Document,
        number: u32,
        object: &Object,
    ) -> Result<(), ArchiveError> {
        if let (Some(dict), true) = (object.dict(), object.data.is_some()) {
            let list = if dict.is("Type", "EmbeddedFile") {
                document.budget.take(SEEN)?;
                self.embedded.push(number);
                None
            } else if dict.is("Subtype", "Image") {
                Some(&mut self.images)
            } else if dict.is("Type", "Metadata") {
                Some(&mut self.metadata)
            } else if dict.is("Type", "3D")
                || dict.is("Subtype", "U3D")
                || dict.is("Subtype", "PRC")
            {
                Some(&mut self.models)
            } else {
                if dict.is("Type", "Sound") {
                    self.sounds.insert(number);
                }
                None
            };
            if let Some(list) = list {
                list.push(number);
                self.found(document, 0)?;
            }
            for (key, _) in dict.iter() {
                self.faults.key(document, number, dict, key, &KIND_KEYS);
            }
            for (key, kinds) in KINDS {
                if let Some(name) = dict.get(key).and_then(Value::name)
                    && let Some(known) = kinds.iter().find(|kind| is_damaged(name, kind))
                {
                    self.faults.near(document, number, name, known);
                }
            }
        }
        self.visit(document, &object.value, number, true)
    }

    /// Look at a value and all values in it. `top` is the object itself.
    fn visit(
        &mut self,
        document: &mut Document,
        value: &Value,
        number: u32,
        top: bool,
    ) -> Result<(), ArchiveError> {
        match value {
            Value::Array(items) => {
                for item in items {
                    self.visit(document, item, number, false)?;
                }
            }
            Value::Dict(dict) => {
                self.dict(document, dict, number, top)?;
                // The writer of macOS names objects here that it does not
                // write.
                let is_structure = dict.is("Type", "StructTreeRoot");
                for (_, value) in dict.iter() {
                    let named = value.reference().filter(|_| is_structure);
                    if !named.is_some_and(|(named, _)| document.is_nowhere(named)) {
                        self.visit(document, value, number, false)?;
                    }
                }
            }
            Value::Reference((named, _)) => {
                document.look_for(*named)?;
                if document.absent.contains(named) {
                    self.wanted.insert(*named);
                }
            }
            _ => {}
        }
        Ok(())
    }

    fn dict(
        &mut self,
        document: &mut Document,
        dict: &Dict,
        number: u32,
        top: bool,
    ) -> Result<(), ArchiveError> {
        for (key, _) in dict.iter() {
            self.faults.key(document, number, dict, key, &KEYS);
        }
        // Usage rights have a list of names under the same key.
        let is_record = match dict.get("EF") {
            None => false,
            Some(_) if dict.is("Type", "Filespec") || dict.is("Type", "F") => true,
            Some(files) => matches!(*document.resolve(files)?, Value::Dict(_) | Value::Null),
        };
        if is_record {
            let object = top.then_some(number);
            self.attachment(document, dict, object, None, None)?;
        } else if dict.is("Type", "Filespec") || dict.is("Type", "F") || dict.has("FS") {
            self.outside_file(document, dict)?;
        }
        let is_script = dict.has("JS");
        if !is_script && dict.is("S", "JavaScript") {
            self.lacks_script(document, number)?;
        }
        if (is_script || dict.has("OnInstantiate"))
            && !(top && self.named_actions.contains(&number))
        {
            self.script(document, dict, number, None)?;
        }
        if let Some(uri) = dict.get("URI") {
            // The catalog has a dictionary with the start of all addresses
            // under the same name.
            if let Some(uri) = document.resolve(uri)?.string() {
                self.links.add(uri);
            }
        }
        if let Some(Value::Name(action)) = dict.get("S")
            && matches!(
                action.as_slice(),
                b"Launch" | b"GoToR" | b"GoToE" | b"SubmitForm" | b"ImportData" | b"Thread"
            )
        {
            let file = document.get(dict, "F")?;
            match &*file {
                Value::String(name) if action == b"SubmitForm" => self.links.add(name),
                Value::String(name) => self.outside.add(name),
                Value::Dict(file) if !file.has("EF") => self.outside_file(document, file)?,
                _ => {}
            }
            if let Some(program) = document.get(dict, "Win")?.dict() {
                let mut line = Vec::new();
                for key in ["F", "P"] {
                    if let Some(part) = document.get(program, key)?.string() {
                        line.extend_from_slice(&part[..part.len().min(4 * MOST_TEXT)]);
                        line.push(b' ');
                    }
                }
                self.outside.add(&line);
            }
        }
        if dict.is("Subtype", "Movie")
            && let Some(movie) = document.get(dict, "Movie")?.dict()
        {
            match &*document.get(movie, "F")? {
                Value::String(name) => self.outside.add(name),
                Value::Dict(file) if !file.has("EF") => self.outside_file(document, file)?,
                _ => {}
            }
        }
        if let Some(parts) = dict.get("Contents") {
            // The text of a note on a page has the same key.
            let parts = parts.array().unwrap_or(std::slice::from_ref(parts));
            for part in parts.iter().filter_map(Value::reference) {
                document.budget.take(SEEN)?;
                self.page_contents.insert(part.0);
            }
        }
        if let Some(form) = dict.get("XFA") {
            // A list has the name of each part before it.
            let parts = document.resolve(form)?;
            let parts = parts.array().unwrap_or(std::slice::from_ref(form));
            for part in parts.iter().filter_map(Value::reference) {
                document.budget.take(SEEN)?;
                self.form_parts.insert(part.0);
            }
        }
        if dict.is("Subtype", "FileAttachment")
            && let Some(file) = dict.get("FS").and_then(Value::reference)
            && let Some(file) = document.current(file)?
        {
            document.budget.take(SEEN)?;
            self.noted.push(file);
        }
        if let Some(files) = dict.get("AF")
            && files
                .reference()
                .is_none_or(|(list, _)| self.associated_lists.insert(list))
        {
            document.budget.take(SEEN)?;
            let files = document.resolve(files)?;
            for file in files
                .array()
                .unwrap_or_default()
                .iter()
                .filter_map(Value::reference)
            {
                document.budget.take(SEEN)?;
                self.associated.extend(document.current(file)?);
            }
        }
        if let Some(sound) = dict.get("Sound").and_then(Value::reference)
            && let Some(sound) = document.current(sound)?
            && !self.sounds.contains(&sound)
        {
            if let Some(stream) = tolerate(document.load(sound))? {
                self.check_type(document, number, &stream, "sound", "Sound");
                if !dict_of(Some(&stream)).has("R") {
                    self.faults
                        .add(|| format!("{} is a sound without a rate", document.describe(sound)));
                }
            }
            self.found(document, 0)?;
            self.sounds.insert(sound);
        }
        Ok(())
    }

    /// A file that is not in the document, or an address.
    fn outside_file(&mut self, document: &mut Document, dict: &Dict) -> Result<(), ArchiveError> {
        for key in SYSTEMS {
            if let Some(name) = document.get(dict, key)?.string() {
                if dict.is("FS", "URL") {
                    self.links.add(name);
                } else {
                    self.outside.add(name);
                }
                break;
            }
        }
        Ok(())
    }

    /// The attachments of a file specification. A stream with several names
    /// is one attachment.
    fn attachment(
        &mut self,
        document: &mut Document,
        dict: &Dict,
        object: Option<u32>,
        label: Option<&[u8]>,
        place: Option<&'static str>,
    ) -> Result<(), ArchiveError> {
        let kept = |name: &[u8]| name[..name.len().min(MOST_NAME)].to_vec();
        let mut names: Vec<Vec<u8>> = Vec::new();
        for key in SYSTEMS {
            if let Some(name) = document.get(dict, key)?.string()
                && !name.is_empty()
            {
                let name = kept(name);
                if names.iter().all(|found| text(found) != text(&name)) {
                    names.push(name);
                }
            }
        }
        let description = document.get(dict, "Desc")?.string().map(shown);
        let relationship = document
            .get(dict, "AFRelationship")?
            .name()
            .map(shown)
            .filter(|relationship| relationship != "Unspecified");
        let streams = document.get(dict, "EF")?;
        let mut numbers: Vec<Option<u32>> = Vec::new();
        let mut removed = false;
        for key in SYSTEMS {
            let stream = streams.dict().and_then(|streams| streams.get(key));
            let Some(stream) = stream.and_then(Value::reference) else {
                continue;
            };
            if document.is_removed(stream)? {
                removed = true;
            } else if !numbers.contains(&Some(stream.0)) {
                numbers.push(Some(stream.0));
            }
        }
        if numbers.is_empty() {
            // The same record can be read twice: as a value in the list, and
            // as a part of the object that has it.
            match object {
                Some(object) if self.by_object.contains_key(&object) => return Ok(()),
                Some(_) => {}
                None if place.is_some() => {
                    if dict.has("EF") {
                        let texts: usize = names.iter().map(Vec::len).sum();
                        document.budget.take(FOUND + texts as u64)?;
                        *self.direct.entry(names.clone()).or_default() += 1;
                    }
                }
                None => {
                    if let Some(count) = self.direct.get_mut(&names).filter(|count| **count > 0) {
                        *count -= 1;
                        return Ok(());
                    }
                }
            }
            numbers.push(None);
        }
        if names.is_empty() {
            names.extend(label.filter(|label| !label.is_empty()).map(kept));
        }
        if names.is_empty() && numbers == [None] {
            if !removed {
                self.faults.add(|| match object {
                    Some(object) => format!(
                        "{} is the record of a file and has no name and no data",
                        document.describe(object)
                    ),
                    None => "a record of a file has no name and no data".into(),
                });
            }
            return Ok(());
        }
        if numbers.len() > 1 {
            self.with_several += 1;
        }
        for stream in numbers {
            if let Some(number) = stream
                && let Some(stream) = tolerate(document.load(number))?
            {
                self.check_type(
                    document,
                    object.unwrap_or(number),
                    &stream,
                    "file",
                    TYPES[0],
                );
            }
            let known = stream.and_then(|stream| self.by_stream.get(&stream).copied());
            let index = match known {
                Some(index) => index,
                None => {
                    self.found(document, 0)?;
                    self.attachments.push(Attachment {
                        stream,
                        removed: removed && object.is_some(),
                        cost: FOUND,
                        ..Attachment::default()
                    });
                    let index = self.attachments.len() - 1;
                    if let Some(stream) = stream {
                        self.by_stream.insert(stream, index);
                    }
                    index
                }
            };
            if let Some(object) = object {
                let indexes = self.by_object.entry(object).or_default();
                if !indexes.contains(&index) {
                    document.budget.take(64)?;
                    indexes.push(index);
                }
            }
            let attachment = &mut self.attachments[index];
            let mut texts = 0;
            for name in &names {
                if attachment.names.contains(name) {
                    continue;
                }
                if attachment.names.len() < MOST_NAMES {
                    texts += NAME + name.len() as u64;
                    attachment.names.push(name.clone());
                } else {
                    attachment.more_names += 1;
                }
            }
            attachment.places.extend(place);
            for (kept, found) in [
                (&mut attachment.description, &description),
                (&mut attachment.relationship, &relationship),
            ] {
                if let (None, Some(found)) = (&kept, found) {
                    texts += found.len() as u64;
                    *kept = Some(found.clone());
                }
            }
            attachment.cost += texts;
            document.budget.take(texts)?;
        }
        Ok(())
    }

    /// Check that a stream is not known as something else than what the object
    /// `number` says.
    fn check_type(
        &mut self,
        document: &Document,
        number: u32,
        stream: &Object,
        what: &str,
        own: &str,
    ) {
        let kind = stream.dict().and_then(|dict| dict.get("Type"));
        if let Some(kind) = kind.and_then(Value::name)
            && kind != own.as_bytes()
            && TYPES.iter().any(|known| known.as_bytes() == kind)
        {
            self.faults.add(|| {
                format!(
                    "the {what} that {} names is something else",
                    document.describe(number)
                )
            });
        }
    }

    fn lacks_script(&mut self, document: &mut Document, number: u32) -> Result<(), ArchiveError> {
        document.budget.take(SEEN)?;
        self.without_script.insert(number);
        Ok(())
    }

    /// The script of an action, or of a model.
    fn script(
        &mut self,
        document: &mut Document,
        dict: &Dict,
        number: u32,
        label: Option<&[u8]>,
    ) -> Result<(), ArchiveError> {
        for key in ["JS", "OnInstantiate"] {
            let Some(value) = dict.get(key) else {
                continue;
            };
            // Fields of a form often have the same script.
            let next = self.scripts.len();
            let mut known = None;
            let mut code = None;
            if let Some(reference) = value.reference() {
                match self.script_objects.get(&reference.0) {
                    Some(None) => continue,
                    Some(found) => known = *found,
                    None => {
                        document.budget.take(FOUND / 4)?;
                        self.script_objects.insert(reference.0, None);
                    }
                }
            }
            if known.is_none() {
                let found = match value.reference() {
                    Some(reference) => document.follow(reference)?.map(Found::There),
                    None => Some(Found::Here(value)),
                };
                let found = found.unwrap_or(Found::Here(&NULL));
                match &found {
                    Found::There(object) if object.data.is_some() => {
                        self.check_type(document, number, object, "script", "");
                        code = Some(Code::Stream(object.key.0));
                    }
                    found => {
                        let Some(string) = found.string() else {
                            if key == "JS" {
                                self.lacks_script(document, number)?;
                            }
                            continue;
                        };
                        // A byte can become a character of three bytes.
                        let room = 3 * string.len() as u64;
                        document.budget.take(room)?;
                        code = Some(Code::Text(text(string).into_bytes()));
                        document.budget.give_back(room);
                    }
                }
            }
            let index = match (known, &code) {
                (Some(known), _) => known,
                (None, Some(Code::Stream(number))) => {
                    *self.script_streams.entry(*number).or_insert(next)
                }
                (None, Some(Code::Text(code))) => {
                    let hash: [u8; 32] = Sha256::digest(code).into();
                    *self.script_texts.entry(hash).or_insert(next)
                }
                (None, None) => continue,
            };
            if let Some((number, _)) = value.reference() {
                self.script_objects.insert(number, Some(index));
            }
            let label = label.map(|label| &label[..label.len().min(MOST_NAME)]);
            let label_size = label.map_or(0, <[u8]>::len);
            if let Some(script) = self.scripts.get_mut(index) {
                script.uses += 1;
                if script.label.is_none() {
                    document.budget.take(label_size as u64)?;
                    script.label = label.map(<[u8]>::to_vec);
                }
                continue;
            }
            let Some(code) = code else {
                continue;
            };
            let size = match &code {
                Code::Stream(_) => 0,
                Code::Text(code) => code.len(),
            };
            self.found(document, size + label_size)?;
            self.scripts.push(Script {
                code,
                label: label.map(<[u8]>::to_vec),
                object: number,
                uses: 1,
            });
        }
        Ok(())
    }

    fn finish(mut self, document: &mut Document) -> Result<Contents, ArchiveError> {
        for (files, place) in [
            (std::mem::take(&mut self.noted), PAGE_NOTE),
            (std::mem::take(&mut self.associated), ASSOCIATED),
        ] {
            for index in files
                .iter()
                .filter_map(|file| self.by_object.get(file))
                .flatten()
            {
                self.attachments[*index].places.insert(place);
            }
        }
        let files = self.by_stream.keys().chain(self.script_streams.keys());
        let files = files.filter(|number| self.page_contents.contains(number));
        for number in files.copied().collect::<BTreeSet<_>>() {
            self.faults.add(|| {
                format!(
                    "{} is what a page shows, and a file too",
                    document.describe(number)
                )
            });
        }
        let unnamed = self.embedded.iter();
        let unnamed = unnamed
            .filter(|number| !self.by_stream.contains_key(number))
            .filter(|number| !self.form_parts.contains(number))
            .count();
        let mut list = List::default();
        for attachment in std::mem::take(&mut self.attachments) {
            // The record of a file that an update removed can stay in the
            // document. Nothing names it, and its data is gone.
            let is_gone = attachment.stream.is_none() && attachment.removed;
            let cost = attachment.cost;
            if !(is_gone && attachment.places.is_empty()) {
                list.attachment(document, attachment)?;
            }
            document.budget.give_back(cost);
        }
        for script in std::mem::take(&mut self.scripts) {
            list.script(document, script)?;
        }
        list.metadata(document, &self.metadata)?;
        list.images(document, &self.images)?;
        for number in &self.sounds {
            list.sound(document, *number)?;
        }
        for number in &self.models {
            list.model(document, *number)?;
        }
        let mut facts = vec![FormatDetail::new(
            "Container",
            "PDF document, listed as files".into(),
        )];
        if !document.version.is_empty() {
            facts.push(FormatDetail::new("PDF version", document.version.clone()));
        }
        if let Some(pages) = page_count(document)? {
            facts.push(FormatDetail::new("Pages", pages.to_string()));
        }
        if document.repaired.is_none() && document.tables > 1 {
            facts.push(FormatDetail::new(
                "Cross-reference tables",
                document.tables.to_string(),
            ));
        }
        if let Some(crypt) = &document.crypt {
            let mut encryption = crypt.describe();
            if !crypt.locks_document() {
                encryption.push_str(", only for attachments");
            } else if document.key.is_some() && crypt.unlock(b"").is_some() {
                encryption.push_str(", opens without a password");
            }
            facts.push(FormatDetail::new("Encryption", encryption));
        }
        facts.extend(self.links.detail("Addresses, not opened"));
        facts.extend(
            self.outside
                .detail("Files outside the document, not opened"),
        );
        for fault in document.partial_containers() {
            self.faults.add(|| fault);
        }
        for fault in document.unread_containers() {
            self.faults.add(|| fault.clone());
        }
        for &(number, at) in &document.outdated {
            self.faults.add(|| {
                format!(
                    "object {number} at byte {at} cannot be read, and an older one is used for it"
                )
            });
        }
        let mut damage: Vec<String> = document.cut.clone().into_iter().collect();
        damage.extend(self.faults.text());
        let damage = (!damage.is_empty()).then(|| damage.join("; "));
        let warning = damage.as_ref().map(|damage| {
            format!(
                "The PDF is damaged: {damage}. A file that only the damaged part names is not listed."
            )
        });
        let mut notes = Vec::new();
        if document.cut.is_none()
            && let Some(reason) = &document.repaired
        {
            notes.push(format!(
                "The table of the PDF is damaged: {reason}. ArcForge looked for the objects in the whole file."
            ));
        }
        if document.mended > 0 {
            notes.push(format!(
                "The cross-reference table of the PDF is wrong for {}. ArcForge found {} in the file.",
                count_of(document.mended, "object"),
                if document.mended == 1 { "it" } else { "them" }
            ));
        }
        if !self.absent.is_empty() {
            let count = self.absent.len();
            notes.push(format!(
                "The cross-reference table of the PDF has {} that {} not there, and nothing in the document uses {}.",
                count_of(count, "object"),
                if count == 1 { "is" } else { "are" },
                if count == 1 { "it" } else { "them" },
            ));
        }
        if unnamed > 0 {
            notes.push(format!(
                "The PDF has the data of {} that nothing names, so {} not listed. A change of the document can have removed {}.",
                count_of(unnamed, "file"),
                if unnamed == 1 { "it is" } else { "they are" },
                if unnamed == 1 { "it" } else { "them" },
            ));
        }
        let count = self.wanted.iter();
        let count = count.filter(|number| document.is_nowhere(**number)).count();
        if count > 0 {
            notes.push(format!(
                "The cross-reference table of the PDF has no place for {} that the document uses, so files can be missing.",
                count_of(count, "object"),
            ));
        }
        let count = self.without_script.len();
        if count > 0 {
            notes.push(format!(
                "{} of the PDF {} a script that is not there.",
                count_of(count, "object"),
                if count == 1 { "names" } else { "name" },
            ));
        }
        if self.with_several > 0 {
            let count = self.with_several;
            notes.push(format!(
                "{} of the PDF {} several files for one name. ArcForge lists all of them.",
                count_of(count, "record"),
                if count == 1 { "has" } else { "have" },
            ));
        }
        if document.cut.is_none() && document.is_unmarked {
            notes.push(
                "The mark at the end of the PDF is missing. The end of the file can be cut off."
                    .into(),
            );
        }
        if let Some((at, count)) = document.after {
            notes.push(format!(
                "{count} bytes after the document ends at {at} are no part of it."
            ));
        }
        Ok(Contents {
            items: list.items,
            facts,
            damage,
            warning,
            notes,
        })
    }
}

/// The number of things, in words.
fn count_of(count: usize, what: &str) -> String {
    match count {
        1 => format!("1 {what}"),
        count => format!("{count} {what}s"),
    }
}

fn page_count(document: &mut Document) -> Result<Option<i64>, ArchiveError> {
    let root = document.root()?;
    let pages = document.get(root.dict().unwrap_or(&NO_DICT), "Pages")?;
    let Some(pages) = pages.dict() else {
        return Ok(None);
    };
    document.integer(pages, "Count")
}

/// The entries, in their order.
#[derive(Default)]
struct List {
    items: Vec<Item>,
    names: Names,
}

/// The parts of an entry that a stream gives.
struct Read {
    object: Option<Rc<Object>>,
    content: Result<Content, Unread>,
}

/// The dictionary of an object that was read, or an empty one.
fn dict_of(object: Option<&Rc<Object>>) -> &Dict {
    object.and_then(|object| object.dict()).unwrap_or(&NO_DICT)
}

/// Read what the stream object `number` says about its data.
fn stream(document: &mut Document, number: u32, purpose: Use) -> Result<Read, ArchiveError> {
    let mut object = None;
    let result = match document.load(number) {
        Ok(found) => {
            let content = document.content_of(&found, purpose);
            object = Some(found);
            content
        }
        Err(error) => Err(error),
    };
    let content = match result {
        Ok(content) => Ok(content),
        Err(ArchiveError::InvalidArchive(reason)) => Err(Unread {
            reason,
            damaged: true,
        }),
        Err(ArchiveError::Unsupported(reason)) => Err(Unread {
            reason,
            damaged: false,
        }),
        Err(error) => return Err(error),
    };
    Ok(Read { object, content })
}

/// The name of what packs the data.
fn codec(content: &Content) -> &'static str {
    let filters = &content.packed.filters;
    let packs = filters
        .iter()
        .map(|filter| filter.codec())
        .find(|codec| !codec.starts_with("ascii"));
    packs
        .or_else(|| filters.first().map(|filter| filter.codec()))
        .unwrap_or("stored")
}

impl List {
    /// Take the name in `folder`, with a number when it is taken. The numbers
    /// are those that an extraction gives.
    fn name(&mut self, folder: &str, name: &str) -> String {
        self.names.take_from(1, folder, name).0
    }

    /// Add an entry with the data of a stream.
    fn stream(
        &mut self,
        document: &mut Document,
        path: String,
        raw: Vec<u8>,
        read: Read,
        mut details: Vec<FormatDetail>,
    ) -> Result<&mut Item, ArchiveError> {
        let mut warnings = Vec::new();
        let object = read.object.as_ref();
        if let Some(object) = object {
            let (number, generation) = object.key;
            details.insert(
                0,
                FormatDetail::new("Object", format!("{number} {generation} R")),
            );
        }
        let at = object.and_then(|object| object.data).unwrap_or_default();
        let (data, codec, unread) = match read.content {
            Ok(content) => {
                let missing = content.doubt().map(|reason| Unread {
                    reason,
                    damaged: true,
                });
                if content.ending != Ending::Stated {
                    let length = match content.stated {
                        Some(_) => "states a wrong length",
                        None => "states no length",
                    };
                    warnings.push(format!(
                        "The document {length} for this file. ArcForge reads it up to the mark at its end."
                    ));
                }
                if content.is_loose && content.packed.is_stored() {
                    warnings.push(
                        "The document can state a wrong length for this file. More than the end of a line is between it and the mark at its end."
                            .into(),
                    );
                }
                let codec = codec(&content);
                let size = content.packed.is_stored().then_some(content.packed.length);
                let stream = Stream {
                    packed: content.packed,
                    size,
                    md5: None,
                };
                (Data::Stream(stream), codec, missing)
            }
            Err(unread) => (Data::Text(Vec::new()), "stored", Some(unread)),
        };
        self.add(
            document,
            Item {
                path,
                raw,
                at,
                data,
                codec,
                modified: None,
                modified_time: ModifiedTime::default(),
                details,
                warnings,
                unread,
            },
        )
    }

    /// Add an entry. The data of a text was counted before.
    fn add(&mut self, document: &mut Document, item: Item) -> Result<&mut Item, ArchiveError> {
        let details = item.details.iter().fold(0, |sum, detail| {
            let items = detail.items.iter().map(|item| DETAIL + item.len() as u64);
            sum + DETAIL + detail.value.len() as u64 + items.sum::<u64>()
        });
        document
            .budget
            .take(ENTRY + (item.path.len() + item.raw.len()) as u64 + details)?;
        self.items.push(item);
        let last = self.items.len() - 1;
        Ok(&mut self.items[last])
    }

    fn attachment(
        &mut self,
        document: &mut Document,
        attachment: Attachment,
    ) -> Result<(), ArchiveError> {
        let read = match attachment.stream {
            Some(number) => stream(document, number, Use::Attachment)?,
            None => Read {
                object: None,
                content: Err(Unread {
                    reason: "the document has its name and no data for it".into(),
                    damaged: true,
                }),
            },
        };
        let object = read.object.clone();
        let dict = dict_of(object.as_ref());
        let raw = attachment.names.first().cloned().unwrap_or_default();
        let recorded = text(&raw);
        let name = mail::file_name(&recorded).unwrap_or_else(|| "attachment".into());
        let path = self.name("", &name);
        let mut details = Vec::new();
        if path != recorded && !recorded.is_empty() {
            details.push(FormatDetail::new("Recorded name", shown(&raw)));
        }
        let mut others: Vec<String> = attachment
            .names
            .iter()
            .skip(1)
            .map(|raw| shown(raw))
            .collect();
        if attachment.more_names > 0 {
            others.push(format!("and {} more", attachment.more_names));
        }
        if !others.is_empty() {
            details.push(FormatDetail::list("Also named", others));
        }
        details.push(FormatDetail::new(
            "Named by",
            if attachment.places.is_empty() {
                "another object of the document".into()
            } else {
                attachment.places.into_iter().collect::<Vec<_>>().join(", ")
            },
        ));
        let media_type = dict.get("Subtype").and_then(Value::name).map(shown);
        let parameters = document.get(dict, "Params")?;
        let parameters = parameters.dict().unwrap_or(&NO_DICT);
        let created = document.get(parameters, "CreationDate")?;
        for (label, value) in [
            ("Description", attachment.description),
            ("Relationship", attachment.relationship),
            ("Media type", media_type),
            (
                "Created",
                created.string().and_then(date).map(|(_, text)| text),
            ),
        ] {
            details.extend(
                value
                    .filter(|value| !value.is_empty())
                    .map(|value| FormatDetail::new(label, value)),
            );
        }
        let size = document.integer(parameters, "Size")?;
        let md5 = document.get(parameters, "CheckSum")?;
        let md5: Option<[u8; 16]> = md5.string().and_then(|md5| md5.try_into().ok());
        let modified = document.get(parameters, "ModDate")?;
        let modified = modified.string().and_then(date);

        let item = self.stream(document, path, raw, read, details)?;
        if recorded.is_empty() {
            item.warnings
                .push("The document has no name for this file.".into());
        }
        if let Some((time, text)) = modified {
            (item.modified_time, item.modified) = (time, Some(text));
        }
        if let Data::Stream(stream) = &mut item.data {
            stream.md5 = md5;
            // Some programs write 0 when they do not know the size.
            let stated = size
                .and_then(|size| u64::try_from(size).ok())
                .filter(|&size| size > 0 || stream.packed.length == 0);
            // They tell better than the length whether all of it is there.
            if stated.is_some() || md5.is_some() {
                item.unread = None;
            }
            match (stream.size, stated) {
                (Some(size), Some(stated)) if size != stated => {
                    item.unread = Some(Unread {
                        reason: format!("the document gives it {stated} bytes, and it has {size}"),
                        damaged: true,
                    });
                }
                (None, Some(stated)) => stream.size = Some(stated),
                _ => {}
            }
        }
        Ok(())
    }

    fn script(&mut self, document: &mut Document, script: Script) -> Result<(), ArchiveError> {
        let raw = script.label.unwrap_or_default();
        let name = mail::title_name(&text(&raw)).unwrap_or_else(|| "script".into());
        let name = match name.to_lowercase().ends_with(".js") {
            true => name,
            false => format!("{name}.js"),
        };
        let folder = "Scripts/";
        let name = self.name(folder, &name);
        let path = format!("{folder}{name}");
        let mut details = Vec::new();
        if script.uses > 1 {
            details.push(FormatDetail::new(
                "Used by",
                format!("{} actions", script.uses),
            ));
        }
        match script.code {
            Code::Stream(number) => {
                let read = stream(document, number, Use::Any)?;
                self.stream(document, path, raw, read, details)?;
            }
            Code::Text(code) => {
                details.push(FormatDetail::new(
                    "Object",
                    format!("{} 0 R", script.object),
                ));
                details.push(FormatDetail::new(
                    "Encoding",
                    "UTF-8, converted from the text in the document".into(),
                ));
                self.add(
                    document,
                    Item {
                        path,
                        raw,
                        at: 0,
                        data: Data::Text(code),
                        codec: "stored",
                        modified: None,
                        modified_time: ModifiedTime::default(),
                        details,
                        warnings: Vec::new(),
                        unread: None,
                    },
                )?;
            }
        }
        Ok(())
    }

    fn metadata(&mut self, document: &mut Document, streams: &[u32]) -> Result<(), ArchiveError> {
        let root = document.root()?;
        let own = root
            .dict()
            .and_then(|root| root.get("Metadata")?.reference())
            .map(|(number, _)| number);
        for &number in own
            .iter()
            .filter(|own| streams.contains(own))
            .chain(streams.iter().filter(|number| Some(**number) != own))
        {
            let (name, purpose) = if Some(number) == own {
                ("document.xmp".to_owned(), Use::Metadata)
            } else {
                (format!("object {number}.xmp"), Use::OtherMetadata)
            };
            let read = stream(document, number, purpose)?;
            let path = format!("Metadata/{name}");
            self.stream(document, path, Vec::new(), read, Vec::new())?;
        }
        Ok(())
    }

    fn sound(&mut self, document: &mut Document, number: u32) -> Result<(), ArchiveError> {
        let read = stream(document, number, Use::Any)?;
        let object = read.object.clone();
        let dict = dict_of(object.as_ref());
        let mut details = vec![FormatDetail::new(
            "Content",
            "sound samples as the document stores them".into(),
        )];
        for (label, key) in [
            ("Samples per second", "R"),
            ("Channels", "C"),
            ("Bits per sample", "B"),
        ] {
            if let Some(value) = document.get(dict, key)?.number() {
                details.push(FormatDetail::new(label, value.to_string()));
            }
        }
        if let Some(encoding) = document.get(dict, "E")?.name() {
            details.push(FormatDetail::new("Encoding", shown(encoding)));
        }
        let name = self.name("Media/", "sound.samples");
        let path = format!("Media/{name}");
        self.stream(document, path, Vec::new(), read, details)?;
        Ok(())
    }

    fn model(&mut self, document: &mut Document, number: u32) -> Result<(), ArchiveError> {
        let read = stream(document, number, Use::Any)?;
        let kind = dict_of(read.object.as_ref()).get("Subtype");
        let name = match kind.and_then(Value::name) {
            Some(b"U3D") => "model.u3d",
            Some(b"PRC") => "model.prc",
            _ => "model.bin",
        };
        let name = self.name("Media/", name);
        let path = format!("Media/{name}");
        self.stream(document, path, Vec::new(), read, Vec::new())?;
        Ok(())
    }

    /// List the images in the order of the pages that show them, and then
    /// the others. The mask of an image comes after it.
    fn images(&mut self, document: &mut Document, images: &[u32]) -> Result<(), ArchiveError> {
        if images.is_empty() {
            return Ok(());
        }
        let known: HashSet<u32> = images.iter().copied().collect();
        let mut order = images_of_pages(document, &known)?;
        let shown: HashSet<u32> = order.iter().map(|&(image, _)| image).collect();
        let others = images.iter().filter(|image| !shown.contains(image));
        order.extend(others.map(|&image| (image, None)));

        let mut masks: HashMap<u32, Vec<u32>> = HashMap::new();
        let mut is_mask = HashSet::new();
        for &(number, _) in &order {
            document.budget.cancel.check()?;
            let Some(object) = tolerate(document.load(number))? else {
                continue;
            };
            for mask in ["SMask", "Mask"]
                .iter()
                .filter_map(|key| object.dict()?.get(key)?.reference())
            {
                let Some(mask) = document.current(mask)? else {
                    continue;
                };
                if mask != number && known.contains(&mask) && !shown.contains(&mask) {
                    document.budget.take(64)?;
                    masks.entry(number).or_default().push(mask);
                    is_mask.insert(mask);
                }
            }
        }
        let mut listed = HashSet::new();
        let mut symbols = HashMap::new();
        let mut count = 0;
        for (number, page) in order {
            if is_mask.contains(&number) {
                continue;
            }
            count += 1;
            self.image(document, number, &format!("{count:04}"), page, &mut symbols)?;
            for &mask in masks.get(&number).into_iter().flatten() {
                if listed.insert(mask) {
                    let name = format!("{count:04}-mask");
                    self.image(document, mask, &name, page, &mut symbols)?;
                }
            }
        }
        // Masks of masks, which no image shows.
        for mask in images.iter().filter(|image| is_mask.contains(image)) {
            if !listed.contains(mask) {
                count += 1;
                self.image(document, *mask, &format!("{count:04}"), None, &mut symbols)?;
            }
        }
        Ok(())
    }

    /// List the data of an image as it is stored.
    fn image(
        &mut self,
        document: &mut Document,
        number: u32,
        name: &str,
        page: Option<u64>,
        symbols: &mut HashMap<u32, String>,
    ) -> Result<(), ArchiveError> {
        let read = stream(document, number, Use::Any)?;
        let object = read.object.clone();
        let dict = dict_of(object.as_ref());
        let mut details = Vec::new();
        if let Some(page) = page {
            details.push(FormatDetail::new("First page", page.to_string()));
        }
        let integer = |document: &mut Document, long, short| {
            let value = dict.first(&[long, short]).unwrap_or(&NULL);
            Ok::<_, ArchiveError>(document.resolve(value)?.integer())
        };
        if let (Some(width), Some(height)) = (
            integer(document, "Width", "W")?,
            integer(document, "Height", "H")?,
        ) {
            details.push(FormatDetail::new("Pixels", format!("{width} × {height}")));
        }
        if let Some(bits) = integer(document, "BitsPerComponent", "BPC")? {
            details.push(FormatDetail::new("Bits per sample", bits.to_string()));
        }
        let space = document.resolve(dict.first(&["ColorSpace", "CS"]).unwrap_or(&NULL))?;
        let space = match &*space {
            Value::Array(parts) => parts.first().unwrap_or(&NULL),
            space => space,
        };
        if let Some(space) = document.resolve(space)?.name() {
            details.push(FormatDetail::new("Color space", shown(space)));
        }
        let filter = read
            .content
            .as_ref()
            .ok()
            .and_then(|content| content.image.clone());
        let mut extension = "samples";
        if let Some(filter) = &filter {
            let start = match &read.content {
                Ok(content) if filter.codec == ImageCodec::Jpeg2000 => {
                    document.start_of(&content.packed, 4)?
                }
                _ => Vec::new(),
            };
            let kind;
            (extension, kind) = match filter.codec {
                ImageCodec::Jpeg => ("jpg", "a JPEG file"),
                // The bare data has no file around it.
                ImageCodec::Jpeg2000 if start == [0xff, 0x4f, 0xff, 0x51] => {
                    ("j2k", "JPEG 2000 data without a file header")
                }
                ImageCodec::Jpeg2000 => ("jp2", "a JPEG 2000 file"),
                ImageCodec::Fax => ("ccitt", "CCITT fax data without a file header"),
                ImageCodec::Jbig2 => ("jb2e", "JBIG2 data without a file header"),
            };
            details.push(FormatDetail::new("Content", kind.into()));
            if filter.codec == ImageCodec::Fax {
                let settings: Vec<String> = filter
                    .parameters
                    .iter()
                    .filter_map(|(key, value)| {
                        let value = match value {
                            Value::Bool(value) => value.to_string(),
                            value => value.integer()?.to_string(),
                        };
                        Some(format!("{} {value}", shown(key)))
                    })
                    .collect();
                if !settings.is_empty() {
                    details.push(FormatDetail::new("Fax settings", settings.join(", ")));
                }
            }
        } else {
            details.push(FormatDetail::new(
                "Content",
                "samples as the document stores them, without a file header".into(),
            ));
        }
        let globals = filter
            .as_ref()
            .and_then(|filter| filter.parameters.get("JBIG2Globals")?.reference());
        let globals = match globals {
            Some(globals) => document.current(globals)?,
            None => None,
        };
        if let Some(globals) = globals {
            let known = symbols.contains_key(&globals);
            let path = symbols
                .entry(globals)
                .or_insert_with(|| format!("Images/{name}.jb2g"))
                .clone();
            details.push(FormatDetail::new("Shared symbols", path.clone()));
            self.stream(
                document,
                format!("Images/{name}.{extension}"),
                Vec::new(),
                read,
                details,
            )?;
            if !known {
                let read = stream(document, globals, Use::Any)?;
                let details = vec![FormatDetail::new(
                    "Content",
                    "symbols of JBIG2 images".into(),
                )];
                self.stream(document, path, Vec::new(), read, details)?;
            }
            return Ok(());
        }
        self.stream(
            document,
            format!("Images/{name}.{extension}"),
            Vec::new(),
            read,
            details,
        )?;
        Ok(())
    }
}

/// The resources that several pages have from the node above them.
struct Shared {
    value: Value,
    /// One of the pages was looked at.
    used: Cell<bool>,
}

/// The images that the pages show.
struct Pages<'a> {
    known: &'a HashSet<u32>,
    /// Each image, and the first page that shows it.
    found: Vec<(u32, Option<u64>)>,
    page: u64,
    tree: Tree,
}

/// The images that the pages show, each at its first page.
fn images_of_pages(
    document: &mut Document,
    known: &HashSet<u32>,
) -> Result<Vec<(u32, Option<u64>)>, ArchiveError> {
    let mut pages = Pages {
        known,
        found: Vec::new(),
        page: 0,
        tree: Tree::default(),
    };
    let root = document.root()?;
    let first = root.dict().unwrap_or(&NO_DICT).get("Pages");
    pages.tree.push(document, first.unwrap_or(&NULL))?;
    // How many nodes were left when a node gave its resources to the nodes
    // below it.
    let mut shared: Vec<(usize, Rc<Shared>)> = Vec::new();
    while let Some(node) = pages.tree.next(document)? {
        let left = pages.tree.todo.len();
        while shared.last().is_some_and(|&(end, _)| left < end) {
            shared.pop();
        }
        let node = document.resolve(&node)?;
        let Some(node) = node.dict() else {
            continue;
        };
        let own = node.get("Resources");
        if let Some(kids) = node.get("Kids") {
            if let Some(own) = own {
                let own = Shared {
                    value: document.budget.copy(own)?,
                    used: Cell::new(false),
                };
                shared.push((left, Rc::new(own)));
            }
            pages.tree.add(document, kids)?;
            continue;
        }
        pages.page += 1;
        if let Some(own) = own {
            pages.look(document, own)?;
        } else if let Some((_, shared)) = shared.last().cloned()
            && !shared.used.replace(true)
        {
            pages.look(document, &shared.value)?;
        }
    }
    Ok(pages.found)
}

impl Pages<'_> {
    /// Look at the resources of a page, and of the drawings on it.
    fn look(&mut self, document: &mut Document, resources: &Value) -> Result<(), ArchiveError> {
        let mut drawings = Vec::new();
        self.resources(document, resources, &mut drawings)?;
        while let Some(number) = drawings.pop() {
            document.budget.cancel.check()?;
            let form = tolerate(document.load(number))?;
            if let Some(resources) = dict_of(form.as_ref()).get("Resources") {
                self.resources(document, resources, &mut drawings)?;
            }
        }
        Ok(())
    }

    fn resources(
        &mut self,
        document: &mut Document,
        resources: &Value,
        drawings: &mut Vec<u32>,
    ) -> Result<(), ArchiveError> {
        if self.tree.knows(document, resources)? {
            return Ok(());
        }
        let resources = document.resolve(resources)?;
        let Some(objects) = resources.dict().and_then(|dict| dict.get("XObject")) else {
            return Ok(());
        };
        if self.tree.knows(document, objects)? {
            return Ok(());
        }
        let objects = document.resolve(objects)?;
        for (_, object) in objects.dict().unwrap_or(&NO_DICT).iter() {
            let Some(reference) = object.reference() else {
                continue;
            };
            if self.tree.knows(document, object)? {
                continue;
            }
            let Some(number) = document.current(reference)? else {
                continue;
            };
            document.budget.take(48)?;
            if self.known.contains(&number) {
                self.found.push((number, Some(self.page)));
            } else {
                drawings.push(number);
            }
        }
        Ok(())
    }
}

/// A date such as `D:20170712214410-07'00'`, as a time and as text.
fn date(raw: &[u8]) -> Option<(ModifiedTime, String)> {
    let recorded = text(raw);
    let recorded = recorded.trim();
    let digits = recorded.strip_prefix("D:").unwrap_or(recorded);
    let count = digits.bytes().take_while(u8::is_ascii_digit).count();
    let (digits, zone) = digits.split_at(count.min(14));
    let part = |at: usize, length: usize, default: u16| match digits.get(at..at + length) {
        Some(part) => part.parse().ok(),
        None => Some(default),
    };
    let year = part(0, 4, 0).filter(|&year| year > 0)?;
    let small = |at, default| u8::try_from(part(at, 2, default)?).ok();
    let (month, day) = (small(4, 1)?, small(6, 1)?);
    let (hour, minute, second) = (small(8, 0)?, small(10, 0)?, small(12, 0)?);
    let seconds = crate::archive::provider::civil_seconds(year, month, day, hour, minute, second)?;
    let mut shown = format!("{year:04}-{month:02}-{day:02} {hour:02}:{minute:02}:{second:02}");
    let numbers: Vec<i64> = zone
        .split(|letter: char| !letter.is_ascii_digit())
        .filter(|part| !part.is_empty())
        .filter_map(|part| part.parse().ok())
        .collect();
    let offset = match (zone.chars().next(), numbers.first()) {
        (Some('Z'), _) => Some(0),
        (Some(sign @ ('+' | '-')), Some(&hours)) if hours < 24 => {
            let minutes = numbers.get(1).copied().filter(|&minutes| minutes < 60);
            let minutes = hours * 60 + minutes.unwrap_or(0);
            Some(if sign == '-' { -minutes } else { minutes })
        }
        _ => None,
    };
    let time = match offset {
        Some(offset) => {
            let sign = if offset < 0 { '-' } else { '+' };
            let (hours, minutes) = (offset.abs() / 60, offset.abs() % 60);
            shown.push_str(&format!(" UTC{sign}{hours:02}:{minutes:02}"));
            ModifiedTime {
                utc_seconds: Some(seconds - offset * 60),
                dos_seconds: None,
            }
        }
        // The clock of a zone that the document does not name.
        None => ModifiedTime {
            utc_seconds: None,
            dos_seconds: Some(seconds),
        },
    };
    Some((time, shown))
}

impl Item {
    /// Add what the entry is to a hash.
    pub fn hash(&self, hash: &mut Sha256) {
        for text in [self.path.as_bytes(), &self.raw] {
            hash.update((text.len() as u64).to_le_bytes());
            hash.update(text);
        }
        match &self.data {
            Data::Text(code) => hash.update(code),
            Data::Stream(stream) => {
                hash.update(stream.packed.at.to_le_bytes());
                hash.update(stream.packed.length.to_le_bytes());
                hash.update(stream.md5.map(|md5| hex(&md5)).unwrap_or_default());
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::memory::Memory;
    use super::super::syntax::Budget;
    use super::*;
    use crate::archive::CancellationToken;
    use crate::archive::provider::BudgetReader;

    /// Many records can name one long text, and each of them has a copy.
    #[test]
    fn texts_of_records_count_as_memory() {
        let (records, length) = (50_u64, 2000);
        let mut pdf = format!(
            "%PDF-1.7\n1 0 obj\n<< /Type /Catalog >>\nendobj\n2 0 obj\n({})\nendobj\n",
            "d".repeat(length)
        );
        for number in 0..records {
            pdf += &format!(
                "{} 0 obj\n<< /F (a) /EF << /F {} 0 R >> /Desc 2 0 R >>\nendobj\n",
                number + 3,
                number + 1000
            );
        }
        let limits = ArchiveLimits::default();
        let cancel = CancellationToken::new();
        let source = Memory::of(pdf.into_bytes());
        let reader = BudgetReader::over_source(source, None, &limits, &cancel);
        let mut document = Document::open(reader, Budget::new(&limits, &cancel), None).unwrap();
        let held = document.budget.held();
        let finder = Finder::look(&mut document, &limits, &OpenProgressSink::default()).unwrap();
        assert_eq!(finder.attachments.len() as u64, records);
        let texts = records * length as u64;
        assert!(document.budget.held() - held >= texts);
        // What they become is counted once.
        finder.finish(&mut document).unwrap();
        assert!(document.budget.held() - held < 2 * texts);
    }

    #[test]
    fn dates_have_the_zone_that_the_document_gives() {
        for (raw, utc, clock, shown) in [
            (
                &b"D:20170712214443-07'00'"[..],
                Some(1_499_921_083),
                None,
                "2017-07-12 21:44:43 UTC-07:00",
            ),
            (
                b"D:20170712214443+05'30",
                Some(1_499_876_083),
                None,
                "2017-07-12 21:44:43 UTC+05:30",
            ),
            (
                b"D:20170712214443Z",
                Some(1_499_895_883),
                None,
                "2017-07-12 21:44:43 UTC+00:00",
            ),
            (b"D:2017", None, Some(1_483_228_800), "2017-01-01 00:00:00"),
            (
                b"20170712",
                None,
                Some(1_499_817_600),
                "2017-07-12 00:00:00",
            ),
        ] {
            let (time, text) = date(raw).unwrap();
            assert_eq!(
                (time.utc_seconds, time.dos_seconds, text.as_str()),
                (utc, clock, shown)
            );
        }
        for raw in [&b"D:"[..], b"yesterday", b"D:20171399", b""] {
            assert!(date(raw).is_none());
        }
    }
}
