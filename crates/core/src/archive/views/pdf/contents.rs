//! What a document holds besides its pages. One pass over all objects finds
//! attachments, scripts, metadata, images, sounds and models, wherever the
//! document names them; the name trees and the pages only add names and an
//! order. Nothing is run, and no address is opened.

use std::collections::{BTreeSet, HashMap, HashSet};
use std::rc::Rc;

use sha2::{Digest, Sha256};

use super::super::mail::{self, Names};
use super::document::{Content, Document, Ending, ImageCodec, Object, Use, tolerate};
use super::filters::Packed;
use super::syntax::{Dict, Value, text};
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
/// What a thing that was found takes in memory besides its texts.
const FOUND: u64 = 512;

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
    pub warnings: Vec<String>,
}

#[derive(Default)]
struct Attachment {
    /// The number of its stream, or none when the document names none.
    stream: Option<u32>,
    names: Vec<Vec<u8>>,
    more_names: u64,
    places: BTreeSet<&'static str>,
    description: Option<String>,
    relationship: Option<String>,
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
    unread_objects: u64,
}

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
            match tolerate(document.load(number))? {
                Some(object) => finder.object(document, number, &object)?,
                None => finder.unread_objects += 1,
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
        let root = document.resolve(&document.root())?;
        let Some(root) = root.dict() else {
            return Ok(());
        };
        let names = document.get(root, "Names")?;
        let Some(names) = names.dict() else {
            return Ok(());
        };
        for key in ["EmbeddedFiles", "JavaScript"] {
            let mut todo: Vec<Value> = names.get(key).cloned().into_iter().collect();
            let mut seen = HashSet::new();
            while let Some(node) = todo.pop() {
                document.budget.cancel.check()?;
                if let Some((number, _)) = node.reference() {
                    if !seen.insert(number) {
                        continue;
                    }
                    document.budget.take(32)?;
                }
                let node = document.resolve(&node)?;
                let Some(node) = node.dict() else {
                    continue;
                };
                if let Value::Array(kids) = document.get(node, "Kids")? {
                    document.budget.take(64 * kids.len() as u64)?;
                    todo.extend(kids.into_iter().rev());
                }
                let Value::Array(pairs) = document.get(node, "Names")? else {
                    continue;
                };
                for [label, value] in pairs.as_chunks::<2>().0 {
                    let label = document.resolve(label)?;
                    let label = label.string();
                    let number = value.reference().map(|(number, _)| number);
                    let value = document.resolve(value)?;
                    let Some(dict) = value.dict() else {
                        continue;
                    };
                    if key == "JavaScript" {
                        self.named_actions.extend(number);
                        self.script(document, dict, number.unwrap_or_default(), label)?;
                    } else if dict.has("EF") {
                        self.attachment(document, dict, number, label, Some(ATTACHMENT_LIST))?;
                    }
                }
            }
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
                // A file specification names it, or it is no longer a part of
                // the document.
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
                    if matches!(item, Value::Array(_) | Value::Dict(_)) {
                        self.visit(document, item, number, false)?;
                    }
                }
            }
            Value::Dict(dict) => {
                self.dict(document, dict, number, top)?;
                for (_, value) in dict.iter() {
                    if matches!(value, Value::Array(_) | Value::Dict(_)) {
                        self.visit(document, value, number, false)?;
                    }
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
        if dict.has("EF") {
            let object = top.then_some(number);
            self.attachment(document, dict, object, None, None)?;
        } else if dict.is("Type", "Filespec") || dict.is("Type", "F") || dict.has("FS") {
            self.outside_file(document, dict)?;
        }
        let is_script = dict.has("JS");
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
            match &file {
                Value::String(name) if action == b"SubmitForm" => self.links.add(name),
                Value::String(name) => self.outside.add(name),
                Value::Dict(file) if !file.has("EF") => self.outside_file(document, file)?,
                _ => {}
            }
            if let Some(program) = document.get(dict, "Win")?.dict() {
                let mut line = Vec::new();
                for key in ["F", "P"] {
                    if let Some(part) = document.get(program, key)?.string() {
                        line.extend_from_slice(part);
                        line.push(b' ');
                    }
                }
                self.outside.add(&line);
            }
        }
        if dict.is("Subtype", "Movie")
            && let Some(movie) = document.get(dict, "Movie")?.dict()
        {
            match document.get(movie, "F")? {
                Value::String(name) => self.outside.add(&name),
                Value::Dict(file) if !file.has("EF") => self.outside_file(document, &file)?,
                _ => {}
            }
        }
        if dict.is("Subtype", "FileAttachment")
            && let Some((file, _)) = dict.get("FS").and_then(Value::reference)
        {
            document.budget.take(4)?;
            self.noted.push(file);
        }
        if let Some(files) = dict.get("AF") {
            let files = document.resolve(files)?;
            for (file, _) in files
                .array()
                .iter()
                .flat_map(|files| files.iter())
                .filter_map(Value::reference)
            {
                document.budget.take(4)?;
                self.associated.push(file);
            }
        }
        if let Some((sound, _)) = dict.get("Sound").and_then(Value::reference)
            && !self.sounds.contains(&sound)
        {
            self.found(document, 0)?;
            self.sounds.insert(sound);
        }
        Ok(())
    }

    /// A file that is not in the document, or an address.
    fn outside_file(&mut self, document: &mut Document, dict: &Dict) -> Result<(), ArchiveError> {
        for key in ["UF", "F", "Unix", "Mac", "DOS"] {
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
        let mut names: Vec<Vec<u8>> = Vec::new();
        for key in ["UF", "F", "Unix", "Mac", "DOS"] {
            if let Value::String(name) = document.get(dict, key)?
                && !name.is_empty()
                && names.iter().all(|found| text(found) != text(&name))
            {
                names.push(name);
            }
        }
        if names.is_empty() {
            names.extend(label.filter(|label| !label.is_empty()).map(<[u8]>::to_vec));
        }
        let description = document.get(dict, "Desc")?.string().map(shown);
        let relationship = document
            .get(dict, "AFRelationship")?
            .name()
            .map(shown)
            .filter(|relationship| relationship != "Unspecified");
        let streams = document.get(dict, "EF")?;
        let mut numbers: Vec<Option<u32>> = Vec::new();
        for key in ["UF", "F", "Unix", "Mac", "DOS"] {
            let stream = streams.dict().and_then(|streams| streams.get(key));
            let number = stream.and_then(Value::reference).map(|(number, _)| number);
            if number.is_some() && !numbers.contains(&number) {
                numbers.push(number);
            }
        }
        if numbers.is_empty() {
            if names.is_empty() {
                return Ok(());
            }
            // The same broken record can be read twice.
            if object.is_some_and(|object| self.by_object.contains_key(&object)) {
                return Ok(());
            }
            numbers.push(None);
        }
        for stream in numbers {
            let known = stream.and_then(|stream| self.by_stream.get(&stream).copied());
            let index = match known {
                Some(index) => index,
                None => {
                    self.found(document, 0)?;
                    self.attachments.push(Attachment {
                        stream,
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
            for name in &names {
                if attachment.names.contains(name) {
                    continue;
                }
                if attachment.names.len() < MOST_NAMES {
                    document.budget.take(name.len() as u64)?;
                    attachment.names.push(name.clone());
                } else {
                    attachment.more_names += 1;
                }
            }
            attachment.places.extend(place);
            if attachment.description.is_none() {
                attachment.description.clone_from(&description);
            }
            if attachment.relationship.is_none() {
                attachment.relationship.clone_from(&relationship);
            }
        }
        Ok(())
    }

    /// The script of an action, or of a model.
    fn script(
        &mut self,
        document: &mut Document,
        dict: &Dict,
        object: u32,
        label: Option<&[u8]>,
    ) -> Result<(), ArchiveError> {
        for key in ["JS", "OnInstantiate"] {
            let Some(value) = dict.get(key) else {
                continue;
            };
            let code = match value {
                Value::Reference((number, _)) => match document.follow(*number)? {
                    Some(found) if found.data.is_some() => Code::Stream(found.key.0),
                    Some(found) => match &found.value {
                        Value::String(code) => Code::Text(text(code).into_bytes()),
                        _ => continue,
                    },
                    None => continue,
                },
                Value::String(code) => Code::Text(text(code).into_bytes()),
                _ => continue,
            };
            // Fields of a form often have the same script.
            let next = self.scripts.len();
            let known = match &code {
                Code::Stream(number) => *self.script_streams.entry(*number).or_insert(next),
                Code::Text(code) => {
                    let hash: [u8; 32] = Sha256::digest(code).into();
                    *self.script_texts.entry(hash).or_insert(next)
                }
            };
            if let Some(script) = self.scripts.get_mut(known) {
                script.uses += 1;
                if script.label.is_none() {
                    script.label = label.map(<[u8]>::to_vec);
                }
                continue;
            }
            let size = match &code {
                Code::Stream(_) => 0,
                Code::Text(code) => code.len(),
            };
            self.found(document, size + label.map_or(0, <[u8]>::len))?;
            self.scripts.push(Script {
                code,
                label: label.map(<[u8]>::to_vec),
                object,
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
        let mut list = List::default();
        for attachment in std::mem::take(&mut self.attachments) {
            list.attachment(document, attachment)?;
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
        let mut warnings = Vec::new();
        if let Some(reason) = &document.repaired {
            warnings.push(format!(
                "The PDF is damaged: {reason}. ArcForge looked for its objects in the whole file, and some can be missing."
            ));
        }
        if document.mended > 0 {
            warnings.push(format!(
                "The cross-reference table of the PDF is wrong for {}. ArcForge found {} in the file.",
                match document.mended {
                    1 => "1 object".to_owned(),
                    count => format!("{count} objects"),
                },
                if document.mended == 1 { "it" } else { "them" }
            ));
        }
        if self.unread_objects > 0 {
            warnings.push(format!(
                "{} of the document could not be read. A file that only they name is not listed.",
                match self.unread_objects {
                    1 => "1 object".to_owned(),
                    count => format!("{count} objects"),
                }
            ));
        }
        Ok(Contents {
            items: list.items,
            facts,
            warnings,
        })
    }
}

fn page_count(document: &mut Document) -> Result<Option<i64>, ArchiveError> {
    let root = document.resolve(&document.root())?;
    let Some(root) = root.dict() else {
        return Ok(None);
    };
    let pages = document.get(root, "Pages")?;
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

impl Read {
    fn dict(&self) -> Dict {
        let dict = self.object.as_ref().and_then(|object| object.dict());
        dict.cloned().unwrap_or_default()
    }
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
        Ok(content) if content.ending == Ending::Missing && content.packed.filters.is_empty() => {
            Err(Unread {
                reason: "the end of its data is missing".into(),
                damaged: true,
            })
        }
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
        path: String,
        raw: Vec<u8>,
        read: Read,
        mut details: Vec<FormatDetail>,
    ) -> &mut Item {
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
                if content.ending != Ending::Stated {
                    warnings.push(
                        "The document states a wrong length for this file. ArcForge reads it up to the mark at its end."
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
                (Data::Stream(stream), codec, None)
            }
            Err(unread) => (Data::Text(Vec::new()), "stored", Some(unread)),
        };
        self.items.push(Item {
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
        });
        let last = self.items.len() - 1;
        &mut self.items[last]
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
        let dict = read.dict();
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
        let parameters = document.get(&dict, "Params")?;
        let parameters = parameters.dict().cloned().unwrap_or_default();
        let created = document.get(&parameters, "CreationDate")?;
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
        let size = document.integer(&parameters, "Size")?;
        let md5 = document.get(&parameters, "CheckSum")?;
        let md5: Option<[u8; 16]> = md5.string().and_then(|md5| md5.try_into().ok());
        let modified = document.get(&parameters, "ModDate")?;
        let modified = modified.string().and_then(date);

        let item = self.stream(path, raw, read, details);
        if let Some((time, text)) = modified {
            (item.modified_time, item.modified) = (time, Some(text));
        }
        if let Data::Stream(stream) = &mut item.data {
            stream.md5 = md5;
            // Some programs write 0 when they do not know the size.
            let stated = size
                .and_then(|size| u64::try_from(size).ok())
                .filter(|&size| size > 0 || stream.packed.length == 0);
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
                self.stream(path, raw, read, details);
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
                self.items.push(Item {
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
                });
            }
        }
        Ok(())
    }

    fn metadata(&mut self, document: &mut Document, streams: &[u32]) -> Result<(), ArchiveError> {
        let root = document.resolve(&document.root())?;
        let own = root
            .dict()
            .and_then(|root| root.get("Metadata")?.reference())
            .map(|(number, _)| number);
        for &number in own
            .iter()
            .filter(|own| streams.contains(own))
            .chain(streams.iter().filter(|number| Some(**number) != own))
        {
            let name = if Some(number) == own {
                "document.xmp".to_owned()
            } else {
                format!("object {number}.xmp")
            };
            let read = stream(document, number, Use::Metadata)?;
            self.stream(format!("Metadata/{name}"), Vec::new(), read, Vec::new());
        }
        Ok(())
    }

    fn sound(&mut self, document: &mut Document, number: u32) -> Result<(), ArchiveError> {
        let read = stream(document, number, Use::Any)?;
        let dict = read.dict();
        let mut details = vec![FormatDetail::new(
            "Content",
            "sound samples as the document stores them".into(),
        )];
        for (label, key) in [
            ("Samples per second", "R"),
            ("Channels", "C"),
            ("Bits per sample", "B"),
        ] {
            if let Some(value) = document.get(&dict, key)?.number() {
                details.push(FormatDetail::new(label, value.to_string()));
            }
        }
        if let Some(encoding) = document.get(&dict, "E")?.name() {
            details.push(FormatDetail::new("Encoding", shown(encoding)));
        }
        let name = self.name("Media/", "sound.samples");
        self.stream(format!("Media/{name}"), Vec::new(), read, details);
        Ok(())
    }

    fn model(&mut self, document: &mut Document, number: u32) -> Result<(), ArchiveError> {
        let read = stream(document, number, Use::Any)?;
        let name = match read.dict().get("Subtype").and_then(Value::name) {
            Some(b"U3D") => "model.u3d",
            Some(b"PRC") => "model.prc",
            _ => "model.bin",
        };
        let name = self.name("Media/", name);
        self.stream(format!("Media/{name}"), Vec::new(), read, Vec::new());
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
                if mask.0 != number && known.contains(&mask.0) && !shown.contains(&mask.0) {
                    document.budget.take(64)?;
                    masks.entry(number).or_default().push(mask.0);
                    is_mask.insert(mask.0);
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
        let dict = read.dict();
        let mut details = Vec::new();
        if let Some(page) = page {
            details.push(FormatDetail::new("First page", page.to_string()));
        }
        let integer = |document: &mut Document, long, short| {
            let value = dict.first(&[long, short]).cloned().unwrap_or_default();
            Ok::<_, ArchiveError>(document.resolve(&value)?.integer())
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
        let space = dict.first(&["ColorSpace", "CS"]).cloned();
        if let Some(space) = space {
            let space = document.resolve(&space)?;
            let space = match &space {
                Value::Array(parts) => parts.first().cloned().unwrap_or_default(),
                space => space.clone(),
            };
            if let Some(space) = document.resolve(&space)?.name() {
                details.push(FormatDetail::new("Color space", shown(space)));
            }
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
            .and_then(|filter| filter.parameters.get("JBIG2Globals")?.reference())
            .map(|(number, _)| number);
        if let Some(globals) = globals {
            let known = symbols.contains_key(&globals);
            let path = symbols
                .entry(globals)
                .or_insert_with(|| format!("Images/{name}.jb2g"))
                .clone();
            details.push(FormatDetail::new("Shared symbols", path.clone()));
            self.stream(
                format!("Images/{name}.{extension}"),
                Vec::new(),
                read,
                details,
            );
            if !known {
                let read = stream(document, globals, Use::Any)?;
                let details = vec![FormatDetail::new(
                    "Content",
                    "symbols of JBIG2 images".into(),
                )];
                self.stream(path, Vec::new(), read, details);
            }
            return Ok(());
        }
        self.stream(
            format!("Images/{name}.{extension}"),
            Vec::new(),
            read,
            details,
        );
        Ok(())
    }
}

/// The images that the pages show, each at its first page.
fn images_of_pages(
    document: &mut Document,
    known: &HashSet<u32>,
) -> Result<Vec<(u32, Option<u64>)>, ArchiveError> {
    let mut found = Vec::new();
    let root = document.resolve(&document.root())?;
    let Some(pages) = root.dict().and_then(|root| root.get("Pages")) else {
        return Ok(found);
    };
    let mut seen = HashSet::new();
    let mut todo: Vec<(Value, Option<Rc<Value>>)> = vec![(pages.clone(), None)];
    let mut page = 0;
    while let Some((node, inherited)) = todo.pop() {
        document.budget.cancel.check()?;
        if let Some((number, _)) = node.reference() {
            if !seen.insert(number) {
                continue;
            }
            document.budget.take(32)?;
        }
        let node = document.resolve(&node)?;
        let Some(dict) = node.dict() else {
            continue;
        };
        let resources = dict.get("Resources").cloned().map(Rc::new).or(inherited);
        if let Value::Array(kids) = document.get(dict, "Kids")? {
            document.budget.take(96 * kids.len() as u64)?;
            todo.extend(kids.into_iter().rev().map(|kid| (kid, resources.clone())));
            continue;
        }
        page += 1;
        // The resources of the page, and of the drawings on it.
        let mut drawings: Vec<Value> = resources.iter().map(|value| (**value).clone()).collect();
        while let Some(resources) = drawings.pop() {
            document.budget.cancel.check()?;
            let mut new = |value: &Value| {
                let number = value.reference().map(|(number, _)| number);
                number.is_none_or(|number| seen.insert(number))
            };
            if !new(&resources) {
                continue;
            }
            let resources = document.resolve(&resources)?;
            let Some(objects) = resources.dict().and_then(|dict| dict.get("XObject")) else {
                continue;
            };
            if !new(objects) {
                continue;
            }
            let objects = document.resolve(objects)?;
            for object in objects.dict().iter().flat_map(|objects| objects.iter()) {
                let Some((number, _)) = object.1.reference() else {
                    continue;
                };
                if !seen.insert(number) {
                    continue;
                }
                document.budget.take(48)?;
                if known.contains(&number) {
                    found.push((number, Some(page)));
                } else if let Some(form) = tolerate(document.load(number))?
                    && let Some(resources) = form.dict().and_then(|form| form.get("Resources"))
                {
                    drawings.push(resources.clone());
                }
            }
        }
    }
    Ok(found)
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
    use super::*;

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
