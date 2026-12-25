//! The exported C functions: the library's only unsafe code.
//!
//! Each function checks its pointers, turns them into references for the
//! duration of the call, and hands those to the safe code in `types`. The
//! header states what a caller must guarantee: a handle pointer is NULL or
//! one this library returned and has not freed; a string is NULL or a
//! NUL-terminated buffer; an array of `count` elements is readable for
//! that many. Every function catches a Rust panic and returns
//! `ARCFORGE_STATUS_INTERNAL`; none unwinds into its caller.

use std::ffi::{CStr, c_char, c_void};
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::Arc;

use arcforge_sdk::Error;

use crate::folder::{ArcforgeFolder, ArcforgeFolderItem, ArcforgeFolderOmission};
use crate::types::{
    self, ArcforgeArchive, ArcforgeCache, ArcforgeCreateOptions, ArcforgeCreateResult,
    ArcforgeEntry, ArcforgeExtractOptions, ArcforgeExtractResult, ArcforgeJob, ArcforgeLimits,
    ArcforgeMember, ArcforgeProgress, ArcforgeReads, ArcforgeSaveResult, ArcforgeStatus,
    ArcforgeString, ArcforgeTestResult, invalid,
};

static VERSION: &CStr =
    match CStr::from_bytes_with_nul(concat!(env!("CARGO_PKG_VERSION"), "\0").as_bytes()) {
        Ok(version) => version,
        Err(_) => panic!("the version has no NUL"),
    };

/// The ABI version: the number in the shared library's name. Programs
/// built against one ABI version do not load another.
const ABI_VERSION: u32 = 0;

/// A progress callback. It runs on the thread of the call or on a thread
/// the library starts for the work, never on two threads at once, and never
/// after the call returns. It may call `arcforge_job_cancel`; it must not
/// start another call with the same job.
pub type ArcforgeProgressFn =
    Option<unsafe extern "C" fn(progress: *const ArcforgeProgress, user_data: *mut c_void)>;

/// The caller's callback and its data.
#[derive(Clone, Copy)]
struct Callback {
    function: unsafe extern "C" fn(*const ArcforgeProgress, *mut c_void),
    user_data: *mut c_void,
}

// SAFETY: the header requires the callback and `user_data` to be usable
// from any thread. The job's reporter calls it under a lock, one call at a
// time, and never after the operation returns.
unsafe impl Send for Callback {}
// SAFETY: as for `Send`; the callback is only ever called, never changed.
unsafe impl Sync for Callback {}

impl Callback {
    fn call(self, progress: arcforge_sdk::Progress) {
        let progress = ArcforgeProgress::from_progress(progress);
        // SAFETY: the caller gave a function of this signature, and the
        // progress value lives until it returns.
        unsafe { (self.function)(&progress, self.user_data) }
    }
}

/// `pointer` as a shared reference, or `None` when it is NULL.
///
/// # Safety
///
/// `pointer` is NULL or points to a live `T` that nothing changes for `'a`.
unsafe fn reference<'a, T>(pointer: *const T) -> Option<&'a T> {
    // SAFETY: as the caller guarantees.
    unsafe { pointer.as_ref() }
}

/// A NUL-terminated UTF-8 string, or `None` for NULL.
///
/// # Safety
///
/// `pointer` is NULL or a NUL-terminated buffer readable for `'a`.
unsafe fn text<'a>(pointer: *const c_char, what: &str) -> Result<Option<&'a str>, Error> {
    if pointer.is_null() {
        return Ok(None);
    }
    // SAFETY: as the caller guarantees.
    let bytes = unsafe { CStr::from_ptr(pointer) };
    bytes
        .to_str()
        .map(Some)
        .map_err(|_| invalid(&format!("{what} is not UTF-8")))
}

/// A string that must be there.
///
/// # Safety
///
/// As for [`text`].
unsafe fn required<'a>(pointer: *const c_char, what: &str) -> Result<&'a str, Error> {
    // SAFETY: as the caller guarantees.
    unsafe { text(pointer, what) }?.ok_or_else(|| invalid(&format!("{what} is NULL")))
}

/// `count` elements at `pointer`; NULL only with a count of 0.
///
/// # Safety
///
/// `pointer` is readable for `count` elements of `T` for `'a`.
unsafe fn elements<'a, T>(pointer: *const T, count: usize, what: &str) -> Result<&'a [T], Error> {
    if count == 0 {
        return Ok(&[]);
    }
    if pointer.is_null() {
        return Err(invalid(&format!("{what} is NULL")));
    }
    // SAFETY: as the caller guarantees; the pointer is not NULL.
    Ok(unsafe { std::slice::from_raw_parts(pointer, count) })
}

