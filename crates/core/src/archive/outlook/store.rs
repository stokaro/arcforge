//! The folders, messages and attachments of an Outlook store ([MS-PST] 2.4)
//! as entries. A part that is damaged is an entry with the reason, and the
//! others are listed.

use std::borrow::Cow;
use std::collections::{HashMap, HashSet};

use super::charset::{Basis, Charset, Page, Reader, Reading, Text};
use super::database::{Database, Fault, Header, Node, Result, damaged, u32_at};
use super::properties::{ANSI, Place, Properties, TEXT, Table};
use super::rtf::{self, Origin};
use super::text::Texts;
use super::{NAME, invalid_limit, seconds};
use crate::archive::lzfu::{self, Decoder, Stream};
use crate::archive::views::mail::{Names, file_name, message_name, numbered, title_name};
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
/// How much of a long text is looked at for letters that are not ASCII.
const SAMPLE: usize = 8 * 1024;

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
    pub const FLAGS: u16 = 0x0e07;
    pub const HAS_FILES: u16 = 0x0e1b;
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

/// What a property is that the entry of a message or a file shows.
pub(super) fn detail_name(id: u16) -> &'static str {
    match id {
        tag::CLASS => "Item class",
        tag::SUBJECT => "Subject",
        tag::SENDER_NAME => "Name of the sender",
        tag::SENDER_ADDRESS => "Address of the sender",
        tag::TO => "To",
        tag::CC => "Cc",
        tag::SENT => "Time sent",
        tag::RECEIVED => "Time received",
        tag::CREATED => "Time created",
        tag::FILE_NAME => "Name of the attachment",
        tag::MEDIA_TYPE => "Content type",
        tag::CONTENT_ID => "Content-ID",
        _ => "Property",
    }
}

/// The name of an entry in its folder.
#[derive(Debug)]
pub(super) enum Name {
    Plain(String),
    /// A name whose encoding the store does not record.
    Unsure {
        text: Text,
        shape: Shape,
        /// Which one it is of the same names in the folder, from 1.
        copy: u32,
    },
}

/// How the name of an entry is made from a text of the store.
#[derive(Clone, Debug)]
pub(super) enum Shape {
    /// From a title, or this name when the title gives none.
    Title(String),
    /// From the name of a file, or this name.
    File(String),
    /// From the number of a message, the digits that the numbers in its
    /// folder have, and its subject.
    Message(usize, usize),
}

impl Shape {
    fn name(&self, text: &str) -> String {
        match self {
            Self::Title(other) => title_name(text).unwrap_or_else(|| other.clone()),
            Self::File(other) => file_name(text).unwrap_or_else(|| other.clone()),
            &Self::Message(number, width) => message_name(number, width, text),
        }
    }
}

impl Name {
    /// The name in this shape, and with a number when `names` has it.
    fn of(shape: Shape, text: Text, reading: Reading, names: Option<&mut Names>) -> Self {
        let name = shape.name(&text.read(reading).0);
        let (name, copy) = match names {
            Some(names) => names.take("", &name),
            None => (name, 1),
        };
        match text {
            Text::Known(_) => Self::Plain(name),
            text => Self::Unsure { text, shape, copy },
        }
    }

    /// The name, and how it was read when the store does not say it.
    pub fn read(&self, reading: Reading) -> (Cow<'_, str>, Option<(Charset, Basis)>) {
        match self {
            Self::Plain(name) => (name.into(), None),
            Self::Unsure { text, shape, copy } => {
                let (text, how) = text.read(reading);
                (numbered(&shape.name(&text), *copy).into(), how)
            }
        }
    }

    /// The bytes that identify the name.
    pub fn raw(&self) -> &[u8] {
        match self {
            Self::Plain(name) => name.as_bytes(),
            Self::Unsure { text, .. } => text.raw(),
        }
    }

    pub fn copy(&self) -> u32 {
        match self {
            Self::Plain(_) => 1,
            Self::Unsure { copy, .. } => *copy,
        }
    }
}

/// How the bytes of a file are made.
#[derive(Clone, Copy, Debug)]
pub(super) enum Body {
    /// As the store has them.
    Stored(Place),
    /// 16-bit text, which ArcForge writes as UTF-8. HTML starts with a byte
    /// order mark, because it can name another encoding.
    Text { place: Place, html: bool },
    /// 8-bit text, which is written as UTF-8 too.
    Ansi(Place, Page),
    /// The RTF of a message.
    Rtf(RichText),
    /// The HTML or the text that Outlook made the RTF from, when the store
    /// has it nowhere else.
    Original {
        rtf: RichText,
        origin: Origin,
        /// The page of its 8-bit text, from the RTF or else from the message.
        page: Page,
    },
    /// A list of the properties of the item with this node, and the page of
    /// its 8-bit text.
    Properties(Node, Page),
}

