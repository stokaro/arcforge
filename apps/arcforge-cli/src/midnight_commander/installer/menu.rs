use std::io::Write as _;
use std::os::unix::ffi::OsStrExt as _;
use std::path::Path;

use super::MENU_PROTOCOL;
use super::ownership::{Edit, Tag, hash};

const TEMPLATE: &[u8] = include_bytes!(concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../../integrations/midnight-commander/extract.menu"
));
const TITLE: &[u8] = b"Extract with ArcForge";
const TAG: Tag = Tag {
    label: "F2",
    conflict: "the ArcForge-owned menu block was modified; restore it from an ArcForge backup or remove the block manually",
};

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
        TAG.find(active)?
    } else {
        if TAG.find(active)?.is_some() {
            return Err("the fallback menu already contains an ArcForge-owned block".into());
        }
        None
    };
    match (managed, executable) {
        (None, None) => Ok(Edit::None),
        (Some(block), None) => Ok(block.remove(active)),
        (managed, Some(executable)) => {
            let outside = managed
                .as_ref()
                .map_or_else(|| active.to_vec(), |block| block.without(active));
            let shortcut = choose_shortcut(&outside)?;
            let body = render_action(executable, shortcut)?;
            let written = if let Some(block) = managed {
                let mut written = active[..block.start].to_vec();
                TAG.append(&mut written, &body, block.seed, block.pad_from);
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
                TAG.append(&mut written, &body, seed.as_deref(), pad_from.as_deref());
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
