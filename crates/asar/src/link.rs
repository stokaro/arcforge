/// What a link in the archive leads to, from the folder that the link is in,
/// as a file system needs it. The list has targets from the top of the
/// archive. `path` is the path of the link.
///
/// An archive made on Windows has backslashes in its targets, and they become
/// slashes. An absolute target stays as it is. A target can lead out of the
/// archive, so check the result before you make such a link on a disk.
///
/// ```
/// use arcforge_asar::relative_target;
///
/// assert_eq!(relative_target("bin/tool", "lib/tool.js"), "../lib/tool.js");
/// assert_eq!(relative_target("lib/a.js", "lib/b.js"), "b.js");
/// ```
pub fn relative_target(path: &str, target: &str) -> String {
    let mut folder: Vec<&str> = path.split('/').collect();
    folder.pop();
    relative(&folder, target)
}

fn relative(folder: &[&str], target: &str) -> String {
    if target.starts_with(['/', '\\']) {
        return target.to_owned();
    }
    let mut names: Vec<&str> = Vec::new();
    let mut above = 0;
    for name in target.split(['/', '\\']) {
        match name {
            "" | "." => {}
            ".." if names.pop().is_none() => above += 1,
            ".." => {}
            name => names.push(name),
        }
    }
    let same = if above == 0 {
        folder
            .iter()
            .zip(&names)
            .take_while(|(left, right)| left == right)
            .count()
    } else {
        0
    };
    let mut path = vec![".."; folder.len() - same + above];
    path.extend(&names[same..]);
    if path.is_empty() {
        return ".".into();
    }
    path.join("/")
}

#[cfg(test)]
mod tests {
    use super::relative;

    #[test]
    fn a_target_is_seen_from_the_folder_of_the_link() {
        for (folder, link, expected) in [
            (&[][..], "a/b", "a/b"),
            (&["a"], "a", "."),
            (&["a", "b"], "a/c", "../c"),
            (&["a", "b"], "a", ".."),
            (&["a"], "b\\c", "../b/c"),
            (&["a"], "a/./x/../c", "c"),
            (&["a"], "../x", "../../x"),
            (&["a"], "/etc", "/etc"),
            (&["a"], "\\\\host\\share", "\\\\host\\share"),
        ] {
            assert_eq!(relative(folder, link), expected, "{folder:?} {link}");
        }
    }
}
