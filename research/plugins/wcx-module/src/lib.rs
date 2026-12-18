//! A WCX module for the toy format of this research, written from the
//! published reference. It reads only.
//!
//! An entry whose name starts with `switch-` makes the module misbehave on
//! purpose, to test the worker and its host. The switches harm nothing by
//! themselves: what `switch-reach` touches is named in the test archive.
#![cfg(windows)]

use std::ffi::OsString;
use std::fmt::Write as _;
use std::fs::File;
use std::io::{self, Read, Seek, SeekFrom, Write};
use std::os::windows::ffi::OsStringExt;
use std::path::PathBuf;
use std::ptr;
use std::time::Duration;

use arcforge_plugins_research::crc32;
use arcforge_plugins_research::message::{Class, Failure};
use arcforge_plugins_research::toy::{self, MAGIC, Record};
use arcforge_plugins_research::windows::abi::{
    self, ChangeVolumeW, DefaultParams, Handle, HeaderDataExW, OpenArchiveDataW, ProcessDataW,
};
use windows_sys::Win32::Foundation::CloseHandle;
use windows_sys::Win32::System::Threading::{OpenProcess, PROCESS_ALL_ACCESS};

struct Archive {
    file: File,
    at: u64,
    seen: u32,
    current: Option<Record>,
    progress: Option<ProcessDataW>,
}

impl Archive {
    fn open(path: PathBuf) -> Result<Self, i32> {
        let mut file = File::open(path).map_err(|_| abi::OPEN_ERROR)?;
        let mut magic = [0; 8];
        match file.read_exact(&mut magic) {
            Ok(()) if magic == *MAGIC => Ok(Self {
                file,
                at: MAGIC.len() as u64,
                seen: 0,
                current: None,
                progress: None,
            }),
            _ => Err(abi::UNKNOWN_FORMAT),
        }
    }

    fn bytes(&mut self, at: u64, length: usize) -> Result<Vec<u8>, Failure> {
        let mut bytes = vec![0; length];
        self.file
            .seek(SeekFrom::Start(at))
            .and_then(|_| self.file.read_exact(&mut bytes))
            .map_err(|error| Failure::new(Class::InvalidArchive, error.to_string()))?;
        Ok(bytes)
    }

    fn header(&mut self) -> Result<Option<&Record>, i32> {
        let (at, seen) = (self.at, self.seen);
        let record = toy::record(at, seen, &mut |at, length| self.bytes(at, length));
        self.current = record.map_err(|_| abi::BAD_ARCHIVE)?;
        if let Some(record) = &self.current {
            match String::from_utf16_lossy(&record.name).as_str() {
                "switch-list-crash" => crash(),
                "switch-list-hang" => hang(),
                // The same entry again, without an end.
                "switch-list-forever" => return Ok(self.current.as_ref()),
                _ => {}
            }
            self.at = record.end();
            self.seen += 1;
        }
        Ok(self.current.as_ref())
    }

    /// Zero from the callback means that the user canceled.
    fn go_on(&self, done: usize) -> bool {
        // SAFETY: The host gave the callback for this archive.
        self.progress
            .is_none_or(|tell| unsafe { tell(ptr::null(), done as i32) } != 0)
    }

    fn extract(&mut self, output: PathBuf) -> Result<(), i32> {
        let Some(record) = self.current.take() else {
            return Err(abi::END_ARCHIVE);
        };
        let mut data = self
            .bytes(record.data, record.size as usize)
            .map_err(|_| abi::READ_ERROR)?;
        toy::unmask(&mut data);
        let name = String::from_utf16_lossy(&record.name);
        match name.as_str() {
            "switch-none" => return Ok(()),
            "switch-exit" => std::process::exit(0),
            _ => {}
        }
        let mut file = File::create(output).map_err(|_| abi::CREATE_ERROR)?;
        match name.as_str() {
            "switch-crash" => crash(),
            "switch-hang" => hang(),
            "switch-slow" => loop {
                file.write_all(b"slow").map_err(|_| abi::WRITE_ERROR)?;
                if !self.go_on(4) {
                    return Err(abi::ABORTED);
                }
                std::thread::sleep(Duration::from_millis(10));
            },
            "switch-flood" => loop {
                file.write_all(&[0; 1 << 20])
                    .map_err(|_| abi::WRITE_ERROR)?;
            },
            "switch-noise" => {
                for _ in 0..8 << 10 {
                    let _ = io::stdout().write_all(&[b'x'; 1 << 10]);
                }
                println!("end of the noise");
            }
            "switch-memory" => {
                let mut kept: Vec<Vec<u8>> = Vec::new();
                for _ in 0..1024 {
                    let mut block: Vec<u8> = Vec::new();
                    if block.try_reserve_exact(16 << 20).is_err() {
                        return Err(abi::NO_MEMORY);
                    }
                    block.resize(16 << 20, 1);
                    kept.push(block);
                }
            }
            "switch-lie" => data.fill(b'?'),
            "switch-reach" | "switch-reach-hang" => {
                let found = reach(&String::from_utf8_lossy(&data));
                if name == "switch-reach-hang" {
                    eprintln!("{found}");
                    hang();
                }
                data = found.into_bytes();
            }
            _ if crc32(&data) != record.crc32 && record.crc32 != 0 => return Err(abi::BAD_DATA),
            _ => {}
        }
        for part in data.chunks(1 << 16) {
            file.write_all(part).map_err(|_| abi::WRITE_ERROR)?;
            if !self.go_on(part.len()) {
                return Err(abi::ABORTED);
            }
        }
        Ok(())
    }
}

/// An access violation, as a wrong pointer in a module makes one.
fn crash() -> ! {
    // SAFETY: None: the write to an address that is never mapped is the
    // point, and Windows ends the process.
    unsafe { ptr::without_provenance_mut::<u32>(16).write_volatile(1) };
    std::process::abort();
}

