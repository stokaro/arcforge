//! A message of a store as a mail file (#1043). The store has properties and
//! not the message that was received, so this is a new message: `Notes` names
//! what is not in it, and a header field in the file says that it was rebuilt.
//!
//! Every part is base64, except an attached message, which RFC 2046 5.2.1
//! does not allow to be, and S/MIME content that has a signature over its
//! bytes. A part is read once before it is written, so a damaged one is left
//! out and named instead of being cut.

use std::collections::HashSet;

use super::database::{Database, Each, Fault, Node, Result, damaged};
use super::eml_header::{self as header, Filter, Seen, mailbox, words};
use super::properties::Properties;
use super::rtf::Origin;
use super::store::{
    self, ATTACHMENTS, Attached, Body, Content, Item, Message, Store, attachment_name, known,
    origin_of, tag,
};
use super::text::{Named, recipients};
use crate::archive::ArchiveError;
use crate::archive::code_page;
use crate::archive::message_export::other_item;

/// The start of every boundary. `=_` is never in base64, and a header line
/// from the store never starts with two hyphens.
const BOUNDARY: &str = "=_ArcForge_";

/// What a rebuilt message does not have.
#[derive(Clone, Debug, Default)]
pub(super) struct Notes {
    /// What the item is, when it is no mail.
    pub kind: Option<String>,
    /// The store has no transport headers, so they are made of properties.
    pub made_headers: bool,
    pub missing: Vec<String>,
    /// What could not be read because of damage.
    pub damaged: Vec<String>,
}

/// The parts of a message, as RFC 2046 nests them. The numbers are entries of
/// the store.
enum Part {
    Multi(&'static str, Vec<Part>),
    Text(usize),
    Html(usize),
    Rtf(usize),
    File {
        entry: usize,
        related: bool,
    },
    Message {
        entry: usize,
        eight_bit: bool,
    },
    /// What is not in the file, for someone who has only the file.
    Lost(String),
    Empty,
}

impl Part {
    fn eight_bit(&self) -> bool {
        match self {
            Self::Multi(_, parts) => parts.iter().any(Self::eight_bit),
            Self::Message { eight_bit, .. } => *eight_bit,
            _ => false,
        }
    }

    /// One part alone, and several in a multipart.
    fn of(kind: &'static str, mut parts: Vec<Self>) -> Option<Self> {
        match parts.len() {
            0 => None,
            1 => parts.pop(),
            _ => Some(Self::Multi(kind, parts)),
        }
    }
}

/// [MS-OXOSMIME] 2.1.3: the attachment that is the content of a signed or
/// encrypted message.
#[derive(Clone, Copy)]
enum Secured {
    /// A whole `multipart/signed` with its own header fields.
    Signed {
        entry: usize,
        eight_bit: bool,
        version: bool,
    },
    /// The bytes of a CMS structure, and the name of what they are.
    Opaque(usize, Option<&'static str>),
}

pub(super) struct Rebuild<'a, 'b> {
    pub store: &'a Store,
    pub db: Database<'b>,
    pub named: &'a mut Named,
    pub out: Each<'a>,
    pub notes: Notes,
    boundaries: u32,
    /// The names of the attached messages that the next part is in.
    inside: Vec<String>,
}

impl<'a, 'b> Rebuild<'a, 'b> {
    pub fn new(store: &'a Store, db: Database<'b>, named: &'a mut Named, out: Each<'a>) -> Self {
        Self {
            store,
            db,
            named,
            out,
            notes: Notes::default(),
            boundaries: 0,
            inside: Vec::new(),
        }
    }

    /// Write the message `entry` to `out`.
    pub fn run(mut self, entry: usize) -> Result<Notes, ArchiveError> {
        let done = (|| {
            let (_, message) = self.open(entry)?;
            self.message(entry, &message)
        })();
        match done {
            Ok(()) => Ok(self.notes),
            // A damaged part is left out before it is written. This is the
            // message itself.
            Err(fault) => Err(fault.into()),
        }
    }

