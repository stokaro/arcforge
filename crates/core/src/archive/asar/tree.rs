//! The list of an ASAR archive as a save changes it. Each value that the
//! change does not touch keeps its own text, so fields that ArcForge does not
//! know stay as they are, and so does the order.

use std::borrow::Cow;

use super::invalid;
use crate::archive::{ArchiveError, CancellationToken};

/// The top of the archive, which has no name.
pub(super) const TOP: usize = 0;

const FILES: &str = "files";

#[derive(Clone, Debug)]
enum Value<'j> {
    /// JSON text.
    Text(Cow<'j, str>),
    /// The items of a folder.
    Items(Vec<usize>),
}

#[derive(Clone, Debug)]
pub(super) struct Item<'j> {
    pub parent: usize,
    /// The name as JSON text, with its quotes.
    name: Cow<'j, str>,
    fields: Vec<(Cow<'j, str>, Value<'j>)>,
}

/// Every item of the list. Item 0 is the top, and item `n` + 1 is entry `n`
/// of [`super::list::parse`].
#[derive(Clone, Debug)]
pub(super) struct Tree<'j> {
    items: Vec<Item<'j>>,
}

/// `text` as a JSON string.
pub(super) fn quoted(text: &str) -> String {
    serde_json::Value::from(text).to_string()
}

fn plain(quoted: &str) -> Cow<'_, str> {
    let text = &quoted[1..quoted.len() - 1];
    if text.contains('\\') {
        serde_json::from_str(quoted).map_or(Cow::Borrowed(text), Cow::Owned)
    } else {
        Cow::Borrowed(text)
    }
}

impl Item<'_> {
    fn new(parent: usize, name: &str) -> Self {
        Self {
            parent,
            name: quoted(name).into(),
            fields: Vec::new(),
        }
    }

    /// Give a field a new value where it is, or add it. When the list has a
    /// field twice, programs use the last one, so only one may stay.
    pub fn set(&mut self, field: &str, value: String) {
        let mut value = Some(Value::Text(value.into()));
        self.fields.retain_mut(|(name, old)| {
            if plain(name) != field {
                return true;
            }
            value.take().map(|value| *old = value).is_some()
        });
        if let Some(value) = value {
            self.fields.push((quoted(field).into(), value));
        }
    }

    pub fn name(&self) -> Cow<'_, str> {
        plain(&self.name)
    }

    pub fn rename(&mut self, name: &str) {
        self.name = quoted(name).into();
    }

    pub fn items(&self) -> &[usize] {
        self.fields
            .iter()
            .find_map(|(_, value)| match value {
                Value::Items(items) => Some(items.as_slice()),
                Value::Text(_) => None,
            })
            .unwrap_or_default()
    }

    fn items_mut(&mut self) -> Option<&mut Vec<usize>> {
        self.fields.iter_mut().find_map(|(_, value)| match value {
            Value::Items(items) => Some(items),
            Value::Text(_) => None,
        })
    }
}

impl<'j> Tree<'j> {
    /// Split `json`, which [`super::list::parse`] has accepted.
    pub fn read(json: &'j str, cancel: &CancellationToken) -> Result<Self, ArchiveError> {
        let mut tree = Self { items: Vec::new() };
        tree.add_read(TOP, "\"\"", json, cancel)?;
        Ok(tree)
    }

    fn add_read(
        &mut self,
        parent: usize,
        name: &'j str,
        json: &'j str,
        cancel: &CancellationToken,
    ) -> Result<usize, ArchiveError> {
        if self.items.len().is_multiple_of(1024) {
            cancel.check()?;
        }
        let item = self.items.len();
        let read = fields(json)?;
        // What is below a link is not used, and is no entry of the archive.
        let link = item != TOP && read.iter().any(|(name, _)| plain(name) == "link");
        self.items.push(Item {
            parent,
            name: Cow::Borrowed(name),
            fields: Vec::with_capacity(read.len()),
        });
        for (name, value) in read {
            let value = if link || plain(name) != FILES {
                Value::Text(Cow::Borrowed(value))
            } else {
                let mut items = Vec::new();
                for (name, value) in fields(value)? {
                    items.push(self.add_read(item, name, value, cancel)?);
                }
                Value::Items(items)
            };
            self.items[item].fields.push((Cow::Borrowed(name), value));
        }
        Ok(item)
    }

