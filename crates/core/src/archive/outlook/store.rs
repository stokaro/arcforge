//! The folders, messages and attachments of an Outlook store ([MS-PST] 2.4)
//! as entries. A part that is damaged is an entry with the reason, and the
//! others are listed.

use std::collections::{HashMap, HashSet};

use encoding_rs::{Encoding, UTF_16LE, WINDOWS_1252};

use super::database::{Database, Fault, Header, Node, Result, damaged, u32_at};
use super::properties::{ANSI, Place, Properties, TEXT, Table, decode};
use super::rtf::{self, Origin};
use super::text::Named;
use super::{NAME, invalid_limit, seconds};
use crate::archive::lzfu::{self, Decoder, Stream};
use crate::archive::views::mail::{file_name, message_name, title_name, unique};
use crate::archive::{ArchiveError, ArchiveLimits, OpenPhase, OpenProgress, OpenProgressSink};

pub(super) const STORE: u32 = 0x21;
pub(super) const ROOT: u32 = 0x122;
pub(super) const ATTACHMENTS: u32 = 0x671;

/// 2.2.2.1: the low five bits of a node ID are its type.
const FOLDER: u32 = 0x02;
const SEARCH_FOLDER: u32 = 0x03;
pub(super) const FOLDERS_OF: u32 = 0x0d;
pub(super) const MESSAGES_OF: u32 = 0x0e;

/// More than any program makes.
const MAX_FOLDER_DEPTH: usize = 128;
const MAX_ATTACHED_DEPTH: usize = 32;
/// The smallest piece of a store. Each entry has at least one of its own,
/// unless the store lists the same one again and again.
const PIECE: u64 = 64;
/// How many problems are listed one by one.
const MAX_WARNINGS: usize = 100;

pub(super) mod tag {
    pub const CLASS: u16 = 0x001a;
    pub const SUBJECT: u16 = 0x0037;
    pub const SENT: u16 = 0x0039;
    pub const HEADERS: u16 = 0x007d;
    pub const SENDER_NAME: u16 = 0x0c1a;
    pub const SENDER_ADDRESS: u16 = 0x0c1f;
    pub const CC: u16 = 0x0e03;
    pub const TO: u16 = 0x0e04;
    pub const RECEIVED: u16 = 0x0e06;
    pub const BODY: u16 = 0x1000;
    pub const RTF: u16 = 0x1009;
    pub const HTML: u16 = 0x1013;
    pub const NAME: u16 = 0x3001;
    pub const CREATED: u16 = 0x3007;
    pub const MESSAGES: u16 = 0x3602;
    pub const HAS_FOLDERS: u16 = 0x360a;
    pub const TOP_FOLDER: u16 = 0x35e0;
    pub const DATA: u16 = 0x3701;
    pub const SHORT_FILE_NAME: u16 = 0x3704;
    pub const METHOD: u16 = 0x3705;
    pub const FILE_NAME: u16 = 0x3707;
    pub const SHORT_PATH: u16 = 0x3708;
    pub const PATH: u16 = 0x370d;
    pub const MEDIA_TYPE: u16 = 0x370e;
    pub const CONTENT_ID: u16 = 0x3712;
    pub const PASSWORD: u16 = 0x67ff;
}

/// The name of an entry in its folder.
#[derive(Debug)]
pub(super) struct Name {
    pub text: String,
    /// The bytes of a name whose encoding the store does not record.
    pub raw: Option<Vec<u8>>,
    /// Which one it is of the same names in the folder, from 1.
    pub copy: u32,
}

impl Name {
    fn plain(text: String) -> Self {
        Self {
            text,
            raw: None,
            copy: 1,
        }
    }
}

/// How the bytes of a file are made.
#[derive(Clone, Copy, Debug)]
pub(super) enum Body {
    /// As the store has them.
    Stored(Place),
    /// Text, which ArcForge writes as UTF-8. A page starts with a byte order
    /// mark, because it can name another encoding.
    Text {
        place: Place,
        encoding: &'static Encoding,
        page: bool,
    },
    /// The RTF of a message.
    Rtf(RichText),
    /// The HTML or the text that Outlook made the RTF from, when the store
    /// has it nowhere else.
    Original(RichText, Origin),
    /// A list of the properties of the item with this node.
    Properties(Node),
}

/// The compressed RTF of a message.
#[derive(Clone, Copy, Debug)]
pub(super) struct RichText {
    pub place: Place,
    pub stream: Stream,
}

