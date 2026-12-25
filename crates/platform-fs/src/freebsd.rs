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

type RenameAt2 = unsafe extern "C" fn(
    libc::c_int,
    *const libc::c_char,
    libc::c_int,
    *const libc::c_char,
    libc::c_uint,
) -> libc::c_int;

/// `renameat2` of the C library, which has it since FreeBSD 15.1. A program
/// that names the function does not link on FreeBSD 14, even if it never
/// calls it, so the function is looked up when it is first needed (#1079).
fn renameat2() -> Option<RenameAt2> {
    static FOUND: std::sync::OnceLock<Option<RenameAt2>> = std::sync::OnceLock::new();
    *FOUND.get_or_init(|| {
        // SAFETY: the name is a NUL-terminated string, and RTLD_DEFAULT
        // searches the objects that are loaded already.
        let address = unsafe { libc::dlsym(libc::RTLD_DEFAULT, c"renameat2".as_ptr()) };
        // SAFETY: a function of this name in the C library has this
        // signature. The C library is never unloaded.
        (!address.is_null())
            .then(|| unsafe { std::mem::transmute::<*mut libc::c_void, RenameAt2>(address) })
    })
}

/// FreeBSD 15.1 added an atomic rename that fails if the destination
/// exists. rustix does not yet expose renameat_with on this target.
/// Accept a single directory entry on each side so that both resolutions
/// start and end at the caller's open directories. On an older system, and
/// on a file system without such a rename, the error is
/// [`std::io::ErrorKind::Unsupported`] and nothing was renamed.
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
    let Some(renameat2) = renameat2() else {
        return Err(io::Error::new(
            io::ErrorKind::Unsupported,
            "FreeBSD has no exclusive rename before version 15.1",
        ));
    };
    // SAFETY: the two C strings are NUL-terminated, and the borrowed
    // directory descriptors and strings outlive the syscall.
    let result = unsafe {
        renameat2(
            from.as_fd().as_raw_fd(),
            source.as_ptr(),
            to.as_fd().as_raw_fd(),
            destination.as_ptr(),
            libc::RENAME_NOREPLACE,
        )
    };
    if result == 0 {
        return Ok(());
    }
    let error = io::Error::last_os_error();
    Err(match error.raw_os_error() {
        Some(libc::EOPNOTSUPP | libc::ENOSYS) => io::ErrorKind::Unsupported.into(),
        _ => error,
    })
}

#[cfg(test)]
mod tests {
    use std::fs::{self, File};
    use std::io::ErrorKind;

    #[test]
    fn invalid_numbers_are_not_ignored_signals() {
        assert!(!super::signal_is_ignored(-1));
    }

    /// The version of the base system, such as (14, 5).
    fn version() -> (u32, u32) {
        let shown = std::process::Command::new("freebsd-version")
            .arg("-u")
            .output()
            .unwrap();
        let shown = String::from_utf8(shown.stdout).unwrap();
        let mut numbers = shown
            .split(['.', '-'])
            .map_while(|part| part.trim().parse().ok());
        (numbers.next().unwrap(), numbers.next().unwrap())
    }

    /// The program links on both versions, and says which one can do it.
    #[test]
    fn an_exclusive_rename_replaces_nothing() {
        let folder =
            std::env::temp_dir().join(format!("arcforge-exclusive-rename-{}", std::process::id()));
        fs::create_dir(&folder).unwrap();
        fs::write(folder.join("new"), b"new").unwrap();
        fs::write(folder.join("taken"), b"taken").unwrap();
        let open = File::open(&folder).unwrap();
        let rename = |to| super::rename_exclusive(&open, "new", &open, to);
        let onto_a_file = rename("taken").unwrap_err().kind();
        assert_eq!(fs::read(folder.join("new")).unwrap(), b"new");
        assert_eq!(fs::read(folder.join("taken")).unwrap(), b"taken");
        let free = rename("free").map_err(|error| error.kind());
        if version() >= (15, 1) {
            assert_eq!(onto_a_file, ErrorKind::AlreadyExists);
            assert_eq!(free, Ok(()));
            assert_eq!(fs::read(folder.join("free")).unwrap(), b"new");
        } else {
            assert_eq!(onto_a_file, ErrorKind::Unsupported);
            assert_eq!(free, Err(ErrorKind::Unsupported));
            assert!(!folder.join("free").exists());
        }
        fs::remove_dir_all(&folder).unwrap();
    }
}
