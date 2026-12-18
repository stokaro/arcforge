//! Valve VPK versions 1 and 2. `name_dir.vpk` holds the index; the data is in
//! `name_000.vpk` and so on, in the index file itself, or partly in both.

use std::collections::BTreeMap;

use crate::{Body, Check, Entry, Error, Fields, Files, Limits, Result, bad};

/// Data that follows the tree in the index file.
const HERE: u16 = 0x7FFF;

pub fn open(files: &mut Files, limits: &Limits) -> Result<(String, Vec<Entry>, Vec<String>)> {
    let header = files.bytes(0, 4, 8, 8)?;
    let mut fields = Fields::new(&header);
    let (version, tree_len) = (fields.u32()?, fields.u32()? as u64);
    let start = match version {
        1 => 12,
        2 => 28,
        _ => return Err(Error::Unsupported(format!("VPK version {version}"))),
    };
    let tree = files.bytes(0, start, tree_len, limits.metadata)?;
    let data = start + tree_len;
    let mut fields = Fields::new(&tree);
    let (mut out, mut parts, mut missing) = (Vec::new(), BTreeMap::new(), Vec::new());
    let stem = files
        .path
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("")
        .to_owned();
    loop {
        let ext = fields.text()?;
        if ext.is_empty() {
            break;
        }
        loop {
            let folder = fields.text()?;
            if folder.is_empty() {
                break;
            }
            loop {
                let name = fields.text()?;
                if name.is_empty() {
                    break;
                }
                let crc = fields.u32()?;
                let preload = fields.u16()? as usize;
                let (part, at, len) = (fields.u16()?, fields.u32()? as u64, fields.u32()? as u64);
                if fields.u16()? != 0xFFFF {
                    return bad("an index entry has no end mark");
                }
                let head = fields.take(preload)?.to_vec();
                let size = Some(preload as u64 + len);
                // " " stands for "none" in both places.
                let name = if ext == " " {
                    name
                } else {
                    format!("{name}.{ext}")
                };
                let name = if folder == " " {
                    name
                } else {
                    format!("{folder}/{name}")
                };
                let file = if part == HERE || len == 0 {
                    Some(0)
                } else {
                    resolve(files, &stem, part, &mut parts, &mut missing)?
                };
                let body = match file {
                    Some(file) => {
                        let at = if file == 0 { data + at } else { at };
                        if len > 0 {
                            files.range(file, at, len)?;
                        }
                        Body::Plain {
                            head,
                            parts: if len > 0 {
                                vec![(file, at, len)]
                            } else {
                                Vec::new()
                            },
                        }
                    }
                    None => Body::Refused("its numbered VPK file is missing"),
                };
                out.push(Entry {
                    name: Some(name),
                    size,
                    check: Check::Crc32(crc),
                    body,
                });
                if out.len() > limits.entries {
                    return Err(Error::Limit("entries"));
                }
            }
        }
    }
    Ok((format!("Valve VPK {version}"), out, missing))
}

/// The numbered file, opened once. A missing one leaves its entries listed.
fn resolve(
    files: &mut Files,
    stem: &str,
    part: u16,
    parts: &mut BTreeMap<u16, Option<usize>>,
    missing: &mut Vec<String>,
) -> Result<Option<usize>> {
    if let Some(found) = parts.get(&part) {
        return Ok(*found);
    }
    let base = stem.strip_suffix("_dir").unwrap_or(stem);
    let name = format!("{base}_{part:03}.vpk");
    let found = match files.sidecar(&name) {
        Ok(file) => Some(file),
        Err(Error::MissingSidecar(name)) => {
            missing.push(format!("missing sidecar: {name}"));
            None
        }
        Err(error) => return Err(error),
    };
    parts.insert(part, found);
    Ok(found)
}
