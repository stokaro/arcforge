//! The exported C functions the extension's Swift code calls: the crate's
//! only unsafe code. `include/arcforge_shortcuts.h` declares them.
//!
//! A job pointer is one `arcforge_shortcuts_job_new` returned and
//! `arcforge_shortcuts_job_free` has not freed; NULL is refused. A request
//! is a NUL-terminated UTF-8 buffer. A returned string belongs to the
//! caller, who frees it with `arcforge_shortcuts_string_free`. No function
//! unwinds into its caller: a panic becomes an `internal` failure.

use std::ffi::{CStr, CString, c_char};
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::time::Duration;

use crate::Job;

/// The build variant, as `arcforge_core::build_variant` records it in every
/// other executable: packaging reads it back from the extension and refuses
/// one compiled as another variant (`xtask/src/variant.rs`). The Swift side
/// reads it through `arcforge_shortcuts_variant`, so the linker keeps it.
#[used]
static MARKER: &CStr = if cfg!(arcforge_variant = "app-store") {
    c"arcforge-build-variant=app-store;"
} else if cfg!(arcforge_variant = "free") {
    c"arcforge-build-variant=free;"
} else if cfg!(arcforge_variant = "unpacker-free") {
    c"arcforge-build-variant=unpacker-free;"
} else {
    c"arcforge-build-variant=full;"
};

/// The outcome of a request that could not even be run.
const INTERNAL: &CStr = c"{\"status\":\"failed\",\"error\":{\"code\":\"internal\",\"message\":\"ArcForge stopped because of an internal error.\"},\"message\":\"ArcForge stopped because of an internal error.\",\"outputs\":[],\"missing\":[],\"missing_count\":0}";

/// `job` as a reference, or `None` for NULL.
///
/// # Safety
///
/// `job` is NULL or a live job from `arcforge_shortcuts_job_new`.
unsafe fn job<'a>(job: *const Job) -> Option<&'a Job> {
    // SAFETY: as the caller guarantees.
    unsafe { job.as_ref() }
}

/// The build variant marker, a static string.
#[unsafe(no_mangle)]
pub extern "C" fn arcforge_shortcuts_variant() -> *const c_char {
    MARKER.as_ptr()
}

/// A new job, for one request.
#[unsafe(no_mangle)]
pub extern "C" fn arcforge_shortcuts_job_new() -> *mut Job {
    Box::into_raw(Box::new(Job::new()))
}

/// Free a job once no call uses it any more.
///
/// # Safety
///
/// `job` is NULL or a job from `arcforge_shortcuts_job_new` that is not
/// freed yet and that no other call is using.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn arcforge_shortcuts_job_free(job: *mut Job) {
    if !job.is_null() {
        // SAFETY: the pointer came from `Box::into_raw` and is freed once.
        drop(unsafe { Box::from_raw(job) });
    }
}

/// Run `request`, a JSON document, to its end on the calling thread, and
/// return the outcome as JSON. The other functions may be called with the
/// same job from other threads meanwhile.
///
/// # Safety
///
/// `job` as for `arcforge_shortcuts_job_free`, and `request` is NULL or a
/// NUL-terminated buffer that stays readable for the call.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn arcforge_shortcuts_job_run(
    job: *const Job,
    request: *const c_char,
) -> *mut c_char {
    // SAFETY: as the caller guarantees.
    let job = unsafe { self::job(job) };
    let request = if request.is_null() {
        None
    } else {
        // SAFETY: a NUL-terminated buffer, as the caller guarantees.
        Some(unsafe { CStr::from_ptr(request) })
    };
    let outcome = catch_unwind(AssertUnwindSafe(|| {
        let (Some(job), Some(request)) = (job, request) else {
            return None;
        };
        let request = request.to_str().ok()?;
        CString::new(crate::run_json(request, job)).ok()
    }));
    match outcome {
        Ok(Some(text)) => text.into_raw(),
        _ => INTERNAL.to_owned().into_raw(),
    }
}

/// Ask the job to stop at the core's next check.
///
/// # Safety
///
/// As for `arcforge_shortcuts_job_free`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn arcforge_shortcuts_job_cancel(job: *const Job) {
    // SAFETY: as the caller guarantees.
    if let Some(job) = unsafe { self::job(job) } {
        job.cancel();
    }
}

/// Thousandths of the work done, or -1 while that is not known.
///
/// # Safety
///
/// As for `arcforge_shortcuts_job_free`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn arcforge_shortcuts_job_progress(job: *const Job) -> i32 {
    // SAFETY: as the caller guarantees.
    unsafe { self::job(job) }
        .and_then(Job::progress)
        .and_then(|progress| i32::try_from(progress).ok())
        .unwrap_or(-1)
}

