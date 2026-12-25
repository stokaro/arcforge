//! The text files that ArcForge makes of a message: its text as UTF-8, and
//! a list of the properties of an item that no other file shows.

use std::collections::HashMap;
use std::fmt::Write as _;

use encoding_rs::UTF_16LE;

use super::charset::{Basis, Charset, Page, Reader, wide};
use super::database::{Database, Each, Node, Result, u16_at, u32_at};
use super::properties::{
    ANSI, BOOLEAN, INTEGER64, LONG, Place, Properties, SHORT, SHORT_TEXT, TEXT, TIME, Table,
};
use super::rtf::{Origin, Original};
use super::seconds;
use super::store::{Body, RichText, sender, tag};
use crate::archive::lzfu::{self, Decoder};
use crate::archive::tar::part;

const BYTE_ORDER_MARK: &[u8] = "\u{feff}".as_bytes();

/// What the files with text need besides the store.
#[derive(Debug, Default)]
pub(super) struct Texts {
    named: Named,
    pub reader: Reader,
}

impl Body {
    /// Give the bytes of the file to `each`.
    pub fn write(self, db: &mut Database<'_>, texts: &mut Texts, each: Each<'_>) -> Result<()> {
        match self {
            Self::Stored(place) => place.stream(db, each),
            Self::Text { place, html } => {
                if html {
                    each(BYTE_ORDER_MARK)?;
                }
                convert(db, place, Charset::Web(UTF_16LE), each)?;
                Ok(())
            }
            Self::Ansi(place, page) => {
                let reading = texts.reader.reading;
                let (mut charset, mut basis) = reading.charset(page);
                // The same rule as for a name.
                if basis == Basis::User && !fits(db, place, charset)? {
                    (charset, basis) = reading.guess(page);
                }
                if convert(db, place, charset, each)? {
                    texts.reader.note(charset, basis);
                }
                Ok(())
            }
            Self::Rtf(rtf) => rtf.unpack(db, each),
            Self::Original { rtf, origin, page } => {
                if origin == Origin::Html {
                    each(BYTE_ORDER_MARK)?;
                }
                let (charset, basis) = texts.reader.reading.charset(page.unsure());
                let mut original = Original::new(origin, charset);
                rtf.unpack(db, &mut |bytes| original.feed(bytes, each))?;
                if original.finish(each)? {
                    texts.reader.note(charset, basis);
                }
                Ok(())
            }
            Self::Properties(node, page) => list(db, node, page, texts, each),
        }
    }
}

impl RichText {
    /// Give the RTF to `each`, and compare its size and checksum.
    fn unpack(self, db: &mut Database<'_>, each: Each<'_>) -> Result<()> {
        let mut decoder = Decoder::new(self.stream);
        let mut header = lzfu::HEADER;
        self.place.stream(db, &mut |bytes| {
            let before = header.min(bytes.len());
            header -= before;
            decoder.feed(&bytes[before..], &mut *each)
        })?;
        Ok(decoder.finish()?)
    }
}

/// The part of a text that is converted at once.
const PIECE: usize = 4096;

/// Text as UTF-8, without the zeros that some writers put at the end. Says
/// whether the store has a byte that is not ASCII in it.
fn convert(db: &mut Database<'_>, place: Place, charset: Charset, each: Each<'_>) -> Result<bool> {
    let mut decoder = charset.decoder();
    let mut text = String::with_capacity(4 * PIECE);
    let mut zeros = 0_u64;
    let mut eight_bit = false;
    let mut feed = |bytes: &[u8], last: bool| {
        decoder.feed(bytes, last, &mut text);
        let kept = text.trim_end_matches('\0');
        if !kept.is_empty() {
            while zeros > 0 {
                let some = zeros.min(1024);
                each(&[0; 1024][..some as usize])?;
                zeros -= some;
            }
            each(kept.as_bytes())?;
        }
        zeros += (text.len() - kept.len()) as u64;
        text.clear();
        Ok(())
    };
    place.stream(db, &mut |bytes| {
        eight_bit |= !bytes.is_ascii();
        bytes.chunks(PIECE).try_for_each(|some| feed(some, false))
    })?;
    feed(&[], true)?;
    Ok(eight_bit)
}

