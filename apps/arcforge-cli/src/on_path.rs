//! Which `afc` a shell runs, for `afc doctor`. Nothing that installs ArcForge
//! replaces another program named afc, so two of them can be on `PATH`, and
//! the one that comes first wins.

use std::ffi::OsStr;
use std::path::{Path, PathBuf};

use serde_json::{Value, json};

/// The names a shell tries for `afc`, in its order.
const NAMES: &[&str] = if cfg!(windows) {
    &["afc.exe", "afc.com", "afc.cmd", "afc.bat"]
} else {
    &["afc"]
};

/// This program and every program named afc on `PATH`.
pub(crate) struct Programs {
    this: Option<PathBuf>,
    on_path: Vec<PathBuf>,
}

impl Programs {
    pub(crate) fn find(this: Option<PathBuf>, path: &OsStr) -> Self {
        Self {
            this,
            on_path: on_path(path),
        }
    }

    /// Whether a shell that runs `afc` runs this program.
    fn runs_this(&self) -> Option<bool> {
        let this = self.this.as_deref()?;
        Some(self.on_path.first().is_some_and(|first| same(first, this)))
    }

    /// The programs named afc that are not this one.
    fn others(&self) -> Vec<&Path> {
        self.on_path
            .iter()
            .map(PathBuf::as_path)
            .filter(|program| self.this.as_deref().is_none_or(|this| !same(program, this)))
            .collect()
    }

    pub(crate) fn json(&self) -> Value {
        json!({
            "path": self.this.as_deref().map(|path| path.to_string_lossy()),
            "on_path": self.on_path.iter().map(|path| path.to_string_lossy()).collect::<Vec<_>>(),
            "runs_this": self.runs_this(),
        })
    }

    /// Lines for the text of `afc doctor`.
    pub(crate) fn text(&self) -> String {
        let mut text = String::new();
        if let Some(this) = &self.this {
            text.push_str(&format!("This program: {}\n", shown(this)));
        }
        let others = self.others();
        match (self.runs_this(), self.on_path.first()) {
            (_, None) => text.push_str(
                "afc is not on PATH. Run it by its full path, or add its folder to PATH.\n",
            ),
            (Some(false), Some(first)) => text.push_str(&format!(
                "Another afc comes first on PATH: {}\nA shell runs that one. Run this one by its full path, or put its folder first in PATH.\n",
                shown(first)
            )),
            _ if !others.is_empty() => text.push_str(&format!(
                "Other programs named afc on PATH, after this one: {}\n",
                others
                    .iter()
                    .map(|path| shown(path))
                    .collect::<Vec<_>>()
                    .join(", ")
            )),
            _ => {}
        }
        text
    }
}

/// A path for a terminal: control characters are written as escapes, and
/// the separators stay as they are.
fn shown(path: &Path) -> String {
    let mut text = String::new();
    for character in path.display().to_string().chars() {
        if character.is_control()
            || matches!(character, '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}')
        {
            text.push_str(&format!("\\u{{{:x}}}", u32::from(character)));
        } else {
            text.push(character);
        }
    }
    text
}

/// The programs named afc in the folders of `path`, in the order a shell
/// tries them. An empty entry, which some shells read as the current
/// folder, is left out.
fn on_path(path: &OsStr) -> Vec<PathBuf> {
    let mut found: Vec<PathBuf> = Vec::new();
    for folder in std::env::split_paths(path) {
        if folder.as_os_str().is_empty() {
            continue;
        }
        if let Some(program) = NAMES
            .iter()
            .map(|name| folder.join(name))
            .find(|candidate| is_program(candidate))
            && !found.iter().any(|known| known == &program)
        {
            found.push(program);
        }
    }
    found
}

fn is_program(path: &Path) -> bool {
    let Ok(metadata) = std::fs::metadata(path) else {
        return false;
    };
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt as _;
        metadata.is_file() && metadata.permissions().mode() & 0o111 != 0
    }
    #[cfg(not(unix))]
    {
        metadata.is_file()
    }
}

