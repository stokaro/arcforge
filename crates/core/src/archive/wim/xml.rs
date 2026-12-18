//! The XML a WIM ends with: the name, description and totals of each image.
//! A writer changes only the numbers of the image it edits and leaves every
//! other element, such as the Windows edition, as it is.

use std::ops::Range;

use quick_xml::events::{BytesStart, Event};
use quick_xml::{Reader, XmlVersion, escape::resolve_predefined_entity};

use super::super::ArchiveError;

/// How deep elements may nest: an image's data takes about six levels.
const MAX_DEPTH: usize = 64;

/// The totals of an image.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
#[cfg_attr(not(test), expect(dead_code, reason = "a written image needs it"))]
pub(super) struct Totals {
    pub folders: u64,
    pub files: u64,
    /// The bytes of every file, each link of a file counted.
    pub bytes: u64,
    /// The bytes of links after the first of each file.
    pub linked: u64,
}

/// What the XML says about one image.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub(super) struct Image {
    pub index: u32,
    pub name: String,
    pub description: String,
    pub display_name: String,
    /// The Windows edition, such as `Professional`.
    pub edition: String,
    pub created: Option<u64>,
    pub modified: Option<u64>,
    /// Where the contents of the elements a writer sets are.
    fields: Vec<(Field, Range<usize>)>,
    /// Where an element can be added: before the image's end tag.
    end: usize,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Field {
    Folders,
    Files,
    Bytes,
    Linked,
    Modified,
}

impl Field {
    const ALL: [Self; 5] = [
        Self::Folders,
        Self::Files,
        Self::Bytes,
        Self::Linked,
        Self::Modified,
    ];

    fn element(self) -> &'static str {
        match self {
            Self::Folders => "DIRCOUNT",
            Self::Files => "FILECOUNT",
            Self::Bytes => "TOTALBYTES",
            Self::Linked => "HARDLINKBYTES",
            Self::Modified => "LASTMODIFICATIONTIME",
        }
    }

    #[cfg_attr(not(test), expect(dead_code, reason = "a written image needs it"))]
    fn value(self, totals: &Totals, modified: u64) -> String {
        match self {
            Self::Folders => totals.folders.to_string(),
            Self::Files => totals.files.to_string(),
            Self::Bytes => totals.bytes.to_string(),
            Self::Linked => totals.linked.to_string(),
            Self::Modified => time(modified),
        }
    }
}

#[cfg_attr(not(test), expect(dead_code, reason = "a written image needs it"))]
fn time(value: u64) -> String {
    format!(
        "<HIGHPART>{:#010X}</HIGHPART><LOWPART>{:#010X}</LOWPART>",
        value >> 32,
        value & 0xffff_ffff
    )
    .replace("0X", "0x")
}

/// The document, and where the parts a writer sets are in it.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub(super) struct ImageXml {
    text: String,
    pub images: Vec<Image>,
    /// The contents of the file's own TOTALBYTES.
    total: Option<Range<usize>>,
    end: usize,
    /// The file says that its resources are encrypted, as the ESD files
    /// Microsoft delivers to Windows Update are.
    pub encrypted: bool,
}

/// The document as text: UTF-16LE with a byte order mark.
fn decode(bytes: &[u8]) -> Result<String, String> {
    let (units, rest) = bytes.as_chunks::<2>();
    if !rest.is_empty() {
        return Err(format!("{} bytes are no UTF-16 text", bytes.len()));
    }
    let units = match units {
        [[0xff, 0xfe], rest @ ..] => rest,
        units => units,
    };
    char::decode_utf16(units.iter().map(|unit| u16::from_le_bytes(*unit)))
        .collect::<Result<String, _>>()
        .map_err(|error| error.to_string())
}

fn name_of(tag: &BytesStart<'_>) -> String {
    String::from_utf8_lossy(tag.name().as_ref()).to_ascii_uppercase()
}

