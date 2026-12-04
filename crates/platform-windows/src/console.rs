//! The console a command-line program was started from, read one key at a
//! time without echo, for a password prompt (#49).
//!
//! This file is compiled only into `arcforge-platform-fs`, the native layer
//! the command-line interface may use; the desktop crate does not include
//! it. Every call takes a handle that `std` opened and keeps open for the
//! life of [`RawConsole`], and buffers owned by the calling frame.

use std::fs::{File, OpenOptions};
use std::io;
use std::os::windows::io::AsRawHandle;
use std::ptr;

use windows_sys::Win32::System::Console::{
    CONSOLE_MODE, ENABLE_ECHO_INPUT, ENABLE_LINE_INPUT, ENABLE_PROCESSED_INPUT, GetConsoleMode,
    ReadConsoleW, SetConsoleMode, WriteConsoleW,
};

/// The console, switched to read keys as they are typed, without echo and
/// without Ctrl+C ending the process, so the caller sees Enter, Backspace
/// and Ctrl+C as characters. Dropping it restores the mode it found.
pub struct RawConsole {
    input: File,
    output: File,
    saved: CONSOLE_MODE,
}

impl RawConsole {
    /// Open the console's input and output. Fails when the process has no
    /// console, as when it runs from a service or with redirected handles
    /// and no console attached.
    pub fn open() -> io::Result<Self> {
        let input = OpenOptions::new().read(true).write(true).open("CONIN$")?;
        let output = OpenOptions::new().read(true).write(true).open("CONOUT$")?;
        let mut saved: CONSOLE_MODE = 0;
        // SAFETY: `input` is an open console input handle owned by this
        // frame, and `saved` is a live, aligned CONSOLE_MODE for the call to
        // write.
        if unsafe { GetConsoleMode(input.as_raw_handle(), &mut saved) } == 0 {
            return Err(io::Error::last_os_error());
        }
        let raw = saved & !(ENABLE_ECHO_INPUT | ENABLE_LINE_INPUT | ENABLE_PROCESSED_INPUT);
        // SAFETY: the same open handle, and a plain mode value.
        if unsafe { SetConsoleMode(input.as_raw_handle(), raw) } == 0 {
            return Err(io::Error::last_os_error());
        }
        Ok(Self {
            input,
            output,
            saved,
        })
    }

    /// Show `text` on the console.
    pub fn write(&self, text: &str) -> io::Result<()> {
        let units: Vec<u16> = text.encode_utf16().collect();
        let mut rest = units.as_slice();
        while !rest.is_empty() {
            let count = u32::try_from(rest.len()).unwrap_or(u32::MAX);
            let mut written = 0_u32;
            // SAFETY: `output` is an open console output handle; `rest`
            // points at `count` initialized UTF-16 units that outlive the
            // call; `written` is a live u32 for the call to write; the
            // reserved argument is null as documented.
            let done = unsafe {
                WriteConsoleW(
                    self.output.as_raw_handle(),
                    rest.as_ptr(),
                    count,
                    &mut written,
                    ptr::null(),
                )
            };
            if done == 0 {
                return Err(io::Error::last_os_error());
            }
            if written == 0 {
                return Err(io::ErrorKind::WriteZero.into());
            }
            rest = &rest[(written as usize).min(rest.len())..];
        }
        Ok(())
    }

    /// The next UTF-16 unit typed, or `None` when the console has no more
    /// input. A character outside the Basic Multilingual Plane arrives as
    /// two units.
    pub fn read_unit(&self) -> io::Result<Option<u16>> {
        let mut unit = 0_u16;
        let mut read = 0_u32;
        // SAFETY: `input` is an open console input handle; the buffer is
        // the single u16 `unit`, live and aligned, and the call reads at
        // most one unit into it; `read` is a live u32 for the call to
        // write; the control argument may be null.
        let done = unsafe {
            ReadConsoleW(
                self.input.as_raw_handle(),
                (&raw mut unit).cast(),
                1,
                &mut read,
                ptr::null(),
            )
        };
        if done == 0 {
            return Err(io::Error::last_os_error());
        }
        Ok((read == 1).then_some(unit))
    }
}

impl Drop for RawConsole {
    fn drop(&mut self) {
        // SAFETY: `input` is still open, and `saved` is the mode
        // GetConsoleMode returned for it.
        unsafe {
            SetConsoleMode(self.input.as_raw_handle(), self.saved);
        }
    }
}