    fn item(&self, entry: usize) -> &'a Item {
        &self.store.items[entry]
    }

    /// The properties of the message `entry`, by way of those that it is
    /// attached to.
    fn open(&mut self, entry: usize) -> Result<(Node, Properties)> {
        let mut found: Option<(Node, Properties)> = None;
        for item in self.store.chain(self.item(entry)) {
            if !matches!(item.content, Content::Message(_)) {
                continue;
            }
            found = Some(match found {
                None => {
                    let node = store::node(&mut self.db, item.id)?;
                    (node, Properties::open(&mut self.db, node)?)
                }
                Some((_, around)) => self.attached(&around, item.id)?,
            });
        }
        match found {
            Some(found) => Ok(found),
            None => damaged("the entry is no message"),
        }
    }

    fn attached(&mut self, around: &Properties, id: u32) -> Result<(Node, Properties)> {
        let file = self.attachment(around, id)?;
        match Attached::read(&mut self.db, &file)? {
            Attached::Message(node) => Ok((node, Properties::open(&mut self.db, node)?)),
            _ => damaged("an attached message is missing"),
        }
    }

    fn attachment(&mut self, message: &Properties, id: u32) -> Result<Properties> {
        match message.subnode(&mut self.db, id)? {
            Some(node) => Properties::open(&mut self.db, node),
            None => damaged(format_args!("the attachment {id:#x} is missing")),
        }
    }

    fn say(&mut self, text: &str) -> Result<()> {
        (self.out)(text.as_bytes())
    }

    /// The name of a part in the notes.
    fn full_name(&self, name: &str) -> String {
        self.inside
            .iter()
            .map(String::as_str)
            .chain([name])
            .collect::<Vec<_>>()
            .join("/")
    }

    fn message(&mut self, entry: usize, message: &Properties) -> Result<()> {
        let Content::Message(facts) = &self.item(entry).content else {
            return damaged("the entry is no message");
        };
        if let Some(kind) = kind(&facts.class) {
            if self.inside.is_empty() {
                self.notes.kind = Some(kind);
            } else {
                let name = self.inside.join("/");
                self.notes
                    .missing
                    .push(format!("{name}: {}", other_item(&kind)));
            }
        }
        let mut lost = Vec::new();
        let seen = self.stored_headers(entry, &mut lost)?;
        self.made_headers(message, facts, seen)?;
        self.say(header::NOTE)?;
        let secured = self.secured(entry, facts)?;
        if !matches!(secured, Some(Secured::Signed { version: true, .. })) {
            self.say("MIME-Version: 1.0\r\n")?;
        }
        if let Some(secured) = secured {
            return self.secured_body(secured);
        }
        if is_secured(facts) {
            let name = self.full_name("Signed or encrypted content");
            self.notes.missing.push(format!(
                "{name}: ArcForge does not recognize its form in the store. The parts that the store has are attached."
            ));
        }
        let part = self.parts(entry, lost)?;
        self.part(message, &part)
    }

    /// The transport headers that the store has, without those about the
    /// encoding of the parts.
    fn stored_headers(&mut self, entry: usize, lost: &mut Vec<String>) -> Result<Seen> {
        let mut filter = Filter::default();
        if let Some(body) = self.headers_of(entry, lost)? {
            let out = &mut *self.out;
            body.write(&mut self.db, self.named, &mut |bytes| {
                filter.feed(bytes, out)
            })?;
            filter.finish(&mut *self.out)?;
            if filter.left_out > 0 {
                let name = self.full_name("Headers.txt");
                self.notes.missing.push(format!(
                    "{name}: {} lines are no header fields of this message.",
                    filter.left_out
                ));
            }
        }
        if !filter.seen.any && self.inside.is_empty() {
            self.notes.made_headers = true;
        }
        Ok(filter.seen)
    }

