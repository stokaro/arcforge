//! What the instructions of an installer say about files. They are read in
//! the order in which they are stored and never run: one that places no file
//! is passed over, and so is a condition or a jump.

use std::sync::Arc;

use super::super::installer::u32_at;
use super::super::model::MAX_NAME;
use super::super::opening::Opening;
use super::header::{Header, INSTRUCTION};
use super::strings::{EXEDIR, First, INSTDIR, OUTDIR, PLUGINSDIR, Strings, TEMP, Text};
use super::{ArchiveError, MAX_BLOCKS, bad};

/// The compiler writes zeros over a function that nothing calls.
const REMOVED: u32 = 0;
/// Instructions by their number in every known build. A build that logs has
/// one more after `WRITE_UNINSTALLER`.
const RETURN: u32 = 1;
const JUMP: u32 = 2;
const CALL: u32 = 5;
const CREATE_FOLDER: u32 = 11;
const IF_FILE_EXISTS: u32 = 12;
const IF_FLAG: u32 = 14;
const EXTRACT_FILE: u32 = 20;
const MESSAGE_BOX: u32 = 22;
const ASSIGN: u32 = 25;
const COMPARE_TEXT: u32 = 26;
const COMPARE_NUMBERS: u32 = 28;
/// `Push`, `Pop` or `Exch`.
const STACK: u32 = 31;
const IS_WINDOW: u32 = 34;
const PLUG_IN: u32 = 44;
const WRITE_UNINSTALLER: u32 = 62;
/// NSIS 3.11 has 69 instructions, and 70 when it logs.
const LAST: u32 = 80;

/// The characters that are read from strings and the bytes of the paths made
/// of them. A path that is kept counts twice, because the list holds it in
/// several forms. An installer of 500,000 files is near this. A smaller one
/// that reaches it has long strings that many instructions share.
const MAX_TEXT: u64 = 128 * 1024 * 1024;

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
    /// Instructions of functions that the compiler removed.
    pub removed: u64,
}

/// The strings, with a count of what they take.
struct Texts<'a, 'b> {
    opening: &'a Opening<'b>,
    strings: &'a Strings<'a>,
    left: u64,
}

impl Texts<'_, '_> {
    fn spend(&mut self, bytes: usize) -> Result<(), ArchiveError> {
        self.left = self
            .left
            .checked_sub(bytes as u64)
            .ok_or_else(|| ArchiveError::LimitExceeded("NSIS path bytes".into()))?;
        self.opening.work(bytes as u64)
    }

    /// The string at `address`. The inner error is about the string.
    fn read(&mut self, address: u32) -> Result<Result<Text, ArchiveError>, ArchiveError> {
        let mut read = 0;
        let text = self.strings.text(address, &mut read);
        self.spend(read as usize)?;
        Ok(text)
    }

    /// Count a path that was made of a string.
    fn made(&mut self, path: Vec<u8>) -> Result<Vec<u8>, ArchiveError> {
        self.spend(path.len())?;
        if path.len() as u64 > MAX_NAME {
            return Err(bad("a path that is too long"));
        }
        Ok(path)
    }
}

type Folder = Arc<Vec<u8>>;
/// The folder of a function before it sets one.
const UNKNOWN: &[u8] = b"$OUTDIR";

/// The folder that `File` writes to, while the instructions are read.
struct Folders {
    current: Folder,
    /// `File /r` keeps the folder in a variable, sets others below it and
    /// sets the first one again.
    kept: Option<(u32, Folder)>,
    /// What the instructions since the last jump or call pushed: the folder
    /// at that time, or something else.
    stack: Vec<Option<Folder>>,
}

impl Folders {
    fn new(name: &[u8]) -> Self {
        Self {
            current: Arc::new(name.to_vec()),
            kept: None,
            stack: Vec::new(),
        }
    }

    /// The folder that a variable at the start of a string stands for.
    fn known(&self, text: &Text) -> Option<&Folder> {
        match text.first {
            First::Variable(OUTDIR) => Some(&self.current),
            First::Variable(number) => self
                .kept
                .as_ref()
                .and_then(|(kept, folder)| (*kept == u32::from(number)).then_some(folder)),
            _ => None,
        }
    }

    /// Whether `text` is a path that does not depend on the current folder.
    fn complete(&self, text: &Text) -> bool {
        match text.first {
            First::Folder | First::Variable(INSTDIR | EXEDIR | TEMP | PLUGINSDIR) => true,
            _ => {
                self.known(text).is_some()
                    || matches!(*text.bytes, [disk, b':', ..] if disk.is_ascii_alphabetic())
                    || text.bytes.starts_with(b"\\\\")
            }
        }
    }