/// Whether all of a text is in the encoding.
fn fits(db: &mut Database<'_>, place: Place, charset: Charset) -> Result<bool> {
    let mut decoder = charset.decoder();
    let mut text = String::with_capacity(4 * PIECE);
    let mut fits = true;
    place.stream(db, &mut |bytes| {
        for some in bytes.chunks(PIECE) {
            fits &= decoder.feed(some, false, &mut text);
            text.clear();
        }
        Ok(())
    })?;
    Ok(fits && decoder.feed(&[], true, &mut text))
}

/// The properties that the list names, in its order. [MS-OXPROPS]
const KNOWN: &[(u16, &str)] = &[
    (tag::CLASS, "Kind"),
    (tag::SUBJECT, "Subject"),
    (tag::SENT, "Sent"),
    (tag::RECEIVED, "Received"),
    (0x0e02, "Bcc"),
    (tag::NAME, "Display name"),
    (0x3a45, "Title"),
    (0x3a06, "First name"),
    (0x3a44, "Middle name"),
    (0x3a11, "Last name"),
    (0x3a05, "Suffix"),
    (0x3a4f, "Nickname"),
    (0x3a16, "Company"),
    (0x3a18, "Department"),
    (0x3a17, "Job title"),
    (0x3a19, "Office"),
    (0x3a08, "Business phone"),
    (0x3a1b, "Business phone 2"),
    (0x3a09, "Home phone"),
    (0x3a2f, "Home phone 2"),
    (0x3a1c, "Mobile phone"),
    (0x3a1f, "Other phone"),
    (0x3a24, "Business fax"),
    (0x3a25, "Home fax"),
    (0x3a15, "Postal address"),
    (0x3a29, "Street"),
    (0x3a27, "City"),
    (0x3a28, "State"),
    (0x3a2a, "Postal code"),
    (0x3a26, "Country"),
    (0x3a51, "Business home page"),
    (0x3a50, "Personal home page"),
    (0x3a42, "Birthday"),
    (0x3a41, "Anniversary"),
    (0x3a48, "Spouse"),
    (0x3a4e, "Manager"),
    (0x3a30, "Assistant"),
    (tag::CREATED, "Created"),
    (0x3008, "Changed"),
];

/// The named properties that the list names: the start of the ID of their
/// set, and the number in it.
const KNOWN_NAMED: &[(u32, u32, &str)] = &[
    (ADDRESS, 0x8005, "File as"),
    (ADDRESS, 0x8080, "Email name"),
    (ADDRESS, 0x8083, "Email address"),
    (ADDRESS, 0x8090, "Email 2 name"),
    (ADDRESS, 0x8093, "Email 2 address"),
    (ADDRESS, 0x80a0, "Email 3 name"),
    (ADDRESS, 0x80a3, "Email 3 address"),
    (ADDRESS, 0x801a, "Home address"),
    (ADDRESS, 0x801b, "Work address"),
    (ADDRESS, 0x801c, "Other address"),
    (ADDRESS, 0x802b, "Web page"),
    (ADDRESS, 0x8062, "Instant messaging address"),
    (APPOINTMENT, 0x820d, "Start"),
    (APPOINTMENT, 0x820e, "End"),
    (APPOINTMENT, 0x8215, "All day"),
    (APPOINTMENT, 0x8208, "Location"),
    (APPOINTMENT, 0x8232, "Recurrence"),
    (APPOINTMENT, 0x8234, "Time zone"),
    (TASK, 0x8104, "Task start"),
    (TASK, 0x8105, "Task due"),
    (TASK, 0x811c, "Task complete"),
    (TASK, 0x811f, "Task owner"),
    (COMMON, 0x8502, "Reminder"),
    (COMMON, 0x8503, "Reminder set"),
];
const APPOINTMENT: u32 = 0x0006_2002;
const TASK: u32 = 0x0006_2003;
const ADDRESS: u32 = 0x0006_2004;
const COMMON: u32 = 0x0006_2008;

/// 2.4.7: the names of the properties that a store numbers from 0x8000.
#[derive(Debug, Default)]
pub(super) struct Named(Option<HashMap<u16, String>>);

