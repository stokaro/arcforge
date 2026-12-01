//! Durable local reports for a foreground extraction batch.

use std::fmt::Write as _;
use std::fs;
use std::io::{self, Write as _};
use std::os::unix::fs::{DirBuilderExt as _, MetadataExt as _};
use std::path::PathBuf;

use cap_fs_ext::{DirExt, FollowSymlinks, OpenOptionsFollowExt};
use cap_std::ambient_authority;
use cap_std::fs::{
    Dir, DirBuilder, DirBuilderExt as _, File, MetadataExt as _, OpenOptions, OpenOptionsExt as _,
};

use super::{Output, escape_display};

pub(super) struct BatchReport {
    file: File,
    path: PathBuf,
    text: String,
    error: Option<io::Error>,
}

impl BatchReport {
    pub(super) fn create() -> io::Result<Self> {
        let root = std::env::var_os("XDG_STATE_HOME")
            .map(PathBuf::from)
            .filter(|path| path.is_absolute())
            .or_else(dirs::state_dir)
            .or_else(dirs::data_local_dir)
            .ok_or_else(|| io::Error::other("no local state directory"))?;
        fs::DirBuilder::new()
            .recursive(true)
            .mode(0o700)
            .create(&root)?;
        let root = fs::canonicalize(root)?;
        let state = Dir::open_ambient_dir(&root, ambient_authority())?;
        verify_directory(&state, 0o022)?;
        let app = open_owned_child(&state, "arcforge", 0o022)?;
        let reports = open_owned_child(&app, "mc-reports", 0o077)?;

        let mut random = [0; 16];
        getrandom::fill(&mut random).map_err(io::Error::other)?;
        let name = format!("batch-{:032x}.log", u128::from_ne_bytes(random));
        let mut options = OpenOptions::new();
        options
            .write(true)
            .create_new(true)
            .mode(0o600)
            .follow(FollowSymlinks::No);
        let file = reports.open_with(&name, &options)?;
        #[cfg(target_os = "macos")]
        arcforge_platform_fs::clear_staging_acl(&file)?;

        Ok(Self {
            file,
            path: root.join("arcforge/mc-reports").join(name),
            text: String::new(),
            error: None,
        })
    }

    pub(super) fn append(&mut self, text: &str) {
        self.text.push_str(text);
        self.save(text);
    }

    pub(super) fn save(&mut self, text: &str) {
        if !self.failed() {
            self.error = self
                .file
                .write_all(text.as_bytes())
                .and_then(|()| self.file.sync_data())
                .err();
        }
    }

    pub(super) fn failed(&self) -> bool {
        self.error.is_some()
    }

    pub(super) fn finish(mut self, code: u8) -> Output {
        let confirmed = self.error.take().map_or_else(
            || {
                let named = fs::symlink_metadata(&self.path)?;
                let open = self.file.metadata()?;
                if named.is_file() && named.dev() == open.dev() && named.ino() == open.ino() {
                    Ok(())
                } else {
                    Err(io::Error::other("the report path changed"))
                }
            },
            Err,
        );
        let path = escape_display(&self.path.to_string_lossy());
        let code = if let Err(error) = confirmed {
            let _ = writeln!(self.text, "Could not confirm the report at {path}: {error}");
            1
        } else {
            let _ = writeln!(self.text, "Report saved to {path}");
            code
        };
        Output {
            code,
            text: self.text,
        }
    }
}

fn open_owned_child(parent: &Dir, name: &str, forbidden: u32) -> io::Result<Dir> {
    let mut builder = DirBuilder::new();
    builder.mode(0o700);
    let created = match parent.create_dir_with(name, &builder) {
        Ok(()) => true,
        Err(error) if error.kind() == io::ErrorKind::AlreadyExists => false,
        Err(error) => return Err(error),
    };
    let directory = parent.open_dir_nofollow(name)?;
    #[cfg(target_os = "macos")]
    if created {
        arcforge_platform_fs::clear_staging_acl(&directory)?;
    }
    #[cfg(not(target_os = "macos"))]
    let _ = created;
    verify_directory(&directory, forbidden)?;
    Ok(directory)
}

pub(super) fn verify_directory(directory: &Dir, forbidden: u32) -> io::Result<()> {
    let info = directory.dir_metadata()?;
    let owned = info.uid() == rustix::process::geteuid().as_raw() && info.mode() & forbidden == 0;
    #[cfg(target_os = "macos")]
    let owned = owned && !arcforge_platform_fs::directory_has_mutating_grants(directory)?;
    if owned {
        Ok(())
    } else {
        Err(io::Error::other(
            "expected a user-owned directory with exclusive write access",
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_replaced_report_is_never_claimed_as_saved() {
        let directory =
            std::env::temp_dir().join(format!("arcforge-mc-report-{}", std::process::id()));
        fs::create_dir(&directory).unwrap();
        let path = directory.join("report");
        let file = File::from_std(fs::File::create_new(&path).unwrap());
        let mut report = BatchReport {
            file,
            path: path.clone(),
            text: String::new(),
            error: None,
        };
        report.append("Completed.\n");
        fs::remove_file(&path).unwrap();
        fs::write(&path, "unrelated replacement").unwrap();
        let outcome = report.finish(0);
        let kept = fs::read_to_string(path).unwrap();
        fs::remove_dir_all(directory).unwrap();
        assert_eq!(outcome.code, 1);
        assert!(!outcome.text.contains("Report saved"));
        assert_eq!(kept, "unrelated replacement");
    }
}