/// What Info shows of a message.
#[derive(Debug, Default)]
pub(super) struct Message {
    pub class: String,
    pub subject: String,
    pub from: String,
    pub to: String,
    pub cc: String,
    pub sent: Option<i64>,
    pub received: Option<i64>,
}

/// What Info shows of an attachment.
#[derive(Debug, Default)]
pub(super) struct Attachment {
    pub media_type: String,
    pub content_id: String,
}

#[derive(Debug)]
pub(super) enum Content {
    Folder {
        messages: u64,
    },
    Message(Box<Message>),
    File(Body, Option<Box<Attachment>>),
    /// An entry that cannot be read, and why.
    Unread {
        reason: String,
        damaged: bool,
    },
}

#[derive(Debug)]
pub(super) struct Item {
    /// The entry of the folder or message that it is in.
    pub parent: Option<u32>,
    /// The ID of the node, or of the property in the message.
    pub id: u32,
    pub name: Name,
    pub content: Content,
    /// `None` when only reading shows it.
    pub size: Option<u64>,
    /// What it takes in the store.
    pub stored: Option<u64>,
    pub time: Option<i64>,
}

/// What an open found.
#[derive(Debug)]
pub(super) struct Store {
    pub header: Header,
    pub items: Vec<Item>,
    pub name: String,
    pub password: bool,
    pub folders: u64,
    pub messages: u64,
    pub searches: u64,
    pub warnings: Vec<String>,
    /// The encoding of folder names in a store that records none, and
    /// whether a message names it.
    pub names: &'static Encoding,
    pub names_known: bool,
}

/// The value, or the damage that keeps it from being read. What ends the
/// work goes on as an error.
pub(super) fn known<T>(result: Result<T>) -> Result<Result<T, String>, ArchiveError> {
    match result {
        Ok(value) => Ok(Ok(value)),
        Err(Fault::Damaged(problem)) => Ok(Err(problem)),
        Err(Fault::Stop(error)) => Err(error),
    }
}

/// The value of a detail that the entry can do without.
fn detail(result: Result<Option<String>>) -> Result<String, ArchiveError> {
    Ok(known(result)?.ok().flatten().unwrap_or_default())
}

/// 2.5.3.1.1.1: a subject with a prefix such as "RE: " starts with 1 and a
/// character that has the length of the prefix.
pub(super) fn subject(text: &str) -> &str {
    let mut rest = text.chars();
    match rest.next() {
        Some('\u{1}') => {
            rest.next();
            rest.as_str()
        }
        _ => text,
    }
}

pub(super) fn node(db: &mut Database<'_>, id: u32) -> Result<Node> {
    match db.node(id)? {
        Some(node) => Ok(node),
        None => damaged(format_args!("the node {id:#x} is missing")),
    }
}

pub(super) fn open(db: &mut Database<'_>, id: u32) -> Result<Properties> {
    let node = node(db, id)?;
    Properties::open(db, node)
}

/// The IDs in the table of the type `kind` that belongs to a folder, if it
/// has one.
pub(super) fn table_of(db: &mut Database<'_>, folder: u32, kind: u32) -> Result<Option<Vec<u32>>> {
    let Some(node) = db.node(folder & !0x1f | kind)? else {
        return Ok(None);
    };
    let index = Table::open(db, node)?.index(db)?;
    Ok(Some(index.into_iter().map(|(id, _)| id).collect()))
}

/// The RTF of a message, and what it was made from.
fn rich_text(
    db: &mut Database<'_>,
    message: &Properties,
) -> Result<Option<(RichText, Option<Origin>)>> {
    let Some((_, place)) = message.place(db, tag::RTF)? else {
        return Ok(None);
    };
    // Packed RTF is never much longer than what it holds, so this has the
    // first words of it.
    let head = place.head(db, lzfu::HEADER + 2 * rtf::START)?;
    let stream = Stream::parse(&head, place.extent(db)?.size)?;
    let origin = rtf::origin(&start_of(&head, stream));
    Ok(Some((RichText { place, stream }, origin)))
}

/// What the RTF of a message was made from.
pub(super) fn origin_of(db: &mut Database<'_>, rtf: RichText) -> Result<Option<Origin>> {
    let head = rtf.place.head(db, lzfu::HEADER + 2 * rtf::START)?;
    Ok(rtf::origin(&start_of(&head, rtf.stream)))
}