/// The same file, through links too: a link to the program in the app is
/// that program.
fn same(first: &Path, second: &Path) -> bool {
    match (first.canonicalize(), second.canonicalize()) {
        (Ok(first), Ok(second)) => first == second,
        _ => first == second,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A folder of its own for one test, removed after it.
    struct Root(PathBuf);

    impl Root {
        fn new(test: &str) -> Self {
            let path = std::env::temp_dir()
                .join(format!("arcforge-on-path-{test}-{}", std::process::id()));
            let _ = std::fs::remove_dir_all(&path);
            std::fs::create_dir_all(&path).unwrap();
            Self(path)
        }

        fn path(&self) -> &Path {
            &self.0
        }
    }

    impl Drop for Root {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    fn program(path: &Path) {
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, b"#!/bin/sh\n").unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt as _;
            std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o755)).unwrap();
        }
    }

    #[test]
    fn another_afc_first_on_path_is_named() {
        let root = Root::new("first");
        let ours = root.path().join("app").join(NAMES[0]);
        let theirs = root.path().join("other").join(NAMES[0]);
        program(&ours);
        program(&theirs);
        let path = std::env::join_paths([
            root.path().join("other"),
            root.path().join("empty"),
            root.path().join("app"),
        ])
        .unwrap();

        let programs = Programs::find(Some(ours.clone()), &path);
        assert_eq!(programs.runs_this(), Some(false));
        assert_eq!(programs.others(), [theirs.as_path()]);
        let text = programs.text();
        assert!(text.contains(&format!(
            "Another afc comes first on PATH: {}",
            theirs.display()
        )));
        assert!(text.contains(&format!("This program: {}", ours.display())));
        assert_eq!(programs.json()["runs_this"], false);
    }

    #[test]
    fn this_afc_first_on_path_names_the_others_after_it() {
        let root = Root::new("after");
        let ours = root.path().join("app").join(NAMES[0]);
        let theirs = root.path().join("other").join(NAMES[0]);
        program(&ours);
        program(&theirs);
        let path =
            std::env::join_paths([root.path().join("app"), root.path().join("other")]).unwrap();

        let programs = Programs::find(Some(ours), &path);
        assert_eq!(programs.runs_this(), Some(true));
        assert!(programs.text().contains("after this one"));

        let alone = Programs::find(
            Some(theirs.clone()),
            &std::env::join_paths([root.path().join("other")]).unwrap(),
        );
        assert_eq!(alone.runs_this(), Some(true));
        assert_eq!(
            alone.text(),
            format!("This program: {}\n", theirs.display())
        );
    }

    #[cfg(unix)]
    #[test]
    fn a_link_to_this_program_is_this_program() {
        let root = Root::new("link");
        let ours = root.path().join("ArcForge.app/Contents/MacOS/afc");
        program(&ours);
        let bin = root.path().join("bin");
        std::fs::create_dir(&bin).unwrap();
        std::os::unix::fs::symlink(&ours, bin.join("afc")).unwrap();
        // A file that is not a program does not count.
        let text = root.path().join("text");
        std::fs::create_dir(&text).unwrap();
        std::fs::write(text.join("afc"), b"notes").unwrap();

        let path = std::env::join_paths([text, bin]).unwrap();
        let programs = Programs::find(Some(ours), &path);
        assert_eq!(programs.runs_this(), Some(true));
        assert!(programs.others().is_empty());
    }

    #[test]
    fn no_afc_on_path_says_how_to_run_it() {
        let programs = Programs::find(Some(PathBuf::from("/opt/afc")), OsStr::new(""));
        assert_eq!(programs.runs_this(), Some(false));
        assert!(programs.text().contains("afc is not on PATH"));
        assert_eq!(programs.json()["on_path"], json!([]));
    }
}
