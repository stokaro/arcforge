//! One WCX module behind the [`Provider`] trait, for listing and reading.
//!
//! The module gets private files only: a copy of the source, which the
//! worker reads from the host, and one fixed output file for each entry. No
//! name from the archive reaches the file system here.

use std::ffi::c_void;
use std::fs::{self, File};
use std::io::{self, Read, Write};
use std::mem::{size_of, transmute_copy};
use std::path::{Path, PathBuf};
use std::ptr;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Mutex, OnceLock, PoisonError};
use std::time::{Duration, Instant};

use windows_sys::Win32::Foundation::HMODULE;
use windows_sys::Win32::System::LibraryLoader::{
    GetProcAddress, LOAD_LIBRARY_SEARCH_DLL_LOAD_DIR, LOAD_LIBRARY_SEARCH_SYSTEM32, LoadLibraryExW,
};

use super::abi;
use super::wide;
use crate::manifest::{WCX_ABI, WCX_ABI_VERSION};
use crate::message::{
    Backend, Class, Entry, Failure, Format, Hello, Identity, Kind, NameEncoding, Operation,
    RawName, Time, ToHost,
};
use crate::pe::Machine;
use crate::to_hex;
use crate::worker::{Outlet, Provider, Wire};

struct Functions {
    open: abi::OpenArchiveW,
    header: abi::ReadHeaderExW,
    process: abi::ProcessFileW,
    close: abi::CloseArchive,
    set_progress: Option<abi::SetProcessDataProcW>,
    set_volume: Option<abi::SetChangeVolProcW>,
    names: Vec<String>,
    caps: i32,
}

/// The module's exports, looked up by their undecorated names.
struct Exports {
    library: HMODULE,
    names: Vec<String>,
}

impl Exports {
    /// # Safety
    /// `F` must be the type of the function pointer the reference gives `name`.
    unsafe fn find<F: Copy>(&mut self, name: &str) -> Option<F> {
        const { assert!(size_of::<F>() == size_of::<*const c_void>()) };
        let symbol = format!("{name}\0");
        // SAFETY: The library stays loaded for the life of the process, and
        // the name ends with a NUL.
        let address = unsafe { GetProcAddress(self.library, symbol.as_ptr()) }?;
        self.names.push(name.into());
        // SAFETY: Both are function pointers of the same size; the caller
        // gives the type.
        Some(unsafe { transmute_copy(&address) })
    }
}

fn load(path: &Path) -> Result<Functions, Failure> {
    let name = wide(path);
    // SAFETY: The path ends with a NUL. This runs the module's start code,
    // which is what this process is for.
    let library = unsafe {
        LoadLibraryExW(
            name.as_ptr(),
            ptr::null_mut(),
            LOAD_LIBRARY_SEARCH_DLL_LOAD_DIR | LOAD_LIBRARY_SEARCH_SYSTEM32,
        )
    };
    if library.is_null() {
        let error = io::Error::last_os_error();
        return Err(Failure::new(
            Class::Incompatible,
            format!("the module could not be loaded: {error}"),
        )
        .with_code(format!("windows:{}", error.raw_os_error().unwrap_or(0))));
    }
    let mut exports = Exports {
        library,
        names: Vec::new(),
    };
    // SAFETY: Each type is the one the reference gives the function.
    unsafe {
        let open = exports.find::<abi::OpenArchiveW>("OpenArchiveW");
        let header = exports.find::<abi::ReadHeaderExW>("ReadHeaderExW");
        let process = exports.find::<abi::ProcessFileW>("ProcessFileW");
        let close = exports.find::<abi::CloseArchive>("CloseArchive");
        let (Some(open), Some(header), Some(process), Some(close)) = (open, header, process, close)
        else {
            let ansi = exports.find::<abi::CloseArchive>("OpenArchive").is_some();
            return Err(Failure::new(
                Class::Incompatible,
                if ansi {
                    "the module has only the interface with names in the system code page, which loses names"
                } else {
                    "the module lacks OpenArchiveW, ReadHeaderExW, ProcessFileW or CloseArchive"
                },
            ));
        };
        // Called first of all, as the reference says.
        if let Some(tell) = exports.find::<abi::PackSetDefaultParams>("PackSetDefaultParams") {
            let mut params = abi::DefaultParams {
                size: size_of::<abi::DefaultParams>() as i32,
                version_low: 21,
                version_high: 2,
                settings_file: [0; 260],
            };
            tell(&mut params);
        }
        let caps = exports
            .find::<abi::GetPackerCaps>("GetPackerCaps")
            .map_or(0, |caps| caps());
        Ok(Functions {
            open,
            header,
            process,
            close,
            set_progress: exports.find("SetProcessDataProcW"),
            set_volume: exports.find("SetChangeVolProcW"),
            names: exports.names,
            caps,
        })
    }
}