/// The first bytes of an RTF, from the first bytes of its stream.
fn start_of(head: &[u8], stream: Stream) -> Vec<u8> {
    let mut start = Vec::with_capacity(rtf::START);
    let mut decoder = Decoder::new(stream);
    // In small steps, because a step with damage gives nothing. Reading the
    // file shows whether the rest is damaged.
    for step in head.get(lzfu::HEADER..).unwrap_or_default().chunks(32) {
        let done = decoder.feed(step, |bytes| {
            start.extend_from_slice(bytes);
            Ok::<_, Fault>(())
        });
        if done.is_err() || start.len() >= rtf::START {
            break;
        }
    }
    start.truncate(rtf::START);
    start
}

/// 2.7.3: the attachments of a message, as subnodes of it.
pub(super) fn attachments(db: &mut Database<'_>, message: &Properties) -> Result<Vec<u32>> {
    let Some(node) = message.subnode(db, ATTACHMENTS)? else {
        return Ok(Vec::new());
    };
    let index = Table::open(db, node)?.index(db)?;
    Ok(index.into_iter().map(|(id, _)| id).collect())
}

/// What an attachment has.
pub(super) enum Attached {
    File(Place),
    Message(Node),
    /// Why it has nothing to read.
    Nothing(String),
}

impl Attached {
    /// [MS-OXCMSG] 2.2.2.9: how the data of an attachment is stored.
    pub fn read(db: &mut Database<'_>, file: &Properties) -> Result<Self> {
        const MESSAGE: u32 = 5;
        let method = file.number(tag::METHOD);
        if let Some(node) = file.object(db, tag::DATA)? {
            return Ok(if method == Some(MESSAGE) {
                Self::Message(node)
            } else {
                Self::File(Place::Tree(node.data))
            });
        }
        if let Some((_, place)) = file.place(db, tag::DATA)? {
            return Ok(Self::File(place));
        }
        let encoding = file.encoding();
        let mut path = None;
        for id in [tag::PATH, tag::SHORT_PATH] {
            if path.is_none() {
                path = file.text(db, id, encoding)?.filter(|path| !path.is_empty());
            }
        }
        Ok(Self::Nothing(match (method, path) {
            (_, Some(path)) => format!(
                "The store has a link to this file and not its contents: {path}. ArcForge does not open links."
            ),
            (Some(2..=4 | 7), None) => {
                "The store has a link to this file and not its contents.".into()
            }
            _ => "The store has no contents for this attachment.".into(),
        }))
    }
}

/// The stored name of an attachment.
pub(super) fn attachment_name(
    db: &mut Database<'_>,
    file: &Properties,
    encoding: &'static Encoding,
) -> Result<Option<String>> {
    for id in [tag::FILE_NAME, tag::SHORT_FILE_NAME, tag::NAME] {
        if let Some(name) = file.text(db, id, encoding)?
            && !name.trim().is_empty()
        {
            return Ok(Some(name));
        }
    }
    Ok(None)
}

/// A folder before its messages are read.
struct Found {
    id: u32,
    parent: Option<usize>,
    /// Its stored name, and the encoding when the store records it.
    name: Option<(Option<&'static Encoding>, Vec<u8>)>,
    messages: Vec<u32>,
    problems: Vec<Lost>,
}

impl Found {
    /// The folder `id` in this one cannot be listed.
    fn lose(&mut self, id: u32, reason: String) {
        self.problems.push(Lost {
            name: format!("Folder {id:#x}"),
            id,
            reason,
        });
    }
}

/// A part of a folder that cannot be listed.
struct Lost {
    name: String,
    id: u32,
    reason: String,
}

pub(super) struct Walk<'a, 'b> {
    pub db: Database<'b>,
    pub limits: &'a ArchiveLimits,
    pub progress: &'a OpenProgressSink,
    store: Store,
    top: u32,
    /// The bytes of the names and details in `store`.
    text: u64,
    /// How often each encoding was named by a message.
    encodings: HashMap<&'static str, (u64, &'static Encoding)>,
    /// The messages that the next one is attached to.
    around: Vec<Node>,
    unlisted_warnings: u64,
}

impl<'a, 'b> Walk<'a, 'b> {
    pub fn new(
        db: Database<'b>,
        limits: &'a ArchiveLimits,
        progress: &'a OpenProgressSink,
    ) -> Self {
        let store = Store {
            header: *db.header,
            items: Vec::new(),
            name: String::new(),
            password: false,
            folders: 0,
            messages: 0,
            searches: 0,
            warnings: Vec::new(),
            names: WINDOWS_1252,
            names_known: false,
        };
        Self {
            db,
            limits,
            progress,
            store,
            top: ROOT,
            text: 0,
            encodings: HashMap::new(),
            around: Vec::new(),
            unlisted_warnings: 0,
        }
    }

