//! The entries of a store that was read, and the bytes of its files.

use std::sync::Arc;

use sha2::{Digest as _, Sha256};

use super::charset::{Basis, Charset, Reader, Reading};
use super::database::{Cache, Database, Layout, WORKSPACE};
use super::rtf::{self, Origin};
use super::store::{Attachment, Body, Content, Doubt, Item, Message, Store, detail_name, sender};
use super::text::Texts;
use super::{LZFU, NAME, STORED, ZLIB};
use crate::archive::members::{CHUNK, Costs, Decoded, MemberFormat, hex};
use crate::archive::message_export::MessageList;
use crate::archive::provider::BudgetReader;
use crate::archive::source::ReadSource;
use crate::archive::tar::part;
use crate::archive::{
    ArchiveEntry, ArchiveError, CancellationToken, EntryFacts, EntryId, ExtractionSelection,
    FilenameChoice, FilenamePolicy, FormatDetail, NameProvenance, NameResolution, NameState,
    ProviderMetadataProperties, derived,
};

/// What the owner decided to say of a password: nobody is asked for it.
pub(super) const PASSWORD: &str =
    "This file has an Outlook password. Its contents are not encrypted.";

/// What to say of a message whose attachments the store does not have.
pub(super) const WITHOUT_FILES: &str = "The store says that this message has attachments, and they are not in the file. A mail program can keep only a part of a message.";

/// What one pass over the store keeps from file to file.
#[derive(Debug, Default)]
pub(super) struct Pass {
    pub cache: Cache,
    pub texts: Texts,
    /// How the user reads the names, and the text without an encoding.
    pub policy: FilenamePolicy,
}

impl Pass {
    pub fn new(policy: &FilenamePolicy) -> Self {
        Self {
            policy: policy.clone(),
            ..Self::default()
        }
    }
}

/// What to say of text that was read by a guess.
pub(super) fn guess_note(charset: Charset, basis: Basis) -> String {
    format!(
        "Letters that are not ASCII are read as {}, {}.",
        charset.name(),
        basis.reason()
    )
}

fn checks() -> Vec<String> {
    vec![
        "The CRC-32 of the header, and of every page and block when it is read.".into(),
        "The recorded size of every value that has more than one block.".into(),
        "The format has no checksum of a whole message or attachment.".into(),
    ]
}

impl Store {
    pub fn item(&self, id: EntryId) -> Option<&Item> {
        self.items.get(usize::try_from(id).ok()?)
    }

    /// The entry and the folders and messages that it is in, from the top.
    pub fn chain<'a>(&'a self, item: &'a Item) -> Vec<&'a Item> {
        let mut chain = vec![item];
        let mut at = item;
        while let Some(parent) = at.parent.and_then(|parent| self.item(parent.into())) {
            chain.push(parent);
            at = parent;
        }
        chain.reverse();
        chain
    }