impl Body {
    /// What the store says of the encoding of the text in the file.
    fn page(self) -> Page {
        match self {
            Self::Ansi(_, page) | Self::Original { page, .. } | Self::Properties(_, page) => page,
            Self::Stored(_) | Self::Text { .. } | Self::Rtf(_) => Page::Unknown,
        }
    }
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
    pub class: Text,
    pub subject: Text,
    /// The name and the address of the sender.
    pub from: [Text; 2],
    pub to: Text,
    pub cc: Text,
    pub sent: Option<i64>,
    pub received: Option<i64>,
    /// The store says that the message has attachments, and has none.
    pub without_files: bool,
}

impl Message {
    fn texts(&self) -> [&Text; 6] {
        let [name, address] = &self.from;
        [
            &self.class,
            &self.subject,
            name,
            address,
            &self.to,
            &self.cc,
        ]
    }
}

/// What Info shows of an attachment.
#[derive(Debug, Default)]
pub(super) struct Attachment {
    pub media_type: Text,
    pub content_id: Text,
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
    /// The properties of the entry that are damaged, and why each cannot be
    /// read. `detail_name` has their names.
    pub problems: Vec<(u16, String)>,
    /// Whether the text in a file has a guessed encoding.
    pub doubt: Doubt,
}

impl Item {
    fn new(parent: Option<u32>, id: u32, name: Name, content: Content) -> Self {
        Self {
            parent,
            id,
            name,
            content,
            size: None,
            stored: None,
            time: None,
            problems: Vec::new(),
            doubt: Doubt::None,
        }
    }

    /// The texts of the entry besides its name.
    fn texts(&self) -> Vec<&Text> {
        match &self.content {
            Content::Message(message) => message.texts().into(),
            Content::File(_, Some(about)) => vec![&about.media_type, &about.content_id],
            _ => Vec::new(),
        }
    }

    /// What the text of the entry is read by when the store does not say it.
    /// `None` for a name, which has its own notes.
    pub fn guess(&self, reading: Reading) -> Option<(Charset, Basis)> {
        let mut reader = Reader::new(reading);
        for text in self.texts() {
            reader.read(text);
        }
        if let (Content::File(body, _), true) = (&self.content, self.doubt != Doubt::None) {
            let (charset, basis) = reading.charset(body.page());
            reader.note(charset, basis);
        }
        reader.take_guess()
    }

    /// Whether another encoding can change the entry.
    fn is_unsure(&self) -> bool {
        matches!(self.name, Name::Unsure { .. })
            || self.doubt != Doubt::None
            || self
                .texts()
                .iter()
                .any(|text| matches!(text, Text::Unsure(..)))
    }
}

/// What is known of a file whose 8-bit text has no recorded encoding.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum Doubt {
    /// It has only ASCII, or the store records the encoding.
    None,
    /// It is long, and its start has only ASCII.
    Possible,
    /// It has other letters.
    Certain,
}

