//! The folder tree a projection shows for an archive: names that Windows
//! can hold, one name per folder regardless of case, and what was changed
//! or left out. Portable, so the rules are tested on every system.

use std::collections::HashMap;

use arcforge_core::archive::{ArchiveEntry, ArchiveSnapshot, EntryId, EntryKind, EntryLink};
use serde_json::{Value, json};

/// 100-ns intervals between 1601-01-01 and 1970-01-01.
const FILETIME_UNIX_EPOCH: i64 = 116_444_736_000_000_000;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Kind {
    Folder,
    File,
}

#[derive(Clone, Debug)]
pub struct Node {
    /// The name the projection shows, valid on Windows.
    pub name: String,
    pub kind: Kind,
    pub size: u64,
    /// FILETIME ticks, 0 when the archive records no time.
    pub modified: i64,
    /// The archive entry whose data this file has.
    pub entry: Option<EntryId>,
    pub encrypted: bool,
    pub parent: usize,
    pub children: Vec<usize>,
}

#[derive(Debug, Default)]
pub struct Report {
    /// (archive path, shown path, reason)
    pub renamed: Vec<(String, String, &'static str)>,
    /// (archive path, reason)
    pub left_out: Vec<(String, &'static str)>,
}

#[derive(Debug)]
pub struct Tree {
    pub nodes: Vec<Node>,
    /// (parent, folded name) to child, for lookups that ignore case as
    /// Windows does.
    index: HashMap<(usize, String), usize>,
    pub report: Report,
}

pub const ROOT: usize = 0;

impl Tree {
    pub fn from_snapshot(snapshot: &ArchiveSnapshot) -> Self {
        Self::from_entries(snapshot.entries.iter())
    }

    pub fn from_entries<'a>(entries: impl Iterator<Item = &'a ArchiveEntry>) -> Self {
        let mut tree = Self {
            nodes: vec![Node {
                name: String::new(),
                kind: Kind::Folder,
                size: 0,
                modified: 0,
                entry: None,
                encrypted: false,
                parent: ROOT,
                children: Vec::new(),
            }],
            index: HashMap::new(),
            report: Report::default(),
        };
        for entry in entries {
            tree.add(entry);
        }
        tree
    }

    fn add(&mut self, entry: &ArchiveEntry) {
        let path = entry.name.display.clone();
        let kind = match entry.kind {
            EntryKind::File => Kind::File,
            EntryKind::Directory => Kind::Folder,
            EntryKind::Symlink => {
                // A link becomes neither a reparse point nor a file: a
                // projection that followed it could show files outside
                // the archive.
                self.report.left_out.push((path, "symbolic link"));
                return;
            }
            EntryKind::Special => {
                self.report.left_out.push((path, "device, FIFO or socket"));
                return;
            }
        };
        if let Some(EntryLink::Symbolic { .. }) = entry.link {
            self.report.left_out.push((path, "symbolic link"));
            return;
        }
        let raw: Vec<&str> = path
            .split(['/'])
            .filter(|part| !part.is_empty() && *part != ".")
            .collect();
        if raw.is_empty() {
            self.report.left_out.push((path, "empty name"));
            return;
        }
        let mut parent = ROOT;
        let mut shown = Vec::with_capacity(raw.len());
        let mut reasons = Vec::new();
        if path.starts_with('/') {
            reasons.push("absolute path, shown under the root");
        }
        for (depth, part) in raw.iter().enumerate() {
            let last = depth + 1 == raw.len();
            let (name, reason) = safe_component(part);
            if let Some(reason) = reason {
                reasons.push(reason);
            }
            let want = if last { kind } else { Kind::Folder };
            let key = (parent, fold(&name));
            match self.index.get(&key).copied() {
                Some(existing)
                    if self.nodes[existing].kind == Kind::Folder && want == Kind::Folder =>
                {
                    if self.nodes[existing].name != name {
                        reasons.push("folder names that differ only in case are merged");
                    }
                    if last {
                        self.set_meta(existing, entry);
                    }
                    shown.push(self.nodes[existing].name.clone());
                    parent = existing;
                }
                Some(_) => {
                    // A file, or a file and a folder, with a name Windows
                    // sees as the same: the later one gets a number.
                    let unique = self.unique_name(parent, &name);
                    reasons.push("same name as an earlier entry, ignoring case");
                    let node = self.push(parent, unique.clone(), want);
                    if last {
                        self.set_meta(node, entry);
                    }
                    shown.push(unique);
                    parent = node;
                }
                None => {
                    let node = self.push(parent, name.clone(), want);
                    if last {
                        self.set_meta(node, entry);
                    }
                    shown.push(name);
                    parent = node;
                }
            }
        }
        let shown = shown.join("/");
        if !reasons.is_empty() {
            let original = raw.join("/");
            for reason in reasons {
                self.report
                    .renamed
                    .push((original.clone(), shown.clone(), reason));
            }
        }
    }

    fn push(&mut self, parent: usize, name: String, kind: Kind) -> usize {
        let id = self.nodes.len();
        self.index.insert((parent, fold(&name)), id);
        self.nodes.push(Node {
            name,
            kind,
            size: 0,
            modified: 0,
            entry: None,
            encrypted: false,
            parent,
            children: Vec::new(),
        });
        self.nodes[parent].children.push(id);
        id
    }

    fn set_meta(&mut self, node: usize, entry: &ArchiveEntry) {
        let target = &mut self.nodes[node];
        target.modified = filetime(entry);
        if target.kind == Kind::File {
            target.size = entry.size;
            target.entry = Some(entry.id);
            target.encrypted = entry.encrypted;
        }
    }

    fn unique_name(&self, parent: usize, name: &str) -> String {
        let (stem, extension) = match name.rfind('.') {
            Some(dot) if dot > 0 => (&name[..dot], &name[dot..]),
            _ => (name, ""),
        };
        (2..)
            .map(|n| format!("{stem} ({n}){extension}"))
            .find(|candidate| !self.index.contains_key(&(parent, fold(candidate))))
            .expect("some number is free")
    }

    /// The child of `parent` called `name`, ignoring case.
    pub fn child(&self, parent: usize, name: &str) -> Option<usize> {
        self.index.get(&(parent, fold(name))).copied()
    }

    /// The node at a path relative to the root, `\` or `/` between names.
    pub fn lookup(&self, relative: &str) -> Option<usize> {
        relative
            .split(['\\', '/'])
            .filter(|part| !part.is_empty())
            .try_fold(ROOT, |node, part| self.child(node, part))
    }

    /// The path of `node` relative to the root, with `\` between names.
    pub fn path(&self, mut node: usize) -> String {
        let mut parts = Vec::new();
        while node != ROOT {
            parts.push(self.nodes[node].name.as_str());
            node = self.nodes[node].parent;
        }
        parts.reverse();
        parts.join("\\")
    }

    pub fn files(&self) -> usize {
        self.nodes
            .iter()
            .filter(|node| node.kind == Kind::File)
            .count()
    }

    pub fn summary(&self) -> Value {
        let renamed: Vec<Value> = self
            .report
            .renamed
            .iter()
            .take(200)
            .map(|(from, to, why)| json!({"archive": from, "shown": to, "reason": why}))
            .collect();
        let left_out: Vec<Value> = self
            .report
            .left_out
            .iter()
            .take(200)
            .map(|(path, why)| json!({"archive": path, "reason": why}))
            .collect();
        json!({
            "nodes": self.nodes.len() - 1,
            "files": self.files(),
            "folders": self.nodes.len() - 1 - self.files(),
            "renamed": renamed,
            "left_out": left_out,
        })
    }
}

fn filetime(entry: &ArchiveEntry) -> i64 {
    let time = entry.modified_time;
    time.utc_seconds
        .or(time.dos_seconds)
        .and_then(|seconds| seconds.checked_mul(10_000_000))
        .and_then(|ticks| ticks.checked_add(FILETIME_UNIX_EPOCH))
        .filter(|ticks| *ticks > 0)
        .unwrap_or(0)
}

/// Fold a name as NTFS compares names: each UTF-16 unit to its simple
/// uppercase form, no Unicode normalization. `char::to_uppercase` with
/// more than one result (`ß`) keeps the character, as NTFS does.
pub fn fold(name: &str) -> String {
    name.chars()
        .map(|c| {
            let mut upper = c.to_uppercase();
            match (upper.next(), upper.next()) {
                (Some(single), None) => single,
                _ => c,
            }
        })
        .collect()
}

const RESERVED: [&str; 4] = ["CON", "PRN", "AUX", "NUL"];

fn reserved(base: &str) -> bool {
    let upper = base.to_ascii_uppercase();
    let upper = upper.trim_end_matches([' ', '.']);
    if RESERVED.contains(&upper) || upper == "CONIN$" || upper == "CONOUT$" {
        return true;
    }
    let digits = ['1', '2', '3', '4', '5', '6', '7', '8', '9', '¹', '²', '³'];
    for prefix in ["COM", "LPT"] {
        if let Some(rest) = upper.strip_prefix(prefix) {
            let mut chars = rest.chars();
            if let (Some(digit), None) = (chars.next(), chars.next())
                && digits.contains(&digit)
            {
                return true;
            }
        }
    }
    false
}

/// A name Windows accepts for one archive path component, and why it had
/// to change. Characters Windows refuses become their full-width forms or
/// control pictures, so the name stays readable and no two refused
/// characters map to the same one.
pub fn safe_component(part: &str) -> (String, Option<&'static str>) {
    if part == ".." {
        return ("．．".into(), Some("parent folder name"));
    }
    let mut reason = None;
    let mut name: String = part
        .chars()
        .map(|c| {
            let mapped = match c {
                '<' => '＜',
                '>' => '＞',
                ':' => '：',
                '"' => '＂',
                '\\' => '＼',
                '|' => '｜',
                '?' => '？',
                '*' => '＊',
                c if (c as u32) < 0x20 => char::from_u32(0x2400 + c as u32).unwrap_or('�'),
                c => c,
            };
            if mapped != c {
                reason = Some("character Windows refuses in a name");
            }
            mapped
        })
        .collect();
    if name.ends_with(['.', ' ']) {
        let trimmed = name.trim_end_matches(['.', ' ']).len();
        let tail: String = name[trimmed..]
            .chars()
            .map(|c| if c == '.' { '．' } else { '␠' })
            .collect();
        name.truncate(trimmed);
        name.push_str(&tail);
        reason = Some("trailing dot or space");
    }
    let base_end = name.find('.').unwrap_or(name.len());
    if reserved(&name[..base_end]) {
        name.insert(base_end, '_');
        reason = Some("reserved device name");
    }
    if name.encode_utf16().count() > 255 {
        let mut cut = String::new();
        for c in name.chars() {
            if cut.encode_utf16().count() + c.len_utf16() > 250 {
                break;
            }
            cut.push(c);
        }
        cut.push_str("~1");
        name = cut;
        reason = Some("longer than 255 UTF-16 units");
    }
    (name, reason)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn refused_characters_are_replaced_one_to_one() {
        assert_eq!(safe_component("a:b?.txt").0, "a：b？.txt");
        assert_eq!(safe_component("tab\there").0, "tab␉here");
        assert_eq!(safe_component("x\\y").0, "x＼y");
        assert_eq!(safe_component("ok.txt"), ("ok.txt".into(), None));
    }

    #[test]
    fn device_names_and_trailing_dots_change() {
        assert_eq!(safe_component("CON.txt").0, "CON_.txt");
        assert_eq!(safe_component("lpt1").0, "lpt1_");
        assert_eq!(safe_component("com10").0, "com10");
        assert_eq!(safe_component("name.").0, "name．");
        assert_eq!(safe_component("name ").0, "name␠");
        assert_eq!(safe_component("..").0, "．．");
    }

    #[test]
    fn long_names_are_cut() {
        let long = "x".repeat(300);
        let (name, reason) = safe_component(&long);
        assert!(name.encode_utf16().count() <= 255);
        assert!(reason.is_some());
    }

    #[test]
    fn folding_matches_ntfs_for_sharp_s() {
        assert_eq!(fold("straße"), "STRAßE");
        assert_eq!(fold("Ärger"), "ÄRGER");
    }
}