    /// The headers of the store when all of them can be read.
    fn headers_of(&mut self, entry: usize, lost: &mut Vec<String>) -> Result<Option<Body>> {
        for part in self.store.parts(entry) {
            if self.item(part).id != u32::from(tag::HEADERS) {
                continue;
            }
            return Ok(match self.item(part).content {
                Content::File(body, None) if self.reads(part, lost, &mut |_| Ok(()))? => Some(body),
                Content::Unread { .. } => {
                    self.lose(part, lost);
                    None
                }
                _ => None,
            });
        }
        Ok(None)
    }

    /// The fields that the store has as properties and not as headers.
    fn made_headers(&mut self, message: &Properties, facts: &Message, seen: Seen) -> Result<()> {
        let encoding = message.encoding();
        let db = &mut self.db;
        let mut text = |id| -> Result<String> {
            let text = known(message.text(db, id, encoding))?.ok().flatten();
            Ok(text.unwrap_or_default())
        };
        let mut strangers = 0_u64;
        if !seen.from {
            // Who the message is from, and who sent it for them.
            let mut person = |name, address, mail| -> Result<(String, String)> {
                let mail = text(mail)?;
                let address = if mail.is_empty() {
                    text(address)?
                } else {
                    mail
                };
                Ok((text(name)?, address))
            };
            let from = person(0x0042, 0x0065, 0x5d02)?;
            let sender = person(tag::SENDER_NAME, tag::SENDER_ADDRESS, 0x5d01)?;
            let mut people: Vec<_> = [from, sender]
                .into_iter()
                .filter(|(name, address)| !name.is_empty() || !address.is_empty())
                .collect();
            people.dedup();
            for (field, (name, address)) in ["From", "Sender"].into_iter().zip(people) {
                let (person, known) = mailbox(&name, &address);
                strangers += u64::from(!known);
                (self.out)(format!("{field}: {person}\r\n").as_bytes())?;
            }
        }
        if !seen.any {
            for (id, field) in [
                (0x1035, "Message-ID"),
                (0x1042, "In-Reply-To"),
                (0x1039, "References"),
            ] {
                if let Some(ids) = header::message_ids(&text(id)?) {
                    (self.out)(format!("{field}: {ids}\r\n").as_bytes())?;
                }
            }
        }
        if !seen.subject && !facts.subject.is_empty() {
            self.say(&format!("Subject: {}\r\n", words(&facts.subject)))?;
        }
        if !seen.date
            && let Some(date) = facts.sent.or(facts.received).and_then(header::date)
        {
            self.say(&format!("Date: {date}\r\n"))?;
        }
        for (field, here) in [
            ("To", seen.to || seen.cc),
            ("Cc", seen.to || seen.cc),
            ("Bcc", seen.bcc),
        ] {
            if !here {
                strangers += self.people(message, field)?;
            }
        }
        if strangers > 0 {
            let name = self.full_name("Recipients and senders");
            self.notes.missing.push(format!(
                "{name}: {strangers} have no Internet address in the store. The file has only their names."
            ));
        }
        Ok(())
    }

    /// One field with everyone whom the message is for in this way. Gives how
    /// many of them have no address.
    fn people(&mut self, message: &Properties, field: &'static str) -> Result<u64> {
        let (mut some, mut strangers) = (false, 0);
        let out = &mut *self.out;
        let done = recipients(&mut self.db, message, &mut |_, person| {
            if person.label() != field {
                return Ok(());
            }
            let (text, known) = mailbox(&person.name, &person.address);
            strangers += u64::from(!known);
            if some {
                out(b",\r\n ")?;
            } else {
                out(field.as_bytes())?;
                out(b": ")?;
            }
            some = true;
            out(text.as_bytes())
        });
        if some {
            self.say("\r\n")?;
        }
        if let Err(problem) = known(done)? {
            let name = self.full_name(&format!("Recipients ({field})"));
            self.notes.damaged.push(format!("{name}: {problem}."));
        }
        Ok(strangers)
    }

