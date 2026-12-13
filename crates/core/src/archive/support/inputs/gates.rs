//! Finding a test in Rust source, and whatever keeps it from running on
//! some target: an `ignore` or `cfg` on the function, on a module around
//! it, on the declaration of its file or at the top of a file.
//!
//! The text is read with comments, strings and character literals blanked
//! out, so braces and attributes are found only where they are code.

use std::collections::BTreeSet;
use std::fs;
use std::ops::Range;
use std::path::{Path, PathBuf};

/// One source file, as it is and with everything that is not code blanked
/// out byte for byte, so that offsets are the same in both.
struct Code {
    text: String,
    blank: String,
}

/// Where an item is: the start of its attributes, and the headers of the
/// blocks around it, outermost first.
struct Place {
    start: usize,
    around: Vec<Range<usize>>,
}

impl Code {
    fn new(text: String) -> Self {
        let blank = blanked(&text);
        Self { text, blank }
    }

    /// Where `keyword name` is declared and followed by one of `next`.
    fn declarations(&self, keyword: &str, name: &str, next: &[char]) -> Vec<usize> {
        self.blank
            .match_indices(keyword)
            .filter(|&(at, _)| !self.blank[..at].ends_with(is_word))
            .filter(|&(at, _)| {
                let rest = &self.blank[at + keyword.len()..];
                rest.starts_with(char::is_whitespace)
                    && rest
                        .trim_start()
                        .strip_prefix(name)
                        .is_some_and(|rest| rest.trim_start().starts_with(next))
            })
            .map(|(at, _)| at)
            .collect()
    }

    fn place(&self, at: usize) -> Place {
        let mut around = Vec::new();
        let mut start = 0;
        // A `;` inside brackets, as in `[u8; 4]`, ends no item.
        let mut depth = 0_usize;
        let mut depths = Vec::new();
        for (offset, byte) in self.blank.bytes().enumerate().take(at) {
            match byte {
                b'(' | b'[' => depth += 1,
                b')' | b']' => depth = depth.saturating_sub(1),
                b'{' => {
                    around.push(start..offset);
                    depths.push(std::mem::take(&mut depth));
                    start = offset + 1;
                }
                b'}' => {
                    around.pop();
                    depth = depths.pop().unwrap_or(0);
                    start = offset + 1;
                }
                b';' if depth == 0 => start = offset + 1,
                _ => {}
            }
        }
        Place { start, around }
    }

    /// The attributes in `range`, `#[…]` and `#![…]`.
    fn attributes(&self, range: Range<usize>) -> Vec<Range<usize>> {
        let mut found = Vec::new();
        let mut at = range.start;
        while let Some(hash) = self.blank[at..range.end].find('#') {
            let start = at + hash;
            at = start + 1;
            let rest = &self.blank[at..range.end];
            let body = rest.trim_start_matches('!').trim_start();
            if !body.starts_with('[') {
                continue;
            }
            let mut depth = 0_usize;
            for (offset, byte) in rest.bytes().enumerate() {
                match byte {
                    b'[' => depth += 1,
                    b']' => depth = depth.saturating_sub(1),
                    _ => continue,
                }
                if depth == 0 {
                    at += offset + 1;
                    found.push(start..at);
                    break;
                }
            }
        }
        found
    }

    /// An attribute without its whitespace and the text of its strings.
    fn compact(&self, attribute: &Range<usize>) -> String {
        self.blank[attribute.clone()].split_whitespace().collect()
    }

    /// The first attribute in `range` that some target may read as "not
    /// here". `#[cfg(test)]` holds wherever a test runs, and a `cfg_attr`
    /// that only changes a lint keeps nothing from running.
    fn gate(&self, range: Range<usize>) -> Option<String> {
        self.attributes(range)
            .iter()
            .find(|attribute| {
                let compact = self.compact(attribute);
                let name = compact.trim_start_matches(['#', '!', '[']);
                name.strip_prefix("cfg_attr(")
                    .is_some_and(|rest| !only_lints(rest))
                    || (name.starts_with("cfg(") && name != "cfg(test)]")
                    || ["ignore]", "ignore="]
                        .iter()
                        .any(|ignore| name.starts_with(ignore))
            })
            .map(|attribute| {
                let words = self.text[attribute.clone()].split_whitespace();
                words
                    .collect::<Vec<_>>()
                    .join(" ")
                    .replace("( ", "(")
                    .replace(", )", ")")
            })
    }