    /// `text` with a variable at its start that stands for a known folder
    /// replaced.
    fn resolve(&self, text: Text) -> Vec<u8> {
        match self.known(&text) {
            Some(folder) => [folder, &text.bytes[text.prefix..]].concat(),
            None => text.bytes,
        }
    }

    fn file(&self, text: Text) -> Vec<u8> {
        // A variable that the script sets can hold a full path.
        let open = matches!(text.first, First::Variable(_)) && *self.current == *UNKNOWN;
        if open || self.complete(&text) {
            self.resolve(text)
        } else {
            [&*self.current, b"\\".as_slice(), &text.bytes].concat()
        }
    }

    fn set(&mut self, texts: &mut Texts<'_, '_>, text: Text) -> Result<(), ArchiveError> {
        self.current = Arc::new(texts.made(self.resolve(text))?);
        Ok(())
    }

    /// The variable gets a value that only the installer knows.
    fn written(&mut self, variable: u32) {
        if variable == u32::from(OUTDIR) {
            self.current = Arc::new(UNKNOWN.to_vec());
        } else if (self.kept.as_ref()).is_some_and(|(kept, _)| *kept == variable) {
            self.kept = None;
        }
    }

    /// `StrCpy`, with the whole of `text` or a part of it.
    fn assign(
        &mut self,
        texts: &mut Texts<'_, '_>,
        variable: u32,
        text: Text,
        whole: bool,
    ) -> Result<(), ArchiveError> {
        let out = variable == u32::from(OUTDIR);
        if whole && out {
            return self.set(texts, text);
        }
        self.written(variable);
        if whole && !out && text.is(OUTDIR) {
            self.kept = Some((variable, Arc::clone(&self.current)));
        }
        Ok(())
    }

    /// `Push`, or `Pop` into a variable.
    fn push(&mut self, text: Option<Text>) {
        let folder = text.is_some_and(|text| text.is(OUTDIR));
        self.stack.push(folder.then(|| Arc::clone(&self.current)));
    }

    fn pop(&mut self, variable: u32) {
        let folder = self.stack.pop().flatten();
        self.written(variable);
        if let Some(folder) = folder
            && variable == u32::from(OUTDIR)
        {
            self.current = folder;
        }
    }
}

/// The operands of an instruction that are variables which it writes, for
/// all but `StrCpy` and `Pop`. The numbers are those of `fileform.h` in NSIS
/// 3.11, and the operands those that `exec.c` uses.
fn outputs(number: u32, operand: impl Fn(usize) -> u32) -> &'static [usize] {
    match number {
        // Get a flag, SearchPath, GetTempFileName, StrLen, ReadEnvStr, IntOp,
        // IntFmt, FindWindow, SendMessage, GetDlgItem, an image, CreateFont,
        // ReadINIStr, ReadRegStr, EnumRegKey, FileOpen and FindNext.
        15 | 18 | 19 | 24 | 27 | 29 | 30 | 32 | 33 | 35 | 37 | 38 => &[0],
        49 | 52 | 53 | 55 | 60 => &[0],
        // GetFullPathName, FileRead and FileSeek.
        17 | 57 | 58 => &[1],
        // ExecWait.
        41 if operand(2) != 0 => &[1],
        // GetFileTime, GetDLLVersion and FindFirst.
        42 | 43 | 61 => &[0, 1],
        // Sections, types of installation, the system and FileReadUTF16LE.
        // A build that logs has other numbers here, with the same operand.
        63.. => &[1],
        _ => &[],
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
    fn add(&mut self, texts: &mut Texts<'_, '_>, file: File) -> Result<(), ArchiveError> {
        let path = file.path.len();
        texts.spend(path)?;
        texts.opening.charge(path as u64)?;
        if self.files.len() == MAX_BLOCKS {
            return Err(ArchiveError::LimitExceeded("NSIS file records".into()));
        }
        self.files.push(file);
        Ok(())
    }

    pub(super) fn read(opening: &Opening<'_>, header: &Header<'_>) -> Result<Self, ArchiveError> {
        let mut script = Self {
            files: Vec::new(),
            unknown: 0,
            removed: 0,
        };
        let mut texts = Texts {
            opening,
            strings: &header.strings,
            left: MAX_TEXT,
        };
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
            opening.work(INSTRUCTION as u64)?;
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
            returned = matches!(number, RETURN | REMOVED);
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
            // Other instructions can push and pop in between.
            if returned || !jumps.is_empty() || matches!(number, CALL | PLUG_IN) {
                folders.stack.clear();
            }
            let at = header.code + index * INSTRUCTION;
            match number {
                CREATE_FOLDER if operand(1) != 0 => {
                    let text = texts.read(operand(0))??;
                    folders.set(&mut texts, text)?;
                }
                // The compiler's own variable has had different numbers.
                ASSIGN if operand(0) == u32::from(OUTDIR) || (27..=31).contains(&operand(0)) => {
                    let whole = operand(2) == 0 && operand(3) == 0;
                    let text = texts.read(operand(1))??;
                    folders.assign(&mut texts, operand(0), text, whole)?;
                }
                STACK if operand(2) != 0 => folders.stack.clear(),
                STACK if operand(1) != 0 => folders.pop(operand(0)),
                STACK => folders.push(texts.read(operand(0))?.ok()),
                EXTRACT_FILE => {
                    let text = texts.read(operand(1))??;
                    let file = File {
                        source: Source::File(operand(2).into()),
                        lossy: text.lossy,
                        path: texts.made(folders.file(text))?,
                        modified: modified(operand(3), operand(4)),
                        at,
                    };
                    script.add(&mut texts, file)?;
                }
                // What does not lead to an uninstaller is passed over later.
                WRITE_UNINSTALLER => {
                    let Ok(mut text) = texts.read(operand(0))? else {
                        continue;
                    };
                    // The compiler adds a path in $INSTDIR for a name that
                    // turns out not to be a full path.
                    if operand(3) != 0
                        && !folders.complete(&text)
                        && let Ok(full) = texts.read(operand(3))?
                    {
                        text = full;
                    }
                    let data = operand(1).into();
                    let file = File {
                        source: if operand(2) == 0 {
                            Source::WholeUninstaller(data)
                        } else {
                            Source::Uninstaller(data)
                        },
                        lossy: text.lossy,
                        path: texts.made(folders.file(text))?,
                        modified: None,
                        at,
                    };
                    script.add(&mut texts, file)?;
                }
                REMOVED => script.removed += 1,
                _ => {
                    script.unknown += u64::from(number >= LAST);
                    for &index in outputs(number, operand) {
                        folders.written(operand(index));
                    }
                }
            }
        }
        Ok(script)
    }
}