impl ImageXml {
    /// Read the XML in `bytes`. The error says what is wrong with it.
    pub(super) fn parse(bytes: &[u8]) -> Result<Self, String> {
        let text = decode(bytes)?;
        let mut document = Self::default();
        let mut reader = Reader::from_str(&text);
        // The open elements: name, where the contents start, text so far.
        let mut open: Vec<(String, usize, String)> = Vec::new();
        loop {
            let before = reader.buffer_position() as usize;
            let event = reader.read_event().map_err(|error| error.to_string())?;
            let after = reader.buffer_position() as usize;
            match event {
                Event::Start(tag) => {
                    if open.len() == MAX_DEPTH {
                        return Err(format!("elements nest deeper than {MAX_DEPTH}"));
                    }
                    let name = name_of(&tag);
                    document.opened(&open, &name, &tag)?;
                    open.push((name, after, String::new()));
                }
                Event::Empty(tag) => {
                    let name = name_of(&tag);
                    document.opened(&open, &name, &tag)?;
                }
                Event::End(_) => {
                    let (name, start, value) =
                        open.pop().ok_or("an element ends that did not start")?;
                    document.closed(&open, &name, start..before, value.trim());
                }
                Event::Text(value) => {
                    let value = value.decode().map_err(|error| error.to_string())?;
                    add(&mut open, &value);
                }
                Event::CData(value) => {
                    let value = value.decode().map_err(|error| error.to_string())?;
                    add(&mut open, &value);
                }
                Event::GeneralRef(reference) => {
                    let name = reference.decode().map_err(|error| error.to_string())?;
                    let character = reference
                        .resolve_char_ref()
                        .map_err(|error| error.to_string())?;
                    match (character, resolve_predefined_entity(&name)) {
                        (Some(character), _) => {
                            add(&mut open, character.encode_utf8(&mut [0; 4]));
                        }
                        (None, Some(text)) => add(&mut open, text),
                        (None, None) => return Err(format!("the entity &{name}; is not defined")),
                    }
                }
                Event::Eof if open.is_empty() => break,
                Event::Eof => return Err("it ends inside an element".into()),
                Event::Comment(_) | Event::Decl(_) | Event::PI(_) | Event::DocType(_) => {}
            }
        }
        document.text = text;
        Ok(document)
    }

    fn opened(
        &mut self,
        open: &[(String, usize, String)],
        name: &str,
        tag: &BytesStart<'_>,
    ) -> Result<(), String> {
        match open {
            [(root, ..)] if root == "WIM" && name == "IMAGE" => {
                let mut index = 0;
                for attribute in tag.attributes() {
                    let attribute = attribute.map_err(|error| error.to_string())?;
                    if attribute.key.as_ref().eq_ignore_ascii_case(b"INDEX") {
                        index = attribute
                            .normalized_value(XmlVersion::Implicit1_0)
                            .map_err(|error| error.to_string())?
                            .trim()
                            .parse()
                            .map_err(|_| "an image has an index that is not a number".to_owned())?;
                    }
                }
                self.images.push(Image {
                    index,
                    ..Image::default()
                });
            }
            [(root, ..), (esd, ..)] if root == "WIM" && esd == "ESD" && name == "ENCRYPTED" => {
                self.encrypted = true;
            }
            _ => {}
        }
        Ok(())
    }

    /// The element `name`, whose contents are at `at`, has ended.
    fn closed(
        &mut self,
        open: &[(String, usize, String)],
        name: &str,
        at: Range<usize>,
        value: &str,
    ) {
        let path: Vec<&str> = open.iter().map(|(name, ..)| name.as_str()).collect();
        match (path.as_slice(), name) {
            ([], "WIM") => self.end = at.end,
            (["WIM"], "TOTALBYTES") => self.total = Some(at),
            (["WIM"], "IMAGE") => {
                if let Some(image) = self.images.last_mut() {
                    image.end = at.end;
                }
            }
            (["WIM", "IMAGE", rest @ ..], name) => {
                let Some(image) = self.images.last_mut() else {
                    return;
                };
                if rest.is_empty()
                    && let Some(field) = Field::ALL.into_iter().find(|f| f.element() == name)
                {
                    image.fields.push((field, at));
                }
                let part = |whole: &mut Option<u64>, shift: u32| {
                    let digits = value.trim_start_matches("0x").trim_start_matches("0X");
                    if let Ok(half) = u32::from_str_radix(digits, 16) {
                        *whole = Some(whole.unwrap_or(0) | u64::from(half) << shift);
                    }
                };
                match (rest, name) {
                    ([], "NAME") => image.name = value.into(),
                    ([], "DESCRIPTION") => image.description = value.into(),
                    ([], "DISPLAYNAME") => image.display_name = value.into(),
                    (["WINDOWS"], "EDITIONID") => image.edition = value.into(),
                    (["CREATIONTIME"], "HIGHPART") => part(&mut image.created, 32),
                    (["CREATIONTIME"], "LOWPART") => part(&mut image.created, 0),
                    (["LASTMODIFICATIONTIME"], "HIGHPART") => part(&mut image.modified, 32),
                    (["LASTMODIFICATIONTIME"], "LOWPART") => part(&mut image.modified, 0),
                    _ => {}
                }
            }
            _ => {}
        }
    }