    /// The gate of the item at `at`: its own, that of a block around it, or
    /// an inner `#![cfg(…)]`.
    fn gate_at(&self, at: usize) -> Option<String> {
        let place = self.place(at);
        place
            .around
            .into_iter()
            .chain(std::iter::once(place.start..at))
            .find_map(|range| self.gate(range))
            .or_else(|| {
                self.attributes(0..self.blank.len())
                    .into_iter()
                    .filter(|attribute| self.blank[attribute.start + 1..].starts_with('!'))
                    .find_map(|attribute| self.gate(attribute))
            })
    }

    /// The end of the block that opens first at or after `at`.
    fn block_end(&self, at: usize) -> Option<usize> {
        let mut depth = 0_usize;
        for (offset, byte) in self.blank.bytes().enumerate().skip(at) {
            match byte {
                b'{' => depth += 1,
                b'}' => {
                    depth = depth.checked_sub(1)?;
                    if depth == 0 {
                        return Some(offset + 1);
                    }
                }
                _ => {}
            }
        }
        None
    }
}

/// Whether the attributes that a compact `cfg_attr(` applies, after its
/// condition, are all lint levels.
fn only_lints(rest: &str) -> bool {
    let mut depth = 0_usize;
    let mut parts = Vec::new();
    let mut start = 0;
    for (offset, byte) in rest.bytes().enumerate() {
        match byte {
            b'(' | b'[' => depth += 1,
            b')' | b']' if depth == 0 => {
                parts.push(&rest[start..offset]);
                break;
            }
            b')' | b']' => depth -= 1,
            b',' if depth == 0 => {
                parts.push(&rest[start..offset]);
                start = offset + 1;
            }
            _ => {}
        }
    }
    let attributes: Vec<_> = parts
        .into_iter()
        .skip(1)
        .filter(|part| !part.is_empty())
        .collect();
    !attributes.is_empty()
        && attributes.iter().all(|attribute| {
            ["allow(", "expect(", "warn(", "deny("]
                .iter()
                .any(|lint| attribute.starts_with(lint))
        })
}

fn is_word(character: char) -> bool {
    character.is_alphanumeric() || character == '_'
}

/// The text of the test `function` in the file `path`: its attributes, doc
/// comment and body, or why it is no evidence for every target.
pub(super) fn test_source(root: &Path, path: &str, function: &str) -> Result<String, String> {
    let code = read(root, Path::new(path))?;
    let found = code.declarations("fn", function, &['(', '<']);
    let [at] = found[..] else {
        return Err(format!("{} functions of that name", found.len()));
    };
    let attributes = code.attributes(code.place(at).start..at);
    if !attributes
        .iter()
        .any(|attribute| code.compact(attribute) == "#[test]")
    {
        return Err("not a #[test] function".into());
    }
    let gate = match code.gate_at(at) {
        Some(gate) => Some(gate),
        None => file_gate(root, Path::new(path))?,
    };
    if let Some(gate) = gate {
        return Err(format!("{gate} keeps it from running on every target"));
    }
    let end = code.block_end(at).ok_or("no end of the function")?;
    // From the line of the first attribute, or of the doc comment above it.
    let line_start = |at: usize| code.text[..at].rfind('\n').map_or(0, |newline| newline + 1);
    let mut start = line_start(attributes[0].start);
    while start > 0 {
        let above = line_start(start - 1);
        if !code.text[above..start].trim_start().starts_with("///") {
            break;
        }
        start = above;
    }
    Ok(code.text[start..end].to_owned())
}

