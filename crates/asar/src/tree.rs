//! The list of an archive as changes are put in it. Each value that a change
//! does not touch keeps its own text, so fields that this crate does not know
//! stay as they are, and so does the order.

use std::borrow::Cow;
use std::ops::Range;

use crate::error::{Result, invalid};
use crate::list;
use crate::progress::Count;

/// The top of the archive, which has no name.
pub(crate) const TOP: usize = 0;

const FILES: &str = "files";

/// A part of the old list, or a new text.
#[derive(Clone, Debug)]
enum Text {
    Old(Range<usize>),
    New(Box<str>),
}

#[derive(Clone, Debug)]
enum Value {
    /// JSON text.
    Text(Text),
    /// The items of a folder.
    Items(Vec<usize>),
    /// The files below a link, as a part of the old list.
    Below(Range<usize>),
}

#[derive(Clone, Debug)]
struct Item {
    parent: usize,
    /// The name as JSON text, with its quotes.
    name: Text,
    fields: Vec<(Text, Value)>,
}

impl Item {
    fn items(&self) -> &[usize] {
        self.fields
            .iter()
            .find_map(|(_, value)| match value {
                Value::Items(items) => Some(items.as_slice()),
                _ => None,
            })
            .unwrap_or_default()
    }

    fn items_mut(&mut self) -> Option<&mut Vec<usize>> {
        self.fields.iter_mut().find_map(|(_, value)| match value {
            Value::Items(items) => Some(items),
            _ => None,
        })
    }
}

/// A file below a link. It is no entry of the archive, but it has data there.
#[derive(Clone, Debug)]
pub(crate) struct Hidden {
    /// The item of the link.
    pub link: usize,
    pub offset: u64,
    pub size: u64,
    /// Where the old list has the offset.
    at: Range<usize>,
    /// The new offset as JSON text.
    moved: Option<Box<str>>,
}

/// Every item of the list. Item 0 is the top, and item `n` + 1 is entry `n`
/// of [`crate::list::parse`], when no name is there twice.
#[derive(Clone, Debug)]
pub(crate) struct Tree {
    json: String,
    items: Vec<Item>,
    /// In the order of the list.
    hidden: Vec<Hidden>,
}

