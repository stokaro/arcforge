//! File names and read-only streams offered to Explorer's virtual file receiver.

use std::ffi::c_void;
use std::io::{Read, Seek, SeekFrom};
use std::mem::{ManuallyDrop, offset_of, size_of};
use std::sync::{Arc, Mutex, OnceLock, mpsc};

use windows_api::Win32::Foundation::{
    E_NOTIMPL, E_POINTER, S_FALSE, S_OK, STG_E_ACCESSDENIED, STG_E_INVALIDFUNCTION,
    STG_E_READFAULT, STG_E_WRITEFAULT,
};
use windows_api::Win32::System::Com::{
    CO_MTA_USAGE_COOKIE, CoDecrementMTAUsage, CoIncrementMTAUsage, ISequentialStream_Impl, IStream,
    IStream_Impl, LOCKTYPE, STATFLAG, STATSTG, STGC, STGM_READ, STGMEDIUM, STGMEDIUM_0,
    STGTY_STREAM, STREAM_SEEK, STREAM_SEEK_CUR, STREAM_SEEK_END, STREAM_SEEK_SET, TYMED_ISTREAM,
};
use windows_api::Win32::UI::Shell::{
    FD_ATTRIBUTES, FD_FILESIZE, FD_UNICODE, FD_WRITESTIME, FILEDESCRIPTORW, FILEGROUPDESCRIPTORW,
};
use windows_core::{AgileReference, HRESULT, Ref, implement};
use windows_sys::Win32::Storage::FileSystem::{FILE_ATTRIBUTE_DIRECTORY, FILE_ATTRIBUTE_NORMAL};

/// Checked metadata from the archive extraction plan. A directory has no
/// payload, and a regular file can have an unknown length until decoded.
pub struct VirtualFile {
    pub name: String,
    pub size: Option<u64>,
    pub modified_utc: Option<i64>,
    pub contents: Option<Arc<dyn Fn() -> Result<VirtualContent, String> + Send + Sync>>,
}

trait SeekRead: Seek + Read + Send {}
impl<T: Seek + Read + Send> SeekRead for T {}

/// A verified private payload. Its handle and cleanup live as long as
/// Explorer holds the stream, and its path is never part of a file drop.
pub struct VirtualContent {
    reader: Mutex<Box<dyn SeekRead>>,
    length: u64,
}

impl VirtualContent {
    pub fn new(reader: impl Read + Seek + Send + 'static, length: u64) -> Self {
        Self {
            reader: Mutex::new(Box::new(reader)),
            length,
        }
    }
}

pub(super) fn descriptors(entries: &[VirtualFile]) -> Option<Vec<u8>> {
    let count = u32::try_from(entries.len()).ok()?;
    if count == 0 || count > i32::MAX as u32 {
        return None;
    }
    let length = entries
        .len()
        .checked_mul(size_of::<FILEDESCRIPTORW>())?
        .checked_add(offset_of!(FILEGROUPDESCRIPTORW, fgd))?;
    let mut group = Vec::new();
    group.try_reserve_exact(length).ok()?;
    group.extend(count.to_le_bytes());
    for entry in entries {
        let mut name = [0; 260];
        let mut units = entry.name.encode_utf16();
        for unit in &mut name[..259] {
            let Some(next) = units.next() else { break };
            if next == 0 {
                return None;
            }
            *unit = next;
        }
        if name[0] == 0 || units.next().is_some() {
            return None;
        }
        let mut descriptor = FILEDESCRIPTORW {
            cFileName: name,
            dwFlags: (FD_ATTRIBUTES.0 | FD_UNICODE.0) as u32,
            ..Default::default()
        };
        if entry.contents.is_some() {
            descriptor.dwFileAttributes = FILE_ATTRIBUTE_NORMAL;
            if let Some(size) = entry.size {
                descriptor.dwFlags |= FD_FILESIZE.0 as u32;
                descriptor.nFileSizeHigh = (size >> 32) as u32;
                descriptor.nFileSizeLow = size as u32;
            }
        } else {
            descriptor.dwFileAttributes = FILE_ATTRIBUTE_DIRECTORY;
        }
        if let Some(ticks) = entry.modified_utc.and_then(file_time) {
            descriptor.dwFlags |= FD_WRITESTIME.0 as u32;
            descriptor.ftLastWriteTime.dwHighDateTime = (ticks >> 32) as u32;
            descriptor.ftLastWriteTime.dwLowDateTime = ticks as u32;
        }
        // SAFETY: FILEDESCRIPTORW is a packed Windows wire record with no
        // padding, and each field is initialized. The bytes are copied here.
        group.extend_from_slice(unsafe {
            std::slice::from_raw_parts(
                (&raw const descriptor).cast::<u8>(),
                size_of::<FILEDESCRIPTORW>(),
            )
        });
    }
    Some(group)
}