fn read(root: &Path, path: &Path) -> Result<Code, String> {
    let text = fs::read_to_string(root.join(path))
        .map_err(|error| format!("{}: {error}", path.display()))?;
    Ok(Code::new(text.replace("\r\n", "\n")))
}

/// Whether Cargo compiles the file by itself: a package's `src/lib.rs` or
/// `src/main.rs`, or a file in its `tests` folder.
fn is_crate_root(path: &Path) -> bool {
    let folder = path.parent().unwrap_or(Path::new(""));
    let name = path.file_name().and_then(|name| name.to_str());
    if folder.ends_with("src") {
        return matches!(name, Some("lib.rs" | "main.rs"));
    }
    folder.ends_with("tests") && !folder.iter().any(|part| part == "src")
}

/// The gate on the module declarations that lead to the file `path`. A
/// file no declaration leads to is not compiled at all.
fn file_gate(root: &Path, path: &Path) -> Result<Option<String>, String> {
    let mut path = path.to_path_buf();
    let mut seen = BTreeSet::new();
    while !is_crate_root(&path) {
        if !seen.insert(path.clone()) {
            return Err(format!(
                "{}: its modules declare each other",
                path.display()
            ));
        }
        let declared = declarations_of(root, &path)?;
        // One declaration without a gate is enough.
        match declared.iter().find(|(_, gate)| gate.is_none()) {
            Some((parent, _)) => path = parent.clone(),
            None => {
                return match declared.into_iter().next() {
                    Some((_, gate)) => Ok(gate),
                    None => Err(format!("no module declares {}", path.display())),
                };
            }
        }
    }
    Ok(None)
}

/// The files that declare `path` as a module, each with the declaration's
/// gate. They are in the file's folder or the one above it. A declaration
/// inside an inline module is not followed, so its file counts as declared
/// by none.
fn declarations_of(root: &Path, path: &Path) -> Result<Vec<(PathBuf, Option<String>)>, String> {
    let folder = path.parent().unwrap_or(Path::new(""));
    let file_name = path
        .file_name()
        .unwrap_or_default()
        .to_string_lossy()
        .into_owned();
    let named_by_folder = file_name == "mod.rs";
    let module = if named_by_folder { folder } else { path }
        .file_stem()
        .unwrap_or_default()
        .to_string_lossy()
        .into_owned();
    let mut found = Vec::new();
    for folder in [Some(folder), folder.parent()].into_iter().flatten() {
        let Ok(files) = fs::read_dir(root.join(folder)) else {
            continue;
        };
        let mut files: Vec<PathBuf> = files
            .filter_map(|file| Some(folder.join(file.ok()?.file_name())))
            .filter(|file| file != path && file.extension().is_some_and(|end| end == "rs"))
            .collect();
        files.sort();
        for parent in files {
            let Ok(text) = fs::read_to_string(root.join(&parent)) else {
                continue;
            };
            if !text.contains(&format!("mod {module};")) && !text.contains(&file_name) {
                continue;
            }
            let code = Code::new(text.replace("\r\n", "\n"));
            for at in module_declarations(&code) {
                if declared_path(&code, &parent, at)
                    .iter()
                    .any(|file| file == path)
                {
                    found.push((parent.clone(), code.gate_at(at)));
                }
            }
        }
    }
    Ok(found)
}

/// Every `mod name;` outside an inline module.
fn module_declarations(code: &Code) -> Vec<usize> {
    code.blank
        .match_indices("mod")
        .filter(|&(at, _)| !code.blank[..at].ends_with(is_word))
        .filter(|&(at, _)| {
            let rest = &code.blank[at + 3..];
            rest.starts_with(char::is_whitespace)
                && rest
                    .trim_start()
                    .trim_start_matches(is_word)
                    .trim_start()
                    .starts_with(';')
        })
        .filter(|&(at, _)| code.place(at).around.is_empty())
        .map(|(at, _)| at)
        .collect()
}

