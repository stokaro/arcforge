//! What the instructions of an installer say about files. They are read in
//! the order in which they are stored and never run: one that places no file
//! is passed over, and so is a condition or a jump.

use std::sync::Arc;

use super::super::installer::u32_at;
use super::super::model::MAX_NAME;
use super::super::opening::Opening;
use super::header::{Header, INSTRUCTION};
use super::strings::{EXEDIR, First, INSTDIR, OUTDIR, PLUGINSDIR, TEMP, Text};
use super::{ArchiveError, MAX_BLOCKS, bad};

/// Instructions by their number in every known build. A build that logs has
/// one more after `WRITE_UNINSTALLER`.
const RETURN: u32 = 1;
const JUMP: u32 = 2;
const CREATE_FOLDER: u32 = 11;
const IF_FILE_EXISTS: u32 = 12;
const IF_FLAG: u32 = 14;
const EXTRACT_FILE: u32 = 20;
const MESSAGE_BOX: u32 = 22;
const ASSIGN: u32 = 25;
const COMPARE_TEXT: u32 = 26;
const COMPARE_NUMBERS: u32 = 28;
const IS_WINDOW: u32 = 34;
const WRITE_UNINSTALLER: u32 = 62;
/// NSIS 3.11 has 69 instructions, and 70 when it logs.
const LAST: u32 = 80;

/// Names for the paths of all files. An installer with more has strings that
/// many instructions share, and is not a real one.
const MAX_PATHS: u64 = 256 * 1024 * 1024;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum Source {
    /// The offset of the block in the data area.
    File(u64),
    /// The offset of the icon data, with the uninstaller in the next block.
    Uninstaller(u64),
    /// The offset of a complete uninstaller.
    WholeUninstaller(u64),
}

pub(super) struct File {
    pub source: Source,
    /// The path as the script has it, with the names of variables.
    pub path: Vec<u8>,
    /// See [`Text::lossy`].
    pub lossy: bool,
    pub modified: Option<i64>,
    /// Where the instruction is in the header.
    pub at: usize,
}

pub(super) struct Script {
    pub files: Vec<File>,
    /// Instructions with a number that no known build has.
    pub unknown: u64,
}

type Folder = Arc<[u8]>;
/// The folder of a function before it sets one.
const UNKNOWN: &[u8] = b"$OUTDIR";

/// The folder that `File` writes to, while the instructions are read.
struct Folders {
    current: Folder,
    /// `File /r` keeps the folder in a variable, sets others below it and
    /// sets the first one again.
    kept: Option<(u16, Folder)>,
}

impl Folders {
    fn new(name: &[u8]) -> Self {
        Self {
            current: Arc::from(name),
            kept: None,
        }
    }

    /// `text` with a variable at its start that stands for a known folder
    /// replaced, and whether it is complete without the current folder.
    fn resolve(&self, text: Text) -> (Vec<u8>, bool) {
        let known = match text.first {
            First::Variable(OUTDIR) => Some(&self.current),
            First::Variable(number) => self
                .kept
                .as_ref()
                .and_then(|(kept, folder)| (*kept == number).then_some(folder)),
            _ => None,
        };
        if let Some(folder) = known {
            return ([folder, &text.bytes[text.prefix..]].concat(), true);
        }
        let complete = match text.first {
            First::Folder | First::Variable(INSTDIR | EXEDIR | TEMP | PLUGINSDIR) => true,
            _ => {
                matches!(*text.bytes, [disk, b':', ..] if disk.is_ascii_alphabetic())
                    || text.bytes.starts_with(b"\\\\")
            }
        };
        (text.bytes, complete)
    }

    fn file(&self, text: Text) -> Vec<u8> {
        // A variable that the script sets can hold a full path.
        let open = matches!(text.first, First::Variable(_)) && *self.current == *UNKNOWN;
        match self.resolve(text) {
            (path, complete) if complete || open => path,
            (name, _) => [&*self.current, b"\\", &*name].concat(),
        }
    }

    fn assign(&mut self, variable: u32, text: Text, whole: bool) {
        // The compiler's own variable has had different numbers.
        const FIRST_KEPT: u32 = 27;
        let copy = text.first == First::Variable(OUTDIR) && text.bytes.len() == text.prefix;
        if variable == u32::from(OUTDIR) {
            self.current = if whole {
                self.resolve(text).0.into()
            } else {
                Arc::from(UNKNOWN)
            };
        } else if whole && copy && (FIRST_KEPT..=31).contains(&variable) {
            self.kept = Some((variable as u16, Arc::clone(&self.current)));
        }
    }
}