fn file_time(seconds: i64) -> Option<u64> {
    let since_1601 = u64::try_from(seconds.checked_add(11_644_473_600)?).ok()?;
    since_1601.checked_mul(10_000_000)
}

pub(super) fn background_stream(
    content: VirtualContent,
) -> windows_core::Result<AgileReference<IStream>> {
    let cleanup = StreamApartment::cleanup()?;
    // SAFETY: Called on a fresh worker. COM enters it into the MTA and
    // returns a usage cookie that keeps the MTA alive after the worker exits.
    let cookie = unsafe { CoIncrementMTAUsage() }?;
    let stream: IStream = ReadOnlyStream {
        content: Some(Arc::new(content)),
        position: Mutex::new(0),
        apartment: Some(Arc::new(StreamApartment {
            cookie: cookie.0 as usize,
            cleanup,
        })),
    }
    .into();
    // Marshal the MTA stream back to the window's OLE apartment. Large
    // reads and CopyTo are served in the MTA, away from window input.
    AgileReference::new(&stream)
}

struct StreamApartment {
    cookie: usize,
    cleanup: &'static mpsc::Sender<usize>,
}

impl StreamApartment {
    fn cleanup() -> windows_core::Result<&'static mpsc::Sender<usize>> {
        static CLEANUP: OnceLock<std::io::Result<mpsc::Sender<usize>>> = OnceLock::new();
        CLEANUP
            .get_or_init(|| {
                let (send, receive) = mpsc::channel::<usize>();
                std::thread::Builder::new()
                    .name("archive-drop-com".into())
                    .spawn(move || {
                        for cookie in receive {
                            // SAFETY: Each value uniquely owns the usage
                            // increment returned by COM. Release is allowed
                            // from a different thread.
                            let _ =
                                unsafe { CoDecrementMTAUsage(CO_MTA_USAGE_COOKIE(cookie as _)) };
                        }
                    })?;
                Ok(send)
            })
            .as_ref()
            .map_err(|error| {
                windows_core::Error::from_hresult(HRESULT::from_win32(
                    error.raw_os_error().unwrap_or(8) as u32,
                ))
            })
    }
}

impl Drop for StreamApartment {
    fn drop(&mut self) {
        // COM can wait for the last MTA call during teardown, so the
        // stream destructor cannot release its own cookie synchronously.
        let _ = self.cleanup.send(self.cookie);
    }
}

pub(super) fn empty_stream() -> IStream {
    ReadOnlyStream {
        content: None,
        position: Mutex::new(0),
        apartment: None,
    }
    .into()
}

pub(super) fn medium(stream: IStream) -> STGMEDIUM {
    STGMEDIUM {
        tymed: TYMED_ISTREAM.0 as u32,
        u: STGMEDIUM_0 {
            pstm: ManuallyDrop::new(Some(stream)),
        },
        pUnkForRelease: ManuallyDrop::new(None),
    }
}

#[implement(IStream, Agile = false)]
struct ReadOnlyStream {
    content: Option<Arc<VirtualContent>>,
    position: Mutex<u64>,
    apartment: Option<Arc<StreamApartment>>,
}

impl ReadOnlyStream {
    fn length(&self) -> u64 {
        self.content.as_ref().map_or(0, |content| content.length)
    }