/// Write `value` to `out` when it is not NULL.
///
/// # Safety
///
/// `out` is NULL or writable for one `T`.
unsafe fn store<T>(out: *mut T, value: T) {
    if !out.is_null() {
        // SAFETY: as the caller guarantees; `T` is plain data.
        unsafe { out.write(value) }
    }
}

/// Run `body` for the job at `job`: record its message, map its error to a
/// status and catch a panic.
///
/// # Safety
///
/// `job` is NULL or a job this library returned and has not freed.
unsafe fn run(
    job: *mut ArcforgeJob,
    body: impl FnOnce(&ArcforgeJob) -> Result<(), Error>,
) -> ArcforgeStatus {
    // SAFETY: as the caller guarantees.
    let Some(job) = (unsafe { reference(job) }) else {
        return ArcforgeStatus::InvalidArgument;
    };
    job.set_warnings(&[]);
    match catch_unwind(AssertUnwindSafe(|| body(job))) {
        Ok(Ok(())) => {
            job.set_message("");
            ArcforgeStatus::Ok
        }
        Ok(Err(error)) => {
            job.set_message(error.message());
            ArcforgeStatus::from_code(error.code())
        }
        Err(_) => {
            job.set_message("internal error in the ArcForge library; please report it");
            ArcforgeStatus::Internal
        }
    }
}

/// The library's version, such as "0.1.0". Static; do not free it.
#[unsafe(no_mangle)]
pub extern "C" fn arcforge_version() -> *const c_char {
    VERSION.as_ptr()
}

/// The ABI version, the number in the shared library's file name.
#[unsafe(no_mangle)]
pub extern "C" fn arcforge_abi_version() -> u32 {
    ABI_VERSION
}

/// The name of a status, such as "ARCFORGE_STATUS_CANCELED", or
/// "ARCFORGE_STATUS_UNKNOWN". Static; do not free it.
#[unsafe(no_mangle)]
pub extern "C" fn arcforge_status_name(status: i32) -> *const c_char {
    ArcforgeStatus::name(status).as_ptr()
}

/// A new job without limits or a progress callback. Free it with
/// `arcforge_job_free`.
#[unsafe(no_mangle)]
pub extern "C" fn arcforge_job_new() -> *mut ArcforgeJob {
    Box::into_raw(Box::new(ArcforgeJob::new()))
}

/// Free a job. NULL does nothing. No call may be using it.
///
/// # Safety
///
/// `job` is NULL or a job this library returned and has not freed.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn arcforge_job_free(job: *mut ArcforgeJob) {
    if !job.is_null() {
        // SAFETY: the pointer came from `Box::into_raw` in `arcforge_job_new`.
        drop(unsafe { Box::from_raw(job) });
    }
}

/// Cancel the job's call that runs and every later call with it. Safe to
/// call from any thread and from the progress callback.
///
/// # Safety
///
/// `job` is NULL or a job this library returned and has not freed.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn arcforge_job_cancel(job: *const ArcforgeJob) {
    // SAFETY: as the caller guarantees.
    if let Some(job) = unsafe { reference(job) } {
        job.cancel();
    }
}

/// Hold the job's later calls to `limits`; NULL removes every limit.
///
/// # Safety
///
/// `job` is NULL or a live job; `limits` is NULL or readable.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn arcforge_job_set_limits(
    job: *mut ArcforgeJob,
    limits: *const ArcforgeLimits,
) -> ArcforgeStatus {
    // SAFETY: as the caller guarantees.
    let limits = unsafe { reference(limits) }.copied().unwrap_or_default();
    // SAFETY: as the caller guarantees.
    unsafe {
        run(job, |job| {
            job.set_limits(limits);
            Ok(())
        })
    }
}

/// Call `callback` with `user_data` as the job's calls go on; NULL removes
/// the callback. See `arcforge_progress_fn` for the threads it runs on.
///
/// # Safety
///
/// `job` is NULL or a live job. `callback` and `user_data` stay usable
/// from any thread for as long as the job makes calls.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn arcforge_job_set_progress(
    job: *mut ArcforgeJob,
    callback: ArcforgeProgressFn,
    user_data: *mut c_void,
) -> ArcforgeStatus {
    let report: Option<types::Report> = callback.map(|function| {
        let callback = Callback {
            function,
            user_data,
        };
        Arc::new(move |progress| callback.call(progress)) as types::Report
    });
    // SAFETY: as the caller guarantees.
    unsafe {
        run(job, |job| {
            job.set_progress(report);
            Ok(())
        })
    }
}

