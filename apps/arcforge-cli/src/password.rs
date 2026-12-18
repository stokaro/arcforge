//! Passwords for encrypted archives (#49).
//!
//! The CLI reads a password only when a flag asks for one:
//! `--ask-password` asks at the terminal with echo off, and
//! `--password-stdin` reads the first line of standard input. A password is
//! never taken from the command line or the environment, never shown, and
//! never written into a report. The bytes read are kept in buffers that are
//! zeroed when they are dropped.

use std::fs::File;
use std::io::{self, IsTerminal, Read};

use arcforge_core::archive::{ArchivePassword, PasswordChange};
use zeroize::{Zeroize, Zeroizing};

use crate::cli::args::Password;
use crate::cli::commands::NewEncryption;

/// The most bytes accepted as a password. RAR uses at most 127 characters.
/// ZIP has no limit.
const MAX_PASSWORD_BYTES: usize = 1024;

/// Tries at the terminal before a wrong password ends the command.
pub(super) const TERMINAL_ATTEMPTS: u32 = 3;

/// Where the password comes from, as the flags chose.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub(super) enum PasswordSource {
    /// No flag: an encrypted archive fails with exit code 15.
    #[default]
    None,
    /// `--ask-password`: the terminal, without echo, asked when needed.
    Terminal,
    /// `--password-stdin`: the first line of standard input.
    Stdin,
}

impl From<Password> for PasswordSource {
    fn from(password: Password) -> Self {
        // The parser refuses both together.
        if password.ask_password {
            Self::Terminal
        } else if password.password_stdin {
            Self::Stdin
        } else {
            Self::None
        }
    }
}

impl From<NewEncryption> for PasswordSource {
    fn from(encryption: NewEncryption) -> Self {
        Self::from(Password {
            ask_password: encryption.ask_password,
            password_stdin: encryption.password_stdin,
        })
    }
}

/// What the `password` command does to the archive's password.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum NewPassword {
    /// `--ask-new-password`: the terminal, twice.
    Terminal,
    /// `--new-password-stdin`: the next line of standard input, after the
    /// one `--password-stdin` takes.
    Stdin,
    /// `--remove-password`: every file becomes readable.
    Remove,
}

impl NewPassword {
    /// The change to save, or `None` when the user typed no password.
    pub(super) fn read(self) -> Result<Option<PasswordChange>, String> {
        Ok(match self {
            Self::Remove => Some(PasswordChange::Remove),
            Self::Stdin => Some(PasswordChange::Set(read_stdin()?)),
            Self::Terminal if !terminal_available() => {
                return Err(
                    "--ask-new-password needs a terminal; in a script use --new-password-stdin"
                        .into(),
                );
            }
            Self::Terminal => match ask_new("New password: ")? {
                Typed::Password(password) => Some(PasswordChange::Set(password)),
                Typed::Nothing => None,
            },
        })
    }
}

/// Read the next line of standard input as the password, without its line
/// ending. It reads no further, so another password can follow.
pub(super) fn read_stdin() -> Result<ArchivePassword, String> {
    let stdin = io::stdin();
    if stdin.is_terminal() {
        return Err(
            "--password-stdin reads a pipe or a file; at a terminal use --ask-password, which does not show what is typed"
                .into(),
        );
    }
    // Read the handle directly, past std's shared buffer, so no copy of the
    // password stays behind in it.
    let mut input = duplicate_stdin(&stdin)
        .map_err(|error| format!("could not read the password from standard input: {error}"))?;
    let mut line = Zeroizing::new(Vec::with_capacity(MAX_PASSWORD_BYTES + 1));
    let mut byte = [0_u8; 1];
    loop {
        match input.read(&mut byte) {
            Ok(0) => break,
            Ok(_) if byte[0] == b'\n' => break,
            Ok(_) if line.len() == MAX_PASSWORD_BYTES => {
                byte.zeroize();
                return Err(format!(
                    "the password on standard input is longer than {MAX_PASSWORD_BYTES} bytes"
                ));
            }
            Ok(_) => line.push(byte[0]),
            Err(error) if error.kind() == io::ErrorKind::Interrupted => {}
            Err(error) => {
                return Err(format!(
                    "could not read the password from standard input: {error}"
                ));
            }
        }
    }
    byte.zeroize();
    if line.last() == Some(&b'\r') {
        line.pop();
    }
    password_from(line)
}

#[cfg(unix)]
fn duplicate_stdin(stdin: &io::Stdin) -> io::Result<File> {
    use std::os::fd::AsFd;
    Ok(File::from(stdin.as_fd().try_clone_to_owned()?))
}

