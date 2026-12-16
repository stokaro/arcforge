/// Query an inherited disposition without replacing it. In particular a
/// command launched by nohup must keep ignoring SIGHUP.
pub fn signal_is_ignored(signal: i32) -> bool {
    let mut previous = std::mem::MaybeUninit::<libc::sigaction>::uninit();
    // SAFETY: a null new action only queries the disposition. The output
    // has the target's layout and is writable. Read only the handler field
    // on success, without invoking it. The OS rejects invalid signals.
    unsafe {
        libc::sigaction(signal, std::ptr::null(), previous.as_mut_ptr()) == 0
            && (*previous.as_ptr()).sa_sigaction == libc::SIG_IGN
    }
}

/// FreeBSD 15.1 added an atomic rename that fails if the destination
/// exists. rustix does not yet expose renameat_with on this target.
/// Accept a single directory entry on each side so that both resolutions
/// start and end at the caller's open directories.
pub fn rename_exclusive(
    from: &impl std::os::fd::AsFd,
    source: impl AsRef<std::path::Path>,
    to: &impl std::os::fd::AsFd,
    destination: impl AsRef<std::path::Path>,
) -> std::io::Result<()> {
    use std::ffi::CString;
    use std::io;
    use std::os::fd::AsRawFd;
    use std::os::unix::ffi::OsStrExt;
    use std::path::Path;

    fn leaf(name: &Path) -> io::Result<CString> {
        if name.file_name() != Some(name.as_os_str()) {
            return Err(io::Error::from(io::ErrorKind::InvalidInput));
        }
        CString::new(name.as_os_str().as_bytes()).map_err(Into::into)
    }

    let source = leaf(source.as_ref())?;
    let destination = leaf(destination.as_ref())?;
    // SAFETY: the two C strings are NUL-terminated, and the borrowed
    // directory descriptors and strings outlive the syscall.
    let result = unsafe {
        libc::renameat2(
            from.as_fd().as_raw_fd(),
            source.as_ptr(),
            to.as_fd().as_raw_fd(),
            destination.as_ptr(),
            libc::RENAME_NOREPLACE,
        )
    };
    if result == 0 {
        Ok(())
    } else {
        Err(io::Error::last_os_error())
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn invalid_numbers_are_not_ignored_signals() {
        assert!(!super::signal_is_ignored(-1));
    }
}