    pub fn run(mut self) -> Result<Store, ArchiveError> {
        let top = self.top_folder()?;
        self.top = top;
        let mut seen = HashSet::new();
        let mut folders = self.folders(top, &mut seen)?;
        if top != ROOT && !seen.contains(&ROOT) {
            let others = self.folders(ROOT, &mut seen)?;
            folders.extend(with_messages(others, folders.len()));
        }
        let mut entries: Vec<Option<u32>> = Vec::with_capacity(folders.len());
        for folder in &mut folders {
            let parent = folder.parent.and_then(|parent| entries[parent]);
            let entry = if folder.id == top {
                None
            } else {
                self.store.folders += 1;
                Some(self.push(Item {
                    parent,
                    id: folder.id,
                    name: Name::plain(String::new()),
                    content: Content::Folder {
                        messages: folder.messages.len() as u64,
                    },
                    size: Some(0),
                    stored: Some(0),
                    time: None,
                })?)
            };
            entries.push(entry);
            for lost in std::mem::take(&mut folder.problems) {
                self.unread(entry, lost.id, lost.name, None, lost.reason, true)?;
            }
            self.messages(entry, std::mem::take(&mut folder.messages))?;
        }
        if let Some(&(_, encoding)) = self.encodings.values().max_by_key(|(count, _)| count) {
            self.store.names = encoding;
            self.store.names_known = true;
        }
        self.name_folders(&folders, &entries)?;
        if let Some(Content::Unread { reason, .. }) =
            self.store.items.first().map(|item| &item.content)
            && self.store.folders + self.store.messages == 0
        {
            // Without the first folder there is nothing to show.
            return Err(ArchiveError::InvalidArchive(format!("{NAME}: {reason}")));
        }
        if self.unlisted_warnings > 0 {
            self.store.warnings.push(format!(
                "{} more problems are not listed here.",
                self.unlisted_warnings
            ));
        }
        Ok(self.store)
    }

    fn warn(&mut self, problem: String) {
        if self.store.warnings.len() < MAX_WARNINGS {
            self.store.warnings.push(problem);
        } else {
            self.unlisted_warnings += 1;
        }
    }

    fn push(&mut self, item: Item) -> Result<u32, ArchiveError> {
        self.db.reader.check()?;
        let count = self.store.items.len() as u64;
        if count >= self.limits.max_entries {
            return Err(invalid_limit("archive entry count"));
        }
        if count > self.db.reader.len() / PIECE {
            return Err(ArchiveError::InvalidArchive(
                "invalid Outlook store: it lists more parts than a file of its size can have"
                    .into(),
            ));
        }
        self.text += item.name.text.len() as u64;
        match &item.content {
            Content::Message(message) => {
                self.text += [
                    &message.class,
                    &message.subject,
                    &message.from,
                    &message.to,
                    &message.cc,
                ]
                .map(|text| text.len() as u64)
                .iter()
                .sum::<u64>();
            }
            Content::Unread { reason, .. } => self.text += reason.len() as u64,
            _ => {}
        }
        if self.text > self.limits.max_metadata_bytes {
            return Err(invalid_limit("archive metadata bytes"));
        }
        if count.is_multiple_of(256) {
            self.progress
                .report(OpenProgress::entries(OpenPhase::Reading, count, None));
        }
        self.store.items.push(item);
        u32::try_from(count).map_err(|_| invalid_limit("archive entry count"))
    }

    /// The folder that a mail program shows as the top one. A PST names it.
    /// In an OST it is `IPM_SUBTREE` in the folder of the mailbox.
    fn top_folder(&mut self) -> Result<u32, ArchiveError> {
        let named = known(self.named_top_folder())?;
        let found = match named {
            Ok(Some(top)) => Ok(Some(top)),
            Ok(None) => known(self.mailbox())?,
            Err(problem) => Err(problem),
        };
        match found {
            Ok(Some(top)) => Ok(top),
            Ok(None) => Ok(ROOT),
            Err(problem) => {
                self.warn(format!("The top folder could not be found: {problem}."));
                Ok(ROOT)
            }
        }
    }

