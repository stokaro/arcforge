//! The name a save panel gives a new file for the type chosen in it (#502).
//!
//! New Archive's save panel offers several file types, each with its own
//! suffix: `zip`, `7z`, or `tar.gz` for a compressed TAR. The macOS Format
//! pop-up, the Windows "Save as type" list, the GTK chooser's filters and
//! ArcForge's check of the panel's answer all follow [`SaveTypes::name_for`],
//! so a name changes alike on every platform and the file written is the
//! one the panel showed.

/// The types a save panel offers, by suffix, and the name of the one file
/// that a single-file type compresses.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct SaveTypes<'a> {
    /// Each type's suffix without its leading dot, such as `zip` or
    /// `tar.gz`.
    pub extensions: &'a [&'a str],
    /// The name of the one input, when there is one. That name with the
    /// chosen suffix is kept, compared without ASCII case, so a gzip file
    /// of `Notes.tar` is `Notes.tar.gz` although `.tar.gz` is also a
    /// compressed TAR's suffix.
    pub input: Option<&'a str>,
}

impl SaveTypes<'_> {
    /// `name` with the suffix of the type at `chosen`. A panel whose type
    /// changed passes the type it showed before as `previous`; the check of
    /// the panel's answer passes `None`.
    ///
    /// - The input's name with the chosen suffix is kept.
    /// - After a type change, the input's name with any known suffix keeps
    ///   the input's name as its stem: a gzip file of `Notes.tar` named
    ///   `Notes.tar.gz` becomes `Notes.tar.tar.gz` as a compressed TAR,
    ///   whether or not the panel already swapped `.gz` for `.tar.gz`. The
    ///   check keeps a name the user typed with the chosen suffix instead.
    /// - When the previous type's suffix has two parts, such as `tar.gz`,
    ///   and the name ends in its first part and the chosen suffix, as
    ///   Windows leaves `Untitled.tar.7z` when it swaps only the last part,
    ///   the first part goes too: `Untitled.7z`.
    /// - Otherwise the longest known suffix that ends the name is the old
    ///   one. Each offered suffix is known, and the last part of a two-part
    ///   one, such as `gz` of `tar.gz`. The chosen suffix is kept; another
    ///   is replaced, so `notes.txt.tar.gz` becomes `notes.txt.gz` as a gzip
    ///   file and `notes.txt.tar.gz` again as a compressed TAR. A name with
    ///   no known suffix gets the chosen one added.
    ///
    /// Suffixes are compared without ASCII case and the rest of the name
    /// keeps its text. An empty name, or a `chosen` outside the types, is
    /// left alone. The result is the same whether or not the panel already
    /// changed the suffix itself.
    pub fn name_for(&self, name: &str, previous: Option<usize>, chosen: usize) -> String {
        let Some(&extension) = self.extensions.get(chosen) else {
            return name.to_owned();
        };
        if name.is_empty() {
            return name.to_owned();
        }
        let renamed = |stem: &str| format!("{stem}.{extension}");
        let before = strip_suffix(name, extension);
        if before
            .zip(self.input)
            .is_some_and(|(before, input)| before.eq_ignore_ascii_case(input))
        {
            return name.to_owned();
        }
        if previous.is_some()
            && let Some(input) = self.input
            && let Some(rest) = name
                .get(..input.len())
                .filter(|head| head.eq_ignore_ascii_case(input))
                .and_then(|_| name.get(input.len()..))
                .and_then(|rest| rest.strip_prefix('.'))
            && self.known().any(|suffix| suffix.eq_ignore_ascii_case(rest))
        {
            return renamed(&name[..input.len()]);
        }
        if let Some((head, _)) = previous
            .and_then(|previous| self.extensions.get(previous))
            .and_then(|previous| previous.rsplit_once('.'))
            && let Some(stem) = before.and_then(|before| strip_suffix(before, head))
        {
            return renamed(stem);
        }
        match self
            .known()
            .filter_map(|suffix| strip_suffix(name, suffix).map(|stem| (suffix, stem)))
            .max_by_key(|(suffix, _)| suffix.len())
        {
            Some((suffix, _)) if suffix.eq_ignore_ascii_case(extension) => name.to_owned(),
            Some((_, stem)) => renamed(stem),
            None => renamed(name),
        }
    }

    /// The suffixes a name may end in: each offered one, and the last part
    /// of a two-part one, such as `gz` of `tar.gz`.
    fn known(&self) -> impl Iterator<Item = &str> {
        self.extensions.iter().flat_map(|extension| {
            [
                Some(*extension),
                extension.rsplit_once('.').map(|(_, last)| last),
            ]
            .into_iter()
            .flatten()
        })
    }

    /// The type whose suffix ends `name`, the longest first, compared
    /// without ASCII case: what a panel that does not report its type most
    /// likely chose. `Notes.tar.gz` reads as a compressed TAR, even when it
    /// is a gzip file of `Notes.tar`.
    pub fn type_of(&self, name: &str) -> Option<usize> {
        self.extensions
            .iter()
            .enumerate()
            .filter(|(_, extension)| strip_suffix(name, extension).is_some())
            .max_by_key(|(_, extension)| extension.len())
            .map(|(index, _)| index)
    }
}

