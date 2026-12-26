//! A path of a script as a path in the list. It stays below the folder that
//! the files are extracted to, whatever the script says.

/// Turn `path`, which has the separators of Windows, into the path that the
/// list shows. What is in `$INSTDIR` has no folder in front. Other folders
/// that only the installer knows keep the name of their variable, and a disk
/// or a server becomes a folder.
///
/// A step to the parent folder goes up as far as the names are known. Above
/// a variable, `..` is written behind its name: `$INSTDIR\..\lib` is
/// `$INSTDIR../lib`.
pub(super) fn shown(path: &str) -> String {
    let separator = |c: char| matches!(c, '\\' | '/');
    let mut names: Vec<String> = Vec::new();
    let mut rest = path;
    let mut installed = false;
    // A server or a disk. Nothing is above them.
    let mut root = 0;
    if path.starts_with("\\\\") {
        names.push("UNC".into());
        root = 1;
    } else if disk(path) {
        root = 1;
    } else if let Some(inside) = path.strip_prefix("$INSTDIR")
        && inside.chars().next().is_none_or(separator)
    {
        installed = true;
        rest = inside;
    }
    for mut name in rest.split(separator) {
        // No path of the list starts with a disk.
        if names.is_empty() && disk(name) {
            names.push(format!("{}_", &name[..1]));
            name = &name[2..];
        }
        match name {
            "" | "." => {}
            ".." if names.len() <= root => {
                if root == 0 {
                    let from = if installed { "$INSTDIR" } else { "$OUTDIR" };
                    names.push(format!("{from}.."));
                }
            }
            ".." => {
                let last = names.last_mut().expect("longer than its root");
                if last.starts_with('$') {
                    last.push_str("..");
                } else {
                    names.pop();
                }
            }
            name => names.push(name.to_owned()),
        }
    }
    if names.is_empty() {
        names.push("$INSTDIR".into());
    }
    names.join("/")
}

fn disk(name: &str) -> bool {
    matches!(name.as_bytes(), [letter, b':', ..] if letter.is_ascii_alphabetic())
}

#[cfg(test)]
mod tests {
    use super::shown;

    #[test]
    fn every_path_is_below_the_folder_it_is_extracted_to() {
        for (path, expected) in [
            ("$INSTDIR\\a.txt", "a.txt"),
            ("$INSTDIR", "$INSTDIR"),
            ("$INSTDIR.txt", "$INSTDIR.txt"),
            ("$INSTDIR\\\\bin\\.\\a/b.txt", "bin/a/b.txt"),
            ("$PLUGINSDIR\\System.dll", "$PLUGINSDIR/System.dll"),
            ("$INSTDIR\\one\\..\\two\\a.txt", "two/a.txt"),
            ("$INSTDIR\\..\\lib\\a.txt", "$INSTDIR../lib/a.txt"),
            ("$INSTDIR\\..\\..\\a.txt", "$INSTDIR..../a.txt"),
            ("$TEMP\\..\\a.txt", "$TEMP../a.txt"),
            ("$INSTDIR\\x\\$0\\..\\a.txt", "x/$0../a.txt"),
            ("..\\a.txt", "$OUTDIR../a.txt"),
            ("C:\\fixed\\a.txt", "C_/fixed/a.txt"),
            ("c:a.txt", "c_/a.txt"),
            ("c:..\\a.txt", "c_/a.txt"),
            ("$INSTDIR\\C:\\a.txt", "C_/a.txt"),
            ("C:\\..\\..\\a.txt", "C_/a.txt"),
            ("\\\\server\\share\\a.txt", "UNC/server/share/a.txt"),
            ("\\\\..\\a.txt", "UNC/a.txt"),
            ("\\a.txt", "a.txt"),
            ("/etc/a.txt", "etc/a.txt"),
            ("", "$INSTDIR"),
        ] {
            assert_eq!(shown(path), expected, "{path}");
        }
    }

    #[test]
    fn no_mix_of_steps_leaves_the_folder() {
        let parts = ["..", ".", "", "a", "$0", "C:", "$INSTDIR"];
        let mut state = 7_usize;
        for _ in 0..20_000 {
            let mut path = String::new();
            for _ in 0..6 {
                state = state.wrapping_mul(1_103_515_245).wrapping_add(12_345);
                path.push_str(parts[(state >> 16) % parts.len()]);
                path.push_str(["\\", "/", "\\\\", ""][(state >> 24) % 4]);
            }
            let shown = shown(&path);
            assert!(
                !shown.is_empty()
                    && !shown.starts_with('/')
                    && shown.as_bytes().get(1) != Some(&b':')
                    && shown
                        .split('/')
                        .all(|name| !matches!(name, "" | "." | "..")),
                "{path:?} is {shown:?}"
            );
        }
    }
}