/// The message of the job's last call: a sentence that says what failed,
/// or "" after a success. It stays valid until the next call with the job
/// or `arcforge_job_free`. NULL for a NULL job.
///
/// # Safety
///
/// `job` is NULL or a live job.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn arcforge_job_message(job: *const ArcforgeJob) -> *const c_char {
    // SAFETY: as the caller guarantees.
    unsafe { reference(job) }.map_or(std::ptr::null(), ArcforgeJob::message)
}

/// How many warnings the job's last call gave: what a successful call did
/// that the caller should know, such as a symbolic link stored with a
/// target that is absolute or leads out of the archive. 0 for a NULL job.
///
/// # Safety
///
/// `job` is NULL or a live job.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn arcforge_job_warning_count(job: *const ArcforgeJob) -> usize {
    // SAFETY: as the caller guarantees.
    unsafe { reference(job) }.map_or(0, ArcforgeJob::warning_count)
}

/// Warning `index` of the job's last call, a sentence. It stays valid until
/// the next call with the job or `arcforge_job_free`. NULL for a NULL job
/// or an index from `arcforge_job_warning_count` on.
///
/// # Safety
///
/// `job` is NULL or a live job.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn arcforge_job_warning(
    job: *const ArcforgeJob,
    index: usize,
) -> *const c_char {
    // SAFETY: as the caller guarantees.
    unsafe { reference(job) }.map_or(std::ptr::null(), |job| job.warning(index))
}

/// Open the archive at `path` (UTF-8) and read its list of entries.
/// `password` is NULL or the UTF-8 password of an encrypted archive. On
/// success `*out` is a new archive handle; free it with
/// `arcforge_archive_free`.
///
/// # Safety
///
/// `job` is NULL or a live job; `path` and `password` are NULL or
/// NUL-terminated; `out` is NULL or writable.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn arcforge_archive_open(
    job: *mut ArcforgeJob,
    path: *const c_char,
    password: *const c_char,
    out: *mut *mut ArcforgeArchive,
) -> ArcforgeStatus {
    // SAFETY: as the caller guarantees.
    unsafe {
        run(job, |job| {
            if out.is_null() {
                return Err(invalid("out is NULL"));
            }
            let path = required(path, "path")?;
            let password = text(password, "password")?;
            let archive = types::open(&job.job(), path, password)?;
            store(out, Box::into_raw(Box::new(archive)));
            Ok(())
        })
    }
}

/// Free an archive handle and the entry paths it holds. NULL does nothing.
///
/// # Safety
///
/// `archive` is NULL or a handle this library returned and has not freed.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn arcforge_archive_free(archive: *mut ArcforgeArchive) {
    if !archive.is_null() {
        // SAFETY: the pointer came from `Box::into_raw` in `arcforge_archive_open`.
        drop(unsafe { Box::from_raw(archive) });
    }
}

/// The archive's format, such as "zip", "7z" or "tar-pax", as the
/// capability report names it. Valid until `arcforge_archive_free`; NULL
/// for a NULL archive.
///
/// # Safety
///
/// `archive` is NULL or a live archive handle.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn arcforge_archive_format(archive: *const ArcforgeArchive) -> *const c_char {
    // SAFETY: as the caller guarantees.
    unsafe { reference(archive) }.map_or(std::ptr::null(), ArcforgeArchive::format)
}

/// The number of entries; 0 for a NULL archive.
///
/// # Safety
///
/// `archive` is NULL or a live archive handle.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn arcforge_archive_entry_count(archive: *const ArcforgeArchive) -> usize {
    // SAFETY: as the caller guarantees.
    unsafe { reference(archive) }.map_or(0, ArcforgeArchive::entry_count)
}

/// Fill `*out` with the entry at `index`, from 0, in the archive's order.
/// Returns `ARCFORGE_STATUS_INVALID_ARGUMENT` for a NULL argument or an index past
/// the end. This call has no job, so it sets no message.
///
/// # Safety
///
/// `archive` is NULL or a live archive handle; `out` is NULL or writable.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn arcforge_archive_entry(
    archive: *const ArcforgeArchive,
    index: usize,
    out: *mut ArcforgeEntry,
) -> ArcforgeStatus {
    // SAFETY: as the caller guarantees.
    let Some(archive) = (unsafe { reference(archive) }) else {
        return ArcforgeStatus::InvalidArgument;
    };
    match archive.entry(index) {
        Some(entry) if !out.is_null() => {
            // SAFETY: `out` is writable, as the caller guarantees.
            unsafe { store(out, entry) };
            ArcforgeStatus::Ok
        }
        _ => ArcforgeStatus::InvalidArgument,
    }
}

