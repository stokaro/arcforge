//! The text in which LVM describes a volume group: `name { key = value }`.
use super::{ArchiveError, bad};

/// No description of LVM has more sections in each other.
const DEEPEST: usize = 8;

#[derive(Debug, PartialEq)]
pub(super) enum Value {
    Number(u64),
    Text(String),
    List(Vec<Value>),
}

/// The values and the sections of a section, in their order.
#[derive(Debug, Default, PartialEq)]
pub(super) struct Section {
    values: Vec<(String, Value)>,
    pub sections: Vec<(String, Section)>,
}

impl Section {
    pub fn parse(text: &[u8]) -> Result<Self, ArchiveError> {
        let text = std::str::from_utf8(text).map_err(|_| wrong("is no text"))?;
        let mut parser = Parser { rest: text };
        let section = parser.section(0)?;
        if parser.rest.is_empty() {
            Ok(section)
        } else {
            Err(wrong("has a “}” too many"))
        }
    }

    fn value(&self, key: &str) -> Option<&Value> {
        let mut values = self.values.iter();
        values.find(|(name, _)| name == key).map(|(_, value)| value)
    }

    pub fn number(&self, key: &str) -> Option<u64> {
        match self.value(key)? {
            Value::Number(number) => Some(*number),
            _ => None,
        }
    }

    pub fn text(&self, key: &str) -> Option<&str> {
        match self.value(key)? {
            Value::Text(text) => Some(text),
            _ => None,
        }
    }

    pub fn list(&self, key: &str) -> &[Value] {
        match self.value(key) {
            Some(Value::List(items)) => items,
            _ => &[],
        }
    }

    /// Whether the list of flags at `key` has `flag`.
    pub fn has(&self, key: &str, flag: &str) -> bool {
        let mut flags = self.list(key).iter();
        flags.any(|item| matches!(item, Value::Text(text) if text == flag))
    }

    pub fn section(&self, key: &str) -> Option<&Self> {
        let mut sections = self.sections.iter();
        sections
            .find(|(name, _)| name == key)
            .map(|(_, section)| section)
    }
}

fn wrong(what: &str) -> ArchiveError {
    bad(&format!("the description of the volume group {what}"))
}

struct Parser<'a> {
    rest: &'a str,
}

impl<'a> Parser<'a> {
    /// Go to the next item. A comment ends with its line.
    fn next(&mut self) -> Option<char> {
        loop {
            self.rest = self.rest.trim_start_matches([' ', '\t', '\r', '\n', '\0']);
            if !self.rest.starts_with('#') {
                return self.rest.chars().next();
            }
            self.rest = self.rest.split_once('\n').map_or("", |(_, rest)| rest);
        }
    }

    fn take(&mut self, wanted: char) -> bool {
        let found = self.next() == Some(wanted);
        if found {
            self.rest = &self.rest[wanted.len_utf8()..];
        }
        found
    }

    fn word(&mut self) -> Result<&'a str, ArchiveError> {
        let end = |c: char| c.is_whitespace() || "={}[],\"#".contains(c);
        let (word, rest) = self
            .rest
            .split_at(self.rest.find(end).unwrap_or(self.rest.len()));
        if word.is_empty() {
            return Err(wrong("lacks a name"));
        }
        self.rest = rest;
        Ok(word)
    }

    fn section(&mut self, depth: usize) -> Result<Section, ArchiveError> {
        if depth > DEEPEST {
            return Err(wrong("has too many sections in each other"));
        }
        let mut found = Section::default();
        while !matches!(self.next(), None | Some('}')) {
            let name = self.word()?.to_owned();
            if self.take('{') {
                let section = self.section(depth + 1)?;
                if !self.take('}') {
                    return Err(wrong("ends in a section"));
                }
                found.sections.push((name, section));
            } else if self.take('=') {
                let value = self.item(depth)?;
                found.values.push((name, value));
            } else {
                return Err(wrong("has a name without a value"));
            }
        }
        Ok(found)
    }

    fn item(&mut self, depth: usize) -> Result<Value, ArchiveError> {
        match self.next() {
            Some('"') => self.quoted().map(Value::Text),
            Some('[') if depth <= DEEPEST => {
                self.take('[');
                let mut items = Vec::new();
                while !self.take(']') {
                    items.push(self.item(depth + 1)?);
                    self.take(',');
                }
                Ok(Value::List(items))
            }
            _ => {
                let word = self.word()?;
                let number = word.parse().map(Value::Number);
                Ok(number.unwrap_or_else(|_| Value::Text(word.to_owned())))
            }
        }
    }

    fn quoted(&mut self) -> Result<String, ArchiveError> {
        let mut text = String::new();
        let mut chars = self.rest.char_indices().skip(1);
        while let Some((at, c)) = chars.next() {
            match c {
                '"' => {
                    self.rest = &self.rest[at + 1..];
                    return Ok(text);
                }
                '\\' => text.extend(chars.next().map(|(_, c)| c)),
                c => text.push(c),
            }
        }
        Err(wrong("ends in a text"))
    }
}

#[cfg(test)]
mod tests {
    use super::{Section, Value};

    #[test]
    fn a_description_has_sections_lists_and_comments() {
        let text = b"vg {\nid = \"a-b\" # who\nseqno = 5\nstatus = [\"READ\", \"WRITE\"]\nflags = []\n\
            stripes = [\n\"pv0\", 40\n]\ninner { a = 1 }\n}\n# end\ndescription = \"say \\\"x\\\"\"\n\0";
        let section = Section::parse(text).unwrap();
        assert_eq!(section.text("description"), Some("say \"x\""));
        let group = section.section("vg").unwrap();
        assert_eq!(group.text("id"), Some("a-b"));
        assert_eq!(group.number("seqno"), Some(5));
        assert!(group.has("status", "WRITE") && !group.has("flags", "WRITE"));
        let stripes = [Value::Text("pv0".into()), Value::Number(40)];
        assert_eq!(group.list("stripes"), stripes);
        assert_eq!(group.section("inner").unwrap().number("a"), Some(1));
    }

    #[test]
    fn a_description_that_is_cut_or_too_deep_is_refused() {
        let whole = "vg { a = [1, \"b\"] c { d = \"e\" } }";
        for end in 1..whole.len() - 1 {
            assert!(Section::parse(&whole.as_bytes()[..end]).is_err(), "{end}");
        }
        assert!(Section::parse("a { ".repeat(100_000).as_bytes()).is_err());
        let lists = format!("a = {}", "[".repeat(100_000));
        assert!(Section::parse(lists.as_bytes()).is_err());
        assert!(Section::parse(b"a = 1 }").is_err());
    }
}
