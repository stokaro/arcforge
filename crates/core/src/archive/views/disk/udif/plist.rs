//! Only resource-fork → blkx → Data supplies block maps. Ignore auxiliary
//! records even when they use the same key names. Never interpret a URL.
use super::{ArchiveError, bad};
use crate::archive::package::{Step, decode_base64, read_preserving_text};

#[derive(Clone, Copy, PartialEq, Eq)]
enum Scope {
    Plist,
    Top,
    Fork,
    Array,
    Record,
    Data,
    Key,
    Other,
}

struct Level {
    scope: Scope,
    pending: Option<bool>,
    found: bool,
}

impl Level {
    fn new(scope: Scope) -> Self {
        Self {
            scope,
            pending: None,
            found: false,
        }
    }
    fn key(&self) -> &'static str {
        match self.scope {
            Scope::Top => "resource-fork",
            Scope::Fork => "blkx",
            Scope::Record => "Data",
            _ => "",
        }
    }

    fn child(&mut self, tag: &str) -> Result<Scope, ArchiveError> {
        use Scope::*;
        match self.scope {
            Other => Ok(Other),
            Plist if tag == "dict" && !self.found => {
                self.found = true;
                Ok(Top)
            }
            Array if tag == "dict" => {
                self.found = true;
                Ok(Record)
            }
            Top | Fork | Record => {
                if tag == "key" {
                    return self.pending.is_none().then_some(Key).ok_or_else(malformed);
                }
                if !self.pending.take().ok_or_else(malformed)? {
                    return Ok(Other);
                }
                if self.found {
                    return Err(malformed());
                }
                self.found = true;
                match (self.scope, tag) {
                    (Top, "dict") => Ok(Fork),
                    (Fork, "array") => Ok(Array),
                    (Record, "data") => Ok(Data),
                    _ => Err(malformed()),
                }
            }
            _ => Err(malformed()),
        }
    }
}

fn malformed() -> ArchiveError {
    bad("invalid DMG resource dictionary")
}

fn map_bytes(text: &str) -> Result<Vec<u8>, ArchiveError> {
    // XAR accepts unpadded names. A plist data value must end on a
    // complete quartet, with any padding confined to its last two bytes.
    let mut count = 0usize;
    let mut padding = 0;
    for ch in text.bytes().filter(|ch| !ch.is_ascii_whitespace()) {
        count += 1;
        if ch == b'=' {
            padding += 1;
        } else if padding != 0 {
            return Err(malformed());
        }
    }
    if count == 0 || !count.is_multiple_of(4) || padding > 2 {
        return Err(malformed());
    }
    let bytes = decode_base64(text).ok_or_else(malformed)?;
    if bytes.len() + padding != count / 4 * 3 {
        return Err(malformed());
    }
    Ok(bytes)
}

pub(super) fn maps(
    xml: &[u8],
    mut add: impl FnMut(&[u8]) -> Result<(), ArchiveError>,
) -> Result<(), ArchiveError> {
    let mut stack: Vec<Level> = Vec::new();
    let mut seen = false;
    read_preserving_text(xml, "the DMG resource list", &mut |step| {
        match step {
            Step::Open(tag, _) => {
                if stack.len() >= 32 {
                    return Err(malformed());
                }
                let scope = match stack.last_mut() {
                    None if !seen && tag == "plist" => {
                        seen = true;
                        Scope::Plist
                    }
                    None => return Err(malformed()),
                    Some(parent) => parent.child(tag)?,
                };
                stack.push(Level::new(scope));
            }
            Step::Close(_, text) => {
                let level = stack.pop().ok_or_else(malformed)?;
                match level.scope {
                    Scope::Other => {}
                    Scope::Data => add(&map_bytes(text)?)?,
                    Scope::Key => {
                        let parent = stack.last_mut().ok_or_else(malformed)?;
                        parent.pending = Some(text == parent.key());
                    }
                    _ if !text.trim().is_empty() || !level.found || level.pending.is_some() => {
                        return Err(malformed());
                    }
                    _ => {}
                }
            }
        }
        Ok(())
    })?;
    if !seen || !stack.is_empty() {
        return Err(malformed());
    }
    Ok(())
}