/// Start positioned reads. On success, *out owns a checked source
/// independent of the archive. Keep the source file available and unchanged.
/// Free the result with arcforge_reads_free.
///
/// # Safety
///
/// Handles are live or NULL. The out slot is writable or NULL.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn arcforge_archive_reads(
    job: *mut ArcforgeJob,
    archive: *const ArcforgeArchive,
    out: *mut *mut ArcforgeReads,
) -> ArcforgeStatus {
    // SAFETY: the handles and the output slot meet the caller's guarantees.
    unsafe {
        store(out, std::ptr::null_mut());
        run(job, |job| {
            if out.is_null() {
                return Err(invalid("out is NULL"));
            }
            let archive = reference(archive).ok_or_else(|| invalid("archive is NULL"))?;
            let reads = archive.reads(&job.job())?;
            store(out, Box::into_raw(Box::new(reads)));
            Ok(())
        })
    }
}

/// Free a positioned read session. Open members remain valid.
///
/// # Safety
///
/// The pointer is NULL or a unique live handle returned by arcforge_archive_reads.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn arcforge_reads_free(reads: *mut ArcforgeReads) {
    if !reads.is_null() {
        // SAFETY: this is the unique pointer previously returned by Box::into_raw.
        drop(unsafe { Box::from_raw(reads) });
    }
}

/// Open one payload using its source entry ordinal (data_entry_id, not a
/// folder item ID). A member requiring decoding returns UNSUPPORTED.
/// Free the result with arcforge_member_free.
///
/// # Safety
///
/// Handles are live or NULL. The out slot is writable or NULL.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn arcforge_reads_open(
    job: *mut ArcforgeJob,
    reads: *const ArcforgeReads,
    entry: u64,
    out: *mut *mut ArcforgeMember,
) -> ArcforgeStatus {
    // SAFETY: the handles and output slot meet the caller's guarantees.
    unsafe {
        store(out, std::ptr::null_mut());
        run(job, |job| {
            if out.is_null() {
                return Err(invalid("out is NULL"));
            }
            let reads = reference(reads).ok_or_else(|| invalid("reads is NULL"))?;
            let member = reads.open(entry, &job.job())?;
            store(out, Box::into_raw(Box::new(member)));
            Ok(())
        })
    }
}

/// Free a member. NULL does nothing.
///
/// # Safety
///
/// The pointer is NULL or a unique live handle returned by arcforge_reads_open.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn arcforge_member_free(member: *mut ArcforgeMember) {
    if !member.is_null() {
        // SAFETY: this is the unique pointer previously returned by Box::into_raw.
        drop(unsafe { Box::from_raw(member) });
    }
}

/// Return the member's size in bytes, or zero for NULL.
///
/// # Safety
///
/// The pointer is NULL or a live member.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn arcforge_member_size(member: *const ArcforgeMember) -> u64 {
    // SAFETY: the caller keeps the member alive for this call.
    unsafe { reference(member) }.map_or(0, ArcforgeMember::size)
}

fn validate_buffer(buffer: *mut u8, capacity: usize, count: *mut usize) -> Result<(), Error> {
    if count.is_null() || (capacity != 0 && buffer.is_null()) || capacity > isize::MAX as usize {
        return Err(invalid("invalid positioned read buffer or count"));
    }
    Ok(())
}

/// # Safety
///
/// The output is writable for capacity bytes, or NULL for zero capacity.
/// The count is writable and disjoint. Both must be separate from bytes.
unsafe fn copy_range(bytes: &[u8], buffer: *mut u8, capacity: usize, count: *mut usize) {
    if !bytes.is_empty() {
        assert!(bytes.len() <= capacity);
        // SAFETY: the caller provides disjoint outputs with the checked extent.
        unsafe {
            std::ptr::copy_nonoverlapping(bytes.as_ptr(), buffer, bytes.len());
            store(count, bytes.len());
        }
    }
}

/// Read from offset within the member. Writes at most 128 KiB and never
/// more than capacity. On success *count is the number of bytes written.
/// At or beyond EOF it is zero. Advance by *count on a short read. A range
/// read does not verify the whole file's checksum. On error the buffer
/// is untouched and *count is zero.
///
/// # Safety
///
/// Handles are live or NULL. The buffer is writable for capacity bytes
/// or NULL (allowed only for zero capacity). The count slot is writable
/// or NULL. Both outputs are exclusive and disjoint from all inputs.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn arcforge_member_read_at(
    job: *mut ArcforgeJob,
    member: *const ArcforgeMember,
    offset: u64,
    buffer: *mut u8,
    capacity: usize,
    count: *mut usize,
) -> ArcforgeStatus {
    // SAFETY: the caller supplies the live handles and disjoint outputs.
    unsafe {
        store(count, 0);
        run(job, |job| {
            validate_buffer(buffer, capacity, count)?;
            let member = reference(member).ok_or_else(|| invalid("member is NULL"))?;
            let bytes = member.read_at(offset, capacity, &job.job())?;
            copy_range(&bytes, buffer, capacity, count);
            Ok(())
        })
    }
}

