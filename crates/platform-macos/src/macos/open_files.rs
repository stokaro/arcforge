//! The limit of open files: more for ArcForge, the usual one for the programs
//! that it starts.

use std::os::unix::process::CommandExt;
use std::process::Command;
use std::sync::OnceLock;

use rustix::process::{Resource, Rlimit, getrlimit, setrlimit};

const OPEN_FILES: u64 = 8192;

/// The limit that macOS gave ArcForge, once it is raised.
static USUAL: OnceLock<Rlimit> = OnceLock::new();

pub fn allow_many_open_files() {
    let usual = getrlimit(Resource::Nofile);
    // None is no limit.
    let wanted = usual
        .maximum
        .map_or(OPEN_FILES, |most| most.min(OPEN_FILES));
    if usual.current.is_some_and(|current| current < wanted) {
        let raised = Rlimit {
            current: Some(wanted),
            ..usual
        };
        if setrlimit(Resource::Nofile, raised).is_ok() {
            let _ = USUAL.set(usual);
        }
    }
}

pub fn with_usual_open_files(command: &mut Command) {
    let Some(&usual) = USUAL.get() else {
        return;
    };
    // SAFETY: The closure runs in the new process between fork and exec, where
    // only async-signal-safe calls are allowed. It makes one system call with a
    // copied value: it takes no lock and allocates nothing, also when it fails.
    unsafe {
        command.pre_exec(move || setrlimit(Resource::Nofile, usual).map_err(Into::into));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn arcforge_may_open_more_files_and_its_programs_as_many_as_before() {
        let limit = |command: &mut Command| {
            let output = command.output().unwrap();
            assert!(output.status.success(), "{output:?}");
            String::from_utf8(output.stdout).unwrap().trim().to_owned()
        };
        let shell = || {
            let mut command = Command::new("/bin/sh");
            command.args(["-c", "ulimit -Sn"]);
            command
        };
        let before = getrlimit(Resource::Nofile);
        let usual = limit(&mut shell());

        allow_many_open_files();
        let now = getrlimit(Resource::Nofile);
        let wanted = before
            .maximum
            .map_or(OPEN_FILES, |most| most.min(OPEN_FILES));
        assert!(now.current.is_none_or(|current| current >= wanted));
        assert_eq!(now.maximum, before.maximum);

        let mut command = shell();
        with_usual_open_files(&mut command);
        assert_eq!(limit(&mut command), usual);
    }
}