    fn named_top_folder(&mut self) -> Result<Option<u32>> {
        let store = open(&mut self.db, STORE)?;
        // All bits are set in a store that never had a password.
        self.store.password = store
            .number(tag::PASSWORD)
            .is_some_and(|sum| sum != 0 && sum != u32::MAX);
        self.store.name = store
            .text(&mut self.db, tag::NAME, WINDOWS_1252)?
            .unwrap_or_default();
        let Some((_, place)) = store.place(&mut self.db, tag::TOP_FOLDER)? else {
            return Ok(None);
        };
        // 2.4.3.2: the node is the last field of an entry ID.
        let id = u32_at(&place.head(&mut self.db, 24)?, 20)?;
        node(&mut self.db, id).map(|_| Some(id))
    }

    fn mailbox(&mut self) -> Result<Option<u32>> {
        let mut at = ROOT;
        for name in ["Root - Mailbox", "IPM_SUBTREE"] {
            let mut found = None;
            for id in table_of(&mut self.db, at, FOLDERS_OF)?.unwrap_or_default() {
                let folder = open(&mut self.db, id)?;
                let text = folder.text(&mut self.db, tag::NAME, WINDOWS_1252)?;
                if text.as_deref() == Some(name) {
                    found = Some(id);
                    break;
                }
            }
            let Some(id) = found else {
                return Ok(None);
            };
            at = id;
        }
        Ok(Some(at))
    }

    /// The folder `top` and those below it, each before the ones in it.
    fn folders(&mut self, top: u32, seen: &mut HashSet<u32>) -> Result<Vec<Found>, ArchiveError> {
        let mut found: Vec<Found> = Vec::new();
        let mut left: Vec<(u32, Option<usize>, usize)> = vec![(top, None, 0)];
        while let Some((id, parent, depth)) = left.pop() {
            self.db.reader.check()?;
            if !seen.insert(id) {
                // The rest of the store has the top folder once more.
                if id != self.top
                    && let Some(parent) = parent
                {
                    found[parent].lose(id, "it is in more than one folder".into());
                }
                continue;
            }
            if let Some(parent) = parent
                && depth > MAX_FOLDER_DEPTH
            {
                let reason = format!("it is inside more than {MAX_FOLDER_DEPTH} folders");
                found[parent].lose(id, reason);
                continue;
            }
            let mut folder = Found {
                id,
                parent,
                name: None,
                messages: Vec::new(),
                problems: Vec::new(),
            };
            let opened = known(open(&mut self.db, id))?;
            let name = match &opened {
                Ok(folder) => known(folder.raw_text(&mut self.db, tag::NAME))?,
                Err(problem) => Err(problem.clone()),
            };
            match name {
                Ok(name) => folder.name = name,
                Err(problem) => {
                    self.warn(format!("The folder {id:#x} has no name: {problem}."));
                }
            }
            // Some writers leave out the table of an empty folder.
            let has = |tag| {
                let count = opened.as_ref().ok().and_then(|folder| folder.number(tag));
                count.is_some_and(|count| count != 0)
            };
            let table = |table: Result<Option<Vec<u32>>>, tag| match table {
                Ok(None) if has(tag) => damaged("the list is missing"),
                table => Ok(table?.unwrap_or_default()),
            };
            let messages = table_of(&mut self.db, id, MESSAGES_OF);
            match known(table(messages, tag::MESSAGES))? {
                Ok(messages) => folder.messages = self.once(id, messages),
                Err(reason) => folder.problems.push(Lost {
                    name: "Unreadable messages".into(),
                    id: id & !0x1f | MESSAGES_OF,
                    reason,
                }),
            }
            let children = table_of(&mut self.db, id, FOLDERS_OF);
            match known(table(children, tag::HAS_FOLDERS))? {
                Ok(children) => {
                    for &child in children.iter().rev() {
                        match child & 0x1f {
                            FOLDER => left.push((child, Some(found.len()), depth + 1)),
                            SEARCH_FOLDER => self.store.searches += 1,
                            _ => folder.lose(child, "it is not a folder".into()),
                        }
                    }
                }
                Err(reason) => folder.problems.push(Lost {
                    name: "Unreadable folders".into(),
                    id: id & !0x1f | FOLDERS_OF,
                    reason,
                }),
            }
            found.push(folder);
        }
        Ok(found)
    }