/// Start a cache of private decoded files for one archive. Both limits
/// apply to the entire resident set. A zero limit disables preparation.
/// The cache retains the listing after arcforge_archive_free. Keep the
/// source available and unchanged. Free with arcforge_cache_free.
///
/// # Safety
///
/// Handles are live or NULL. The out slot is writable or NULL.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn arcforge_archive_cache(
    job: *mut ArcforgeJob,
    archive: *const ArcforgeArchive,
    max_files: usize,
    max_bytes: u64,
    out: *mut *mut ArcforgeCache,
) -> ArcforgeStatus {
    // SAFETY: the handles and the output slot meet the caller's guarantees.
    unsafe {
        store(out, std::ptr::null_mut());
        run(job, |job| {
            if out.is_null() {
                return Err(invalid("out is NULL"));
            }
            let archive = reference(archive).ok_or_else(|| invalid("archive is NULL"))?;
            let cache = archive.cache(max_files, max_bytes, &job.job())?;
            store(out, Box::into_raw(Box::new(cache)));
            Ok(())
        })
    }
}

/// Free the cache and remove its private copies.
///
/// # Safety
///
/// The pointer is NULL or a unique live handle returned by arcforge_archive_cache.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn arcforge_cache_free(cache: *mut ArcforgeCache) {
    if !cache.is_null() {
        // SAFETY: this is the unique pointer previously returned by Box::into_raw.
        drop(unsafe { Box::from_raw(cache) });
    }
}

/// Drop all cached copies, keeping the checked source.
///
/// # Safety
///
/// The pointer is NULL or an exclusively held live cache.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn arcforge_cache_clear(cache: *mut ArcforgeCache) {
    // SAFETY: the caller holds the cache exclusively for this call.
    if let Some(cache) = unsafe { cache.as_mut() } {
        cache.clear();
    }
}

/// Number of cached files. Returns zero for NULL.
///
/// # Safety
///
/// The pointer is NULL or a live cache with no concurrent changes.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn arcforge_cache_files(cache: *const ArcforgeCache) -> usize {
    // SAFETY: the caller supplies a readable cache or NULL.
    unsafe { reference(cache) }.map_or(0, ArcforgeCache::files)
}

/// Cached payload bytes, excluding filesystem overhead. Returns zero for NULL.
///
/// # Safety
///
/// The pointer is NULL or a live cache with no concurrent changes.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn arcforge_cache_bytes(cache: *const ArcforgeCache) -> u64 {
    // SAFETY: the caller supplies a readable cache or NULL.
    unsafe { reference(cache) }.map_or(0, ArcforgeCache::bytes)
}

/// Prepare distinct data entry IDs synchronously. Call on a worker.
/// *decoded receives the number of new files on success or zero on
/// failure. A failed operation publishes no new files. It may have
/// evicted other entries. A request for zero entries prepares nothing.
///
/// # Safety
///
/// Handles are live or NULL. Hold the cache exclusively until return,
/// including during callbacks. The array is readable for count IDs or
/// NULL when count is zero. The decoded slot is writable and disjoint
/// from the inputs, or NULL.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn arcforge_cache_prepare(
    job: *mut ArcforgeJob,
    cache: *mut ArcforgeCache,
    entries: *const u64,
    count: usize,
    decoded: *mut u64,
) -> ArcforgeStatus {
    // SAFETY: the caller supplies a live job, exclusive cache and disjoint output.
    unsafe {
        store(decoded, 0);
        run(job, |job| {
            if decoded.is_null() || count > isize::MAX as usize / size_of::<u64>() {
                return Err(invalid("invalid cache entry count or output"));
            }
            let cache = cache.as_mut().ok_or_else(|| invalid("cache is NULL"))?;
            let entries = elements(entries, count, "entries")?;
            store(decoded, cache.prepare(entries, &job.job())?);
            Ok(())
        })
    }
}

