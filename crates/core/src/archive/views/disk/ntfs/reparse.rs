//! What a reparse point makes of a file or folder. Windows gives every kind
//! a number; some are links, and some say that the data is somewhere else.
use super::super::filesystem::Problem;
use super::{bad, le16, le32};
use crate::archive::wim::{JUNCTION_TAG, SYMLINK_TAG, link_target};

pub(super) const MOST: u64 = 16 * 1024 + 8;

/// How the data of a file is stored that `compact /exe` or Windows itself
/// compressed (WOF).
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(in crate::archive::views) enum System {
    Xpress4k,
    Xpress8k,
    Xpress16k,
    Lzx,
}

pub(super) enum Meaning {
    /// A symbolic link with its target, or a junction.
    Link {
        target: String,
        junction: bool,
    },
    /// The file is read as usual. The text is for Info.
    Plain(String),
    System(System),
    /// A file whose data is fetched when a program asks for it.
    Cloud,
    /// A special file: its type bits as in a Unix mode, and its name.
    Special(u32, &'static str),
    Unread(Problem),
}

/// What `data`, the value of a reparse point attribute, means.
pub(super) fn meaning(data: &[u8]) -> Meaning {
    if data.len() < 8 {
        return Meaning::Unread(damaged("its reparse point is damaged"));
    }
    let tag = le32(data, 0) as u32;
    let value = &data[8..data.len().min(8 + le16(data, 4) as usize)];
    match tag {
        SYMLINK_TAG | JUNCTION_TAG => match link_target(tag, value) {
            Some(target) => Meaning::Link {
                target: target.text,
                junction: tag == JUNCTION_TAG,
            },
            None => Meaning::Unread(damaged("the link names no target")),
        },
        // A link of the Windows Subsystem for Linux: a version and UTF-8.
        0xa000_001d => match value.get(4..).map(str::from_utf8) {
            Some(Ok(target)) if !target.is_empty() => Meaning::Link {
                target: target.to_owned(),
                junction: false,
            },
            _ => Meaning::Unread(damaged("the link names no target")),
        },
        0x8000_0017 => system(value),
        0x8000_0013 => Meaning::Unread(Problem::unsupported(
            "Windows deduplicated the file. Its data is in the store of the volume (System Volume Information), which ArcForge does not read.",
        )),
        0x8000_0021 => Meaning::Cloud,
        _ if tag & 0xffff_0fff == 0x9000_001a => Meaning::Cloud,
        0x8000_0023 => Meaning::Special(0o140_000, "Socket of the Windows Subsystem for Linux"),
        0x8000_0024 => Meaning::Special(0o010_000, "FIFO of the Windows Subsystem for Linux"),
        0x8000_0025 => Meaning::Special(
            0o020_000,
            "Character device of the Windows Subsystem for Linux",
        ),
        0x8000_0026 => {
            Meaning::Special(0o060_000, "Block device of the Windows Subsystem for Linux")
        }
        0x8000_001b => Meaning::Plain("Alias of a Store app, which has no data".into()),
        _ => Meaning::Unread(Problem::unsupported(format!(
            "A reparse point of type {tag:#010x}, which only the system that made it can follow."
        ))),
    }
}

fn damaged(what: &str) -> Problem {
    Problem::of(bad(what)).expect("damage is a problem of one item")
}

/// The Windows Overlay Filter: its version, the provider and what that needs.
fn system(value: &[u8]) -> Meaning {
    if value.len() < 8 {
        return Meaning::Unread(damaged("its reparse point is damaged"));
    }
    match (le32(value, 0), le32(value, 4)) {
        (1, 2) if value.len() >= 16 => match le32(value, 12) {
            0 => Meaning::System(System::Xpress4k),
            1 => Meaning::System(System::Lzx),
            2 => Meaning::System(System::Xpress8k),
            3 => Meaning::System(System::Xpress16k),
            other => Meaning::Unread(Problem::unsupported(format!(
                "Windows compressed the file with method {other}, which ArcForge does not know."
            ))),
        },
        (1, 1) => Meaning::Unread(Problem::unsupported(
            "The data of the file is in a WIM file (WIMBoot), not on this volume.",
        )),
        (_, provider) => Meaning::Unread(Problem::unsupported(format!(
            "The data of the file is kept by provider {provider} of the Windows Overlay Filter, which ArcForge does not know."
        ))),
    }
}