/// What an open found.
#[derive(Debug)]
pub(super) struct Store {
    pub header: Header,
    pub items: Vec<Item>,
    pub name: Text,
    pub password: bool,
    pub folders: u64,
    pub messages: u64,
    pub searches: u64,
    pub warnings: Vec<String>,
    /// The first damage that no entry stands for, as a clause.
    pub damage: Option<String>,
    /// The encoding that most messages name.
    pub common: Option<Charset>,
    /// Whether another encoding for names can change something.
    pub unsure: bool,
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

/// The value of a detail that the entry can do without. When it is damaged,
/// `problems` gets the reason with the ID of the property.
fn detail<T: Default>(
    id: u16,
    result: Result<Option<T>>,
    problems: &mut Vec<(u16, String)>,
) -> Result<T, ArchiveError> {
    Ok(match known(result)? {
        Ok(value) => value.unwrap_or_default(),
        Err(problem) => {
            problems.push((id, problem));
            T::default()
        }
    })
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

/// The RTF of a message, what it was made from, and the code page that it
/// names.
type FoundRtf = (RichText, Option<Origin>, Option<Charset>);

fn rich_text(db: &mut Database<'_>, message: &Properties) -> Result<Option<FoundRtf>> {
    let Some((_, place)) = message.place(db, tag::RTF)? else {
        return Ok(None);
    };
    // Packed RTF is never much longer than what it holds, so this has the
    // first words of it.
    let head = place.head(db, lzfu::HEADER + 2 * rtf::START)?;
    let stream = Stream::parse(&head, place.extent(db)?.size)?;
    let start = start_of(&head, stream);
    Ok(Some((
        RichText { place, stream },
        rtf::origin(&start),
        rtf::page(&start),
    )))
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
        let page = file.page();
        let mut path = None;
        for id in [tag::PATH, tag::SHORT_PATH] {
            if path.is_none() {
                path = file.text(db, id, page)?.filter(|path| !path.is_empty());
            }
        }
        let path = path.map(|path| path.read(Reading::default()).0.into_owned());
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
    page: Page,
) -> Result<Option<Text>> {
    for id in [tag::FILE_NAME, tag::SHORT_FILE_NAME, tag::NAME] {
        if let Some(name) = file.text(db, id, page)?
            && !name.read(Reading::default()).0.trim().is_empty()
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
    /// Its stored name.
    name: Option<Text>,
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
    encodings: HashMap<&'static str, (u64, Charset)>,
    /// The names of properties, for a look at a list of them.
    texts: Texts,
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
            name: Text::default(),
            password: false,
            folders: 0,
            messages: 0,
            searches: 0,
            warnings: Vec::new(),
            damage: None,
            common: None,
            unsure: false,
        };
        Self {
            db,
            limits,
            progress,
            store,
            top: ROOT,
            text: 0,
            encodings: HashMap::new(),
            texts: Texts::default(),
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
                let content = Content::Folder {
                    messages: folder.messages.len() as u64,
                };
                let name = Name::Plain(String::new());
                Some(self.push(Item {
                    size: Some(0),
                    stored: Some(0),
                    ..Item::new(parent, folder.id, name, content)
                })?)
            };
            entries.push(entry);
            for lost in std::mem::take(&mut folder.problems) {
                let name = Name::Plain(lost.name);
                self.unread(entry, lost.id, name, None, lost.reason, true)?;
            }
            self.messages(entry, std::mem::take(&mut folder.messages))?;
        }
        self.store.common = self
            .encodings
            .values()
            .max_by_key(|(count, charset)| (*count, charset.name()))
            .map(|&(_, charset)| charset);
        self.name_folders(folders, &entries)?;
        if let Some(Content::Unread { reason, .. }) =
            self.store.items.first().map(|item| &item.content)
            && self.store.folders + self.store.messages == 0
        {
            // Without the first folder there is nothing to show.
            return Err(ArchiveError::InvalidArchive(format!("{NAME}: {reason}")));
        }
        match self.unlisted_warnings {
            0 => {}
            1 => self
                .store
                .warnings
                .push("1 more problem is not listed here.".into()),
            more => self
                .store
                .warnings
                .push(format!("{more} more problems are not listed here.")),
        }
        self.guesses()?;
        Ok(self.store)
    }

    /// Say in how many entries the encoding of some text is a guess.
    fn guesses(&mut self) -> Result<(), ArchiveError> {
        let store = &mut self.store;
        let reading = Reading {
            chosen: None,
            common: store.common,
        };
        let mut guessed = 0_u64;
        for (index, item) in store.items.iter().enumerate() {
            if index % 4096 == 0 {
                self.db.reader.check()?;
            }
            if !item.is_unsure() {
                continue;
            }
            store.unsure = true;
            let by_name =
                matches!(item.name.read(reading), (_, Some((_, basis))) if basis != Basis::Common);
            guessed += u64::from(
                by_name || item.doubt != Doubt::Possible && item.guess(reading).is_some(),
            );
        }
        if guessed > 0 {
            store.warnings.push(format!(
                "The store does not record the encoding of some of its text, so ArcForge guesses it for {guessed} {}. If letters are wrong, choose another encoding for names.",
                if guessed == 1 { "entry" } else { "entries" }
            ));
        }
        Ok(())
    }