/// `text` as a JSON string.
pub(crate) fn quoted(text: &str) -> String {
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

fn text<'a>(json: &'a str, text: &'a Text) -> &'a str {
    match text {
        Text::Old(range) => &json[range.clone()],
        Text::New(text) => text,
    }
}

impl Tree {
    /// Split `json`, which [`crate::list::parse`] has accepted.
    pub fn read(json: String, count: &mut Count<'_, '_>) -> Result<Self> {
        let mut reading = Reading {
            json: &json,
            items: Vec::new(),
            hidden: Vec::new(),
            count,
        };
        reading.item(TOP, Text::New("\"\"".into()), 0..json.len())?;
        let Reading { items, hidden, .. } = reading;
        Ok(Self {
            json,
            items,
            hidden,
        })
    }

    pub fn len(&self) -> usize {
        self.items.len()
    }

    pub fn parent(&self, item: usize) -> usize {
        self.items[item].parent
    }

    pub fn items(&self, item: usize) -> &[usize] {
        self.items[item].items()
    }

    pub fn name(&self, item: usize) -> Cow<'_, str> {
        plain(text(&self.json, &self.items[item].name))
    }

    pub fn rename(&mut self, item: usize, name: &str) {
        self.items[item].name = Text::New(quoted(name).into());
    }

    /// Give a field a new value where it is, or add it. When the list has a
    /// field twice, programs use the last one, so only one may stay.
    pub fn set(&mut self, item: usize, field: &str, value: &str) {
        let mut value = Some(Value::Text(Text::New(value.into())));
        let json = &self.json;
        let fields = &mut self.items[item].fields;
        fields.retain_mut(|(name, old)| {
            if plain(text(json, name)) != field {
                return true;
            }
            value.take().map(|value| *old = value).is_some()
        });
        if let Some(value) = value {
            fields.push((Text::New(quoted(field).into()), value));
        }
    }

    pub fn hidden(&self) -> &[Hidden] {
        &self.hidden
    }

    /// Give a file of [`hidden`](Self::hidden) a new offset. All else below
    /// the link stays as it is, also a field that is there twice: programs
    /// use the last one, and that is the one that changes.
    pub fn move_hidden(&mut self, index: usize, offset: u64) {
        self.hidden[index].moved = Some(quoted(&offset.to_string()).into());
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
        self.items.push(Item {
            parent: folder,
            name: Text::New(quoted(name).into()),
            fields: Vec::new(),
        });
        self.attach(item, folder);
        item
    }

    pub fn add_folder(&mut self, folder: usize, name: &str) -> usize {
        let item = self.add_file(folder, name);
        self.items[item]
            .fields
            .push((Text::New(quoted(FILES).into()), Value::Items(Vec::new())));
        item
    }

    /// The items in the order of the list, without the top.
    pub fn walk(&self) -> Vec<usize> {
        let mut order = Vec::with_capacity(self.items.len());
        let mut next: Vec<usize> = self.items(TOP).iter().rev().copied().collect();
        while let Some(item) = next.pop() {
            order.push(item);
            next.extend(self.items(item).iter().rev());
        }
        order
    }

    /// The list as JSON without spaces, as the asar program writes it.
    pub fn write(&self) -> String {
        let mut json = String::with_capacity(self.json.len());
        self.write_item(TOP, &mut json);
        json
    }

    fn write_item(&self, item: usize, json: &mut String) {
        json.push('{');
        for (index, (name, value)) in self.items[item].fields.iter().enumerate() {
            if index > 0 {
                json.push(',');
            }
            json.push_str(text(&self.json, name));
            json.push(':');
            match value {
                Value::Text(value) => json.push_str(text(&self.json, value)),
                Value::Items(items) => {
                    json.push('{');
                    for (index, &item) in items.iter().enumerate() {
                        if index > 0 {
                            json.push(',');
                        }
                        json.push_str(text(&self.json, &self.items[item].name));
                        json.push(':');
                        self.write_item(item, json);
                    }
                    json.push('}');
                }
                Value::Below(part) => self.write_below(part, json),
            }
        }
        json.push('}');
    }

    fn write_below(&self, part: &Range<usize>, json: &mut String) {
        let first = self
            .hidden
            .partition_point(|file| file.at.start < part.start);
        let mut from = part.start;
        for file in &self.hidden[first..] {
            if file.at.start >= part.end {
                break;
            }
            if let Some(moved) = &file.moved {
                json.push_str(&self.json[from..file.at.start]);
                json.push_str(moved);
                from = file.at.end;
            }
        }
        json.push_str(&self.json[from..part.end]);
    }
}

/// The list while it is split.
struct Reading<'a, 'b, 'c> {
    json: &'a str,
    items: Vec<Item>,
    hidden: Vec<Hidden>,
    count: &'a mut Count<'b, 'c>,
}