    pub(super) fn image(&self, index: u32) -> Option<&Image> {
        self.images.iter().find(|image| image.index == index)
    }

    /// The document with the totals of the images in `edited` set, as of
    /// `modified`, and the file's own total.
    #[cfg_attr(not(test), expect(dead_code, reason = "a written image needs it"))]
    pub(super) fn updated(
        &self,
        edited: &[(u32, Totals)],
        modified: u64,
        total: u64,
    ) -> Result<String, ArchiveError> {
        let mut changes: Vec<(Range<usize>, String)> = Vec::new();
        for (index, totals) in edited {
            let image = self.image(*index).ok_or_else(|| {
                ArchiveError::InvalidArchive(format!("the XML has no element for image {index}"))
            })?;
            let mut added = String::new();
            for field in Field::ALL {
                let value = field.value(totals, modified);
                match image.fields.iter().find(|(known, _)| *known == field) {
                    Some((_, at)) => changes.push((at.clone(), value)),
                    None => {
                        let name = field.element();
                        added.push_str(&format!("<{name}>{value}</{name}>"));
                    }
                }
            }
            if image.end == 0 {
                return Err(ArchiveError::InvalidArchive(format!(
                    "the XML element of image {index} is empty"
                )));
            }
            if !added.is_empty() {
                changes.push((image.end..image.end, added));
            }
        }
        match &self.total {
            Some(at) => changes.push((at.clone(), total.to_string())),
            None => changes.push((
                self.end..self.end,
                format!("<TOTALBYTES>{total}</TOTALBYTES>"),
            )),
        }
        changes.sort_by_key(|(at, _)| at.start);
        let mut text = String::with_capacity(self.text.len() + 64);
        let mut copied = 0;
        for (at, value) in changes {
            text.push_str(self.text.get(copied..at.start).ok_or_else(|| {
                ArchiveError::InvalidArchive("the XML repeats an element of an image".into())
            })?);
            text.push_str(&value);
            copied = at.end;
        }
        text.push_str(&self.text[copied..]);
        Ok(text)
    }
}

fn add(open: &mut [(String, usize, String)], text: &str) {
    if let Some((_, _, all)) = open.last_mut() {
        all.push_str(text);
    }
}

/// The XML of a new file with one image.
#[cfg_attr(not(test), expect(dead_code, reason = "a written image needs it"))]
pub(super) fn new_document(name: &str, totals: &Totals, created: u64, total: u64) -> String {
    let mut image = String::new();
    for field in Field::ALL {
        if field == Field::Modified {
            image.push_str(&format!("<CREATIONTIME>{}</CREATIONTIME>", time(created)));
        }
        let element = field.element();
        image.push_str(&format!(
            "<{element}>{}</{element}>",
            field.value(totals, created)
        ));
    }
    format!(
        "<WIM><TOTALBYTES>{total}</TOTALBYTES><IMAGE INDEX=\"1\">{image}<NAME>{}</NAME></IMAGE></WIM>",
        quick_xml::escape::escape(name)
    )
}