/// The files `mod name;` at `at` in `parent` may mean: the one its `path`
/// attribute names, or `name.rs` and `name/mod.rs` in the module's folder.
fn declared_path(code: &Code, parent: &Path, at: usize) -> Vec<PathBuf> {
    let folder = parent.parent().unwrap_or(Path::new(""));
    let start = code.place(at).start;
    for attribute in code.attributes(start..at) {
        if code.compact(&attribute).starts_with("#[path=") {
            let value = code.text[attribute].split('"').nth(1).unwrap_or_default();
            return vec![folder.join(value)];
        }
    }
    let name: String = code.blank[at + 3..]
        .trim_start()
        .chars()
        .take_while(|&character| is_word(character))
        .collect();
    let own_folder = parent.ends_with("mod.rs") || is_crate_root(parent);
    let folder = if own_folder {
        folder.to_path_buf()
    } else {
        parent.with_extension("")
    };
    vec![
        folder.join(format!("{name}.rs")),
        folder.join(&name).join("mod.rs"),
    ]
}

/// `text` with comments, strings and character literals replaced by as
/// many spaces, line feeds kept.
fn blanked(text: &str) -> String {
    let bytes = text.as_bytes();
    let mut out = bytes.to_vec();
    let mut at = 0;
    while at < bytes.len() {
        let end = match bytes[at] {
            b'/' => comment_end(bytes, at),
            b'"' => Some(string_end(bytes, at)),
            b'r' => raw_string_end(text, at),
            b'\'' => character_end(text, at),
            _ => None,
        };
        let Some(end) = end else {
            at += 1;
            continue;
        };
        for byte in &mut out[at..end] {
            if *byte != b'\n' {
                *byte = b' ';
            }
        }
        at = end;
    }
    String::from_utf8(out).expect("whole characters are blanked")
}

fn comment_end(bytes: &[u8], at: usize) -> Option<usize> {
    match bytes.get(at + 1)? {
        b'/' => Some(
            bytes[at..]
                .iter()
                .position(|&byte| byte == b'\n')
                .map_or(bytes.len(), |length| at + length),
        ),
        b'*' => {
            // Block comments nest.
            let mut depth = 0_usize;
            let mut end = at;
            while end < bytes.len() {
                if bytes[end..].starts_with(b"/*") {
                    depth += 1;
                    end += 2;
                } else if bytes[end..].starts_with(b"*/") {
                    depth -= 1;
                    end += 2;
                    if depth == 0 {
                        return Some(end);
                    }
                } else {
                    end += 1;
                }
            }
            Some(bytes.len())
        }
        _ => None,
    }
}

fn string_end(bytes: &[u8], at: usize) -> usize {
    let mut end = at + 1;
    while end < bytes.len() {
        match bytes[end] {
            b'\\' => end += 2,
            b'"' => return end + 1,
            _ => end += 1,
        }
    }
    bytes.len()
}

/// `r"…"` and `r#"…"#`, also after a `b` or `c`; not a name that ends in r,
/// and not a raw identifier.
fn raw_string_end(text: &str, at: usize) -> Option<usize> {
    let before = text[..at].strip_suffix(['b', 'c']).unwrap_or(&text[..at]);
    if before.ends_with(is_word) {
        return None;
    }
    let rest = &text[at + 1..];
    let hashes = rest.len() - rest.trim_start_matches('#').len();
    let body = rest[hashes..].strip_prefix('"')?;
    let closing = format!("\"{}", "#".repeat(hashes));
    Some(body.find(&closing).map_or(text.len(), |length| {
        at + 1 + hashes + 1 + length + closing.len()
    }))
}

/// A character literal; a lifetime is code.
fn character_end(text: &str, at: usize) -> Option<usize> {
    let rest = &text[at + 1..];
    let first = rest.chars().next()?;
    if first == '\\' {
        // The character after the backslash may be a quote.
        let skip = 1 + rest[1..].chars().next()?.len_utf8();
        return rest[skip..]
            .find('\'')
            .map(|length| at + 1 + skip + length + 1);
    }
    let after = first.len_utf8();
    rest[after..]
        .starts_with('\'')
        .then_some(at + 1 + after + 1)
}