    pub fn len(&self) -> usize {
        self.items.len()
    }

    pub fn item(&self, item: usize) -> &Item<'j> {
        &self.items[item]
    }

    pub fn item_mut(&mut self, item: usize) -> &mut Item<'j> {
        &mut self.items[item]
    }

    /// Take the items for which `out` is true from the folders they are in.
    pub fn detach(&mut self, out: &[bool]) {
        for item in &mut self.items {
            if let Some(items) = item.items_mut() {
                items.retain(|&item| !out[item]);
            }
        }
    }

    /// Put an item at the end of a folder.
    pub fn attach(&mut self, item: usize, folder: usize) {
        self.items[item].parent = folder;
        if let Some(items) = self.items[folder].items_mut() {
            items.push(item);
        }
    }

    pub fn add_file(&mut self, folder: usize, name: &str) -> usize {
        let item = self.items.len();
        self.items.push(Item::new(folder, name));
        self.attach(item, folder);
        item
    }

    pub fn add_folder(&mut self, folder: usize, name: &str) -> usize {
        let item = self.add_file(folder, name);
        self.items[item]
            .fields
            .push((quoted(FILES).into(), Value::Items(Vec::new())));
        item
    }

    /// The items in the order of the list, without the top.
    pub fn walk(&self) -> Vec<usize> {
        let mut order = Vec::with_capacity(self.items.len());
        let mut next: Vec<usize> = self.items[TOP].items().iter().rev().copied().collect();
        while let Some(item) = next.pop() {
            order.push(item);
            next.extend(self.items[item].items().iter().rev());
        }
        order
    }

    /// The list as JSON without spaces, as the asar program writes it.
    pub fn write(&self) -> String {
        let mut json = String::new();
        self.write_item(TOP, &mut json);
        json
    }

    fn write_item(&self, item: usize, json: &mut String) {
        json.push('{');
        for (index, (name, value)) in self.items[item].fields.iter().enumerate() {
            if index > 0 {
                json.push(',');
            }
            json.push_str(name);
            json.push(':');
            match value {
                Value::Text(text) => json.push_str(text),
                Value::Items(items) => {
                    json.push('{');
                    for (index, &item) in items.iter().enumerate() {
                        if index > 0 {
                            json.push(',');
                        }
                        json.push_str(&self.items[item].name);
                        json.push(':');
                        self.write_item(item, json);
                    }
                    json.push('}');
                }
            }
        }
        json.push('}');
    }
}

/// The names and values of a JSON object as they are written.
fn fields(json: &str) -> Result<Vec<(&str, &str)>, ArchiveError> {
    split(json).ok_or_else(|| invalid("its list cannot be split into its fields"))
}

fn split(json: &str) -> Option<Vec<(&str, &str)>> {
    let mut fields = Vec::new();
    let mut rest = json
        .trim_ascii_start()
        .strip_prefix('{')?
        .trim_ascii_start();
    while !rest.starts_with('}') {
        let (name, after) = rest.split_at_checked(value_length(rest)?)?;
        rest = after
            .trim_ascii_start()
            .strip_prefix(':')?
            .trim_ascii_start();
        let (value, after) = rest.split_at_checked(value_length(rest)?)?;
        fields.push((name, value));
        rest = after.trim_ascii_start();
        rest = rest.strip_prefix(',').unwrap_or(rest).trim_ascii_start();
    }
    Some(fields)
}

/// The length of the JSON value that `json` starts with.
fn value_length(json: &str) -> Option<usize> {
    let bytes = json.as_bytes();
    let mut depth = 0_usize;
    let mut at = 0;
    loop {
        match bytes.get(at)? {
            b'"' => {
                at += 1;
                while *bytes.get(at)? != b'"' {
                    at += if bytes[at] == b'\\' { 2 } else { 1 };
                }
            }
            b'{' | b'[' => depth += 1,
            b'}' | b']' => depth = depth.checked_sub(1)?,
            b',' | b':' | b' ' | b'\t' | b'\n' | b'\r' => {}
            // A number, `true`, `false` or `null`.
            _ => {
                let end = bytes[at..]
                    .iter()
                    .position(|byte| b",:]} \t\n\r".contains(byte))
                    .unwrap_or(bytes.len() - at);
                at += end - 1;
            }
        }
        at += 1;
        if depth == 0 {
            return Some(at);
        }
    }
}
