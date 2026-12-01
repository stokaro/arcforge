use std::io::Write as _;
use std::os::unix::ffi::OsStrExt as _;
use std::path::Path;

use sha2::{Digest, Sha256};

use super::MENU_PROTOCOL;

const TEMPLATE: &[u8] = include_bytes!(concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../../integrations/midnight-commander/extract.menu"
));
const BEGIN: &[u8] = b"# BEGIN ArcForge F2 ";
const END: &[u8] = b"# END ArcForge F2\n";
const TITLE: &[u8] = b"Extract with ArcForge";
const CONFLICT: &str = "the ArcForge-owned menu block was modified; restore it from an ArcForge backup or remove the block manually";

pub(super) enum Edit {
    None,
    Write(Vec<u8>),
    Remove,
}

pub(super) fn plan(
    existing: Option<&[u8]>,
    fallback: &[u8],
    executable: Option<&Path>,
) -> Result<Edit, String> {
    let active = existing.unwrap_or(fallback);
    if executable.is_some() && active.contains(&0) {
        return Err(
            "the active menu has a NUL byte; fix the menu before installing ArcForge".into(),
        );
    }
    let managed = if existing.is_some() {
        owned_block(active)?
    } else {
        if owned_block(active)?.is_some() {
            return Err("the fallback menu already contains an ArcForge-owned block".into());
        }
        None
    };
    match (managed, executable) {
        (None, None) => Ok(Edit::None),
        (Some(block), None) => {
            let remainder = block.without(active);
            if block.seed.is_some_and(|seed| seed == hash(&remainder)) {
                Ok(Edit::Remove)
            } else {
                Ok(Edit::Write(remainder))
            }
        }
        (managed, Some(executable)) => {
            let outside = managed
                .as_ref()
                .map_or_else(|| active.to_vec(), |block| block.without(active));
            let shortcut = choose_shortcut(&outside)?;
            let body = render_action(executable, shortcut)?;
            let written = if let Some(block) = managed {
                let mut written = active[..block.start].to_vec();
                append_block(&mut written, &body, block.seed, block.pad_from);
                written.extend_from_slice(&active[block.end..]);
                written
            } else {
                let seed = existing.is_none().then(|| hash(active));
                let mut written = active.to_vec();
                let pad_from =
                    (!written.is_empty() && !written.ends_with(b"\n")).then(|| hash(active));
                if pad_from.is_some() {
                    written.push(b'\n');
                }
                append_block(&mut written, &body, seed.as_deref(), pad_from.as_deref());
                written
            };
            if existing == Some(written.as_slice()) {
                Ok(Edit::None)
            } else {
                Ok(Edit::Write(written))
            }
        }
    }
}

struct Block<'a> {
    start: usize,
    end: usize,
    seed: Option<&'a str>,
    pad_from: Option<&'a str>,
}

impl Block<'_> {
    fn without(&self, bytes: &[u8]) -> Vec<u8> {
        // A later edit may have changed the prefix or may need its line separator.
        let drop_pad = self.end == bytes.len()
            && self.start > 0
            && self
                .pad_from
                .is_some_and(|prior| prior == hash(&bytes[..self.start - 1]));
        let mut outside = bytes[..self.start - usize::from(drop_pad)].to_vec();
        outside.extend_from_slice(&bytes[self.end..]);
        outside
    }
}

fn owned_block(bytes: &[u8]) -> Result<Option<Block<'_>>, String> {
    let mut pending = None;
    let mut block = None;
    let mut offset = 0;
    for line in bytes.split_inclusive(|&byte| byte == b'\n') {
        if line.starts_with(b"# BEGIN ArcForge F2") {
            if pending.is_some() || block.is_some() {
                return Err(CONFLICT.into());
            }
            let header = line
                .strip_prefix(BEGIN)
                .and_then(|line| line.strip_suffix(b"\n"))
                .and_then(|line| std::str::from_utf8(line).ok())
                .ok_or(CONFLICT)?;
            let parts: Vec<_> = header.split(' ').collect();
            let ["v1", seed, pad_from, expected] = parts.as_slice() else {
                return Err(CONFLICT.into());
            };
            if !valid_hash(expected)
                || [seed, pad_from]
                    .into_iter()
                    .any(|value| *value != "-" && !valid_hash(value))
            {
                return Err(CONFLICT.into());
            }
            pending = Some((offset, offset + line.len(), *seed, *pad_from, *expected));
        } else if line.starts_with(b"# END ArcForge F2") {
            let (start, body, seed, pad_from, expected) = pending.take().ok_or(CONFLICT)?;
            let actual = checksum(seed, pad_from, &bytes[body..offset]);
            if line != END || actual != expected {
                return Err(CONFLICT.into());
            }
            block = Some(Block {
                start,
                end: offset + line.len(),
                seed: (seed != "-").then_some(seed),
                pad_from: (pad_from != "-").then_some(pad_from),
            });
        }
        offset += line.len();
    }
    if pending.is_some() {
        return Err(CONFLICT.into());
    }
    Ok(block)
}

