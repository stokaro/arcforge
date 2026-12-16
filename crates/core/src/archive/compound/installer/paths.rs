//! Resolve static target names and the source of each file without
//! evaluating properties, feature conditions, actions or transforms.
use std::collections::{BTreeMap, BTreeSet};

use super::database::{Row, Tables};
use super::{Context, invalid, unsupported};
use crate::archive::ArchiveError;
use crate::archive::source::validate_sidecar_name;

#[derive(Debug)]
pub(super) enum Location {
    Cabinet(String),
    Loose(String),
    Unavailable(String),
}

#[derive(Debug)]
pub(super) struct File {
    pub key: String,
    pub path: String,
    pub size: u64,
    pub source: Location,
}

fn text<'a>(row: &'a Row, column: &str) -> Result<&'a str, ArchiveError> {
    row.get(column)
        .and_then(|v| v.as_str())
        .filter(|v| !v.is_empty())
        .ok_or_else(|| invalid(&format!("missing text in {column}")))
}

fn optional<'a>(row: &'a Row, column: &str) -> Result<Option<&'a str>, ArchiveError> {
    if row.get(column).is_some_and(|v| v.is_null()) {
        Ok(None)
    } else {
        text(row, column).map(Some)
    }
}

fn number(row: &Row, column: &str) -> Result<u32, ArchiveError> {
    row.get(column)
        .and_then(|v| v.as_u64())
        .and_then(|n| u32::try_from(n).ok())
        .ok_or_else(|| invalid(&format!("invalid number in {column}")))
}

fn rows<'a>(tables: &'a Tables, table: &str) -> Result<&'a [Row], ArchiveError> {
    tables
        .get(table)
        .map(Vec::as_slice)
        .ok_or_else(|| invalid(&format!("missing {table} table")))
}

fn leaf(name: &str) -> Result<&str, ArchiveError> {
    validate_sidecar_name(name).map_err(|why| invalid(&format!("unsafe installer name: {why}")))?;
    Ok(name)
}

/// The target always uses the long name. The source may use the short
/// one, independently of the leaf name in the cabinet (the File key).
fn choose(name: &str, short: bool) -> Result<&str, ArchiveError> {
    if let Some((a, b)) = name.split_once('|') {
        if b.contains('|') {
            return Err(invalid("multiple long names"));
        }
        leaf(a)?;
        leaf(b)?;
        Ok(if short { a } else { b })
    } else {
        leaf(name)
    }
}

struct Directory<'a> {
    parent: Option<&'a str>,
    target: Option<&'a str>,
    source_folder: bool,
}

fn directories(tables: &Tables) -> Result<BTreeMap<&str, Directory<'_>>, ArchiveError> {
    let mut result = BTreeMap::new();
    for row in rows(tables, "Directory")? {
        let id = text(row, "Directory")?;
        let parent = optional(row, "Directory_Parent")?;
        let name = text(row, "DefaultDir")?;
        let (target, source) = name.split_once(':').unwrap_or((name, name));
        let root = id == "TARGETDIR" && parent.is_none();
        if parent.is_none() && !root {
            return Err(unsupported("a directory root other than TARGETDIR"));
        }
        let target = if target == "." || root {
            None
        } else {
            Some(choose(target, false)?)
        };
        let source_folder = !root && source != ".";
        if source_folder {
            choose(source, false)?;
        }
        if result
            .insert(
                id,
                Directory {
                    parent,
                    target,
                    source_folder,
                },
            )
            .is_some()
        {
            return Err(invalid("duplicate Directory key"));
        }
    }
    Ok(result)
}

fn folder(
    cx: &Context<'_>,
    dirs: &BTreeMap<&str, Directory<'_>>,
    start: &str,
) -> Result<(String, bool), ArchiveError> {
    let mut next = Some(start);
    let mut seen = BTreeSet::new();
    let mut target = Vec::new();
    let mut source_folder = false;
    while let Some(id) = next {
        cx.check()?;
        if !seen.insert(id) {
            return Err(invalid("cycle in Directory_Parent"));
        }
        if seen.len() > 256 {
            return Err(ArchiveError::LimitExceeded(
                "installer directory depth".into(),
            ));
        }
        let dir = dirs
            .get(id)
            .ok_or_else(|| invalid("missing Directory row"))?;
        if let Some(component) = dir.target {
            target.push(component);
        }
        source_folder |= dir.source_folder;
        next = dir.parent;
    }
    target.reverse();
    let mut joined = String::from("Files/");
    for part in target {
        joined.push_str(part);
        joined.push('/');
    }
    Ok((joined, source_folder))
}