const NAMES: u32 = 0x61;
const FIRST_NAMED: u16 = 0x8000;

impl Named {
    fn read(&mut self, db: &mut Database<'_>) -> Result<&HashMap<u16, String>> {
        if self.0.is_none() {
            // A store without the list, or with a damaged one, has numbers.
            let names = super::store::known(names(db))?.unwrap_or_default();
            self.0 = Some(names);
        }
        Ok(self.0.get_or_insert_default())
    }
}

fn names(db: &mut Database<'_>) -> Result<HashMap<u16, String>> {
    const SETS: u16 = 2;
    const ENTRIES: u16 = 3;
    const STRINGS: u16 = 4;
    /// More than the 32,767 numbers that there are.
    const MOST: usize = 1 << 20;
    /// The bytes of the longest name that MAPI allows, which has 254
    /// characters and a zero. A longer one is damage.
    const LONGEST: u32 = 2 * 255;
    let mut names = HashMap::new();
    let Some(node) = db.node(NAMES)? else {
        return Ok(names);
    };
    let map = Properties::open(db, node)?;
    let mut stream = |id| match map.place(db, id)? {
        Some((_, place)) => place.head(db, MOST),
        None => Ok(Vec::new()),
    };
    let (sets, entries, strings) = (stream(SETS)?, stream(ENTRIES)?, stream(STRINGS)?);
    // Each name has its own bytes, so all of them are not longer than these.
    let mut room = strings.len();
    for entry in entries.as_chunks::<8>().0 {
        let (value, set, number) = (u32_at(entry, 0)?, u16_at(entry, 4)?, u16_at(entry, 6)?);
        let name = if set & 1 == 1 {
            // The value is where the name is.
            let at = value as usize;
            let text = u32_at(&strings, at)
                .ok()
                .filter(|&length| length <= LONGEST)
                .and_then(|length| strings.get(at + 4..)?.get(..length as usize));
            // A property without a sound name is listed by its number.
            let (Some(text), Some(left)) = (text, room.checked_sub(text.map_or(0, <[u8]>::len)))
            else {
                continue;
            };
            room = left;
            wide(text)
        } else {
            // 1 and 2 are sets that every store has, and the others are in
            // the list of sets, from 3.
            let set = usize::from(set >> 1)
                .checked_sub(3)
                .and_then(|set| u32_at(&sets, set * 16).ok());
            let known = KNOWN_NAMED
                .iter()
                .find(|known| set == Some(known.0) && value == known.1);
            match known {
                Some((_, _, label)) => (*label).to_owned(),
                None => format!("Property {value:#06x}"),
            }
        };
        if let Some(id) = FIRST_NAMED.checked_add(number) {
            names.insert(id, name);
        }
    }
    Ok(names)
}

/// What the files of a message have already.
fn elsewhere(id: u16) -> bool {
    matches!(id, tag::HEADERS | tag::BODY | tag::HTML | 0x1009)
}