/// Seconds since 1970 for the time of a file, which is in 100 nanoseconds
/// since 1601.
fn modified(low: u32, high: u32) -> Option<i64> {
    let time = u64::from(high) << 32 | u64::from(low);
    // The files of plug-ins have no time.
    (time != u64::MAX && time != 0).then(|| (time / 10_000_000) as i64 - 11_644_473_600)
}

impl Script {
    pub(super) fn read(opening: &Opening<'_>, header: &Header<'_>) -> Result<Self, ArchiveError> {
        let mut script = Self {
            files: Vec::new(),
            unknown: 0,
        };
        let mut left = MAX_PATHS;
        // The sections run one after another. A function is called from
        // anywhere, so its folder is not known until it sets one.
        let mut installed = Folders::new(b"$INSTDIR");
        let mut function = Folders::new(UNKNOWN);
        let mut sections = header.sections.iter().peekable();
        let mut inside = 0;
        // The last instruction that the current function jumps to.
        let mut furthest = 0;
        let mut returned = true;
        for (index, record) in header.instructions.iter().enumerate() {
            if index % 1024 == 0 {
                opening.cancel.check()?;
            }
            while let Some(section) = sections.next_if(|section| section.start <= index) {
                inside = inside.max(section.end);
            }
            let folders = if index < inside {
                &mut installed
            } else {
                // The instruction after a return is another function unless
                // something before it jumps to it or over it.
                if returned && furthest <= index {
                    function = Folders::new(UNKNOWN);
                }
                &mut function
            };
            let operand = |at: usize| u32_at(record, 4 * (at + 1));
            let number = u32_at(record, 0);
            returned = number == RETURN;
            let jumps: &[usize] = match number {
                JUMP => &[0],
                IF_FILE_EXISTS | IS_WINDOW => &[1, 2],
                IF_FLAG => &[0, 1],
                MESSAGE_BOX => &[3, 5],
                COMPARE_TEXT => &[2, 3],
                COMPARE_NUMBERS => &[2, 3, 4],
                _ => &[],
            };
            for &jump in jumps {
                // One more than the instruction; negative for a variable.
                let target = operand(jump).cast_signed();
                furthest = furthest.max(usize::try_from(target).unwrap_or(0));
            }
            let mut found = |source, path: Vec<u8>, lossy, modified| {
                if path.len() as u64 > MAX_NAME {
                    return Err(bad("a path that is too long"));
                }
                left = left
                    .checked_sub(path.len() as u64)
                    .ok_or_else(|| ArchiveError::LimitExceeded("NSIS path bytes".into()))?;
                opening.charge(path.len() as u64)?;
                if script.files.len() == MAX_BLOCKS {
                    return Err(ArchiveError::LimitExceeded("NSIS file records".into()));
                }
                script.files.push(File {
                    source,
                    path,
                    lossy,
                    modified,
                    at: header.code + index * INSTRUCTION,
                });
                Ok(())
            };
            match number {
                CREATE_FOLDER if operand(1) != 0 => {
                    let text = header.strings.text(operand(0))?;
                    folders.current = folders.resolve(text).0.into();
                    if folders.current.len() as u64 > MAX_NAME {
                        return Err(bad("a path that is too long"));
                    }
                }
                ASSIGN if operand(0) == u32::from(OUTDIR) || (27..=31).contains(&operand(0)) => {
                    let whole = operand(2) == 0 && operand(3) == 0;
                    folders.assign(operand(0), header.strings.text(operand(1))?, whole);
                }
                EXTRACT_FILE => {
                    let text = header.strings.text(operand(1))?;
                    let lossy = text.lossy;
                    let modified = modified(operand(3), operand(4));
                    let source = Source::File(operand(2).into());
                    found(source, folders.file(text), lossy, modified)?;
                }
                // What does not lead to an uninstaller is passed over later.
                WRITE_UNINSTALLER => {
                    let Ok(mut text) = header.strings.text(operand(0)) else {
                        continue;
                    };
                    // The compiler adds a path in $INSTDIR for a name that
                    // turns out not to be a full path.
                    if operand(3) != 0
                        && !folders.resolve(text.clone()).1
                        && let Ok(full) = header.strings.text(operand(3))
                    {
                        text = full;
                    }
                    let lossy = text.lossy;
                    let data = operand(1).into();
                    let source = if operand(2) == 0 {
                        Source::WholeUninstaller(data)
                    } else {
                        Source::Uninstaller(data)
                    };
                    found(source, folders.file(text), lossy, None)?;
                }
                0 | LAST.. => script.unknown += 1,
                _ => {}
            }
        }
        Ok(script)
    }
}
