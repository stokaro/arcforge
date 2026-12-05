//! The file name in the Save dialog after the user picks another type.

/// `name` with its suffix changed from the type at `previous` to the type
/// at `chosen`, among the offered `extensions` (without dots, such as `zip`
/// or `tar.gz`), by the rule every platform's save panel follows
/// ([`arcforge_save_name::SaveTypes::name_for`]). `input` is the name of
/// the one file a single-file type compresses.
///
/// The dialog may change the suffix itself before it reports the new type:
/// it may swap the whole suffix, or only the last part of a two-part one,
/// as `Untitled.tar.7z` for `tar.gz` to `7z`. Every state gives the name
/// that the unchanged name gives.
pub(crate) fn name_for_type(
    name: &str,
    extensions: &[&str],
    input: Option<&str>,
    previous: usize,
    chosen: usize,
) -> String {
    arcforge_save_name::SaveTypes { extensions, input }.name_for(name, Some(previous), chosen)
}

#[cfg(test)]
mod tests {
    use super::name_for_type;

    const TYPES: [&str; 8] = ["zip", "7z", "rar", "tar", "tar.gz", "tar.xz", "gz", "xz"];

    fn change(name: &str, input: Option<&str>, from: &str, to: &str) -> String {
        let index = |extension: &str| TYPES.iter().position(|t| *t == extension).unwrap();
        name_for_type(name, &TYPES, input, index(from), index(to))
    }

    #[test]
    fn the_previous_types_suffix_becomes_the_chosen_ones() {
        assert_eq!(
            change("Untitled.tar.gz", None, "tar.gz", "7z"),
            "Untitled.7z"
        );
        assert_eq!(
            change("Untitled.zip", None, "zip", "tar.xz"),
            "Untitled.tar.xz"
        );
        assert_eq!(
            change("Untitled.tar", None, "tar", "tar.gz"),
            "Untitled.tar.gz"
        );
        assert_eq!(change("backup.tar.gz", None, "tar.gz", "gz"), "backup.gz");
        // A gzip file of a TAR keeps the TAR's own suffix.
        assert_eq!(
            change("backup.tar.gz", Some("backup.tar"), "tar.gz", "gz"),
            "backup.tar.gz"
        );
    }

    /// The dialog may leave the name alone or swap the suffix before it
    /// reports the new type; from a gzip file to TAR with gzip, the swapped
    /// name became notes.txt.tar.tar.gz (#549).
    #[test]
    fn the_name_is_the_same_whether_or_not_windows_swapped_the_suffix() {
        let input = Some("notes.txt");
        for name in ["notes.txt.gz", "notes.txt.tar.gz"] {
            assert_eq!(
                change(name, input, "gz", "tar.gz"),
                "notes.txt.tar.gz",
                "{name}"
            );
            assert_eq!(
                change(name, input, "tar.gz", "gz"),
                "notes.txt.gz",
                "{name}"
            );
        }
        // The input's own name ends in a known suffix and stays the stem.
        let input = Some("Notes.tar");
        for name in ["Notes.tar.gz", "Notes.tar.tar.gz"] {
            assert_eq!(
                change(name, input, "gz", "tar.gz"),
                "Notes.tar.tar.gz",
                "{name}"
            );
            assert_eq!(
                change(name, input, "tar.gz", "gz"),
                "Notes.tar.gz",
                "{name}"
            );
        }
        for name in ["Untitled.tar.gz", "Untitled.7z", "Untitled.tar.7z"] {
            assert_eq!(change(name, None, "tar.gz", "7z"), "Untitled.7z", "{name}");
        }
        // Only the last part of tar.xz swapped in, with no plain XZ type
        // offered for more than one input.
        let many = ["zip", "7z", "rar", "tar", "tar.gz", "tar.xz"];
        assert_eq!(
            name_for_type("Untitled.xz", &many, None, 0, 5),
            "Untitled.tar.xz"
        );
    }

    #[test]
    fn suffixes_match_without_case_and_names_keep_their_text() {
        assert_eq!(change("UNTITLED.ZIP", None, "zip", "7z"), "UNTITLED.7z");
        assert_eq!(change("Notes.Tar.Gz", None, "tar.gz", "rar"), "Notes.rar");
        assert_eq!(change("Отчёт.zip", None, "zip", "7z"), "Отчёт.7z");
    }

    #[test]
    fn a_typed_suffix_of_another_type_is_replaced() {
        assert_eq!(change("Notes.rar", None, "zip", "7z"), "Notes.7z");
        assert_eq!(change("Notes.x.tar.xz", None, "zip", "7z"), "Notes.x.7z");
    }

    #[test]
    fn a_name_without_an_offered_suffix_gets_the_chosen_one() {
        assert_eq!(change("Report", None, "zip", "7z"), "Report.7z");
        assert_eq!(change("Report.txt", None, "zip", "7z"), "Report.txt.7z");
        assert_eq!(change("", None, "zip", "7z"), "");
        assert_eq!(
            name_for_type("Report.zip", &TYPES, None, 0, 99),
            "Report.zip"
        );
    }
}