    /// Read a part once. `false` when it is damaged, which `lost` then says.
    fn reads(&mut self, entry: usize, lost: &mut Vec<String>, each: Each<'_>) -> Result<bool> {
        let Content::File(body, _) = self.item(entry).content else {
            return Ok(false);
        };
        let mut size = 0;
        let read = body.write(&mut self.db, self.named, &mut |bytes| {
            size += bytes.len() as u64;
            each(bytes)
        });
        let problem = match known(read)? {
            Ok(()) if self.item(entry).size.is_none_or(|known| known == size) => return Ok(true),
            Ok(()) => "it has another size than the store records".into(),
            Err(problem) => problem,
        };
        let name = &self.item(entry).name.text;
        lost.push(format!("{name}: it is damaged: {problem}."));
        let name = self.full_name(name);
        self.notes.damaged.push(format!("{name}: {problem}."));
        Ok(false)
    }

    /// Name a part that the list has already as one that cannot be read.
    fn lose(&mut self, entry: usize, lost: &mut Vec<String>) {
        let Content::Unread { reason, damaged } = &self.item(entry).content else {
            return;
        };
        let name = &self.item(entry).name.text;
        lost.push(format!("{name}: {reason}"));
        let note = format!("{}: {reason}", self.full_name(name));
        if *damaged {
            self.notes.damaged.push(note);
        } else {
            self.notes.missing.push(note);
        }
    }

    /// The bodies and attachments of a message in their places.
    fn parts(&mut self, entry: usize, mut lost: Vec<String>) -> Result<Part> {
        let (mut text, mut html, mut rtf) = (None, None, None);
        let mut files = Vec::new();
        for part in self.store.parts(entry) {
            let item = self.item(part);
            match &item.content {
                Content::Message(_) => files.push(part),
                Content::File(_, Some(_)) => files.push(part),
                Content::File(..) if item.id == u32::from(tag::BODY) => text = Some(part),
                Content::File(..) if item.id == u32::from(tag::HTML) => html = Some(part),
                Content::File(Body::Rtf(stored), None) => rtf = Some((part, *stored)),
                // The headers were lost before.
                Content::Unread { .. } if item.id == u32::from(tag::HEADERS) => {}
                Content::Unread { .. } => self.lose(part, &mut lost),
                Content::File(..) | Content::Folder { .. } => {}
            }
        }
        // The attachments that the page shows are next to it.
        let ids: HashSet<String> = files
            .iter()
            .filter_map(|&file| self.content_id(file))
            .collect();
        let mut links = Links::new(ids);
        if let Some(page) = html
            && !self.reads(page, &mut lost, &mut |bytes| {
                links.feed(bytes);
                Ok(())
            })?
        {
            html = None;
        }
        links.finish();
        if let Some(part) = text
            && !self.reads(part, &mut lost, &mut |_| Ok(()))?
        {
            text = None;
        }
        let mut bodies = Vec::new();
        if let Some(text) = text {
            bodies.push(Part::Text(text));
        }
        let mut related = Vec::new();
        let mut others = Vec::new();
        for file in files {
            if let Content::Message(_) = self.item(file).content {
                let eight_bit = self.eight_bit(file)?;
                others.push(Part::Message {
                    entry: file,
                    eight_bit,
                });
                continue;
            }
            if !self.reads(file, &mut lost, &mut |_| Ok(()))? {
                continue;
            }
            let shown = html.is_some()
                && self
                    .content_id(file)
                    .is_some_and(|id| links.found.contains(&id));
            let part = Part::File {
                entry: file,
                related: shown,
            };
            if shown { &mut related } else { &mut others }.push(part);
        }
        if let Some(page) = html {
            related.insert(0, Part::Html(page));
            bodies.extend(Part::of("related", related));
        } else if let Some((part, stored)) = rtf {
            if bodies.is_empty() {
                if self.reads(part, &mut lost, &mut |_| Ok(()))? {
                    bodies.push(Part::Rtf(part));
                }
            } else if known(origin_of(&mut self.db, stored))?.ok().flatten() != Some(Origin::Text) {
                let name = self.full_name("Message.rtf");
                self.notes.missing.push(format!(
                    "{name}: only this RTF has the formatting of the text. Extract it if you need it."
                ));
            }
        }
        let mut all = Vec::new();
        all.extend(Part::of("alternative", bodies));
        all.extend(others);
        if !lost.is_empty() {
            all.push(Part::Lost(lost.join("\r\n")));
        }
        Ok(Part::of("mixed", all).unwrap_or(Part::Empty))
    }