    /// What is directly in the message `entry`.
    pub fn parts(&self, entry: usize) -> impl Iterator<Item = usize> + '_ {
        let parent = u32::try_from(entry).ok();
        // Everything in a message follows it.
        self.items
            .iter()
            .enumerate()
            .skip(entry + 1)
            .take_while(move |(_, item)| item.parent >= parent)
            .filter(move |(_, item)| item.parent == parent)
            .map(|(index, _)| index)
    }

    /// The nodes that lead to an entry, for Info.
    fn node_path(&self, item: &Item) -> String {
        let chain = self.chain(item);
        // The ID of a folder or a message is one of the whole store.
        let start = chain
            .iter()
            .position(|item| matches!(item.content, Content::Message(_)))
            .unwrap_or(chain.len() - 1);
        chain[start..]
            .iter()
            .filter(|item| item.id != 0)
            .map(|item| format!("{:#x}", item.id))
            .collect::<Vec<_>>()
            .join("/")
    }

    /// How text without an encoding is read, with what the user chose.
    pub fn reading(&self, choice: FilenameChoice) -> Reading {
        Reading {
            chosen: choice.encoding,
            common: self.common,
        }
    }

    pub fn resolve(&self, item: &Item, choice: FilenameChoice) -> NameResolution {
        let reading = self.reading(choice);
        let mut resolution = NameResolution {
            display: String::new(),
            encoding: None,
            provenance: NameProvenance::SourceName,
            state: NameState::Resolved,
            diagnostics: Vec::new(),
            candidates: Vec::new(),
            selected_candidate: None,
        };
        for (index, item) in self.chain(item).into_iter().enumerate() {
            if index > 0 {
                resolution.display.push('/');
            }
            let (name, how) = item.name.read(reading);
            resolution.display.push_str(&name);
            let Some((charset, basis)) = how else {
                continue;
            };
            resolution.encoding = charset.choice();
            if !basis.is_guess() {
                resolution.provenance = NameProvenance::UserFallback;
                continue;
            }
            resolution.provenance = NameProvenance::DetectedEncoding;
            // The other messages of a store are no bad witness.
            if basis != Basis::Common {
                resolution.state = NameState::Provisional;
            }
            if resolution.diagnostics.is_empty() {
                resolution.diagnostics.push(format!(
                    "The store does not record the encoding of this name. It is read as {}, {}.",
                    charset.name(),
                    basis.reason()
                ));
            }
        }
        resolution
    }

    /// What changes when the store or its list does.
    pub fn revision(&self, length: u64) -> String {
        let mut hash = Sha256::new();
        hash.update(b"ArcForge Outlook store v1 ");
        hash.update(length.to_le_bytes());
        hash.update(self.header.version.to_le_bytes());
        hash.update(self.header.sum.to_le_bytes());
        for item in &self.items {
            hash.update(item.parent.unwrap_or(u32::MAX).to_le_bytes());
            hash.update(item.id.to_le_bytes());
            hash.update(item.size.unwrap_or(u64::MAX).to_le_bytes());
            hash.update((item.name.raw().len() as u64).to_le_bytes());
            hash.update(item.name.raw());
            hash.update(item.name.copy().to_le_bytes());
            hash.update([match item.content {
                Content::Folder { .. } => 0,
                Content::Message(_) => 1,
                Content::File(..) => 2,
                Content::Unread { .. } => 3,
            }]);
        }
        format!("{:x}", hash.finalize())
    }

    fn details(&self, reading: Reading) -> Vec<FormatDetail> {
        let header = &self.header;
        let kind = if header.offline {
            "Offline copy of a mailbox (OST)"
        } else {
            "Personal folders (PST)"
        };
        let mut details = vec![
            FormatDetail::new("Contents", kind.into()),
            FormatDetail::new("Layout", layout_name(header.layout).into()),
            FormatDetail::new("Version", header.version.to_string()),
            FormatDetail::new("Encoding", header.encoding.to_string()),
            FormatDetail::new("Folders", self.folders.to_string()),
            FormatDetail::new("Items", self.messages.to_string()),
        ];
        if !self.name.is_empty() {
            let name = self.name.read(reading).0.into_owned();
            details.insert(0, FormatDetail::new("Name", name));
        }
        if self.password {
            details.push(FormatDetail::new("Password", PASSWORD.into()));
        }
        if self.searches > 0 {
            details.push(FormatDetail::new(
                "Search folders",
                format!(
                    "{}. They have no messages of their own and are not listed.",
                    self.searches
                ),
            ));
        }
        details.push(FormatDetail::new("Checks", checks().join(" ")));
        details
    }
}

fn layout_name(layout: Layout) -> &'static str {
    match layout {
        Layout::Ansi => "ANSI, of Outlook 97 to 2002",
        Layout::Unicode => "Unicode, since Outlook 2003",
        Layout::Large => "Unicode with 4 KiB pages, since Outlook 2013",
    }
}

fn time(seconds: Option<i64>) -> String {
    seconds
        .and_then(part::utc_text)
        .map(|text| format!("{text} UTC"))
        .unwrap_or_default()
}

fn add(details: &mut Vec<FormatDetail>, label: &'static str, value: &str) {
    if !value.is_empty() {
        details.push(FormatDetail::new(label, value.to_owned()));
    }
}

fn message_details(details: &mut Vec<FormatDetail>, message: &Message, reading: Reading) {
    let [name, address] = &message.from;
    let from = sender(&name.read(reading).0, &address.read(reading).0);
    add(details, "From", &from);
    add(details, "To", &message.to.read(reading).0);
    add(details, "Cc", &message.cc.read(reading).0);
    add(details, "Subject", message.subject.read(reading).0.trim());
    add(details, "Sent", &time(message.sent));
    add(details, "Received", &time(message.received));
    add(details, "Item class", &message.class.read(reading).0);
}