    /// Give each folder a name that no other one next to it has.
    fn name_folders(
        &mut self,
        folders: &[Found],
        entries: &[Option<u32>],
    ) -> Result<(), ArchiveError> {
        let mut used: HashMap<Option<u32>, HashSet<String>> = HashMap::new();
        for (folder, entry) in folders.iter().zip(entries) {
            let Some(entry) = entry else { continue };
            let names = self.store.names;
            let item = &mut self.store.items[*entry as usize];
            let mut name = Name::plain(if folder.id == ROOT {
                "Other folders".into()
            } else {
                format!("Folder {:#x}", folder.id)
            });
            if folder.id != ROOT
                && let Some((encoding, bytes)) = &folder.name
            {
                if let Some(text) = title_name(&decode(encoding.unwrap_or(names), bytes)) {
                    name.text = text;
                }
                name.raw = encoding.is_none().then(|| bytes.clone());
            }
            let taken = used.entry(item.parent).or_default();
            (name.text, name.copy) = unique(&name.text, |text| taken.insert(text.to_lowercase()));
            self.text += name.text.len() as u64;
            item.name = name;
        }
        if self.text > self.limits.max_metadata_bytes {
            return Err(invalid_limit("archive metadata bytes"));
        }
        Ok(())
    }

    /// The messages of a folder without those that its list repeats.
    fn once(&mut self, folder: u32, mut messages: Vec<u32>) -> Vec<u32> {
        let whole = messages.len();
        let mut seen = HashSet::with_capacity(whole);
        messages.retain(|&id| seen.insert(id));
        let repeated = whole - messages.len();
        if repeated > 0 {
            self.warn(format!(
                "The list of the folder {folder:#x} repeats {repeated} of its items. Each is shown once."
            ));
        }
        messages
    }

    fn messages(&mut self, folder: Option<u32>, ids: Vec<u32>) -> Result<(), ArchiveError> {
        let width = ids.len().to_string().len().max(4);
        self.store.messages += ids.len() as u64;
        for (index, id) in ids.into_iter().enumerate() {
            let number = index + 1;
            let opened = node(&mut self.db, id)
                .and_then(|node| Ok((node, Properties::open(&mut self.db, node)?)));
            match known(opened)? {
                Ok((node, properties)) => {
                    self.message(
                        folder,
                        id,
                        node,
                        &properties,
                        Title::Number(number, width),
                        0,
                    )?;
                }
                Err(problem) => {
                    let name = message_name(number, width, "");
                    self.unread(folder, id, name, None, problem, true)?;
                }
            }
        }
        Ok(())
    }

    fn unread(
        &mut self,
        parent: Option<u32>,
        id: u32,
        name: String,
        time: Option<i64>,
        reason: String,
        damaged: bool,
    ) -> Result<(), ArchiveError> {
        let reason = if damaged {
            format!("This part of the store is damaged: {reason}.")
        } else {
            reason
        };
        self.push(Item {
            parent,
            id,
            name: Name::plain(name),
            content: Content::Unread { reason, damaged },
            size: None,
            stored: None,
            time,
        })?;
        Ok(())
    }

    fn message(
        &mut self,
        parent: Option<u32>,
        id: u32,
        node: Node,
        message: &Properties,
        title: Title<'_>,
        depth: usize,
    ) -> Result<(), ArchiveError> {
        let db = &mut self.db;
        let encoding = message.encoding();
        if message.number(0x3ffd).is_some() {
            self.encodings
                .entry(encoding.name())
                .or_insert((0, encoding))
                .0 += 1;
        }
        let mut text = |id| detail(message.text(db, id, encoding));
        let (name, address) = (text(tag::SENDER_NAME)?, text(tag::SENDER_ADDRESS)?);
        let mut facts = Message {
            class: text(tag::CLASS)?,
            subject: subject(&text(tag::SUBJECT)?).trim().to_owned(),
            from: sender(&name, &address),
            to: text(tag::TO)?,
            cc: text(tag::CC)?,
            sent: None,
            received: None,
        };
        let mut time = |id| {
            let time = known(message.long(db, id))?.ok().flatten();
            Ok::<_, ArchiveError>(time.and_then(seconds))
        };
        facts.sent = time(tag::SENT)?;
        facts.received = time(tag::RECEIVED)?;
        let time = match facts.sent.or(facts.received) {
            Some(time) => Some(time),
            None => time(tag::CREATED)?,
        };
        let name = match title {
            Title::Number(number, width) => message_name(number, width, &facts.subject),
            Title::Attached { name, names } => {
                // Programs put the size after the name of an attachment.
                let name = title_name(&facts.subject).or(name);
                names.take(&name.unwrap_or_else(|| "Attached message".into()))
            }
        };
        let entry = self.push(Item {
            parent,
            id,
            name: Name::plain(name),
            content: Content::Message(Box::new(facts)),
            size: Some(0),
            stored: Some(0),
            time,
        })?;
        let mut names = Names::default();
        let mut parts = Parts {
            entry,
            time,
            names: &mut names,
        };
        self.bodies(&mut parts, node, message, encoding)?;
        self.around.push(node);
        match known(attachments(&mut self.db, message))? {
            Ok(files) => {
                for id in files {
                    self.attachment(&mut parts, message, id, encoding, depth)?;
                }
            }
            Err(problem) => {
                let name = parts.names.take("Attachments");
                self.unread(Some(entry), ATTACHMENTS, name, time, problem, true)?;
            }
        }
        self.around.pop();
        Ok(())
    }