    fn content_id(&self, entry: usize) -> Option<String> {
        match &self.item(entry).content {
            Content::File(_, Some(about)) => header::content_id(&about.content_id),
            _ => None,
        }
    }

    /// Whether the message `entry`, which is attached to another one, has
    /// bytes that are not ASCII. Only its headers and signed content can.
    fn eight_bit(&mut self, entry: usize) -> Result<bool> {
        let mut found = false;
        if let Some(body) = self.quiet_headers(entry) {
            let mut filter = Filter::default();
            let read = body.write(&mut self.db, self.named, &mut |bytes| {
                filter.feed(bytes, &mut |line| {
                    found |= !line.is_ascii();
                    Ok(())
                })
            });
            // Damaged headers are not written.
            if known(read)?.is_err() {
                found = false;
            }
            filter.finish(&mut |line| {
                found |= !line.is_ascii();
                Ok(())
            })?;
        }
        if let Content::Message(facts) = &self.item(entry).content
            && let Some(Secured::Signed { eight_bit, .. }) = self.secured(entry, facts)?
        {
            return Ok(found || eight_bit);
        }
        for part in self.store.parts(entry) {
            if let Content::Message(_) = self.item(part).content {
                found |= self.eight_bit(part)?;
            }
        }
        Ok(found)
    }

    fn quiet_headers(&self, entry: usize) -> Option<Body> {
        self.store.parts(entry).find_map(|part| {
            let item = self.item(part);
            match item.content {
                Content::File(body, None) if item.id == u32::from(tag::HEADERS) => Some(body),
                _ => None,
            }
        })
    }

    /// The content of a signed or encrypted message, when it can be the body
    /// of the file as it is.
    fn secured(&mut self, entry: usize, facts: &Message) -> Result<Option<Secured>> {
        if !is_secured(facts) {
            return Ok(None);
        }
        let parts: Vec<usize> = self
            .store
            .parts(entry)
            .filter(|&part| {
                let item = self.item(part);
                item.id == ATTACHMENTS
                    || matches!(
                        item.content,
                        Content::File(_, Some(_)) | Content::Message(_)
                    )
                    || matches!(item.content, Content::Unread { .. }) && item.id & 0x1f == 0x05
            })
            .collect();
        let [part] = parts[..] else {
            return Ok(None);
        };
        let Content::File(Body::Stored(place), Some(_)) = &self.item(part).content else {
            return Ok(None);
        };
        let head = match known(place.head(&mut self.db, header::MOST_FIELDS))? {
            Ok(head) => head,
            Err(_) => return Ok(None),
        };
        let signed = header::signed_entity(&head);
        if signed.is_none() && head.first() != Some(&0x30) {
            return Ok(None);
        }
        // A boundary of this file in the content would end a part early.
        let mut scan = Scan::default();
        let read = place.stream(&mut self.db, &mut |bytes| {
            scan.feed(bytes);
            Ok(())
        });
        if known(read)?.is_err() || signed.is_some() && scan.boundary && !self.inside.is_empty() {
            return Ok(None);
        }
        Ok(Some(match signed {
            Some(signed) => Secured::Signed {
                entry: part,
                eight_bit: scan.eight_bit,
                version: signed.version,
            },
            None => Secured::Opaque(part, cms_type(&head)),
        }))
    }

    fn secured_body(&mut self, secured: Secured) -> Result<()> {
        match secured {
            Secured::Signed { entry, .. } => self.copy(entry),
            Secured::Opaque(entry, kind) => {
                let kind = kind.map(|kind| format!(" smime-type={kind};"));
                self.say(&format!(
                    "Content-Type: application/pkcs7-mime;{}\r\n name=\"smime.p7m\"\r\n\
                     Content-Transfer-Encoding: base64\r\n\
                     Content-Disposition: attachment; filename=\"smime.p7m\"\r\n\r\n",
                    kind.unwrap_or_default()
                ))?;
                self.encoded(entry)?;
                self.say("\r\n")
            }
        }
    }