fn list(
    db: &mut Database<'_>,
    node: Node,
    page: Page,
    texts: &mut Texts,
    each: Each<'_>,
) -> Result<()> {
    let item = Properties::open(db, node)?;
    let Texts { named, reader } = texts;
    let named = named.read(db)?;
    let known = |id: u16| KNOWN.iter().position(|known| known.0 == id);
    let label = |id: u16| -> (usize, String) {
        if let Some(at) = known(id) {
            return (at, KNOWN[at].1.to_owned());
        }
        match named.get(&id) {
            Some(name) => {
                let at = KNOWN_NAMED.iter().position(|known| known.2 == name);
                (KNOWN.len() + at.unwrap_or(KNOWN_NAMED.len()), name.clone())
            }
            None => (usize::MAX, format!("Property {id:#06x}")),
        }
    };
    let mut text = |id| item.text(db, id, page);
    let (name, address) = (
        text(tag::SENDER_NAME)?.unwrap_or_default(),
        text(tag::SENDER_ADDRESS)?.unwrap_or_default(),
    );
    line(
        each,
        "From",
        &sender(&reader.read(&name), &reader.read(&address)),
    )?;
    recipients(db, &item, reader, &mut |person| {
        line(each, person.label(), &sender(&person.name, &person.address))
    })?;
    let mut found: Vec<(usize, String, u16, u16)> = item
        .list()
        .filter(|&(id, _)| !elsewhere(id) && !matches!(id, tag::SENDER_NAME | tag::SENDER_ADDRESS))
        .map(|(id, kind)| {
            let (order, label) = label(id);
            (order, label, id, kind)
        })
        .collect();
    found.sort_by_key(|&(order, _, id, _)| (order, id));
    let mut others = false;
    let mut binary = 0_u64;
    for (order, label, id, kind) in found {
        let value = match kind {
            ANSI | TEXT => {
                let mut value = item.text(db, id, page)?.unwrap_or_default();
                if id == tag::SUBJECT {
                    value = value.without_mark();
                }
                let mut value = reader.read(&value).into_owned();
                if value.len() >= SHORT_TEXT / 2 {
                    value.push_str(" [...]");
                }
                value
            }
            BOOLEAN => match item.number(id) {
                Some(0) => "no".into(),
                _ => "yes".into(),
            },
            SHORT | LONG => item.number(id).unwrap_or_default().to_string(),
            INTEGER64 => item.long(db, id)?.unwrap_or_default().to_string(),
            TIME => match item
                .long(db, id)?
                .and_then(seconds)
                .and_then(part::utc_text)
            {
                Some(time) => format!("{time} UTC"),
                None => continue,
            },
            _ => {
                binary += 1;
                continue;
            }
        };
        if order >= KNOWN.len() + KNOWN_NAMED.len() && !others && !value.is_empty() {
            others = true;
            each(b"\r\nOther properties\r\n")?;
        }
        line(each, &label, &value)?;
    }
    if binary > 0 {
        let what = match binary {
            1 => "1 property is not text and is left out.".into(),
            _ => format!("{binary} properties are not text and are left out."),
        };
        each(format!("\r\n{what}\r\n").as_bytes())?;
    }
    Ok(())
}

/// One line of the list. A value of several lines goes on indented.
fn line(each: Each<'_>, label: &str, value: &str) -> Result<()> {
    let value = value.trim_end();
    if value.is_empty() {
        return Ok(());
    }
    let mut line = format!("{label}: ");
    for (index, part) in value.lines().enumerate() {
        if index > 0 {
            line.push_str("    ");
        }
        let _ = write!(line, "{part}\r\n");
    }
    each(line.as_bytes())
}

/// 2.7.1: someone whom a message is for.
pub(super) struct Person {
    kind: u32,
    pub name: String,
    pub address: String,
}

/// The label of the person who wrote the message, whom some programs list
/// with those whom it is for.
pub(super) const ORIGINATOR: &str = "Originator";

impl Person {
    /// [MS-OXCMSG] 2.2.3.1.2: the field that has the person.
    pub fn label(&self) -> &'static str {
        match self.kind & 0xf {
            0 => ORIGINATOR,
            2 => "Cc",
            3 => "Bcc",
            _ => "To",
        }
    }
}

/// Give everyone whom the message is for to `each`.
pub(super) fn recipients(
    db: &mut Database<'_>,
    message: &Properties,
    reader: &mut Reader,
    each: &mut dyn FnMut(Person) -> Result<()>,
) -> Result<()> {
    const RECIPIENTS: u32 = 0x692;
    const KIND: u16 = 0x0c15;
    const ADDRESS: u16 = 0x3003;
    /// The address on the Internet, when the other one is in a directory.
    const MAIL_ADDRESS: u16 = 0x39fe;
    let Some(node) = message.subnode(db, RECIPIENTS)? else {
        return Ok(());
    };
    let page = message.page();
    Table::open(db, node)?.rows(db, &mut |db, row| {
        let mail = row.text(db, MAIL_ADDRESS, page)?;
        let address = match mail.filter(|address| !address.is_empty()) {
            Some(address) => address,
            None => row.text(db, ADDRESS, page)?.unwrap_or_default(),
        };
        let name = row.text(db, tag::NAME, page)?.unwrap_or_default();
        each(Person {
            kind: row.number(KIND).unwrap_or(1),
            name: reader.read(&name).into_owned(),
            address: reader.read(&address).into_owned(),
        })
    })
}