    /// A problem that starts with a noun without its article.
    fn damaged(&mut self, problem: String) {
        self.warn(format!("The {problem}."));
        self.store
            .damage
            .get_or_insert_with(|| format!("the {problem}"));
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
        let texts = item.texts();
        self.text += item.name.raw().len() as u64;
        self.text += texts.iter().map(|text| text.len() as u64).sum::<u64>();
        if let Some((_, problem)) = item.problems.first() {
            self.store
                .damage
                .get_or_insert_with(|| format!("a part of a message cannot be read: {problem}"));
        }
        let problems = item.problems.iter().map(|(_, problem)| problem);
        self.text += problems.map(|problem| problem.len() as u64).sum::<u64>();
        if let Content::Unread { reason, .. } = &item.content {
            self.text += reason.len() as u64;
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
                self.damaged(format!("top folder could not be found: {problem}"));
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
            .text(&mut self.db, tag::NAME, store.page())?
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
                let text = folder.text(&mut self.db, tag::NAME, Page::Unknown)?;
                if matches!(text, Some(Text::Known(text)) if text == name) {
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
                Ok(folder) => known(folder.text(&mut self.db, tag::NAME, folder.page()))?,
                Err(problem) => Err(problem.clone()),
            };
            match name {
                Ok(name) => folder.name = name,
                Err(problem) => {
                    self.damaged(format!("folder {id:#x} has no name: {problem}"));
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
        folders: Vec<Found>,
        entries: &[Option<u32>],
    ) -> Result<(), ArchiveError> {
        let reading = Reading {
            chosen: None,
            common: self.store.common,
        };
        let mut used: HashMap<Option<u32>, Names> = HashMap::new();
        for (folder, entry) in folders.into_iter().zip(entries) {
            let Some(entry) = entry else { continue };
            let item = &mut self.store.items[*entry as usize];
            let (shape, text) = if folder.id == ROOT {
                (Shape::Title("Other folders".into()), Text::default())
            } else {
                let shape = Shape::Title(format!("Folder {:#x}", folder.id));
                (shape, folder.name.unwrap_or_default())
            };
            let names = used.entry(item.parent).or_default();
            item.name = Name::of(shape, text, reading, Some(names));
            self.text += item.name.raw().len() as u64;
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
                    let name = Name::Plain(message_name(number, width, ""));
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
        name: Name,
        time: Option<i64>,
        reason: String,
        damaged: bool,
    ) -> Result<(), ArchiveError> {
        let reason = if damaged {
            format!("This part of the store is damaged: {reason}.")
        } else {
            reason
        };
        let content = Content::Unread { reason, damaged };
        self.push(Item {
            time,
            ..Item::new(parent, id, name, content)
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
        let page = message.page();
        if let Page::Known(charset) = page {
            self.encodings
                .entry(charset.name())
                .or_insert((0, charset))
                .0 += 1;
        }
        let mut problems = Vec::new();
        let mut text = |id| detail(id, message.text(db, id, page), &mut problems);
        let mut facts = Message {
            class: text(tag::CLASS)?,
            subject: text(tag::SUBJECT)?.without_mark(),
            from: [text(tag::SENDER_NAME)?, text(tag::SENDER_ADDRESS)?],
            to: text(tag::TO)?,
            cc: text(tag::CC)?,
            ..Message::default()
        };
        let mut time = |id| detail(id, message.long(db, id), &mut problems).map(seconds);
        facts.sent = time(tag::SENT)?;
        facts.received = time(tag::RECEIVED)?;
        let time = match facts.sent.or(facts.received) {
            Some(time) => Some(time),
            None => time(tag::CREATED)?,
        };
        let name = match title {
            Title::Number(number, width) => Name::of(
                Shape::Message(number, width),
                facts.subject.clone(),
                Reading::default(),
                None,
            ),
            Title::Attached { name, names } => {
                let other = "Attached message".into();
                // Programs put the size after the name of an attachment.
                let titled = title_name(&facts.subject.read(Reading::default()).0).is_some();
                let (shape, text) = match name {
                    Some(name) if !titled => (Shape::File(other), name),
                    _ => (Shape::Title(other), facts.subject.clone()),
                };
                Name::of(shape, text, Reading::default(), Some(names))
            }
        };
        let content = Content::Message(Box::new(facts));
        let entry = self.push(Item {
            size: Some(0),
            stored: Some(0),
            time,
            problems,
            ..Item::new(parent, id, name, content)
        })?;
        let mut names = Names::default();
        let mut parts = Parts {
            entry,
            time,
            names: &mut names,
        };
        self.bodies(&mut parts, node, message, page)?;
        self.around.push(node);
        match known(attachments(&mut self.db, message))? {
            Ok(files) => {
                // [MS-OXCMSG] 2.2.1.6: mfHasAttach.
                let says = |id, bits| message.number(id).is_some_and(|value| value & bits != 0);
                if files.is_empty() && (says(tag::FLAGS, 0x10) || says(tag::HAS_FILES, u32::MAX)) {
                    self.without_files(entry);
                }
                for id in files {
                    self.attachment(&mut parts, message, id, page, depth)?;
                }
            }
            Err(problem) => {
                let name = parts.plain("Attachments");
                self.unread(Some(entry), ATTACHMENTS, name, time, problem, true)?;
            }
        }
        self.around.pop();
        Ok(())
    }

    fn without_files(&mut self, entry: u32) {
        if let Content::Message(message) = &mut self.store.items[entry as usize].content {
            message.without_files = true;
        }
    }

    fn bodies(
        &mut self,
        parts: &mut Parts<'_>,
        node: Node,
        message: &Properties,
        page: Page,
    ) -> Result<(), ArchiveError> {
        let rtf = known(rich_text(&mut self.db, message))?;
        let made = rtf.as_ref().ok().copied().flatten();
        let mut headers = false;
        for (id, name) in [
            (tag::HEADERS, "Headers.txt"),
            (tag::BODY, "Message.txt"),
            (tag::HTML, "Message.html"),
        ] {
            let found = filled(&mut self.db, message, id);
            let (kind, place) = match known(found)? {
                Ok(Some(found)) => found,
                Ok(None) => {
                    if let Some((rtf, Some(origin), named)) = made
                        && id == origin.tag()
                    {
                        let page = named.map_or(page.unsure(), Page::Known);
                        let body = Body::Original { rtf, origin, page };
                        self.file(parts, id.into(), name, body)?;
                    }
                    continue;
                }
                Err(problem) => {
                    let name = parts.plain(name);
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
            let html = id == tag::HTML;
            let body = match kind {
                TEXT => Body::Text { place, html },
                // A page says itself which encoding it has.
                ANSI if !html => Body::Ansi(place, page),
                _ => Body::Stored(place),
            };
            self.file(parts, id.into(), name, body)?;
        }
        let (id, name) = (tag::RTF.into(), "Message.rtf");
        match rtf {
            Ok(Some((rtf, ..))) => self.file(parts, id, name, Body::Rtf(rtf))?,
            Ok(None) => {}
            Err(problem) => {
                let name = parts.plain(name);
                self.unread(Some(parts.entry), id, name, parts.time, problem, true)?;
            }
        }
        if !headers {
            let body = Body::Properties(node, page);
            self.file(parts, 0, "Properties.txt", body)?;
            let has_ansi = message.list().any(|(_, kind)| kind == ANSI);
            if has_ansi && !matches!(page, Page::Known(_)) {
                // Damage is no matter here: reading the file reports it.
                let _ = known(body.write(&mut self.db, &mut self.texts, &mut |_| Ok(())))?;
                if self.texts.reader.take_guess().is_some()
                    && let Some(item) = self.store.items.last_mut()
                {
                    item.doubt = Doubt::Certain;
                }
            }
        }
        Ok(())
    }

    /// A file that ArcForge makes of the text of a message.
    fn file(
        &mut self,
        parts: &mut Parts<'_>,
        id: u32,
        name: &str,
        body: Body,
    ) -> Result<(), ArchiveError> {
        let item = Item::new(
            Some(parts.entry),
            id,
            parts.plain(name),
            Content::File(body, None),
        );
        self.sized(parts, item, body)
    }

    /// Add the entry of a file with what is known of its size.
    fn sized(&mut self, parts: &Parts<'_>, item: Item, body: Body) -> Result<(), ArchiveError> {
        match known(sizes(&mut self.db, body))? {
            Ok((size, stored, doubt)) => {
                self.push(Item {
                    size,
                    stored,
                    doubt,
                    time: parts.time,
                    ..item
                })?;
                Ok(())
            }
            Err(problem) => self.unread(item.parent, item.id, item.name, parts.time, problem, true),
        }
    }

    fn attachment(
        &mut self,
        parts: &mut Parts<'_>,
        message: &Properties,
        id: u32,
        page: Page,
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
                let name = parts.plain(&format!("Attachment {id:#x}"));
                return self.unread(Some(parts.entry), id, name, parts.time, problem, true);
            }
        };
        let mut problems = Vec::new();
        let stored = attachment_name(db, &file, page);
        let name: Text = detail(tag::FILE_NAME, stored, &mut problems)?;
        let read = Attached::read(db, &file);
        let (reason, is_damaged) = match known(read)? {
            Ok(Attached::File(place)) => {
                let mut text = |id| detail(id, file.text(db, id, page), &mut problems);
                let about = Attachment {
                    media_type: text(tag::MEDIA_TYPE)?,
                    content_id: text(tag::CONTENT_ID)?,
                };
                let shape = Shape::File(format!("Attachment {id:#x}.bin"));
                let body = Body::Stored(place);
                let content = Content::File(body, Some(Box::new(about)));
                let item = Item {
                    problems,
                    ..Item::new(Some(parts.entry), id, parts.named(shape, name), content)
                };
                return self.sized(parts, item, body);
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
                        name: Some(name).filter(|name| !name.is_empty()),
                        names: parts.names,
                    };
                    return self.message(Some(parts.entry), id, node, &inner, title, depth + 1);
                }
                Err(problem) => (problem, true),
            },
            Ok(Attached::Nothing(reason)) => (reason, false),
            Err(problem) => (problem, true),
        };
        let name = parts.named(Shape::File(format!("Attachment {id:#x}")), name);
        self.unread(Some(parts.entry), id, name, parts.time, reason, is_damaged)
    }
}

/// Where a text of a message is, when there is something in it. Outlook can
/// leave an empty one next to the RTF that has the text.
fn filled(db: &mut Database<'_>, message: &Properties, id: u16) -> Result<Option<(u16, Place)>> {
    let Some((kind, place)) = message.place(db, id)? else {
        return Ok(None);
    };
    let size = place.extent(db)?.size;
    // Some writers end a text with a zero, also an empty one.
    let zero = match kind {
        TEXT => 2,
        ANSI => 1,
        _ => 0,
    };
    let empty = size == 0 || size <= zero && place.head(db, 2)?.iter().all(|&byte| byte == 0);
    Ok((!empty).then_some((kind, place)))
}

/// How a message gets its name.
enum Title<'a> {
    /// Its number in the folder, and the digits that the numbers have.
    Number(usize, usize),
    Attached {
        name: Option<Text>,
        names: &'a mut Names,
    },
}

/// The message that the next files are in.
struct Parts<'a> {
    entry: u32,
    time: Option<i64>,
    names: &'a mut Names,
}

impl Parts<'_> {
    fn plain(&mut self, name: &str) -> Name {
        Name::Plain(self.names.take("", name).0)
    }

    fn named(&mut self, shape: Shape, text: Text) -> Name {
        Name::of(shape, text, Reading::default(), Some(self.names))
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
/// known without reading a long text, and whether it has 8-bit text in an
/// encoding that the store does not record.
fn sizes(db: &mut Database<'_>, body: Body) -> Result<(Option<u64>, Option<u64>, Doubt)> {
    match body {
        Body::Stored(place) => {
            let extent = place.extent(db)?;
            Ok((Some(extent.size), extent.stored, Doubt::None))
        }
        Body::Text { place, .. } | Body::Ansi(place, Page::Known(_)) => {
            // A text in the heap is short, and its block was just read.
            let size = match place {
                Place::Heap { .. } => Some(length(db, body)?),
                Place::Tree(id) => (id == 0).then_some(0),
            };
            Ok((size, place.extent(db)?.stored, Doubt::None))
        }
        Body::Ansi(place, _) => {
            let extent = place.extent(db)?;
            let doubt = if !place.head(db, SAMPLE)?.is_ascii() {
                Doubt::Certain
            } else if extent.size > SAMPLE as u64 {
                Doubt::Possible
            } else {
                Doubt::None
            };
            // Letters that are not ASCII take what their encoding says.
            let size = match doubt {
                Doubt::None => Some(length(db, body)?),
                _ => None,
            };
            Ok((size, extent.stored, doubt))
        }
        Body::Rtf(rtf) => {
            let stored = rtf.place.extent(db)?.stored;
            Ok((Some(rtf.stream.size), stored, Doubt::None))
        }
        Body::Original { page, .. } => Ok((
            None,
            None,
            match page {
                Page::Known(_) => Doubt::None,
                _ => Doubt::Possible,
            },
        )),
        Body::Properties(..) => Ok((None, None, Doubt::None)),
    }
}

/// The size of a short text as a file.
fn length(db: &mut Database<'_>, body: Body) -> Result<u64> {
    let mut size = 0;
    body.write(db, &mut Texts::default(), &mut |bytes| {
        size += bytes.len() as u64;
        Ok(())
    })?;
    Ok(size)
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