/// One sample of the watching thread's base priority, `milliseconds` after
/// the job started. Returns 1 once the job counts as canceled in
/// Shortcuts, and cancels it; 0 otherwise. See `src/watch.rs`.
///
/// # Safety
///
/// As for `arcforge_shortcuts_job_free`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn arcforge_shortcuts_job_priority(
    job: *const Job,
    priority: i32,
    milliseconds: u64,
) -> i32 {
    // SAFETY: as the caller guarantees.
    let canceled = unsafe { self::job(job) }
        .is_some_and(|job| job.priority(priority, Duration::from_millis(milliseconds)));
    i32::from(canceled)
}

/// The formats Create Archive offers, as a JSON array of objects with
/// `value` and `title`. Free it with `arcforge_shortcuts_string_free`.
#[unsafe(no_mangle)]
pub extern "C" fn arcforge_shortcuts_formats() -> *mut c_char {
    CString::new(crate::formats_json())
        .unwrap_or_default()
        .into_raw()
}

/// Free a string a function here returned.
///
/// # Safety
///
/// `text` is NULL or a string from this library, not freed yet.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn arcforge_shortcuts_string_free(text: *mut c_char) {
    if !text.is_null() {
        // SAFETY: the pointer came from `CString::into_raw` and is freed once.
        drop(unsafe { CString::from_raw(text) });
    }
}

#[cfg(test)]
mod tests {
    use std::ptr;

    use super::*;

    #[test]
    fn a_request_runs_through_the_c_functions() {
        let job = arcforge_shortcuts_job_new();
        let request =
            c"{\"operation\":\"test\",\"archive\":\"/nonexistent/arcforge-shortcuts.zip\"}";
        // SAFETY: a live job and a NUL-terminated request.
        let outcome = unsafe { arcforge_shortcuts_job_run(job, request.as_ptr()) };
        // SAFETY: the outcome is a string from this library.
        let text = unsafe { CStr::from_ptr(outcome) }
            .to_str()
            .unwrap()
            .to_owned();
        // SAFETY: freed once each.
        unsafe {
            arcforge_shortcuts_string_free(outcome);
            arcforge_shortcuts_job_free(job);
        }
        let outcome: serde_json::Value = serde_json::from_str(&text).unwrap();
        assert_eq!(outcome["status"], "failed");
        assert_eq!(outcome["error"]["code"], "io");
    }

    #[test]
    fn null_pointers_are_refused_without_a_crash() {
        // SAFETY: NULL is allowed for each.
        unsafe {
            let outcome = arcforge_shortcuts_job_run(ptr::null(), ptr::null());
            assert_eq!(CStr::from_ptr(outcome), INTERNAL);
            arcforge_shortcuts_string_free(outcome);
            arcforge_shortcuts_job_cancel(ptr::null());
            assert_eq!(arcforge_shortcuts_job_progress(ptr::null()), -1);
            assert_eq!(arcforge_shortcuts_job_priority(ptr::null(), 4, 0), 0);
            arcforge_shortcuts_job_free(ptr::null_mut());
        }
    }

    #[test]
    fn the_marker_names_this_variant() {
        // SAFETY: a static NUL-terminated string.
        let marker = unsafe { CStr::from_ptr(arcforge_shortcuts_variant()) };
        let name = match arcforge_core::BuildVariant::CURRENT {
            arcforge_core::BuildVariant::Full => "full",
            arcforge_core::BuildVariant::Free => "free",
            arcforge_core::BuildVariant::AppStore => "app-store",
            arcforge_core::BuildVariant::UnpackerFree => "unpacker-free",
        };
        assert_eq!(
            marker.to_str().unwrap(),
            format!("arcforge-build-variant={name};")
        );
    }

    #[test]
    fn the_header_declares_every_exported_function() {
        let header = include_str!("../include/arcforge_shortcuts.h");
        let source = include_str!("abi.rs");
        let exported: Vec<_> = source
            .lines()
            .filter_map(|line| line.split("extern \"C\" fn ").nth(1))
            .filter_map(|rest| rest.split('(').next())
            .filter(|name| name.starts_with("arcforge_shortcuts_"))
            .collect();
        assert_eq!(exported.len(), 9);
        for name in exported {
            assert!(header.contains(&format!("{name}(")), "{name}");
        }
    }
}
