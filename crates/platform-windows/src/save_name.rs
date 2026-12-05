//! The file name in the Save dialog after the user picks another type.

/// `name` with its suffix changed from the type at `previous` to the type
/// at `chosen`, among the offered `extensions` (without dots, such as `zip`
/// or `tar.gz`). Suffixes are compared without ASCII case.
///
/// The previous type's suffix is replaced first, so `backup.tar.gz` as a
/// gzip file becomes `backup.tar.xz` as an XZ file. A name that already
/// ends in the chosen suffix keeps it, except where only the last part of
/// a two-part suffix was swapped, as `Untitled.tar.7z` for `tar.gz` to
/// `7z`, which becomes `Untitled.7z`. Otherwise the longest offered suffix
/// that ends the name is replaced, as for a suffix the user typed. A name
/// with none of them is left alone, and the dialog adds the default suffix
/// when it saves.
pub(crate) fn name_for_type(
    name: &str,
    extensions: &[&str],
    previous: usize,
    chosen: usize,
) -> String {
    let Some(&extension) = extensions.get(chosen) else {
        return name.to_owned();
    };
    let replaced = |stem: &str| format!("{stem}.{extension}");
    if let Some(stem) = extensions
        .get(previous)
        .and_then(|previous| strip_suffix(name, previous))
    {
        return replaced(stem);
    }
    if let Some(before) = strip_suffix(name, extension) {
        let head = extensions
            .get(previous)
            .and_then(|previous| previous.rsplit_once('.'))
            .map(|(head, _)| head);
        return match head.and_then(|head| strip_suffix(before, head)) {
            Some(stem) => replaced(stem),
            None => name.to_owned(),
        };
    }
    extensions
        .iter()
        .filter_map(|other| strip_suffix(name, other))
        .min_by_key(|stem| stem.len())
        .map_or_else(|| name.to_owned(), replaced)
}

/// `name` without `.extension` at its end, compared without ASCII case,
/// when something is left before it.
fn strip_suffix<'a>(name: &'a str, extension: &str) -> Option<&'a str> {
    let at = name.len().checked_sub(extension.len() + 1)?;
    let (stem, suffix) = (name.get(..at)?, name.get(at..)?);
    (!stem.is_empty() && suffix.starts_with('.') && suffix[1..].eq_ignore_ascii_case(extension))
        .then_some(stem)
}

#[cfg(test)]
mod tests {
    use super::name_for_type;

    const TYPES: [&str; 7] = ["zip", "7z", "rar", "tar", "tar.gz", "tar.xz", "gz"];

    fn change(name: &str, from: &str, to: &str) -> String {
        let index = |extension: &str| TYPES.iter().position(|t| *t == extension).unwrap();
        name_for_type(name, &TYPES, index(from), index(to))
    }

    #[test]
    fn the_previous_types_suffix_becomes_the_chosen_ones() {
        assert_eq!(change("Untitled.tar.gz", "tar.gz", "7z"), "Untitled.7z");
        assert_eq!(change("Untitled.zip", "zip", "tar.xz"), "Untitled.tar.xz");
        assert_eq!(change("Untitled.tar", "tar", "tar.gz"), "Untitled.tar.gz");
        // A gzip file of a TAR keeps the TAR's own suffix.
        assert_eq!(change("backup.tar.gz", "gz", "tar.xz"), "backup.tar.tar.xz");
        assert_eq!(change("backup.tar.gz", "tar.gz", "gz"), "backup.gz");
    }

    #[test]
    fn suffixes_match_without_case_and_names_keep_their_text() {
        assert_eq!(change("UNTITLED.ZIP", "zip", "7z"), "UNTITLED.7z");
        assert_eq!(change("Notes.Tar.Gz", "tar.gz", "rar"), "Notes.rar");
        assert_eq!(change("Отчёт.zip", "zip", "7z"), "Отчёт.7z");
    }

    #[test]
    fn a_typed_suffix_of_another_type_is_replaced() {
        assert_eq!(change("Notes.rar", "zip", "7z"), "Notes.7z");
        assert_eq!(change("Notes.x.tar.xz", "zip", "7z"), "Notes.x.7z");
    }

    #[test]
    fn a_suffix_windows_swapped_in_part_is_completed() {
        assert_eq!(change("Untitled.tar.7z", "tar.gz", "7z"), "Untitled.7z");
        // Already the chosen suffix: nothing to change.
        assert_eq!(change("Untitled.7z", "tar.gz", "7z"), "Untitled.7z");
        assert_eq!(
            change("Untitled.tar.gz", "zip", "tar.gz"),
            "Untitled.tar.gz"
        );
    }

    #[test]
    fn a_name_without_an_offered_suffix_is_left_alone() {
        assert_eq!(change("Report", "zip", "7z"), "Report");
        assert_eq!(change("Report.txt", "zip", "7z"), "Report.txt");
        assert_eq!(change(".zip", "zip", "7z"), ".zip");
        assert_eq!(name_for_type("Report.zip", &TYPES, 0, 99), "Report.zip");
    }
}