/// Read at most 128 KiB without decoding. On a hit, *hit is true and
/// *count receives the number of bytes copied, possibly zero at EOF.
/// A miss returns OK. On a miss or error, *hit is false, *count is zero
/// and the buffer is unchanged.
///
/// # Safety
///
/// Handles are live or NULL. Hold the cache exclusively for this call.
/// The buffer is writable for capacity bytes or NULL for zero capacity.
/// Out slots are writable or NULL. All outputs are disjoint from one
/// another and from the inputs.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn arcforge_cache_read_at(
    job: *mut ArcforgeJob,
    cache: *mut ArcforgeCache,
    entry: u64,
    offset: u64,
    buffer: *mut u8,
    capacity: usize,
    count: *mut usize,
    hit: *mut bool,
) -> ArcforgeStatus {
    // SAFETY: the caller supplies a live job, exclusive cache and disjoint outputs.
    unsafe {
        store(count, 0);
        store(hit, false);
        run(job, |job| {
            if hit.is_null() {
                return Err(invalid("hit is NULL"));
            }
            validate_buffer(buffer, capacity, count)?;
            let cache = cache.as_mut().ok_or_else(|| invalid("cache is NULL"))?;
            if let Some(bytes) = cache.read_at(entry, offset, capacity, &job.job())? {
                copy_range(&bytes, buffer, capacity, count);
                store(hit, true);
            }
            Ok(())
        })
    }
}

/// Build a read-only index of the open archive, without reading payloads.
/// Pass an arcforge_folder_platform. The job's entry limit applies to
/// source entries and to the number of items including implied parents,
/// excluding the root. Free the result with arcforge_folder_free.
///
/// # Safety
///
/// The handles are NULL or live. The out pointer is NULL or writable.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn arcforge_archive_folder(
    job: *mut ArcforgeJob,
    archive: *const ArcforgeArchive,
    platform: u32,
    out: *mut *mut ArcforgeFolder,
) -> ArcforgeStatus {
    // SAFETY: the handles and output slot meet the caller's guarantees.
    unsafe {
        run(job, |job| {
            if out.is_null() {
                return Err(invalid("out is NULL"));
            }
            let archive = reference(archive).ok_or_else(|| invalid("archive is NULL"))?;
            let folder = archive.folder(platform, &job.job())?;
            store(out, Box::into_raw(Box::new(folder)));
            Ok(())
        })
    }
}

/// Free an index and all its names and link targets. NULL does nothing.
///
/// # Safety
///
/// The pointer is NULL or a unique live handle returned by arcforge_archive_folder.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn arcforge_folder_free(folder: *mut ArcforgeFolder) {
    if !folder.is_null() {
        // SAFETY: the pointer came from Box::into_raw above and is freed once.
        drop(unsafe { Box::from_raw(folder) });
    }
}

/// Return an item's attributes and borrowed names. Use ARCFORGE_FOLDER_ROOT
/// to start. An invalid ID or a NULL argument gives INVALID_ARGUMENT.
///
/// # Safety
///
/// The folder is NULL or live. The out pointer is NULL or writable.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn arcforge_folder_get(
    folder: *const ArcforgeFolder,
    id: u64,
    out: *mut ArcforgeFolderItem,
) -> ArcforgeStatus {
    // SAFETY: the caller keeps the index and its names alive.
    let item = unsafe { reference(folder) }.and_then(|tree| tree.item(id));
    if let Some(item) = item
        && !out.is_null()
    {
        // SAFETY: the caller guarantees a writable output slot.
        unsafe { store(out, item) };
        ArcforgeStatus::Ok
    } else {
        ArcforgeStatus::InvalidArgument
    }
}

/// Child item ID at a zero-based position in a directory. Returns zero for
/// an invalid parent, NULL or a position past the end.
///
/// # Safety
///
/// The folder is NULL or live.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn arcforge_folder_child(
    folder: *const ArcforgeFolder,
    parent: u64,
    index: usize,
) -> u64 {
    // SAFETY: as the caller guarantees.
    unsafe { reference(folder) }
        .and_then(|tree| tree.child(parent, index))
        .unwrap_or(0)
}

/// Find one visible UTF-8 component. Returns its item ID, or zero for
/// NULL, a missing item, invalid input or a name containing a slash.
/// No link traversal.
///
/// # Safety
///
/// The folder is NULL or live. The name is NULL or NUL-terminated.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn arcforge_folder_lookup(
    folder: *const ArcforgeFolder,
    parent: u64,
    name: *const c_char,
) -> u64 {
    // SAFETY: both inputs are readable for the call as guaranteed above.
    let Some(tree) = (unsafe { reference(folder) }) else {
        return 0;
    };
    // SAFETY: the caller supplies a readable string or NULL.
    let Ok(Some(name)) = (unsafe { text(name, "name") }) else {
        return 0;
    };
    tree.lookup(parent, name).unwrap_or(0)
}

/// The item ID of an entry from the original listing. Zero for NULL,
/// an unknown entry or an entry omitted from the folder.
///
/// # Safety
///
/// The folder is NULL or live.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn arcforge_folder_for_entry(
    folder: *const ArcforgeFolder,
    entry_id: u64,
) -> u64 {
    // SAFETY: as the caller guarantees.
    unsafe { reference(folder) }
        .and_then(|tree| tree.for_entry(entry_id))
        .unwrap_or(0)
}