    fn read_chunk(&self, buffer: &mut [u8]) -> windows_core::Result<usize> {
        let Some(content) = &self.content else {
            return Ok(0);
        };
        let mut position = self.position.lock().map_err(|_| STG_E_READFAULT)?;
        let count = buffer.len().min(
            content
                .length
                .saturating_sub(*position)
                .min(usize::MAX as u64) as usize,
        );
        if count == 0 {
            return Ok(0);
        }
        let mut reader = content.reader.lock().map_err(|_| STG_E_READFAULT)?;
        reader
            .seek(SeekFrom::Start(*position))
            .map_err(|_| STG_E_READFAULT)?;
        let read = reader
            .read(&mut buffer[..count])
            .map_err(|_| STG_E_READFAULT)?;
        if read == 0 {
            return Err(STG_E_READFAULT.into());
        }
        *position += read as u64;
        Ok(read)
    }
}

impl ISequentialStream_Impl for ReadOnlyStream_Impl {
    fn Read(&self, output: *mut c_void, count: u32, read: *mut u32) -> HRESULT {
        if count != 0 && output.is_null() {
            return E_POINTER;
        }
        let mut bytes = [0; 16 * 1024];
        let mut total = 0;
        let result = loop {
            let remaining = (count - total) as usize;
            if remaining == 0 {
                break S_OK;
            }
            let chunk = remaining.min(bytes.len());
            match self.read_chunk(&mut bytes[..chunk]) {
                Ok(0) => break S_FALSE,
                Ok(length) => {
                    // SAFETY: COM guarantees count writable bytes. The local
                    // buffer is initialized and disjoint from the destination.
                    unsafe {
                        std::ptr::copy_nonoverlapping(
                            bytes.as_ptr(),
                            output.cast::<u8>().add(total as usize),
                            length,
                        );
                    }
                    total += length as u32;
                }
                Err(error) => break error.code(),
            }
        };
        // SAFETY: The optional count is a caller-owned output parameter.
        unsafe { write_count(read, total) };
        result
    }

    fn Write(&self, _: *const c_void, _: u32, written: *mut u32) -> HRESULT {
        // SAFETY: The optional count is a caller-owned output parameter.
        unsafe { write_count(written, 0) };
        STG_E_ACCESSDENIED
    }
}

impl IStream_Impl for ReadOnlyStream_Impl {
    fn Seek(&self, offset: i64, base: STREAM_SEEK, position: *mut u64) -> windows_core::Result<()> {
        let mut cursor = self.position.lock().map_err(|_| STG_E_READFAULT)?;
        let start = match base {
            STREAM_SEEK_SET => 0,
            STREAM_SEEK_CUR => *cursor,
            STREAM_SEEK_END => self.length(),
            _ => return Err(STG_E_INVALIDFUNCTION.into()),
        };
        let next = start
            .checked_add_signed(offset)
            .ok_or(STG_E_INVALIDFUNCTION)?;
        *cursor = next;
        // SAFETY: COM supplies an optional writable position.
        unsafe { write_count(position, next) };
        Ok(())
    }

    fn SetSize(&self, _: u64) -> windows_core::Result<()> {
        Err(STG_E_ACCESSDENIED.into())
    }

    fn CopyTo(
        &self,
        target: Ref<IStream>,
        count: u64,
        read: *mut u64,
        written: *mut u64,
    ) -> windows_core::Result<()> {
        let target = target.ok()?;
        let mut bytes = [0; 16 * 1024];
        let mut total_read = 0;
        let mut total_written = 0;
        let result = (|| {
            while total_read < count {
                let chunk = (count - total_read).min(bytes.len() as u64) as usize;
                let length = self.read_chunk(&mut bytes[..chunk])? as u32;
                if length == 0 {
                    break;
                }
                total_read += u64::from(length);
                let mut sent = 0;
                // SAFETY: Both the initialized bytes and the output count
                // remain live through the synchronous COM call.
                let status =
                    unsafe { target.Write(bytes.as_ptr().cast(), length, Some(&raw mut sent)) };
                total_written += u64::from(sent);
                status.ok()?;
                if sent != length {
                    return Err(STG_E_WRITEFAULT.into());
                }
            }
            Ok(())
        })();
        // SAFETY: Both counts are optional, caller-owned output parameters.
        unsafe {
            write_count(read, total_read);
            write_count(written, total_written);
        }
        result
    }