pub(super) fn hash(bytes: &[u8]) -> String {
    format!("{:x}", Sha256::digest(bytes))
}

fn valid_hash(value: &str) -> bool {
    value.len() == 64
        && value
            .bytes()
            .all(|byte| matches!(byte, b'0'..=b'9' | b'a'..=b'f'))
}

fn checksum(seed: &str, pad: &str, body: &[u8]) -> String {
    let mut digest = Sha256::new();
    digest.update(format!("v1 {seed} {pad}\n"));
    digest.update(body);
    format!("{:x}", digest.finalize())
}

fn append_block(bytes: &mut Vec<u8>, body: &[u8], seed: Option<&str>, pad_from: Option<&str>) {
    let seed = seed.unwrap_or("-");
    let pad = pad_from.unwrap_or("-");
    let digest = checksum(seed, pad, body);
    bytes.extend_from_slice(BEGIN);
    writeln!(bytes, "v1 {seed} {pad} {digest}").expect("write to byte vector");
    bytes.extend_from_slice(body);
    bytes.extend_from_slice(END);
}

fn choose_shortcut(menu: &[u8]) -> Result<u8, String> {
    let mut used = [false; 128];
    for line in menu.split(|&byte| byte == b'\n') {
        let Some((&shortcut, title)) = line.split_first() else {
            continue;
        };
        if shortcut.is_ascii_alphanumeric() {
            if title.trim_ascii() == TITLE {
                return Err(
                    "the menu already contains an unmanaged Extract with ArcForge action".into(),
                );
            }
            used[usize::from(shortcut.to_ascii_uppercase())] = true;
        }
    }
    (b'A'..=b'Z')
        .chain(b'0'..=b'9')
        .find(|&key| !used[usize::from(key)])
        .ok_or_else(|| "the menu has no unused letter or digit shortcut".into())
}

fn render_action(executable: &Path, shortcut: u8) -> Result<Vec<u8>, String> {
    let path = executable.as_os_str().as_bytes();
    if !executable.is_absolute() || path.iter().any(|&byte| matches!(byte, b'\n' | b'\r' | 0)) {
        return Err("install the ArcForge CLI at an absolute path without line breaks".into());
    }
    let mut body = Vec::new();
    write!(body, "{}  ", char::from(shortcut)).expect("write to byte vector");
    body.extend_from_slice(TITLE);
    body.extend_from_slice(b"\n    arcforge_cli='");
    for &byte in path {
        match byte {
            b'\'' => body.extend_from_slice(b"'\\''"),
            // These bytes are interpreted by MC before the shell sees them.
            b'%' => body.extend_from_slice(b"%%"),
            _ => body.push(byte),
        }
    }
    body.extend_from_slice(b"'\n");
    writeln!(
        body,
        "    if [ \"$(\"$arcforge_cli\" __mc-extract --protocol 2>/dev/null)\" != {MENU_PROTOCOL} ]; then"
    ).expect("write to byte vector");
    body.extend_from_slice(b"    printf 'ArcForge F2 requires a matching CLI. Run arcforge-cli mc install.\\n' >&2\n    exit 1\n    fi\n");
    let (_, commands) = TEMPLATE.split_at(
        TEMPLATE
            .iter()
            .position(|&byte| byte == b'\n')
            .expect("menu title")
            + 1,
    );
    let commands = commands
        .strip_prefix(b"    exec arcforge-cli ")
        .expect("menu CLI command");
    body.extend_from_slice(b"    exec \"$arcforge_cli\" ");
    body.extend_from_slice(commands);
    Ok(body)
}
