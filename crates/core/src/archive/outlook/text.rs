//! The text files that ArcForge makes of a message: its text as UTF-8, and
//! a list of the properties of an item that no other file shows.

use std::collections::HashMap;
use std::fmt::Write as _;

use encoding_rs::{Encoding, UTF_16LE};

use super::database::{Database, Each, Node, Result, u16_at, u32_at};
use super::properties::{
    ANSI, BOOLEAN, INTEGER64, LONG, Place, Properties, SHORT, SHORT_TEXT, TEXT, TIME, Table, decode,
};
use super::rtf::{Origin, Original};
use super::seconds;
use super::store::{Body, RichText, sender, subject, tag};
use crate::archive::lzfu::{self, Decoder};
use crate::archive::tar::part;

const BYTE_ORDER_MARK: &[u8] = "\u{feff}".as_bytes();

impl Body {
    /// Give the bytes of the file to `each`.
    pub fn write(self, db: &mut Database<'_>, named: &mut Named, each: Each<'_>) -> Result<()> {
        match self {
            Self::Stored(place) => place.stream(db, each),
            Self::Text {
                place,
                encoding,
                page,
            } => {
                if page {
                    each(BYTE_ORDER_MARK)?;
                }
                convert(db, place, encoding, each)
            }
            Self::Rtf(rtf) => rtf.unpack(db, each),
            Self::Original(rtf, origin) => {
                if origin == Origin::Html {
                    each(BYTE_ORDER_MARK)?;
                }
                let mut original = Original::new(origin);
                rtf.unpack(db, &mut |bytes| original.feed(bytes, each))?;
                original.finish(each)
            }
            Self::Properties(node) => list(db, node, named, each),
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

/// Text as UTF-8, without the zeros that some writers put at the end.
fn convert(
    db: &mut Database<'_>,
    place: Place,
    encoding: &'static Encoding,
    each: Each<'_>,
) -> Result<()> {
    let mut decoder = encoding.new_decoder_without_bom_handling();
    let mut text = String::with_capacity(16 * 1024);
    let mut zeros = 0_u64;
    let mut feed = |bytes: &[u8], last: bool| {
        let mut rest = bytes;
        loop {
            let (result, read, _) = decoder.decode_to_string(rest, &mut text, last);
            rest = &rest[read..];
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
            if result == encoding_rs::CoderResult::InputEmpty {
                return Ok(());
            }
        }
    };
    place.stream(db, &mut |bytes| feed(bytes, false))?;
    feed(&[], true)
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
    for entry in entries.as_chunks::<8>().0 {
        let (value, set, number) = (u32_at(entry, 0)?, u16_at(entry, 4)?, u16_at(entry, 6)?);
        let name = if set & 1 == 1 {
            // The value is where the name is.
            let at = value as usize;
            let Ok(length) = u32_at(&strings, at) else {
                continue;
            };
            let Some(text) = strings
                .get(at + 4..)
                .and_then(|text| text.get(..length as usize))
            else {
                continue;
            };
            decode(UTF_16LE, text)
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

fn list(db: &mut Database<'_>, node: Node, named: &mut Named, each: Each<'_>) -> Result<()> {
    let item = Properties::open(db, node)?;
    let encoding = item.encoding();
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
    let mut text = |id| item.text(db, id, encoding);
    let (name, address) = (
        text(tag::SENDER_NAME)?.unwrap_or_default(),
        text(tag::SENDER_ADDRESS)?.unwrap_or_default(),
    );
    line(each, "From", &sender(&name, &address))?;
    recipients(db, &item, &mut |_, person| {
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
                let mut value = item.text(db, id, encoding)?.unwrap_or_default();
                if value.len() >= SHORT_TEXT / 2 {
                    value.push_str(" [...]");
                }
                if id == tag::SUBJECT {
                    value = subject(&value).to_owned();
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
        each(format!("\r\n{binary} properties are not text and are left out.\r\n").as_bytes())?;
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

impl Person {
    /// [MS-OXCMSG] 2.2.3.1.2: the field that has the person.
    pub fn label(&self) -> &'static str {
        match self.kind & 0xf {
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
    each: &mut dyn FnMut(&mut Database<'_>, Person) -> Result<()>,
) -> Result<()> {
    const RECIPIENTS: u32 = 0x692;
    const KIND: u16 = 0x0c15;
    const ADDRESS: u16 = 0x3003;
    /// The address on the Internet, when the other one is in a directory.
    const MAIL_ADDRESS: u16 = 0x39fe;
    let Some(node) = message.subnode(db, RECIPIENTS)? else {
        return Ok(());
    };
    let encoding = message.encoding();
    Table::open(db, node)?.rows(db, &mut |db, row| {
        let mail = row.text(db, MAIL_ADDRESS, encoding)?;
        let address = match mail.filter(|address| !address.is_empty()) {
            Some(address) => address,
            None => row.text(db, ADDRESS, encoding)?.unwrap_or_default(),
        };
        let person = Person {
            kind: row.number(KIND).unwrap_or(1),
            name: row.text(db, tag::NAME, encoding)?.unwrap_or_default(),
            address,
        };
        each(db, person)
    })
}