    fn Commit(&self, _: &STGC) -> windows_core::Result<()> {
        Ok(())
    }

    fn Revert(&self) -> windows_core::Result<()> {
        Err(STG_E_ACCESSDENIED.into())
    }

    fn LockRegion(&self, _: u64, _: u64, _: &LOCKTYPE) -> windows_core::Result<()> {
        Err(E_NOTIMPL.into())
    }

    fn UnlockRegion(&self, _: u64, _: u64, _: u32) -> windows_core::Result<()> {
        Err(E_NOTIMPL.into())
    }

    fn Stat(&self, stat: *mut STATSTG, _: &STATFLAG) -> windows_core::Result<()> {
        if stat.is_null() {
            return Err(E_POINTER.into());
        }
        // SAFETY: COM supplies writable storage for one STATSTG.
        unsafe {
            stat.write(STATSTG {
                r#type: STGTY_STREAM.0 as u32,
                cbSize: self.length(),
                grfMode: STGM_READ,
                ..STATSTG::default()
            });
        }
        Ok(())
    }

    fn Clone(&self) -> windows_core::Result<IStream> {
        Ok(ReadOnlyStream {
            content: self.content.clone(),
            position: Mutex::new(*self.position.lock().map_err(|_| STG_E_READFAULT)?),
            apartment: self.apartment.clone(),
        }
        .into())
    }
}