struct Disk<'a> {
    last: u32,
    cab: Option<&'a str>,
}

fn media(tables: &Tables) -> Result<Vec<Disk<'_>>, ArchiveError> {
    if tables.contains_key("ModuleSignature") {
        if rows(tables, "ModuleSignature")?.len() != 1
            || tables.get("Media").is_some_and(|t| !t.is_empty())
        {
            return Err(unsupported("ambiguous merge module media"));
        }
        return Ok(vec![Disk {
            last: u32::MAX,
            cab: Some("#MergeModule.CABinet"),
        }]);
    }
    let mut disks = BTreeMap::new();
    for row in rows(tables, "Media")? {
        let id = number(row, "DiskId")?;
        let last = number(row, "LastSequence")?;
        let cab = optional(row, "Cabinet")?;
        if let Some(name) = cab {
            leaf(name.strip_prefix('#').unwrap_or(name))?;
        }
        if id == 0 || disks.insert(id, Disk { last, cab }).is_some() {
            return Err(invalid("invalid or duplicate Media disk ID"));
        }
    }
    let ordered: Vec<_> = disks.into_values().collect();
    if ordered.windows(2).any(|p| p[0].last > p[1].last) {
        return Err(invalid("out-of-order Media sequences"));
    }
    Ok(ordered)
}

pub(super) fn files(
    cx: &mut Context<'_>,
    tables: &Tables,
    flags: u32,
) -> Result<Vec<File>, ArchiveError> {
    let files = rows(tables, "File")?;
    if files.is_empty() {
        return Ok(Vec::new());
    }
    if flags & 4 != 0 {
        return Err(unsupported("administrative installation source image"));
    }
    let dirs = directories(tables)?;
    let mut components = BTreeMap::new();
    for row in rows(tables, "Component")? {
        let key = text(row, "Component")?;
        let parent = text(row, "Directory_")?;
        if !dirs.contains_key(parent) || components.insert(key, parent).is_some() {
            return Err(invalid("missing Directory or duplicate Component"));
        }
    }
    let media = media(tables)?;
    let module = tables.contains_key("ModuleSignature");
    let mut result = BTreeMap::new();
    let mut ids = BTreeSet::new();
    for row in files {
        cx.check()?;
        let key = text(row, "File")?;
        if key.len() > 255 || !key.is_ascii() {
            return Err(unsupported("non-ASCII or long File identifier"));
        }
        if !ids.insert(key) {
            return Err(invalid("duplicate File key"));
        }
        let component = text(row, "Component_")?;
        let start = components
            .get(component)
            .ok_or_else(|| invalid("File refers to a missing Component"))?;
        let (mut path, source_folder) = folder(cx, &dirs, start)?;
        let name = text(row, "FileName")?;
        path.push_str(choose(name, false)?);
        if path.len() > 16 * 1024 {
            return Err(ArchiveError::LimitExceeded("installer target path".into()));
        }
        cx.charge((path.len() + key.len() + 512) as u64)?;
        let size = u64::from(number(row, "FileSize")?);
        let seq = number(row, "Sequence")?;
        let disk = media
            .get(media.partition_point(|d| d.last < seq))
            .ok_or_else(|| invalid("File sequence has no Media row"))?;
        let attributes = if row.get("Attributes").is_some_and(|a| a.is_null()) {
            0
        } else {
            number(row, "Attributes")?
        };
        let compressed = match attributes & 0x6000 {
            0x4000 => true,
            0x2000 => false,
            0 => flags & 2 != 0 || module,
            _ => return Err(invalid("conflicting compression flags in File")),
        };
        let source = if compressed {
            Location::Cabinet(
                disk.cab
                    .ok_or_else(|| invalid("compressed file has no cabinet"))?
                    .to_owned(),
            )
        } else if source_folder {
            Location::Unavailable(
                "Loose files in source subfolders cannot be resolved by a plain sibling name."
                    .into(),
            )
        } else {
            Location::Loose(choose(name, flags & 1 != 0)?.to_owned())
        };
        let file = File {
            path,
            key: key.to_owned(),
            size,
            source,
        };
        if seq == 0 || result.insert(seq, file).is_some() {
            return Err(invalid("invalid or duplicate File sequence"));
        }
    }
    Ok(result.into_values().collect())
}