/// `text` as the file stores it.
#[cfg_attr(not(test), expect(dead_code, reason = "a written image needs it"))]
pub(super) fn encode(text: &str) -> Vec<u8> {
    std::iter::once(0xfeff)
        .chain(text.encode_utf16())
        .flat_map(u16::to_le_bytes)
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    const TWO: &str = "<WIM><TOTALBYTES>900</TOTALBYTES><IMAGE INDEX=\"1\"><DIRCOUNT>3</DIRCOUNT><FILECOUNT>9</FILECOUNT><TOTALBYTES>70</TOTALBYTES><CREATIONTIME><HIGHPART>0x01DD8E8E</HIGHPART><LOWPART>0x36E18D71</LOWPART></CREATIONTIME><WINDOWS><EDITIONID>Core</EDITIONID><VERSION><MAJOR>10</MAJOR></VERSION></WINDOWS><NAME>A &amp; B</NAME></IMAGE><IMAGE INDEX=\"2\"><NAME>Черновики</NAME><TOTALBYTES>5</TOTALBYTES></IMAGE></WIM>";

    #[test]
    fn images_give_their_names_and_times() {
        let xml = ImageXml::parse(&encode(TWO)).unwrap();
        assert_eq!(xml.images.len(), 2);
        assert_eq!(xml.image(1).unwrap().name, "A & B");
        assert_eq!(xml.image(1).unwrap().edition, "Core");
        assert_eq!(xml.image(1).unwrap().created, Some(0x01DD_8E8E_36E1_8D71));
        assert_eq!(xml.image(2).unwrap().name, "Черновики");
        assert!(!xml.encrypted);
    }

    #[test]
    fn an_update_changes_one_image_and_keeps_the_rest_as_written() {
        let xml = ImageXml::parse(&encode(TWO)).unwrap();
        let totals = Totals {
            folders: 4,
            files: 8,
            bytes: 60,
            linked: 0,
        };
        let text = xml
            .updated(&[(1, totals)], 0x01DD_8E8E_0000_0001, 1000)
            .unwrap();
        let tail = TWO.find("<IMAGE INDEX=\"2\">").unwrap();
        assert!(text.ends_with(&TWO[tail..]), "{text}");
        assert!(text.starts_with("<WIM><TOTALBYTES>1000</TOTALBYTES><IMAGE INDEX=\"1\"><DIRCOUNT>4</DIRCOUNT><FILECOUNT>8</FILECOUNT><TOTALBYTES>60</TOTALBYTES>"), "{text}");
        assert!(text.contains("<HARDLINKBYTES>0</HARDLINKBYTES><LASTMODIFICATIONTIME><HIGHPART>0x01DD8E8E</HIGHPART><LOWPART>0x00000001</LOWPART></LASTMODIFICATIONTIME></IMAGE>"), "{text}");
        assert!(text.contains("<EDITIONID>Core</EDITIONID>"));
        let again = ImageXml::parse(&encode(&text)).unwrap();
        assert_eq!(
            again.image(1).unwrap().modified,
            Some(0x01DD_8E8E_0000_0001)
        );
    }

    #[test]
    fn damage_is_reported_and_encryption_is_seen() {
        assert!(ImageXml::parse(&encode("<WIM><IMAGE INDEX=\"1\">")).is_err());
        assert!(ImageXml::parse(&encode("<WIM>&other;</WIM>")).is_err());
        assert!(ImageXml::parse(&encode("<WIM></IMAGE></WIM>")).is_err());
        assert!(ImageXml::parse(&[0, 0xd8, 0, 0]).is_err());
        let deep = "<A>".repeat(MAX_DEPTH + 1);
        assert!(ImageXml::parse(&encode(&deep)).is_err());
        let esd = ImageXml::parse(&encode(
            "<WIM><ESD><ENCRYPTED><KEY/></ENCRYPTED></ESD></WIM>",
        ))
        .unwrap();
        assert!(esd.encrypted);
    }

    #[test]
    fn a_new_document_reads_back() {
        let totals = Totals {
            folders: 1,
            files: 2,
            bytes: 3,
            linked: 0,
        };
        let text = new_document("Notes <1>", &totals, 0x01DD_8E8E_36E1_8D71, 512);
        let xml = ImageXml::parse(&encode(&text)).unwrap();
        assert_eq!(xml.image(1).unwrap().name, "Notes <1>");
        assert_eq!(xml.image(1).unwrap().created, Some(0x01DD_8E8E_36E1_8D71));
    }
}