#[cfg(windows)]
fn duplicate_stdin(stdin: &io::Stdin) -> io::Result<File> {
    use std::os::windows::io::AsHandle;
    Ok(File::from(stdin.as_handle().try_clone_to_owned()?))
}

/// A password from bytes that were read, refusing empty or non-UTF-8 ones.
fn password_from(mut line: Zeroizing<Vec<u8>>) -> Result<ArchivePassword, String> {
    let bytes = std::mem::take(&mut *line);
    ArchivePassword::from_utf8(bytes).map_err(|error| error.to_string())
}

/// A key the prompt acts on.
#[derive(Clone)]
enum Key {
    Text(char),
    Enter,
    Cancel,
    Erase,
    Clear,
    Ignore,
}

/// Collect a line from `next` without showing it. `None` when the user
/// cancels with Ctrl+C, or with Ctrl+D (Ctrl+Z on Windows) on an empty
/// line, or when the input ends.
fn edit_line(
    mut next: impl FnMut() -> io::Result<Option<Key>>,
) -> io::Result<Option<Zeroizing<Vec<u8>>>> {
    // Reserved once, so pushing never moves the bytes and leaves a copy.
    let mut line = Zeroizing::new(Vec::with_capacity(MAX_PASSWORD_BYTES));
    loop {
        match next()? {
            None | Some(Key::Cancel) => return Ok(None),
            Some(Key::Enter) => return Ok(Some(line)),
            Some(Key::Erase) => {
                // Remove the whole last character, not one byte of it.
                while let Some(byte) = line.pop() {
                    if byte & 0xc0 != 0x80 {
                        break;
                    }
                }
            }
            Some(Key::Clear) => line.zeroize(),
            Some(Key::Text(character)) => {
                if line.len() + character.len_utf8() <= MAX_PASSWORD_BYTES {
                    let mut buffer = [0_u8; 4];
                    line.extend_from_slice(character.encode_utf8(&mut buffer).as_bytes());
                    buffer.zeroize();
                }
            }
            Some(Key::Ignore) => {}
        }
    }
}

/// What the user typed at a password prompt.
pub(super) enum Typed {
    Password(ArchivePassword),
    /// Cancelled, or nothing typed.
    Nothing,
}

/// Ask for a password at the terminal with `prompt`, without echo.
pub(super) fn ask(prompt: &str) -> Result<Typed, String> {
    let line = terminal::read_line(prompt)
        .map_err(|error| format!("could not ask for the password at the terminal: {error}"))?;
    Ok(match line {
        Some(line) if !line.is_empty() => Typed::Password(password_from(line)?),
        Some(_) | None => Typed::Nothing,
    })
}

/// Ask for a new password with `prompt`, twice, until both match, at most
/// [`TERMINAL_ATTEMPTS`] times.
pub(super) fn ask_new(prompt: &str) -> Result<Typed, String> {
    for _ in 0..TERMINAL_ATTEMPTS {
        let Typed::Password(first) = ask(prompt)? else {
            return Ok(Typed::Nothing);
        };
        let again = terminal::read_line("Enter it again: ")
            .map_err(|error| format!("could not ask for the password at the terminal: {error}"))?;
        let Some(again) = again else {
            return Ok(Typed::Nothing);
        };
        if first.matches(&again) {
            return Ok(Typed::Password(first));
        }
        say("The passwords do not match. Try again.")?;
    }
    Err("the passwords did not match".into())
}

/// Show a line at the terminal, beside the prompt.
pub(super) fn say(text: &str) -> Result<(), String> {
    terminal::write_line(text).map_err(|error| format!("could not write to the terminal: {error}"))
}

/// Whether a terminal is there to ask at.
pub(super) fn terminal_available() -> bool {
    terminal::available()
}

#[cfg(any(target_os = "linux", target_os = "macos", target_os = "freebsd"))]
mod terminal {
    use std::fs::{File, OpenOptions};
    use std::io::{self, Read, Write};

    use rustix::termios::{
        LocalModes, OptionalActions, SpecialCodeIndex, Termios, tcgetattr, tcsetattr,
    };
    use zeroize::Zeroizing;

    use super::{Key, edit_line};

    /// The controlling terminal with echo and line editing off; dropping it
    /// restores the settings it found. While it lives, the interrupt
    /// handler restores them too before it ends the process.
    struct Raw {
        terminal: File,
        saved: Termios,
        _hold: crate::interrupt::TerminalHold,
    }