fn file_details(
    details: &mut Vec<FormatDetail>,
    body: Body,
    about: Option<&Attachment>,
    doubt: Doubt,
    reading: Reading,
) {
    if let Some(about) = about {
        add(details, "Content type", &about.media_type.read(reading).0);
        add(details, "Content-ID", &about.content_id.read(reading).0);
    }
    match body {
        Body::Stored(_) | Body::Rtf(_) => {}
        Body::Original { origin, .. } => {
            let contents = match origin {
                Origin::Html => {
                    "The HTML that Outlook made the RTF of this message from. The store has it only inside the RTF."
                }
                Origin::Text => {
                    "The text that Outlook made the RTF of this message from. The store has it only inside the RTF."
                }
            };
            add(details, "Contents", contents);
            add(details, "Written as", "UTF-8");
        }
        Body::Text { .. } => {
            add(details, "Stored text", "UTF-16LE");
            add(details, "Written as", "UTF-8");
        }
        Body::Ansi(_, page) => {
            let (charset, basis) = reading.charset(page);
            let stored = match (basis, doubt) {
                (Basis::Store, _) => charset.name().into(),
                (_, Doubt::None) => "ASCII".into(),
                (Basis::User, _) => format!("{} (as you chose)", charset.name()),
                _ => format!("{} (a guess)", charset.name()),
            };
            add(details, "Stored text", &stored);
            add(details, "Written as", "UTF-8");
        }
        Body::Properties(..) => add(
            details,
            "Contents",
            "A list that ArcForge makes of the properties of the item. The store has no transport headers for it.",
        ),
    }
}

impl MemberFormat for Arc<Store> {
    const NAME: &'static str = NAME;
    const CHECKSUMS: bool = true;
    const MESSAGES: bool = true;
    type State = Pass;

    fn costs(&self, id: EntryId) -> Option<Costs> {
        let item = self.item(id)?;
        Some(Costs {
            size: item.size,
            packed: item.stored.or(item.size).unwrap_or(0),
            memory: WORKSPACE + rtf::WORKSPACE,
            before: 0,
        })
    }

    fn is_directory(&self, id: EntryId) -> bool {
        self.item(id).is_some_and(|item| {
            matches!(item.content, Content::Folder { .. } | Content::Message(_))
        })
    }

    fn refusal(&self, id: EntryId) -> Option<&str> {
        match &self.item(id)?.content {
            Content::Unread { reason, .. } => Some(reason),
            _ => None,
        }
    }

    fn damaged(&self, id: EntryId) -> bool {
        self.item(id)
            .is_some_and(|item| matches!(item.content, Content::Unread { damaged: true, .. }))
    }

    fn decode(
        &self,
        id: EntryId,
        state: &mut Pass,
        reader: &mut BudgetReader,
        output: &mut dyn Decoded,
    ) -> Result<(), ArchiveError> {
        let item = self.item(id).ok_or(ArchiveError::EntryNotFound(id))?;
        reader.check()?;
        let Content::File(body, _) = item.content else {
            return Ok(());
        };
        let mut db = Database {
            header: &self.header,
            cache: &mut state.cache,
            reader,
        };
        state.texts.reader = Reader::new(self.reading(state.policy.choice_for(id)));
        let mut written = 0;
        body.write(&mut db, &mut state.texts, &mut |bytes| {
            for part in bytes.chunks(CHUNK) {
                output.take(part)?;
            }
            written += bytes.len() as u64;
            Ok(())
        })?;
        if item.size.is_some_and(|size| size != written) {
            return Err(ArchiveError::InvalidArchive(format!(
                "invalid {NAME}: a file has another size than the store records"
            )));
        }
        Ok(())
    }

    fn state(&self, policy: &FilenamePolicy) -> Pass {
        Pass::new(policy)
    }

    fn properties(&self, entry: Option<EntryId>) -> ProviderMetadataProperties {
        self.properties_by(entry, &FilenamePolicy::default())
    }