    fn part(&mut self, message: &Properties, part: &Part) -> Result<()> {
        match part {
            Part::Multi(kind, parts) => {
                self.boundaries += 1;
                // No boundary is the start of another one.
                let boundary = format!("{BOUNDARY}{}_", self.boundaries);
                let first = if *kind == "related" {
                    " type=\"text/html\";"
                } else {
                    ""
                };
                self.say(&format!(
                    "Content-Type: multipart/{kind};{first}\r\n boundary=\"{boundary}\"\r\n"
                ))?;
                if part.eight_bit() {
                    self.say("Content-Transfer-Encoding: 8bit\r\n")?;
                }
                for part in parts {
                    self.say(&format!("\r\n--{boundary}\r\n"))?;
                    self.part(message, part)?;
                }
                self.say(&format!("\r\n--{boundary}--\r\n"))
            }
            Part::Text(entry) => {
                self.say("Content-Type: text/plain; charset=utf-8\r\n")?;
                self.base64_part(*entry)
            }
            Part::Html(entry) => {
                let charset = match self.item(*entry).content {
                    // The page itself need not say which one it has.
                    Content::File(Body::Stored(_), _) => message
                        .number(0x3fde)
                        .and_then(code_page::encoding)
                        .map(|encoding| encoding.name().to_ascii_lowercase()),
                    _ => Some("utf-8".into()),
                };
                let charset = charset.map(|name| format!("; charset={name}"));
                self.say(&format!(
                    "Content-Type: text/html{}\r\n",
                    charset.unwrap_or_default()
                ))?;
                self.base64_part(*entry)
            }
            Part::Rtf(entry) => {
                self.say(
                    "Content-Type: application/rtf\r\n\
                     Content-Disposition: attachment; filename=\"Message.rtf\"\r\n",
                )?;
                self.base64_part(*entry)
            }
            Part::File { entry, related } => self.file(message, *entry, *related),
            Part::Message { entry, eight_bit } => {
                let name = self.item(*entry).name.text.clone();
                let bits = if *eight_bit { "8bit" } else { "7bit" };
                let disposition = header::disposition("attachment", &format!("{name}.eml"));
                self.say(&format!(
                    "Content-Type: message/rfc822\r\nContent-Transfer-Encoding: {bits}\r\n{disposition}\r\n"
                ))?;
                let (_, inner) = self.attached(message, self.item(*entry).id)?;
                self.inside.push(name);
                self.message(*entry, &inner)?;
                self.inside.pop();
                Ok(())
            }
            Part::Lost(lost) => {
                self.say(&format!(
                    "Content-Type: text/plain; charset=utf-8\r\n{}\
                     Content-Transfer-Encoding: base64\r\n\r\n",
                    header::disposition("attachment", "Not in this file.txt")
                ))?;
                let text = format!(
                    "ArcForge could not put these parts of the message in this file:\r\n\r\n{lost}\r\n"
                );
                let mut lines = Lines::new(&mut *self.out);
                lines.feed(text.as_bytes())?;
                lines.finish()
            }
            Part::Empty => self.say("Content-Type: text/plain; charset=utf-8\r\n\r\n"),
        }?;
        Ok(())
    }

    fn file(&mut self, message: &Properties, entry: usize, related: bool) -> Result<()> {
        let item = self.item(entry);
        let Content::File(_, Some(about)) = &item.content else {
            return damaged("the entry is no attachment");
        };
        // The list has a name that is safe and unique. This is the one that
        // the store has.
        let file = self.attachment(message, item.id)?;
        let stored = known(attachment_name(&mut self.db, &file, message.encoding()))?;
        let name = stored
            .ok()
            .flatten()
            .and_then(|name| header::attachment_name(&name))
            .unwrap_or_else(|| item.name.text.clone());
        let id = header::content_id(&about.content_id)
            .map(|id| format!("Content-ID: <{id}>\r\n"))
            .unwrap_or_default();
        self.say(&format!(
            "Content-Type: {}\r\n{}{id}",
            header::media_type(&about.media_type),
            header::disposition(if related { "inline" } else { "attachment" }, &name),
        ))?;
        self.base64_part(entry)
    }

