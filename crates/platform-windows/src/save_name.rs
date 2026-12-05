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

/// The file name to report when the dialog returned `result` for the
/// text `typed` in its name field, with the type at `chosen`.
///
/// The dialog adds its default suffix to a name typed with a suffix it
/// does not know, so `Notes.rar` typed with ZIP chosen may come back as
/// `Notes.rar.zip`. A suffix typed for another offered type chooses that
/// type when ArcForge reads the answer
/// ([`arcforge_save_name::SaveTypes::answer`]), so that name is reported
/// as typed. Any other result is reported as the dialog returned it.
pub(crate) fn typed_name(
    result: &str,
    typed: &str,
    extensions: &[&str],
    input: Option<&str>,
    chosen: usize,
) -> Option<String> {
    let extension = extensions.get(chosen)?;
    // The field may hold a path; the result's folder is the one it names.
    let typed = typed.rsplit(['\\', '/']).next()?;
    let added = result
        .len()
        .checked_sub(extension.len() + 1)
        .and_then(|at| result.get(..at).zip(result.get(at..)))
        .filter(|(head, tail)| {
            head.eq_ignore_ascii_case(typed)
                && tail
                    .strip_prefix('.')
                    .is_some_and(|tail| tail.eq_ignore_ascii_case(extension))
        });
    let other = arcforge_save_name::SaveTypes { extensions, input }
        .type_of(typed)
        .is_some_and(|typed| typed != chosen);
    (added.is_some() && other).then(|| typed.to_owned())
}

#[cfg(test)]
mod tests {
    use super::{name_for_type, typed_name};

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

    /// Windows adds the chosen type's suffix to a name typed with a suffix
    /// it does not know; ArcForge reads the name as typed, so the typed
    /// suffix chooses its type (#502).
    #[test]
    fn a_suffix_the_dialog_added_to_another_types_is_left_out() {
        let zip = 0;
        let typed = |result, typed| typed_name(result, typed, &TYPES, None, zip);
        assert_eq!(
            typed("Notes.rar.zip", "Notes.rar").as_deref(),
            Some("Notes.rar")
        );
        assert_eq!(
            typed("Notes.RAR.ZIP", "Notes.RAR").as_deref(),
            Some("Notes.RAR")
        );
        assert_eq!(
            typed("Notes.tar.xz.zip", "C:\\Archives\\Notes.tar.xz").as_deref(),
            Some("Notes.tar.xz")
        );
        // A name the dialog returned as typed, a typed name without an
        // offered suffix, and a name ending in the chosen type's suffix
        // are reported as returned.
        assert_eq!(typed("Notes.rar", "Notes.rar"), None);
        assert_eq!(typed("Notes.txt.zip", "Notes.txt"), None);
        assert_eq!(typed("Notes.zip", "Notes"), None);
        assert_eq!(typed("Notes.zip", "Notes.zip"), None);
        assert_eq!(typed("Other.rar.zip", "Notes.rar"), None);
        assert_eq!(
            typed_name("Notes.rar.zip", "Notes.rar", &TYPES, None, 99),
            None
        );
        // The one input's name with another type's suffix is reported as
        // typed too.
        assert_eq!(
            typed_name(
                "Notes.tar.gz.zip",
                "Notes.tar.gz",
                &TYPES,
                Some("Notes.tar"),
                zip
            )
            .as_deref(),
            Some("Notes.tar.gz")
        );
    }

    #[test]
    fn suffixes_match_without_case_and_names_keep_their_text() {
        assert_eq!(change("UNTITLED.ZIP", None, "zip", "7z"), "UNTITLED.7z");
        assert_eq!(change("Notes.Tar.Gz", None, "tar.gz", "rar"), "Notes.rar");
        assert_eq!(change("Отчёт.zip", None, "zip", "7z"), "Отчёт.7z");
    }

    #[test]
    fn a_type_change_replaces_a_typed_suffix_of_another_type() {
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