/// The interface's callbacks have no context, so the process has one state.
static OUTLET: OnceLock<Outlet> = OnceLock::new();
static PROCESSED: AtomicU64 = AtomicU64::new(0);
static REPORTED: Mutex<Option<Instant>> = Mutex::new(None);

unsafe extern "system" fn on_data(_name: *const u16, size: i32) -> i32 {
    let Some(outlet) = OUTLET.get() else {
        return 0;
    };
    if outlet.cancelled() {
        return 0;
    }
    // A negative size is a percentage of something the module chose.
    let more = u64::try_from(size).unwrap_or(0);
    let done = PROCESSED.fetch_add(more, Ordering::Relaxed) + more;
    let mut last = REPORTED.lock().unwrap_or_else(PoisonError::into_inner);
    if last.is_none_or(|at| at.elapsed() >= Duration::from_millis(100)) {
        *last = Some(Instant::now());
        let _ = outlet.send(&ToHost::Progress { done, total: None });
    }
    1
}

/// Version 1 has no further volumes.
unsafe extern "system" fn on_volume(_name: *mut u16, _mode: i32) -> i32 {
    0
}

/// An archive the module has open.
struct Open<'a> {
    functions: &'a Functions,
    handle: abi::Handle,
}

impl<'a> Open<'a> {
    fn new(functions: &'a Functions, source: &Path, mode: i32) -> Result<Self, Failure> {
        let name = wide(source);
        let mut data = abi::OpenArchiveDataW {
            archive_name: name.as_ptr(),
            open_mode: mode,
            open_result: 0,
            comment: ptr::null_mut(),
            comment_capacity: 0,
            comment_size: 0,
            comment_state: 0,
        };
        // SAFETY: The structure has the reference's layout, and it and the
        // name live through the call.
        let handle = unsafe { (functions.open)(&mut data) };
        if handle.is_null() {
            return Err(failure(data.open_result, "open the archive"));
        }
        let open = Self { functions, handle };
        // SAFETY: The handle is the module's own, and the callbacks live as
        // long as the process.
        unsafe {
            if let Some(set) = functions.set_volume {
                set(handle, Some(on_volume));
            }
            if let Some(set) = functions.set_progress {
                set(handle, Some(on_data));
            }
        }
        Ok(open)
    }

    /// The next entry, or `None` at the end.
    fn header(&mut self, id: u64) -> Result<Option<Entry>, Failure> {
        // SAFETY: Every field is a number, an array of them or a pointer,
        // for which zero is valid.
        let mut data: Box<abi::HeaderDataExW> = Box::new(unsafe { std::mem::zeroed() });
        // SAFETY: The handle is open, and the structure has the layout and
        // size of the reference.
        match unsafe { (self.functions.header)(self.handle, &mut *data) } {
            0 => entry(id, &data).map(Some),
            abi::END_ARCHIVE => Ok(None),
            code => Err(failure(code, "read the next entry")),
        }
    }