    fn base64_part(&mut self, entry: usize) -> Result<()> {
        self.say("Content-Transfer-Encoding: base64\r\n\r\n")?;
        self.encoded(entry)
    }

    fn encoded(&mut self, entry: usize) -> Result<()> {
        let Content::File(body, _) = self.item(entry).content else {
            return damaged("the entry has no contents");
        };
        let mut lines = Lines::new(&mut *self.out);
        whole(body.write(&mut self.db, self.named, &mut |bytes| lines.feed(bytes)))?;
        lines.finish()
    }

    fn copy(&mut self, entry: usize) -> Result<()> {
        let Content::File(body, _) = self.item(entry).content else {
            return damaged("the entry has no contents");
        };
        whole(body.write(&mut self.db, self.named, &mut *self.out))
    }
}

/// A part was read before without a fault, so the source changed or fails
/// now. The file must not be kept.
fn whole(read: Result<()>) -> Result<()> {
    read.map_err(|fault| match fault {
        Fault::Damaged(problem) => Fault::Stop(ArchiveError::InvalidArchive(problem)),
        stop => stop,
    })
}

/// [MS-OXCMSG] 2.2.1.3: what an item is, when it is no mail.
fn kind(class: &str) -> Option<String> {
    let class = class.trim();
    let upper = class.to_ascii_uppercase();
    let starts = |name: &str| {
        upper
            .strip_prefix(name)
            .is_some_and(|rest| rest.is_empty() || rest.starts_with('.'))
    };
    if upper.is_empty()
        || upper == "IPM"
        || ["IPM.NOTE", "IPM.POST", "REPORT"]
            .iter()
            .any(|name| starts(name))
    {
        return None;
    }
    [
        ("IPM.CONTACT", "a contact"),
        ("IPM.DISTLIST", "a contact group"),
        ("IPM.APPOINTMENT", "an appointment"),
        ("IPM.SCHEDULE.MEETING", "a meeting request or answer"),
        ("IPM.TASKREQUEST", "a task request"),
        ("IPM.TASK", "a task"),
        ("IPM.STICKYNOTE", "a note"),
        ("IPM.ACTIVITY", "a journal entry"),
    ]
    .iter()
    .find(|(name, _)| starts(name))
    .map(|(_, kind)| (*kind).to_owned())
    .or_else(|| Some(format!("an item of the class {class}")))
}

/// [MS-OXOSMIME] 2.1.3: whether the class says that the message is signed or
/// encrypted.
fn is_secured(facts: &Message) -> bool {
    let mut words = facts.class.split('.');
    words.any(|word| word.eq_ignore_ascii_case("SMIME"))
}

/// RFC 5652: what a CMS structure holds, from the object identifier at its
/// start. RFC 8551 3.2.2 has the names.
fn cms_type(head: &[u8]) -> Option<&'static str> {
    let start = &head[..head.len().min(64)];
    let has = |id: &[u8]| start.windows(id.len()).any(|window| window == id);
    if has(b"\x06\x09\x2a\x86\x48\x86\xf7\x0d\x01\x07\x02") {
        Some("signed-data")
    } else if has(b"\x06\x09\x2a\x86\x48\x86\xf7\x0d\x01\x07\x03") {
        Some("enveloped-data")
    } else if has(b"\x06\x0b\x2a\x86\x48\x86\xf7\x0d\x01\x09\x10\x01\x17") {
        Some("authEnveloped-data")
    } else {
        None
    }
}

/// Bytes as lines of base64, without a line end after the last one.
struct Lines<'a> {
    out: Each<'a>,
    held: Vec<u8>,
    text: Vec<u8>,
    first: bool,
}