#[cfg(test)]
mod tests {
    use std::fs::File;
    use std::sync::Arc;
    use std::time::Duration;

    use super::super::super::super::source::ReadMeter;
    use super::super::super::super::{ArchiveLimits, CancellationToken, OpenProgressSink};
    use super::super::header::Header;
    use super::{ArchiveError, INSTRUCTION, MAX_NAME, Opening, Script, Strings, Texts};

    fn with_opening(limits: &ArchiveLimits, test: impl FnOnce(&Opening<'_>)) {
        let file = File::open(concat!(env!("CARGO_MANIFEST_DIR"), "/Cargo.toml")).unwrap();
        let cancel = CancellationToken::new();
        let progress = OpenProgressSink::default();
        test(&Opening::new(
            Arc::new(file),
            (0, String::new(), Vec::new()),
            limits,
            &cancel,
            &progress,
            ReadMeter::default(),
        ));
    }

    #[test]
    fn reading_the_instructions_keeps_to_the_time_limit() {
        const COUNT: u32 = 50_000;
        let code = 68;
        let strings = code + COUNT * INSTRUCTION as u32;
        let end = strings + 2;
        let words = [
            0, code, 0, code, 0, code, COUNT, strings, 0, end, 0, end, 0, end, 0, end, 0,
        ];
        let mut bytes: Vec<u8> = words.into_iter().flat_map(u32::to_le_bytes).collect();
        // Nop
        let mut record = [0; INSTRUCTION];
        record[0] = 2;
        bytes.extend(record.repeat(COUNT as usize));
        bytes.extend([0, 0]);
        let header = Header::read(&bytes).unwrap();
        for (timeout, stops) in [(Duration::ZERO, true), (Duration::MAX, false)] {
            let limits = ArchiveLimits {
                operation_timeout: timeout,
                ..Default::default()
            };
            with_opening(&limits, |opening| {
                let result = Script::read(opening, &header);
                if stops {
                    assert!(matches!(
                        result.err(),
                        Some(ArchiveError::LimitExceeded(what)) if what == "package listing time"
                    ));
                } else {
                    assert!(result.is_ok());
                }
            });
        }
    }

    /// An uninstaller whose name is no string is passed over, but not for
    /// free.
    #[test]
    fn a_string_that_cannot_be_read_counts_too() {
        let table = [&[0, 0][..], &b"a\0".repeat(MAX_NAME as usize + 100)].concat();
        let strings = Strings::new(&table, false).unwrap();
        with_opening(&ArchiveLimits::default(), |opening| {
            let mut texts = Texts {
                opening,
                strings: &strings,
                left: MAX_NAME + 100,
            };
            assert!(matches!(texts.read(1), Ok(Err(_))));
            assert!(matches!(texts.read(1), Err(ArchiveError::LimitExceeded(_))));
        });
    }
}