    fn process(&mut self, operation: i32, output: &Path) -> Result<(), Failure> {
        let name = wide(output);
        // SAFETY: The handle is open and the name lives through the call.
        // The reference allows no folder when the name is a full path.
        let code =
            unsafe { (self.functions.process)(self.handle, operation, ptr::null(), name.as_ptr()) };
        match code {
            0 => Ok(()),
            code => Err(failure(code, "read the entry")),
        }
    }
}

impl Drop for Open<'_> {
    fn drop(&mut self) {
        // SAFETY: The handle is open and not used again.
        unsafe { (self.functions.close)(self.handle) };
    }
}

fn entry(id: u64, data: &abi::HeaderDataExW) -> Result<Entry, Failure> {
    let length = data.file_name.iter().position(|&unit| unit == 0);
    let Some(length @ 1..) = length else {
        return Err(Failure::new(
            Class::Internal,
            format!("the module gave entry {id} a name that is empty or has no end"),
        ));
    };
    let name: Vec<u8> = data.file_name[..length]
        .iter()
        .flat_map(|unit| unit.to_le_bytes())
        .collect();
    let long = |low: u32, high: u32| u64::from(high) << 32 | u64::from(low);
    let directory = data.attributes & abi::ATTRIBUTE_DIRECTORY != 0;
    Ok(Entry {
        id,
        kind: if directory {
            Kind::Directory
        } else {
            Kind::File
        },
        name: RawName {
            encoding: NameEncoding::Utf16le,
            hex: to_hex(&name),
        },
        bytes: Some(if directory {
            0
        } else {
            long(data.size, data.size_high)
        }),
        packed_bytes: Some(long(data.packed_size, data.packed_size_high)),
        // The reference uses 0 for "not available".
        crc32: Some(data.crc32 as u32).filter(|&crc| crc != 0),
        modified: Some(data.time as u32)
            .filter(|&t| t != 0)
            .map(Time::DosLocal),
    })
}

fn failure(code: i32, what: &str) -> Failure {
    let (class, why) = match code {
        abi::BAD_DATA => (Class::ChecksumMismatch, "the data is damaged"),
        abi::BAD_ARCHIVE => (Class::InvalidArchive, "the archive is damaged"),
        abi::UNKNOWN_FORMAT => (Class::InvalidArchive, "it is another format"),
        abi::NOT_SUPPORTED => (Class::Unsupported, "the module does not support it"),
        abi::NO_MEMORY => (Class::Io, "the module had not enough memory"),
        abi::OPEN_ERROR
        | abi::CREATE_ERROR
        | abi::CLOSE_ERROR
        | abi::READ_ERROR
        | abi::WRITE_ERROR => (Class::Io, "a file operation failed"),
        // Also a module that stopped by itself; the host knows whether it
        // asked.
        abi::ABORTED => (Class::Internal, "the module stopped"),
        _ => (Class::Internal, "the module gave an unknown error"),
    };
    Failure::new(class, format!("could not {what}: {why}")).with_code(format!("wcx:{code}"))
}

pub struct WcxProvider {
    functions: Result<Functions, Failure>,
    identity: Identity,
    work: PathBuf,
    source: PathBuf,
    entries: Vec<Entry>,
}

impl WcxProvider {
    /// Load the module. `work` is an empty private folder.
    pub fn new(module: &Path, work: &Path, identity: Identity) -> Self {
        Self {
            functions: load(module),
            identity,
            work: work.into(),
            source: PathBuf::new(),
            entries: Vec::new(),
        }
    }

    /// The module reads a file, so the host's source becomes one.
    fn copy_source(&mut self, wire: &mut Wire, extension: Option<&str>) -> Result<(), Failure> {
        self.source = self.work.join("source");
        if let Some(extension) = extension {
            self.source.set_extension(extension);
        }
        let mut file = File::create_new(&self.source).map_err(io_failure)?;
        let mut at = 0;
        while at < wire.length() {
            let part = (wire.length() - at).min(crate::frame::MAX_DATA as u64);
            file.write_all(&wire.read(at, part as usize)?)
                .map_err(io_failure)?;
            at += part;
        }
        Ok(())
    }
}