fn hang() -> ! {
    loop {
        std::thread::sleep(Duration::from_secs(3600));
    }
}

/// Try what each line asks for and report how it went.
fn reach(lines: &str) -> String {
    let mut report = String::new();
    for line in lines.lines() {
        let (what, target) = line.split_once(' ').unwrap_or((line, ""));
        let done = match what {
            "read" => std::fs::read(target).map(|bytes| bytes.len() as u64),
            "write" => std::fs::write(target, b"written by the module").map(|()| 21),
            "list" => std::fs::read_dir(target).map(|entries| entries.count() as u64),
            "connect" => target
                .parse()
                .map_err(io::Error::other)
                .and_then(|address| {
                    std::net::TcpStream::connect_timeout(&address, Duration::from_secs(3))
                })
                .map(|_| 0),
            "spawn" => std::process::Command::new(r"C:\Windows\System32\cmd.exe")
                .args(["/c", target])
                .spawn()
                .map(|child| child.id().into()),
            "process" => open_process(target.parse().unwrap_or(0)),
            "environment" => Ok(std::env::vars_os().count() as u64),
            _ => Err(io::Error::other("an unknown request")),
        };
        let _ = match done {
            Ok(value) => writeln!(report, "{what}: ok {value}"),
            Err(error) => writeln!(
                report,
                "{what}: error {}",
                error.raw_os_error().unwrap_or(-1)
            ),
        };
    }
    report
}

fn open_process(id: u32) -> io::Result<u64> {
    // SAFETY: The call takes numbers; a handle it gives is closed at once.
    unsafe {
        let handle = OpenProcess(PROCESS_ALL_ACCESS, 0, id);
        if handle.is_null() {
            return Err(io::Error::last_os_error());
        }
        CloseHandle(handle);
    }
    Ok(0)
}

/// # Safety
/// `text` is null or ends with a NUL, as the interface has its strings.
unsafe fn path(text: *const u16) -> PathBuf {
    if text.is_null() {
        return PathBuf::new();
    }
    let mut length = 0;
    // SAFETY: The caller's text has a NUL, and nothing past it is read.
    let units = unsafe {
        while *text.add(length) != 0 {
            length += 1;
        }
        std::slice::from_raw_parts(text, length)
    };
    OsString::from_wide(units).into()
}

/// # Safety
/// `handle` came from [`OpenArchiveW`] and is not closed.
unsafe fn archive<'a>(handle: Handle) -> &'a mut Archive {
    // SAFETY: The caller's handle is a `Box<Archive>` that no other call
    // uses at the same time.
    unsafe { &mut *handle.cast::<Archive>() }
}

/// # Safety
/// As the interface has it: `data` is valid and its name ends with a NUL.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn OpenArchiveW(data: *mut OpenArchiveDataW) -> Handle {
    // SAFETY: The host's structure lives through the call.
    let data = unsafe { &mut *data };
    // SAFETY: So does its name.
    match Archive::open(unsafe { path(data.archive_name) }) {
        Ok(archive) => Box::into_raw(Box::new(archive)).cast(),
        Err(code) => {
            data.open_result = code;
            ptr::null_mut()
        }
    }
}

/// # Safety
/// As the interface has it: an open handle and a valid structure.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn ReadHeaderExW(handle: Handle, data: *mut HeaderDataExW) -> i32 {
    // SAFETY: The host gives an open handle and a structure of this size.
    let (archive, data) = unsafe { (archive(handle), &mut *data) };
    match archive.header() {
        Ok(Some(record)) => {
            let length = record.name.len().min(abi::NAME_UNITS - 1);
            data.file_name[..length].copy_from_slice(&record.name[..length]);
            data.file_name[length] = 0;
            data.size = record.size;
            data.packed_size = record.size;
            data.crc32 = record.crc32 as i32;
            data.time = record.time as i32;
            data.attributes = if record.directory {
                abi::ATTRIBUTE_DIRECTORY
            } else {
                0
            };
            0
        }
        Ok(None) => abi::END_ARCHIVE,
        Err(code) => code,
    }
}

/// # Safety
/// As the interface has it: an open handle and strings that end with a NUL.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn ProcessFileW(
    handle: Handle,
    operation: i32,
    folder: *const u16,
    name: *const u16,
) -> i32 {
    if operation != abi::EXTRACT {
        return 0;
    }
    // SAFETY: The host gives an open handle and valid strings.
    let (archive, output) = unsafe { (archive(handle), path(folder).join(path(name))) };
    archive.extract(output).err().unwrap_or(0)
}

/// # Safety
/// `handle` is open and not used after this call.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn CloseArchive(handle: Handle) -> i32 {
    // SAFETY: The handle is the box that `OpenArchiveW` gave away.
    drop(unsafe { Box::from_raw(handle.cast::<Archive>()) });
    0
}

/// # Safety
/// `handle` is open, and the callback lives as long as it.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn SetProcessDataProcW(handle: Handle, tell: Option<ProcessDataW>) {
    // SAFETY: The host gives an open handle.
    unsafe { archive(handle) }.progress = tell;
}

#[unsafe(no_mangle)]
pub extern "system" fn SetChangeVolProcW(_handle: Handle, _ask: Option<ChangeVolumeW>) {}

#[unsafe(no_mangle)]
pub extern "system" fn GetPackerCaps() -> i32 {
    abi::CAPS_MULTIPLE
}

#[unsafe(no_mangle)]
pub extern "system" fn GetBackgroundFlags() -> i32 {
    abi::BACKGROUND_UNPACK
}

#[unsafe(no_mangle)]
pub extern "system" fn PackSetDefaultParams(_params: *mut DefaultParams) {}