/// Number of entries left out, or zero for NULL.
///
/// # Safety
///
/// The folder is NULL or live.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn arcforge_folder_omission_count(folder: *const ArcforgeFolder) -> usize {
    // SAFETY: as the caller guarantees.
    unsafe { reference(folder) }.map_or(0, ArcforgeFolder::omission_count)
}

/// Look up the omitted entry at a zero-based position in archive order.
/// A NULL argument or an invalid position gives INVALID_ARGUMENT.
///
/// # Safety
///
/// The folder is NULL or live. The out pointer is NULL or writable.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn arcforge_folder_omission_at(
    folder: *const ArcforgeFolder,
    index: usize,
    out: *mut ArcforgeFolderOmission,
) -> ArcforgeStatus {
    // SAFETY: as the caller guarantees.
    let omitted = unsafe { reference(folder) }.and_then(|tree| tree.omission(index));
    if let Some(reason) = omitted
        && !out.is_null()
    {
        // SAFETY: the caller guarantees a writable output slot.
        unsafe { store(out, reason) };
        ArcforgeStatus::Ok
    } else {
        ArcforgeStatus::InvalidArgument
    }
}

/// Whether the archive supports `operation`, an `arcforge_operation`
/// value, in this build. False for a NULL archive or an unknown operation.
///
/// # Safety
///
/// `archive` is NULL or a live archive handle.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn arcforge_archive_supports(
    archive: *const ArcforgeArchive,
    operation: u32,
) -> bool {
    // SAFETY: as the caller guarantees.
    unsafe { reference(archive) }.is_some_and(|archive| archive.supports(operation))
}

/// Read every entry and check it against its checksum. `out`, when not
/// NULL, receives what the test found.
///
/// # Safety
///
/// `job` and `archive` are NULL or live handles; `out` is NULL or writable.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn arcforge_archive_test(
    job: *mut ArcforgeJob,
    archive: *const ArcforgeArchive,
    out: *mut ArcforgeTestResult,
) -> ArcforgeStatus {
    // SAFETY: as the caller guarantees.
    unsafe {
        run(job, |job| {
            let archive = reference(archive).ok_or_else(|| invalid("archive is NULL"))?;
            let result = archive.test(&job.job())?;
            store(out, result);
            Ok(())
        })
    }
}

/// Extract into `destination` (UTF-8): a new folder, or an existing one
/// when `options->into_existing` is set. `options` is NULL for every entry
/// into a new folder. Nothing is written outside the destination; an entry
/// whose path would leave it fails the call before any file is written. An
/// entry whose name the destination cannot use is written under a new name,
/// which is one of the job's warnings.
///
/// # Safety
///
/// `job` and `archive` are NULL or live handles; `destination` is NULL or
/// NUL-terminated; `options` is NULL or readable, with `entries` readable
/// for `entry_count` elements; `out` is NULL or writable.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn arcforge_archive_extract(
    job: *mut ArcforgeJob,
    archive: *const ArcforgeArchive,
    destination: *const c_char,
    options: *const ArcforgeExtractOptions,
    out: *mut ArcforgeExtractResult,
) -> ArcforgeStatus {
    // SAFETY: as the caller guarantees.
    unsafe {
        run(job, |job| {
            let archive = reference(archive).ok_or_else(|| invalid("archive is NULL"))?;
            let destination = required(destination, "destination")?;
            let (into_existing, on_conflict, entries) = match reference(options) {
                None => (false, 0, None),
                Some(options) => (
                    options.into_existing != 0,
                    options.on_conflict,
                    if options.entries.is_null() {
                        None
                    } else {
                        Some(elements(options.entries, options.entry_count, "entries")?)
                    },
                ),
            };
            let result = archive.extract(job, destination, into_existing, on_conflict, entries)?;
            store(out, result);
            Ok(())
        })
    }
}

/// Save a copy of the archive without the `count` entries in `ids`, to
/// `destination` (UTF-8), which must not exist. With a NULL destination
/// the copy replaces the archive once it is written and verified. A failed
/// or canceled call leaves the archive as it was.
///
/// # Safety
///
/// `job` and `archive` are NULL or live handles; `ids` is readable for
/// `count` elements; `destination` is NULL or NUL-terminated; `out` is NULL
/// or writable.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn arcforge_archive_delete(
    job: *mut ArcforgeJob,
    archive: *const ArcforgeArchive,
    ids: *const u64,
    count: usize,
    destination: *const c_char,
    out: *mut ArcforgeSaveResult,
) -> ArcforgeStatus {
    // SAFETY: as the caller guarantees.
    unsafe {
        run(job, |job| {
            let archive = reference(archive).ok_or_else(|| invalid("archive is NULL"))?;
            let ids = elements(ids, count, "ids")?;
            let destination = text(destination, "destination")?;
            let result = archive.delete(job, ids, destination)?;
            store(out, result);
            Ok(())
        })
    }
}