    fn bodies(
        &mut self,
        parts: &mut Parts<'_>,
        node: Node,
        message: &Properties,
        encoding: &'static Encoding,
    ) -> Result<(), ArchiveError> {
        let rtf = known(rich_text(&mut self.db, message))?;
        let made = rtf.as_ref().ok().copied().flatten();
        let mut headers = false;
        for (id, name) in [
            (tag::HEADERS, "Headers.txt"),
            (tag::BODY, "Message.txt"),
            (tag::HTML, "Message.html"),
        ] {
            let found = message.place(&mut self.db, id);
            let (kind, place) = match known(found)? {
                Ok(Some(found)) => found,
                Ok(None) => {
                    if let Some((rtf, Some(origin))) = made
                        && id == origin.tag()
                    {
                        self.file(parts, id.into(), name, Body::Original(rtf, origin), None)?;
                    }
                    continue;
                }
                Err(problem) => {
                    let name = parts.names.take(name);
                    self.unread(
                        Some(parts.entry),
                        id.into(),
                        name,
                        parts.time,
                        problem,
                        true,
                    )?;
                    continue;
                }
            };
            headers |= id == tag::HEADERS;
            let page = id == tag::HTML;
            let body = match kind {
                TEXT => Body::Text {
                    place,
                    encoding: UTF_16LE,
                    page,
                },
                // A page says itself which encoding it has.
                ANSI if !page => Body::Text {
                    place,
                    encoding,
                    page,
                },
                _ => Body::Stored(place),
            };
            self.file(parts, id.into(), name, body, None)?;
        }
        let (id, name) = (tag::RTF.into(), "Message.rtf");
        match rtf {
            Ok(Some((rtf, _))) => self.file(parts, id, name, Body::Rtf(rtf), None)?,
            Ok(None) => {}
            Err(problem) => {
                let name = parts.names.take(name);
                self.unread(Some(parts.entry), id, name, parts.time, problem, true)?;
            }
        }
        if !headers {
            self.file(parts, 0, "Properties.txt", Body::Properties(node), None)?;
        }
        Ok(())
    }

    fn file(
        &mut self,
        parts: &mut Parts<'_>,
        id: u32,
        name: &str,
        body: Body,
        about: Option<Box<Attachment>>,
    ) -> Result<(), ArchiveError> {
        let name = parts.names.take(name);
        let sizes = match known(sizes(&mut self.db, body))? {
            Ok(sizes) => sizes,
            Err(problem) => {
                return self.unread(Some(parts.entry), id, name, parts.time, problem, true);
            }
        };
        self.push(Item {
            parent: Some(parts.entry),
            id,
            name: Name::plain(name),
            content: Content::File(body, about),
            size: sizes.0,
            stored: sizes.1,
            time: parts.time,
        })?;
        Ok(())
    }