impl Reading<'_, '_, '_> {
    /// Add the item that the JSON object at `object` is, with all that is in
    /// it.
    fn item(&mut self, parent: usize, name: Text, object: Range<usize>) -> Result<usize> {
        if self.items.len().is_multiple_of(1024) {
            self.count.report()?;
        }
        let json = self.json;
        let item = self.items.len();
        let read_fields = fields(json, object)?;
        let link = item != TOP
            && read_fields
                .iter()
                .any(|(name, _)| plain(&json[name.clone()]) == "link");
        self.items.push(Item {
            parent,
            name,
            fields: Vec::with_capacity(read_fields.len()),
        });
        for (name, value) in read_fields {
            let value = if plain(&json[name.clone()]) != FILES {
                Value::Text(Text::Old(value))
            } else if link {
                self.below(item, value.clone())?;
                Value::Below(value)
            } else {
                let mut found = Vec::new();
                for (name, value) in fields(json, value)? {
                    found.push(self.item(item, Text::Old(name), value)?);
                }
                Value::Items(found)
            };
            self.items[item].fields.push((Text::Old(name), value));
        }
        Ok(item)
    }

    /// Find the files below a link that have a place in the data. What counts
    /// as a file, a folder or a link is the same as in [`crate::list`].
    fn below(&mut self, link: usize, files: Range<usize>) -> Result<()> {
        let json = self.json;
        for (number, (_, entry)) in fields(json, files)?.into_iter().enumerate() {
            if number % 1024 == 0 {
                self.count.report()?;
            }
            let (mut files, mut size, mut offset) = (None, None, None);
            let (mut is_link, mut unpacked) = (false, false);
            for (name, value) in fields(json, entry)? {
                match &*plain(&json[name]) {
                    FILES => files = Some(value),
                    "size" => size = Some(value),
                    "offset" => offset = Some(value),
                    "link" => is_link = true,
                    "unpacked" => unpacked = &json[value] == "true",
                    _ => {}
                }
            }
            if let Some(files) = files {
                self.below(link, files)?;
            } else if !is_link
                && !unpacked
                && let (Some(size), Some(at)) = (size, offset)
                && let (Some(size), Some(offset)) =
                    (list::number(&json[size]), list::number(&json[at.clone()]))
            {
                self.hidden.push(Hidden {
                    link,
                    offset,
                    size,
                    at,
                    moved: None,
                });
            }
        }
        Ok(())
    }
}

type Field = (Range<usize>, Range<usize>);

/// Where the names and the values of the JSON object at `object` are.
fn fields(json: &str, object: Range<usize>) -> Result<Vec<Field>> {
    split(&json[object.clone()])
        .map(|fields| {
            let moved = |part: Range<usize>| part.start + object.start..part.end + object.start;
            fields
                .into_iter()
                .map(|(name, value)| (moved(name), moved(value)))
                .collect()
        })
        .ok_or_else(|| invalid("its list cannot be split into its fields"))
}

fn split(json: &str) -> Option<Vec<Field>> {
    let mut fields = Vec::new();
    // Where `rest`, the end of `json`, starts.
    let at = |rest: &str| json.len() - rest.len();
    let mut rest = json
        .trim_ascii_start()
        .strip_prefix('{')?
        .trim_ascii_start();
    while !rest.starts_with('}') {
        let name = at(rest)..at(rest) + value_length(rest)?;
        rest = json
            .get(name.end..)?
            .trim_ascii_start()
            .strip_prefix(':')?
            .trim_ascii_start();
        let value = at(rest)..at(rest) + value_length(rest)?;
        rest = json.get(value.end..)?.trim_ascii_start();
        rest = rest.strip_prefix(',').unwrap_or(rest).trim_ascii_start();
        fields.push((name, value));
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

#[cfg(test)]
mod tests {
    use super::Tree;
    use crate::progress::{Count, Phase, unwatched};

    /// The list after it was taken apart and put together again.
    fn split_and_join(json: &str) -> String {
        let mut watch = unwatched;
        let mut count = Count::new(&mut watch, Phase::Planning, 0);
        Tree::read(json.to_owned(), &mut count).unwrap().write()
    }

    #[test]
    fn a_list_that_is_not_changed_stays_as_it_is() {
        assert_eq!(
            split_and_join(
                "\n{ \"files\" : {\t\"a\\\"}\" :{\"size\":1 ,\"x\" : [ {\"y\":\"]\"} ]} , \"b\":{ \"files\":{ } } } , \"z\":-1.5e3 }\r\n"
            ),
            r#"{"files":{"a\"}":{"size":1,"x":[ {"y":"]"} ]},"b":{"files":{}}},"z":-1.5e3}"#
        );
    }
}