/// Save a copy of the archive with the entry `id` renamed to `name`
/// (UTF-8, without folders), to `destination` as for
/// `arcforge_archive_delete`. A folder's entries move with it.
///
/// # Safety
///
/// As for `arcforge_archive_delete`; `name` is NULL or NUL-terminated.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn arcforge_archive_rename(
    job: *mut ArcforgeJob,
    archive: *const ArcforgeArchive,
    id: u64,
    name: *const c_char,
    destination: *const c_char,
    out: *mut ArcforgeSaveResult,
) -> ArcforgeStatus {
    // SAFETY: as the caller guarantees.
    unsafe {
        run(job, |job| {
            let archive = reference(archive).ok_or_else(|| invalid("archive is NULL"))?;
            let name = required(name, "name")?;
            let destination = text(destination, "destination")?;
            let result = archive.rename(job, id, name, destination)?;
            store(out, result);
            Ok(())
        })
    }
}

/// Create an archive at `destination` (UTF-8), which must not exist, from
/// the `count` files and folders in `inputs` (UTF-8 paths), each at the top
/// of the archive under its own name. `options` is NULL for a ZIP at the
/// default level. The archive is read back and checked before it is put in
/// place; a failed or canceled call leaves nothing at `destination`.
///
/// # Safety
///
/// `job` is NULL or a live job; `inputs` is readable for `count` pointers,
/// each NULL or NUL-terminated; `destination` is NULL or NUL-terminated;
/// `options` is NULL or readable, with `password` NULL or NUL-terminated;
/// `out` is NULL or writable.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn arcforge_create(
    job: *mut ArcforgeJob,
    inputs: *const *const c_char,
    count: usize,
    destination: *const c_char,
    options: *const ArcforgeCreateOptions,
    out: *mut ArcforgeCreateResult,
) -> ArcforgeStatus {
    // SAFETY: as the caller guarantees.
    unsafe {
        run(job, |job| {
            let pointers = elements(inputs, count, "inputs")?;
            let mut paths = Vec::with_capacity(pointers.len());
            for pointer in pointers {
                paths.push(required(*pointer, "an input")?);
            }
            let destination = required(destination, "destination")?;
            let (format, level, password) = match reference(options) {
                None => (0, -1, None),
                Some(options) => (
                    options.format,
                    options.level,
                    text(options.password, "password")?,
                ),
            };
            let result = types::create(job, &paths, destination, format, level, password)?;
            store(out, result);
            Ok(())
        })
    }
}

/// The capability report of this build on this machine, as JSON: the
/// `data` member of `afc formats --json` from the same build. On
/// success `*out` is a new string; free it with `arcforge_string_free`.
///
/// # Safety
///
/// `job` is NULL or a live job; `out` is NULL or writable.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn arcforge_capabilities(
    job: *mut ArcforgeJob,
    out: *mut *mut ArcforgeString,
) -> ArcforgeStatus {
    // SAFETY: as the caller guarantees.
    unsafe {
        run(job, |_| {
            if out.is_null() {
                return Err(invalid("out is NULL"));
            }
            store(out, Box::into_raw(Box::new(types::capabilities())));
            Ok(())
        })
    }
}

/// The string's UTF-8 bytes, NUL-terminated; NULL for a NULL string.
///
/// # Safety
///
/// `string` is NULL or a live string this library returned.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn arcforge_string_data(string: *const ArcforgeString) -> *const c_char {
    // SAFETY: as the caller guarantees.
    unsafe { reference(string) }.map_or(std::ptr::null(), ArcforgeString::data)
}

/// The string's length in bytes, without the NUL; 0 for a NULL string.
///
/// # Safety
///
/// `string` is NULL or a live string this library returned.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn arcforge_string_length(string: *const ArcforgeString) -> usize {
    // SAFETY: as the caller guarantees.
    unsafe { reference(string) }.map_or(0, ArcforgeString::length)
}

/// Free a string. NULL does nothing.
///
/// # Safety
///
/// `string` is NULL or a string this library returned and has not freed.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn arcforge_string_free(string: *mut ArcforgeString) {
    if !string.is_null() {
        // SAFETY: the pointer came from `Box::into_raw` in `arcforge_capabilities`.
        drop(unsafe { Box::from_raw(string) });
    }
}