    fn attachment(
        &mut self,
        parts: &mut Parts<'_>,
        message: &Properties,
        id: u32,
        encoding: &'static Encoding,
        depth: usize,
    ) -> Result<(), ArchiveError> {
        let db = &mut self.db;
        let opened = match message.subnode(db, id) {
            Ok(Some(node)) => Properties::open(db, node),
            Ok(None) => damaged("it is missing"),
            Err(fault) => Err(fault),
        };
        let file = match known(opened)? {
            Ok(file) => file,
            Err(problem) => {
                let name = parts.names.take(&format!("Attachment {id:#x}"));
                return self.unread(Some(parts.entry), id, name, parts.time, problem, true);
            }
        };
        let name = known(attachment_name(db, &file, encoding))?
            .ok()
            .flatten()
            .as_deref()
            .and_then(file_name);
        let read = Attached::read(db, &file);
        let (reason, is_damaged) = match known(read)? {
            Ok(Attached::File(place)) => {
                let about = Attachment {
                    media_type: detail(file.text(db, tag::MEDIA_TYPE, encoding))?,
                    content_id: detail(file.text(db, tag::CONTENT_ID, encoding))?,
                };
                let name = name.unwrap_or_else(|| format!("Attachment {id:#x}.bin"));
                return self.file(parts, id, &name, Body::Stored(place), Some(Box::new(about)));
            }
            Ok(Attached::Message(node)) if self.around.contains(&node) => {
                ("the message is attached to itself".into(), true)
            }
            Ok(Attached::Message(_)) if depth >= MAX_ATTACHED_DEPTH => (
                format!("It is a message inside more than {MAX_ATTACHED_DEPTH} others."),
                false,
            ),
            Ok(Attached::Message(node)) => match known(Properties::open(db, node))? {
                Ok(inner) => {
                    let title = Title::Attached {
                        name,
                        names: parts.names,
                    };
                    return self.message(Some(parts.entry), id, node, &inner, title, depth + 1);
                }
                Err(problem) => (problem, true),
            },
            Ok(Attached::Nothing(reason)) => (reason, false),
            Err(problem) => (problem, true),
        };
        let name = name.unwrap_or_else(|| format!("Attachment {id:#x}"));
        let name = parts.names.take(&name);
        self.unread(Some(parts.entry), id, name, parts.time, reason, is_damaged)
    }
}

/// How a message gets its name.
enum Title<'a> {
    /// Its number in the folder, and the digits that the numbers have.
    Number(usize, usize),
    Attached {
        name: Option<String>,
        names: &'a mut Names,
    },
}

/// The message that the next files are in.
struct Parts<'a> {
    entry: u32,
    time: Option<i64>,
    names: &'a mut Names,
}

/// The names in one message, in lower case.
#[derive(Default)]
struct Names(HashSet<String>);

impl Names {
    fn take(&mut self, name: &str) -> String {
        unique(name, |text| self.0.insert(text.to_lowercase())).0
    }
}

pub(super) fn sender(name: &str, address: &str) -> String {
    match (name.trim(), address.trim()) {
        (name, "") => name.to_owned(),
        ("", address) => address.to_owned(),
        (name, address) if name == address => name.to_owned(),
        (name, address) => format!("{name} <{address}>"),
    }
}

/// The size of a file and what it takes in the store, as far as they are
/// known without reading a long text.
fn sizes(db: &mut Database<'_>, body: Body) -> Result<(Option<u64>, Option<u64>)> {
    match body {
        Body::Stored(place) => {
            let extent = place.extent(db)?;
            Ok((Some(extent.size), extent.stored))
        }
        Body::Text { place, .. } => {
            let stored = place.extent(db)?.stored;
            // A text in the heap is short, and its block was just read.
            let size = match place {
                Place::Heap { .. } => {
                    let mut size = 0;
                    body.write(db, &mut Named::default(), &mut |bytes| {
                        size += bytes.len() as u64;
                        Ok(())
                    })?;
                    Some(size)
                }
                Place::Tree(id) => (id == 0).then_some(0),
            };
            Ok((size, stored))
        }
        Body::Rtf(rtf) => Ok((Some(rtf.stream.size), rtf.place.extent(db)?.stored)),
        Body::Original(..) | Body::Properties(_) => Ok((None, None)),
    }
}

/// The folders that have a message in them or below them, for the part of
/// the store that mail programs do not show. `before` folders come first.
fn with_messages(folders: Vec<Found>, before: usize) -> Vec<Found> {
    let mut keep: Vec<bool> = folders
        .iter()
        .map(|folder| !folder.messages.is_empty() || !folder.problems.is_empty())
        .collect();
    for index in (0..folders.len()).rev() {
        if keep[index]
            && let Some(parent) = folders[index].parent
        {
            keep[parent] = true;
        }
    }
    let mut moved = vec![0; folders.len()];
    let mut kept: Vec<Found> = Vec::new();
    for (index, mut folder) in folders.into_iter().enumerate() {
        if keep[index] {
            moved[index] = before + kept.len();
            folder.parent = folder.parent.map(|parent| moved[parent]);
            kept.push(folder);
        }
    }
    kept
}