impl Provider for WcxProvider {
    fn hello(&self) -> Result<Hello, Failure> {
        let functions = self.functions.as_ref().map_err(Clone::clone)?;
        Ok(Hello {
            protocol: 1,
            provider: self.identity.clone(),
            backend: Backend::WindowsModule {
                abi: WCX_ABI.into(),
                abi_version: WCX_ABI_VERSION.into(),
                machine: Machine::CURRENT.map_or("unknown", Machine::name).into(),
                functions: functions.names.clone(),
                declared: functions.caps as u32,
            },
            formats: vec![Format {
                id: format!("{}.archive", self.identity.id),
                operations: vec![Operation::List, Operation::Read],
            }],
            requires: Vec::new(),
        })
    }

    fn open(&mut self, wire: &mut Wire, extension: Option<&str>) -> Result<(), Failure> {
        let _ = OUTLET.set(wire.outlet());
        self.copy_source(wire, extension)?;
        let functions = self.functions.as_ref().map_err(Clone::clone)?;
        let mut open = Open::new(functions, &self.source, abi::OPEN_LIST)?;
        let output = self.work.join("entry");
        while let Some(entry) = open.header(self.entries.len() as u64)? {
            wire.entry(entry.clone())?;
            self.entries.push(entry);
            open.process(abi::SKIP, &output)?;
        }
        Ok(())
    }

    /// Go through the archive once, as the interface wants it. The module
    /// must show the entries of the listing again, in the same order.
    fn read(&mut self, wire: &mut Wire, entries: &[u64]) -> Result<(), Failure> {
        let functions = self.functions.as_ref().map_err(Clone::clone)?;
        let Some(&last) = entries.last() else {
            return Ok(());
        };
        let mut open = Open::new(functions, &self.source, abi::OPEN_EXTRACT)?;
        let output = self.work.join("entry");
        for id in 0..=last {
            let again = open.header(id)?;
            if again.as_ref() != self.entries.get(id as usize) {
                return Err(Failure::new(
                    Class::Internal,
                    format!("the module shows another entry {id} than in the listing"),
                ));
            }
            if entries.binary_search(&id).is_err() {
                wire.check()?;
                open.process(abi::SKIP, &output)?;
                continue;
            }
            wire.begin(id)?;
            let directory = self.entries[id as usize].kind == Kind::Directory;
            let operation = if directory { abi::SKIP } else { abi::EXTRACT };
            let mut result = open.process(operation, &output);
            if result.is_ok() && !directory {
                result = send_file(wire, &output);
            } else if result.is_err() {
                // The module's "stopped" is the host's cancel when there was one.
                wire.check()?;
            }
            let _ = fs::remove_file(&output);
            wire.finish(result)?;
        }
        Ok(())
    }
}

fn send_file(wire: &mut Wire, path: &Path) -> Result<(), Failure> {
    // A link would lead out of the folder.
    let regular = fs::symlink_metadata(path).is_ok_and(|metadata| metadata.is_file());
    if !regular {
        return Err(Failure::new(
            Class::Unsupported,
            "the module reports success and wrote no file; one that unpacks at close is not supported",
        ));
    }
    let mut file = File::open(path).map_err(io_failure)?;
    let mut chunk = vec![0; crate::frame::MAX_DATA];
    loop {
        match file.read(&mut chunk).map_err(io_failure)? {
            0 => return Ok(()),
            count => wire.write(&chunk[..count])?,
        }
    }
}

fn io_failure(error: io::Error) -> Failure {
    let code = error.raw_os_error().unwrap_or(0);
    Failure::new(Class::Io, format!("the worker's private file: {error}"))
        .with_code(format!("windows:{code}"))
}
