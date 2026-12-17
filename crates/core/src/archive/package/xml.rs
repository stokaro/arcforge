//! The XML of XAR archives and macOS packages, read as a stream of elements.
//!
//! The documents come from the archive, so what one can make the reader hold
//! is bounded: how deep elements nest, and how long a tag or the text of one
//! element is. There is no DTD, so an entity that XML does not define stays
//! as it is written.

use std::io::{self, BufRead, Read};

use quick_xml::events::{BytesStart, Event};
use quick_xml::{Reader, XmlVersion, escape::resolve_predefined_entity};

use super::super::ArchiveError;

/// How deep elements may nest: a XAR nests one for each folder of a path.
const MAX_DEPTH: usize = 1024;

/// The longest tag, and the longest text of one element. The certificates in
/// a signature take a few kilobytes.
const MAX_TEXT: usize = 4 * 1024 * 1024;

pub(in crate::archive) struct Attributes(Vec<(String, String)>);

impl Attributes {
    pub(super) fn get(&self, name: &str) -> Option<&str> {
        self.0
            .iter()
            .find(|(key, _)| key == name)
            .map(|(_, value)| value.as_str())
    }
}

pub(in crate::archive) enum Step<'a> {
    Open(&'a str, Attributes),
    /// The end of an element, with the text directly in it.
    Close(&'a str, &'a str),
}

fn invalid(what: &str, reason: impl std::fmt::Display) -> ArchiveError {
    ArchiveError::InvalidArchive(format!("{what} is not valid XML: {reason}"))
}