    impl Raw {
        fn open() -> io::Result<Self> {
            // The controlling terminal, not standard input, so a password
            // prompt works while standard input and output are redirected.
            let terminal = OpenOptions::new().read(true).write(true).open("/dev/tty")?;
            let saved = tcgetattr(&terminal)?;
            let mut raw = saved.clone();
            // Keys arrive one at a time, unechoed, and Ctrl+C arrives as a
            // character: the prompt ends itself and restores the terminal
            // instead of being killed with echo still off.
            raw.local_modes.remove(
                LocalModes::ECHO | LocalModes::ICANON | LocalModes::ISIG | LocalModes::IEXTEN,
            );
            raw.special_codes[SpecialCodeIndex::VMIN] = 1;
            raw.special_codes[SpecialCodeIndex::VTIME] = 0;
            // ISIG is off, so a signal sent from elsewhere, such as
            // SIGTERM, does not end the prompt; the handler ends the
            // process at once and puts these settings back first.
            let restore = (terminal.try_clone()?, saved.clone());
            let hold = crate::interrupt::hold_terminal(move || {
                let _ = tcsetattr(&restore.0, OptionalActions::Now, &restore.1);
            });
            tcsetattr(&terminal, OptionalActions::Now, &raw)?;
            Ok(Self {
                terminal,
                saved,
                _hold: hold,
            })
        }

        fn byte(&mut self) -> io::Result<Option<u8>> {
            let mut byte = [0_u8; 1];
            loop {
                match self.terminal.read(&mut byte) {
                    Ok(0) => return Ok(None),
                    Ok(_) => return Ok(Some(byte[0])),
                    Err(error) if error.kind() == io::ErrorKind::Interrupted => {}
                    Err(error) => return Err(error),
                }
            }
        }

        /// The next key, decoding UTF-8 and skipping escape sequences such
        /// as the arrow keys.
        fn key(&mut self) -> io::Result<Option<Key>> {
            let Some(byte) = self.byte()? else {
                return Ok(None);
            };
            Ok(Some(match byte {
                b'\r' | b'\n' => Key::Enter,
                0x03 => Key::Cancel,
                0x04 => Key::Cancel,
                0x08 | 0x7f => Key::Erase,
                0x15 => Key::Clear,
                0x1b => {
                    if let Some(b'[' | b'O') = self.byte()? {
                        while let Some(byte) = self.byte()? {
                            if (0x40..=0x7e).contains(&byte) {
                                break;
                            }
                        }
                    }
                    Key::Ignore
                }
                0x00..=0x1f => Key::Ignore,
                0x80.. => {
                    let length = match byte {
                        0xc0..=0xdf => 2,
                        0xe0..=0xef => 3,
                        0xf0..=0xf7 => 4,
                        _ => return Ok(Some(Key::Ignore)),
                    };
                    let mut buffer = Zeroizing::new([0_u8; 4]);
                    buffer[0] = byte;
                    for slot in &mut buffer[1..length] {
                        match self.byte()? {
                            Some(next) => *slot = next,
                            None => return Ok(None),
                        }
                    }
                    match std::str::from_utf8(&buffer[..length])
                        .ok()
                        .and_then(|text| text.chars().next())
                    {
                        Some(character) => Key::Text(character),
                        None => Key::Ignore,
                    }
                }
                _ => Key::Text(char::from(byte)),
            }))
        }
    }

    impl Drop for Raw {
        fn drop(&mut self) {
            let _ = tcsetattr(&self.terminal, OptionalActions::Now, &self.saved);
        }
    }

    pub(super) fn available() -> bool {
        OpenOptions::new()
            .read(true)
            .write(true)
            .open("/dev/tty")
            .is_ok()
    }

    pub(super) fn read_line(prompt: &str) -> io::Result<Option<Zeroizing<Vec<u8>>>> {
        let mut raw = Raw::open()?;
        raw.terminal.write_all(prompt.as_bytes())?;
        raw.terminal.flush()?;
        let line = edit_line(|| raw.key());
        // Echo was off, so Enter did not move to the next line.
        raw.terminal.write_all(b"\r\n")?;
        line
    }

    pub(super) fn write_line(text: &str) -> io::Result<()> {
        let mut terminal = OpenOptions::new().write(true).open("/dev/tty")?;
        terminal.write_all(text.as_bytes())?;
        terminal.write_all(b"\r\n")
    }
}

#[cfg(windows)]
mod terminal {
    use std::io;

    use arcforge_platform_fs::RawConsole;
    use zeroize::Zeroizing;

    use super::{Key, edit_line};