/// The caller must pass null or an output pointer supplied by COM.
unsafe fn write_count<T>(out: *mut T, value: T) {
    if !out.is_null() {
        // SAFETY: Guaranteed by this function's caller.
        unsafe { out.write(value) };
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn descriptor_records_unicode_names_large_sizes_and_directory_attributes() {
        let entries = [
            VirtualFile {
                name: "Notes".into(),
                size: None,
                modified_utc: None,
                contents: None,
            },
            VirtualFile {
                name: "Notes\\Guide café.txt".into(),
                size: Some(5 << 32 | 13),
                modified_utc: Some(0),
                contents: Some(Arc::new(|| unreachable!())),
            },
        ];
        let group = descriptors(&entries).unwrap();
        let group_header = offset_of!(FILEGROUPDESCRIPTORW, fgd);
        assert_eq!(group[..group_header], 2u32.to_le_bytes());
        let first = &group[group_header..][..size_of::<FILEDESCRIPTORW>()];
        let second = &group[group_header + first.len()..];
        let read = |bytes: &[u8], offset| {
            u32::from_le_bytes(bytes[offset..offset + 4].try_into().unwrap())
        };
        assert_eq!(
            read(first, offset_of!(FILEDESCRIPTORW, dwFileAttributes)),
            FILE_ATTRIBUTE_DIRECTORY
        );
        assert_eq!(read(second, offset_of!(FILEDESCRIPTORW, nFileSizeHigh)), 5);
        assert_eq!(read(second, offset_of!(FILEDESCRIPTORW, nFileSizeLow)), 13);
        assert_eq!(
            read(second, offset_of!(FILEDESCRIPTORW, dwFlags)),
            (FD_ATTRIBUTES.0 | FD_UNICODE.0 | FD_FILESIZE.0 | FD_WRITESTIME.0) as u32
        );
        let name = second[offset_of!(FILEDESCRIPTORW, cFileName)..]
            .as_chunks::<2>()
            .0
            .iter()
            .map(|&pair| u16::from_le_bytes(pair))
            .take_while(|unit| *unit != 0)
            .collect::<Vec<_>>();
        assert_eq!(String::from_utf16(&name).unwrap(), entries[1].name);
        assert_eq!(file_time(0), Some(116_444_736_000_000_000));
    }

    #[test]
    fn unknown_length_file_has_file_attributes_without_a_claimed_size() {
        let entry = VirtualFile {
            name: "Guide.txt".into(),
            size: None,
            modified_utc: None,
            contents: Some(Arc::new(|| unreachable!())),
        };
        let group = descriptors(&[entry]).unwrap();
        let data = &group[offset_of!(FILEGROUPDESCRIPTORW, fgd)..];
        let field = |offset| u32::from_le_bytes(data[offset..offset + 4].try_into().unwrap());
        assert_eq!(
            field(offset_of!(FILEDESCRIPTORW, dwFileAttributes)),
            FILE_ATTRIBUTE_NORMAL
        );
        assert_eq!(
            field(offset_of!(FILEDESCRIPTORW, dwFlags)) & FD_FILESIZE.0 as u32,
            0
        );
    }

    #[test]
    fn background_stream_serves_reads_away_from_the_window_apartment() {
        use std::io::{Cursor, Result};

        struct ThreadProbe {
            bytes: Cursor<[u8; 3]>,
            reader: Arc<Mutex<Option<std::thread::ThreadId>>>,
        }

        impl Read for ThreadProbe {
            fn read(&mut self, buffer: &mut [u8]) -> Result<usize> {
                self.reader
                    .lock()
                    .unwrap()
                    .replace(std::thread::current().id());
                self.bytes.read(buffer)
            }
        }

        impl Seek for ThreadProbe {
            fn seek(&mut self, position: SeekFrom) -> Result<u64> {
                self.bytes.seek(position)
            }
        }

        let _apartment = super::super::OleApartment::enter().unwrap();
        let reader = Arc::new(Mutex::new(None));
        let probe = ThreadProbe {
            bytes: Cursor::new(*b"zip"),
            reader: Arc::clone(&reader),
        };
        let reference = std::thread::spawn(|| background_stream(VirtualContent::new(probe, 3)))
            .join()
            .unwrap()
            .unwrap();
        let stream = reference.resolve().unwrap();
        let mut bytes = [0; 3];
        let mut count = 0;
        // SAFETY: Both output buffers stay live through the COM call.
        assert_eq!(
            unsafe { stream.Read(bytes.as_mut_ptr().cast(), 3, Some(&raw mut count)) },
            S_OK
        );
        assert_eq!(bytes, *b"zip");
        assert_eq!(count, 3);
        assert_ne!(reader.lock().unwrap().unwrap(), std::thread::current().id());
    }

    #[test]
    fn stream_clones_share_bytes_with_independent_positions() {
        use windows_api::Win32::System::Com::STATFLAG_NONAME;

        let stream: IStream = ReadOnlyStream {
            content: Some(Arc::new(VirtualContent::new(
                std::io::Cursor::new(*b"archive"),
                7,
            ))),
            position: Mutex::new(0),
            apartment: None,
        }
        .into();
        // SAFETY: Each output points to live, appropriately sized storage.
        unsafe {
            let mut stat = STATSTG::default();
            stream.Stat(&raw mut stat, STATFLAG_NONAME).unwrap();
            assert_eq!(stat.cbSize, 7);
            stream.Seek(2, STREAM_SEEK_SET, None).unwrap();
            let cloned = IStream::Clone(&stream).unwrap();
            stream.Seek(-1, STREAM_SEEK_END, None).unwrap();
            let mut out = [0; 7];
            let mut read = 0;
            assert_eq!(
                stream.Read(out.as_mut_ptr().cast(), 7, Some(&raw mut read)),
                S_FALSE
            );
            assert_eq!(&out[..read as usize], b"e");
            assert_eq!(
                cloned.Read(out.as_mut_ptr().cast(), 5, Some(&raw mut read)),
                S_OK
            );
            assert_eq!(&out[..read as usize], b"chive");
            assert_eq!(
                cloned.Write(out.as_ptr().cast(), 5, None),
                STG_E_ACCESSDENIED
            );
        }
    }

    #[test]
    fn filenames_that_do_not_fit_one_descriptor_are_not_truncated() {
        let mut entry = VirtualFile {
            name: "a".repeat(259),
            size: Some(0),
            modified_utc: None,
            contents: Some(Arc::new(|| unreachable!())),
        };
        assert!(descriptors(std::slice::from_ref(&entry)).is_some());
        entry.name.push('é');
        assert!(descriptors(&[entry]).is_none());
    }
}