/// Read the document in `input`, which errors call `what`.
pub(in crate::archive) fn read(
    input: impl Read,
    what: &str,
    visit: &mut dyn FnMut(Step<'_>) -> Result<(), ArchiveError>,
) -> Result<(), ArchiveError> {
    read_preserving_text(input, what, &mut |step| match step {
        Step::Close(name, text) => visit(Step::Close(name, text.trim())),
        open => visit(open),
    })
}

/// A plist key can start or end with whitespace. Let the caller decide
/// where to discard indentation and where to keep text exactly.
pub(in crate::archive) fn read_preserving_text(
    input: impl Read,
    what: &str,
    visit: &mut dyn FnMut(Step<'_>) -> Result<(), ArchiveError>,
) -> Result<(), ArchiveError> {
    let mut reader = Reader::from_reader(Runs {
        inner: io::BufReader::new(input),
        run: 0,
    });
    let mut buffer = Vec::new();
    // The names of the open elements, each with its text so far.
    let mut open: Vec<(String, String)> = Vec::new();
    loop {
        buffer.clear();
        let event = reader
            .read_event_into(&mut buffer)
            .map_err(|error| match error {
                // What the source reported: a canceled read, or damage.
                quick_xml::Error::Io(error) => match error
                    .get_ref()
                    .and_then(|inner| inner.downcast_ref::<ArchiveError>())
                {
                    Some(error) => error.clone(),
                    None => invalid(what, error),
                },
                error => invalid(what, error),
            })?;
        match event {
            Event::Start(tag) => {
                if open.len() == MAX_DEPTH {
                    return Err(invalid(
                        what,
                        format!("elements nest deeper than {MAX_DEPTH}"),
                    ));
                }
                let name = name(&tag);
                visit(Step::Open(&name, attributes(&tag, what)?))?;
                open.push((name, String::new()));
            }
            Event::Empty(tag) => {
                let name = name(&tag);
                visit(Step::Open(&name, attributes(&tag, what)?))?;
                visit(Step::Close(&name, ""))?;
            }
            Event::End(_) => {
                let (name, text) = open
                    .pop()
                    .ok_or_else(|| invalid(what, "an element ends that did not start"))?;
                visit(Step::Close(&name, &text))?;
            }
            Event::Text(text) => {
                add(
                    &mut open,
                    &text.decode().map_err(|error| invalid(what, error))?,
                    what,
                )?;
            }
            Event::CData(text) => {
                add(
                    &mut open,
                    &text.decode().map_err(|error| invalid(what, error))?,
                    what,
                )?;
            }
            Event::GeneralRef(reference) => {
                let name = reference.decode().map_err(|error| invalid(what, error))?;
                let character = reference
                    .resolve_char_ref()
                    .map_err(|error| invalid(what, error))?;
                match (character, resolve_predefined_entity(&name)) {
                    (Some(character), _) => {
                        add(&mut open, character.encode_utf8(&mut [0; 4]), what)?;
                    }
                    (None, Some(text)) => add(&mut open, text, what)?,
                    (None, None) => add(&mut open, &format!("&{name};"), what)?,
                }
            }
            Event::Eof if open.is_empty() => return Ok(()),
            Event::Eof => return Err(invalid(what, "it ends inside an element")),
            Event::Comment(_) | Event::Decl(_) | Event::PI(_) | Event::DocType(_) => {}
        }
    }
}

fn name(tag: &BytesStart<'_>) -> String {
    String::from_utf8_lossy(tag.name().as_ref()).into_owned()
}

fn attributes(tag: &BytesStart<'_>, what: &str) -> Result<Attributes, ArchiveError> {
    tag.attributes()
        .map(|attribute| {
            let attribute = attribute.map_err(|error| invalid(what, error))?;
            let value = attribute
                .normalized_value(XmlVersion::Implicit1_0)
                .map_err(|error| invalid(what, error))?;
            Ok((
                String::from_utf8_lossy(attribute.key.as_ref()).into_owned(),
                value.into_owned(),
            ))
        })
        .collect::<Result<_, _>>()
        .map(Attributes)
}

fn add(open: &mut [(String, String)], text: &str, what: &str) -> Result<(), ArchiveError> {
    let Some((name, all)) = open.last_mut() else {
        return Ok(());
    };
    if all.len() + text.len() > MAX_TEXT {
        return Err(invalid(what, format!("the text of “{name}” is too long")));
    }
    all.push_str(text);
    Ok(())
}

/// A reader that fails when the bytes between two tags, or inside one, are
/// more than [`MAX_TEXT`]: the parser holds such a run in memory.
struct Runs<R> {
    inner: R,
    run: usize,
}

impl<R: BufRead> Read for Runs<R> {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        let available = self.fill_buf()?;
        let count = available.len().min(buffer.len());
        buffer[..count].copy_from_slice(&available[..count]);
        self.consume(count);
        Ok(count)
    }
}

impl<R: BufRead> BufRead for Runs<R> {
    fn fill_buf(&mut self) -> io::Result<&[u8]> {
        if self.run > MAX_TEXT {
            return Err(io::Error::other("a tag or a text is too long"));
        }
        let available = self.inner.fill_buf()?;
        // Measure what is handed out; `consume` takes it from there.
        Ok(available)
    }

    fn consume(&mut self, amount: usize) {
        if let Ok(available) = self.inner.fill_buf() {
            let taken = &available[..amount.min(available.len())];
            match taken.iter().rposition(|&byte| matches!(byte, b'<' | b'>')) {
                Some(at) => self.run = taken.len() - at,
                None => self.run += taken.len(),
            }
        }
        self.inner.consume(amount);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn steps(text: &str) -> Result<Vec<String>, ArchiveError> {
        let mut steps = Vec::new();
        read(text.as_bytes(), "the test", &mut |step| {
            steps.push(match step {
                Step::Open(name, attributes) => {
                    format!("<{name} {}", attributes.get("a").unwrap_or("-"))
                }
                Step::Close(name, text) => format!("{name}>{text}"),
            });
            Ok(())
        })?;
        Ok(steps)
    }

    #[test]
    fn elements_come_with_their_own_text_and_references_resolved() {
        assert_eq!(
            steps(
                "<?xml version=\"1.0\"?><x a=\"1 &amp; 2\">a&lt;&#x42;<y/><![CDATA[<c>]]>&own;</x>"
            )
            .unwrap(),
            ["<x 1 & 2", "<y -", "y>", "x>a<B<c>&own;"]
        );
    }

    #[test]
    fn a_document_cannot_make_the_reader_hold_much() {
        for text in [
            "<a>".repeat(MAX_DEPTH + 1),
            format!("<a>{}</a>", "b".repeat(MAX_TEXT + 64 * 1024)),
            format!("<a b=\"{}\"/>", "b".repeat(MAX_TEXT + 64 * 1024)),
            "<a><b></a>".to_owned(),
            "<a>".to_owned(),
        ] {
            assert!(
                matches!(steps(&text), Err(ArchiveError::InvalidArchive(_))),
                "{}",
                &text[..text.len().min(20)]
            );
        }
    }
}