/// The bytes in a line of 76 characters.
const LINE: usize = 57;

impl<'a> Lines<'a> {
    fn new(out: Each<'a>) -> Self {
        Self {
            out,
            held: Vec::with_capacity(LINE),
            text: Vec::new(),
            first: true,
        }
    }

    fn feed(&mut self, mut bytes: &[u8]) -> Result<()> {
        if !self.held.is_empty() {
            let missing = (LINE - self.held.len()).min(bytes.len());
            self.held.extend_from_slice(&bytes[..missing]);
            bytes = &bytes[missing..];
            if self.held.len() < LINE {
                return Ok(());
            }
            let line = std::mem::take(&mut self.held);
            self.lines(&line)?;
        }
        let whole = bytes.len() - bytes.len() % LINE;
        // So that a large block does not need as much memory again.
        for some in bytes[..whole].chunks(LINE * 512) {
            self.lines(some)?;
        }
        self.held.extend_from_slice(&bytes[whole..]);
        Ok(())
    }

    fn lines(&mut self, bytes: &[u8]) -> Result<()> {
        self.text.clear();
        for line in bytes.chunks(LINE) {
            if !std::mem::take(&mut self.first) {
                self.text.extend_from_slice(b"\r\n");
            }
            header::base64(line, &mut self.text);
        }
        (self.out)(&self.text)
    }

    fn finish(mut self) -> Result<()> {
        let rest = std::mem::take(&mut self.held);
        if rest.is_empty() {
            return Ok(());
        }
        self.lines(&rest)
    }
}

/// Finds the attachments that a page refers to (RFC 2392).
struct Links {
    wanted: HashSet<String>,
    found: HashSet<String>,
    /// How much of `cid:` was just read.
    matched: usize,
    id: Option<Vec<u8>>,
}

impl Links {
    fn new(wanted: HashSet<String>) -> Self {
        Self {
            wanted,
            found: HashSet::new(),
            matched: 0,
            id: None,
        }
    }

    fn feed(&mut self, bytes: &[u8]) {
        const START: &[u8] = b"cid:";
        if self.wanted.is_empty() {
            return;
        }
        for &byte in bytes {
            if let Some(id) = &mut self.id {
                let ends = byte <= b' ' || b"\"'<>()".contains(&byte);
                if !ends && id.len() < 1000 {
                    id.push(byte);
                    continue;
                }
                self.finish();
            }
            let byte = byte.to_ascii_lowercase();
            self.matched = match self.matched {
                at if byte == START[at] => at + 1,
                _ => usize::from(byte == START[0]),
            };
            if self.matched == START.len() {
                self.matched = 0;
                self.id = Some(Vec::new());
            }
        }
    }

    fn finish(&mut self) {
        let Some(id) = self.id.take() else { return };
        for id in [
            String::from_utf8_lossy(&id).into_owned(),
            header::percent_decoded(&id),
        ] {
            if self.wanted.contains(&id) {
                self.found.insert(id);
            }
        }
    }
}

/// What a signed content has that matters around it.
#[derive(Default)]
struct Scan {
    eight_bit: bool,
    boundary: bool,
    tail: Vec<u8>,
}

impl Scan {
    fn feed(&mut self, bytes: &[u8]) {
        const KEPT: usize = BOUNDARY.len() - 1;
        let has = |bytes: &[u8]| {
            bytes
                .windows(BOUNDARY.len())
                .any(|window| window == BOUNDARY.as_bytes())
        };
        self.eight_bit |= !bytes.is_ascii();
        // The word can be in two pieces.
        self.tail.extend_from_slice(&bytes[..bytes.len().min(KEPT)]);
        self.boundary |= has(&self.tail) || has(bytes);
        if bytes.len() >= KEPT {
            self.tail.clear();
            self.tail.extend_from_slice(&bytes[bytes.len() - KEPT..]);
        } else {
            let extra = self.tail.len().saturating_sub(KEPT);
            self.tail.drain(..extra);
        }
    }
}