    fn properties_by(
        &self,
        entry: Option<EntryId>,
        policy: &FilenamePolicy,
    ) -> ProviderMetadataProperties {
        let mut details = Vec::new();
        let choice = entry.map_or(policy.archive, |id| policy.choice_for(id));
        let reading = self.reading(choice);
        match entry.map(|id| self.item(id)) {
            None => details = self.details(reading),
            Some(None) => {}
            Some(Some(item)) => {
                match &item.content {
                    Content::Folder { messages } => {
                        details.push(FormatDetail::new("Items", messages.to_string()));
                    }
                    Content::Message(message) => message_details(&mut details, message, reading),
                    Content::File(body, about) => {
                        let about = about.as_deref();
                        file_details(&mut details, *body, about, item.doubt, reading);
                    }
                    Content::Unread { reason, .. } => add(&mut details, "Not read", reason),
                }
                add(&mut details, "Node", &self.node_path(item));
            }
        }
        ProviderMetadataProperties {
            header_encrypted: entry.is_none().then_some(false),
            volume_count: entry.is_none().then_some(1),
            decoded_comment: None,
            comment_encoding: None,
            format_details: details,
        }
    }

    fn checks(&self) -> Vec<String> {
        checks()
    }

    fn count(&self) -> usize {
        self.items.len()
    }

    fn damage(&self) -> Option<String> {
        self.damage.clone()
    }

    fn entry(&self, id: EntryId, policy: &FilenamePolicy) -> Option<ArchiveEntry> {
        let item = self.item(id)?;
        let choice = policy.choice_for(id);
        let raw = hex(item.name.raw());
        let mut entry = derived::entry(
            id,
            String::new(),
            raw,
            item.size.unwrap_or(0),
            self.is_directory(id),
            0,
        );
        entry.name = self.resolve(item, choice);
        entry.compressed_size = item.stored.unwrap_or(0);
        entry.container = EntryFacts {
            size: item.size,
            packed_size: item.stored,
            checksums: Vec::new(),
            codec: codec(item).map(Into::into),
        };
        if let Some(seconds) = item.time {
            entry.modified_time.utc_seconds = Some(seconds);
            entry.modified = entry.modified_time.in_zone(&jiff::tz::TimeZone::UTC);
        }
        match &item.content {
            Content::Unread { reason, .. } => entry.warnings.push(reason.clone()),
            Content::Message(message) if message.without_files => {
                entry.warnings.push(WITHOUT_FILES.into());
            }
            _ => {}
        }
        for (id, problem) in &item.problems {
            entry.warnings.push(format!(
                "{} is not shown, because the store is damaged: {problem}.",
                detail_name(*id)
            ));
        }
        if let Some((charset, basis)) = item.guess(self.reading(choice)) {
            entry.warnings.push(format!(
                "The store does not record the encoding of the text here. {}",
                guess_note(charset, basis)
            ));
        }
        Some(entry)
    }

    fn message_files(
        &self,
        source: &Arc<dyn ReadSource>,
        selection: &ExtractionSelection,
        policy: &FilenamePolicy,
        cancel: &CancellationToken,
    ) -> Result<MessageList, ArchiveError> {
        super::messages::list(self, source, selection, policy, cancel)
    }

    fn has_messages(&self, id: EntryId) -> bool {
        let Some(item) = self.item(id) else {
            return false;
        };
        // What is in a folder follows it.
        let folder = u32::try_from(id).ok();
        matches!(item.content, Content::Message(_))
            || matches!(item.content, Content::Folder { .. })
                && self
                    .items
                    .iter()
                    .skip(id as usize + 1)
                    .take_while(|item| item.parent >= folder)
                    .any(|item| matches!(item.content, Content::Message(_)))
    }

    fn unlisted(&self) -> Option<String> {
        Some(
            "messages that were removed for good are not listed, although the file can still have \
             their data; neither are the settings and search folders of the mailbox"
                .into(),
        )
    }
}

/// How the bytes of a file are stored, when ArcForge gives them unchanged.
fn codec(item: &Item) -> Option<&'static str> {
    match item.content {
        Content::File(Body::Stored(_), _) => match (item.size, item.stored) {
            (Some(size), Some(stored)) if size == stored => Some(STORED),
            (Some(_), Some(_)) => Some(ZLIB),
            _ => None,
        },
        Content::File(Body::Text { .. } | Body::Ansi(..), _) => Some(STORED),
        Content::File(Body::Rtf(rtf), _) if rtf.stream.packed => Some(LZFU),
        Content::File(Body::Rtf(_), _) => Some(STORED),
        _ => None,
    }
}