    fn key(console: &RawConsole) -> io::Result<Option<Key>> {
        let Some(unit) = console.read_unit()? else {
            return Ok(None);
        };
        Ok(Some(match unit {
            0x0d | 0x0a => Key::Enter,
            0x03 => Key::Cancel,
            0x1a => Key::Cancel,
            0x08 | 0x7f => Key::Erase,
            0x15 => Key::Clear,
            0x00..=0x1f => Key::Ignore,
            0xd800..=0xdbff => {
                let Some(low) = console.read_unit()? else {
                    return Ok(None);
                };
                match char::decode_utf16([unit, low]).next() {
                    Some(Ok(character)) => Key::Text(character),
                    _ => Key::Ignore,
                }
            }
            0xdc00..=0xdfff => Key::Ignore,
            _ => char::from_u32(u32::from(unit)).map_or(Key::Ignore, Key::Text),
        }))
    }

    pub(super) fn available() -> bool {
        RawConsole::open().is_ok()
    }

    pub(super) fn read_line(prompt: &str) -> io::Result<Option<Zeroizing<Vec<u8>>>> {
        let console = RawConsole::open()?;
        // Ctrl+Break and closing the window still reach the handler, which
        // puts the console mode back before it ends the process.
        let restore = console.restorer()?;
        let _hold = crate::interrupt::hold_terminal(move || restore.restore());
        console.write(prompt)?;
        let line = edit_line(|| key(&console));
        console.write("\r\n")?;
        line
    }

    pub(super) fn write_line(text: &str) -> io::Result<()> {
        let console = RawConsole::open()?;
        console.write(text)?;
        console.write("\r\n")
    }
}

#[cfg(not(any(
    target_os = "linux",
    target_os = "macos",
    target_os = "freebsd",
    windows
)))]
mod terminal {
    use std::io;

    use zeroize::Zeroizing;

    fn unavailable() -> io::Error {
        io::Error::new(
            io::ErrorKind::Unsupported,
            "this build cannot ask at the terminal; use --password-stdin",
        )
    }

    pub(super) fn available() -> bool {
        false
    }

    pub(super) fn read_line(_prompt: &str) -> io::Result<Option<Zeroizing<Vec<u8>>>> {
        Err(unavailable())
    }

    pub(super) fn write_line(_text: &str) -> io::Result<()> {
        Err(unavailable())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn typed(keys: Vec<Key>) -> Option<Vec<u8>> {
        let mut keys = keys.into_iter();
        edit_line(|| Ok(keys.next()))
            .unwrap()
            .map(|line| line.to_vec())
    }

    #[test]
    fn the_line_editor_erases_whole_characters_and_cancels() {
        assert_eq!(
            typed(vec![
                Key::Text('п'),
                Key::Text('a'),
                Key::Erase,
                Key::Text('ж'),
                Key::Erase,
                Key::Text('z'),
                Key::Enter
            ]),
            Some("пz".as_bytes().to_vec())
        );
        assert_eq!(
            typed(vec![Key::Text('a'), Key::Clear, Key::Text('b'), Key::Enter]),
            Some(b"b".to_vec())
        );
        assert_eq!(typed(vec![Key::Text('a'), Key::Cancel]), None);
        assert_eq!(typed(vec![Key::Text('a')]), None, "input ended");
        assert_eq!(
            typed(vec![Key::Ignore, Key::Enter]),
            Some(Vec::new()),
            "an empty line"
        );
    }

    #[test]
    fn the_line_editor_stops_at_the_byte_limit() {
        let mut keys = vec![Key::Text('x'); MAX_PASSWORD_BYTES + 10];
        keys.push(Key::Enter);
        assert_eq!(typed(keys).unwrap().len(), MAX_PASSWORD_BYTES);
    }

    #[test]
    fn only_the_two_password_flags_choose_a_source() {
        let of = |ask_password, password_stdin| {
            PasswordSource::from(Password {
                ask_password,
                password_stdin,
            })
        };
        assert_eq!(of(true, false), PasswordSource::Terminal);
        assert_eq!(of(false, true), PasswordSource::Stdin);
        assert_eq!(of(false, false), PasswordSource::None);
        let refused = |args: &[&str]| {
            let args: Vec<_> = args.iter().map(std::ffi::OsString::from).collect();
            match crate::cli::read(&args, crate::cli::System::CURRENT) {
                Err(error) => error.output().text,
                Ok(_) => panic!("{args:?} was accepted"),
            }
        };
        let both = refused(&["list", "--ask-password", "--password-stdin", "a.zip"]);
        assert!(both.contains("cannot be combined"), "{both}");
        // A password is never an argument, and is not shown when it is one.
        for args in [
            ["list", "--password", "swordfish", "a.zip"],
            ["list", "--password=swordfish", "a.zip", "b"],
        ] {
            let text = refused(&args);
            assert!(text.contains("unknown option '--password'"), "{text}");
            assert!(!text.contains("swordfish"), "{text}");
        }
    }
}