/// `name` without `.extension` at its end, compared without ASCII case,
/// when something is left before it.
fn strip_suffix<'a>(name: &'a str, extension: &str) -> Option<&'a str> {
    let at = name.len().checked_sub(extension.len() + 1)?;
    let (stem, suffix) = (name.get(..at)?, name.get(at..)?);
    (!stem.is_empty()
        && suffix
            .strip_prefix('.')
            .is_some_and(|suffix| suffix.eq_ignore_ascii_case(extension)))
    .then_some(stem)
}

#[cfg(test)]
mod tests {
    use super::SaveTypes;

    /// New Archive's types for one file: ZIP, 7z and RAR, the TARs, then
    /// the single-file formats.
    const ONE_FILE: [&str; 11] = [
        "zip", "7z", "rar", "tar", "tar.gz", "tar.bz2", "tar.xz", "gz", "bz2", "xz", "zst",
    ];
    /// The types for more than one input, without the single-file formats.
    const MANY: [&str; 7] = ["zip", "7z", "rar", "tar", "tar.gz", "tar.bz2", "tar.xz"];

    fn types(
        extensions: &'static [&'static str],
        input: Option<&'static str>,
    ) -> SaveTypes<'static> {
        SaveTypes { extensions, input }
    }

    fn index(extension: &str) -> usize {
        ONE_FILE
            .iter()
            .position(|offered| *offered == extension)
            .unwrap()
    }

    /// The name after the panel changes from `from` to `to`, and the one
    /// the check of the answer gives, which must agree without an input.
    fn change(types: SaveTypes<'_>, name: &str, from: &str, to: &str) -> String {
        let (from, to) = (
            types
                .extensions
                .iter()
                .position(|offered| *offered == from)
                .unwrap(),
            types
                .extensions
                .iter()
                .position(|offered| *offered == to)
                .unwrap(),
        );
        let told = types.name_for(name, Some(from), to);
        assert_eq!(types.name_for(name, None, to), told, "{name}");
        told
    }

    #[test]
    fn the_old_suffix_becomes_the_chosen_one() {
        let many = types(&MANY, None);
        assert_eq!(
            change(many, "Untitled.zip", "zip", "tar.xz"),
            "Untitled.tar.xz"
        );
        assert_eq!(
            change(many, "Untitled.tar.gz", "tar.gz", "7z"),
            "Untitled.7z"
        );
        assert_eq!(
            change(many, "Untitled.tar", "tar", "tar.gz"),
            "Untitled.tar.gz"
        );
        assert_eq!(change(many, "UNTITLED.ZIP", "zip", "7z"), "UNTITLED.7z");
        assert_eq!(change(many, "Notes.Tar.Gz", "tar.gz", "rar"), "Notes.rar");
        assert_eq!(change(many, "Отчёт.zip", "zip", "7z"), "Отчёт.7z");
        // A suffix typed by hand that names another type is replaced too.
        assert_eq!(change(many, "Notes.RAR", "zip", "7z"), "Notes.7z");
        assert_eq!(change(many, "Notes.x.tar.xz", "zip", "7z"), "Notes.x.7z");
        // The chosen suffix stays as typed.
        assert_eq!(change(many, "Notes.ZIP", "7z", "zip"), "Notes.ZIP");
    }

    #[test]
    fn a_name_without_a_known_suffix_gets_the_chosen_one() {
        let many = types(&MANY, None);
        assert_eq!(change(many, "Report", "zip", "7z"), "Report.7z");
        assert_eq!(change(many, "Report.txt", "zip", "7z"), "Report.txt.7z");
        assert_eq!(change(many, ".zip", "zip", "7z"), ".zip.7z");
        // Nothing to name, or a type the panel does not offer.
        assert_eq!(many.name_for("", None, 1), "");
        assert_eq!(many.name_for("Report.zip", None, 99), "Report.zip");
    }

    /// The pop-up from TAR with gzip to a gzip file wrote a gzip stream
    /// under the TAR's suffix, since `.gz` also ends `.tar.gz` (#549).
    #[test]
    fn a_stream_never_keeps_its_tar_twins_suffix() {
        let one = types(&ONE_FILE, Some("notes.txt"));
        let tar_gz = one.name_for("notes.txt.zip", None, index("tar.gz"));
        assert_eq!(tar_gz, "notes.txt.tar.gz");
        assert_eq!(one.name_for(&tar_gz, None, index("gz")), "notes.txt.gz");
        assert_eq!(
            one.name_for("notes.txt.tar.xz", None, index("xz")),
            "notes.txt.xz"
        );
        assert_eq!(
            one.name_for("notes.txt.tar.bz2", Some(index("tar.bz2")), index("bz2")),
            "notes.txt.bz2"
        );
        // A name typed with the TAR's suffix, the panel left at gzip.
        assert_eq!(
            one.name_for("Backup.tar.gz", None, index("gz")),
            "Backup.gz"
        );
    }

    #[test]
    fn the_inputs_own_name_keeps_its_suffix_before_a_streams() {
        let one = types(&ONE_FILE, Some("Notes.tar"));
        assert_eq!(
            one.name_for("Notes.tar.gz", None, index("gz")),
            "Notes.tar.gz"
        );
        assert_eq!(
            one.name_for("Notes.TAR.GZ", None, index("gz")),
            "Notes.TAR.GZ"
        );
        assert_eq!(
            one.name_for("Notes.tar.gz", Some(index("tar.gz")), index("gz")),
            "Notes.tar.gz"
        );
        assert_eq!(
            one.name_for("Notes.tar.zip", None, index("gz")),
            "Notes.tar.gz"
        );
        assert_eq!(
            one.name_for("Notes.tar.zip", None, index("xz")),
            "Notes.tar.xz"
        );
        // Only the input's own name: another stem loses the TAR suffix.
        assert_eq!(one.name_for("Other.tar.gz", None, index("gz")), "Other.gz");
        // The input's name as a TAR is a TAR of Notes.tar.
        assert_eq!(
            one.name_for("Notes.tar.zip", None, index("tar.gz")),
            "Notes.tar.tar.gz"
        );
        // The check keeps a name typed with the chosen suffix.
        assert_eq!(
            one.name_for("Notes.tar.gz", None, index("tar.gz")),
            "Notes.tar.gz"
        );
    }

    /// When the input's own name ends in a known suffix, the panel's type
    /// change keeps that name as the stem, whether or not Windows already
    /// swapped the suffix: from a gzip file of Notes.tar to TAR with gzip,
    /// the name was Notes.tar.gz when left alone and Notes.tar.tar.gz when
    /// swapped (#549).
    #[test]
    fn a_type_change_keeps_the_inputs_name_as_the_stem() {
        let one = types(&ONE_FILE, Some("Notes.tar"));
        let (gz, tar_gz, seven) = (index("gz"), index("tar.gz"), index("7z"));
        for name in ["Notes.tar.gz", "Notes.tar.tar.gz"] {
            assert_eq!(
                one.name_for(name, Some(gz), tar_gz),
                "Notes.tar.tar.gz",
                "{name}"
            );
        }
        for name in ["Notes.tar.tar.gz", "Notes.tar.gz"] {
            assert_eq!(
                one.name_for(name, Some(tar_gz), gz),
                "Notes.tar.gz",
                "{name}"
            );
        }
        for name in ["Notes.tar.tar.gz", "Notes.tar.7z", "Notes.tar.tar.7z"] {
            assert_eq!(
                one.name_for(name, Some(tar_gz), seven),
                "Notes.tar.7z",
                "{name}"
            );
        }
        assert_eq!(
            one.name_for("NOTES.TAR.ZIP", Some(index("zip")), gz),
            "NOTES.TAR.gz"
        );
        // Another stem follows the longest known suffix.
        assert_eq!(
            one.name_for("Other.tar.gz", Some(gz), tar_gz),
            "Other.tar.gz"
        );
    }

    /// Windows may change the suffix itself before it reports the new
    /// type, swapping the whole suffix or only its last part. Each state
    /// gives the same name (#549).
    #[test]
    fn a_suffix_the_panel_already_changed_gives_the_same_name() {
        let one = types(&ONE_FILE, Some("notes.txt"));
        let (gz, tar_gz, seven) = (index("gz"), index("tar.gz"), index("7z"));
        // gzip file to TAR with gzip: left alone, or swapped.
        assert_eq!(
            one.name_for("notes.txt.gz", Some(gz), tar_gz),
            "notes.txt.tar.gz"
        );
        assert_eq!(
            one.name_for("notes.txt.tar.gz", Some(gz), tar_gz),
            "notes.txt.tar.gz"
        );
        // TAR with gzip to a gzip file: left alone, or swapped.
        assert_eq!(
            one.name_for("notes.txt.tar.gz", Some(tar_gz), gz),
            "notes.txt.gz"
        );
        assert_eq!(
            one.name_for("notes.txt.gz", Some(tar_gz), gz),
            "notes.txt.gz"
        );
        // TAR with gzip to 7z: left alone, swapped whole, or swapped in part.
        for name in ["notes.txt.tar.gz", "notes.txt.7z", "notes.txt.tar.7z"] {
            assert_eq!(
                one.name_for(name, Some(tar_gz), seven),
                "notes.txt.7z",
                "{name}"
            );
        }
        // ZIP to TAR with XZ when only the last part was swapped in, with
        // and without a plain XZ type on offer.
        let many = types(&MANY, None);
        let tar_xz = MANY
            .iter()
            .position(|offered| *offered == "tar.xz")
            .unwrap();
        assert_eq!(
            many.name_for("Untitled.xz", Some(0), tar_xz),
            "Untitled.tar.xz"
        );
        assert_eq!(
            one.name_for("Untitled.xz", Some(0), index("tar.xz")),
            "Untitled.tar.xz"
        );
        // Applying the rule again changes nothing.
        for (name, chosen) in [("notes.txt.tar.gz", tar_gz), ("notes.txt.gz", gz)] {
            let once = one.name_for(name, None, chosen);
            assert_eq!(one.name_for(&once, None, chosen), once);
            assert_eq!(one.name_for(&once, Some(chosen), chosen), once);
        }
    }

    #[test]
    fn the_type_of_a_name_is_its_longest_suffix() {
        let one = types(&ONE_FILE, None);
        assert_eq!(one.type_of("Notes.7z"), Some(index("7z")));
        assert_eq!(one.type_of("Notes.TAR.GZ"), Some(index("tar.gz")));
        assert_eq!(one.type_of("notes.txt.gz"), Some(index("gz")));
        assert_eq!(one.type_of("Notes"), None);
        assert_eq!(one.type_of(".zip"), None);
        assert_eq!(one.type_of("Отчёт.zip"), Some(index("zip")));
    }
}
