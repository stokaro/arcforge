//! What the short form of New Archive does not show (#1165).
//!
//! The short form has the files, a preset, the name, the folder, the purpose
//! and the password. Everything else comes from the purpose. When a person or
//! a preset chose something else, the form says it in one sentence, so that no
//! choice acts without a word.

#[cfg(test)]
use arcforge_core::BuildVariant;
use arcforge_core::Edition;
use arcforge_core::archive::rar::RarVersion;
use arcforge_core::archive::{CreateFormat, ZipSizeMode};

use super::NewArchive;
use super::draft::Draft;
use super::kinds::{ArchiveKind, Purpose};
use super::pages::{Step, size_name, spare_name, unused_sentence};
use crate::counted;
use crate::forms::rows::binary_size;

/// The choices that the short form has no row for.
#[derive(Clone, Debug, Eq, PartialEq)]
pub(super) struct Elsewhere {
    /// The page of the first of them, for the button beside the sentence.
    pub step: Step,
    /// "Also set: parts of 25 MB. Afterward the packed files go to the Trash."
    pub text: String,
}

impl Draft {
    /// The choices that differ from those of the purpose and that the short
    /// form does not show, in the order of the pages.
    ///
    /// The draft is taken apart without `..`. A new choice does not compile
    /// until somebody decides whether the short form shows it.
    pub(super) fn beyond_the_short_form(&self, edition: Edition) -> Vec<(Step, String)> {
        let Self {
            // The short form shows these.
            purpose,
            name: _,
            // The name in the form comes from it.
            name_pattern: _,
            folder: _,
            password: _,
            // This is not a choice. It says who made one.
            chosen: _,
            // These follow.
            kind,
            effort: _,
            solid: _,
            recovery: _,
            size_mode,
            rar,
            // The options of the format have these, where it uses them.
            dictionary: _,
            threads: _,
            solid_block: _,
            x64: _,
            tar: _,
            parts: _,
            cut: _,
            spare: _,
            each: _,
            filter,
            gitignore,
            hide_names,
            // `NewArchive::afterward` says these.
            after: _,
        } = self;
        let own = *purpose == Purpose::Own;
        let mut usual = Self::default();
        usual.choose_purpose(*purpose, edition);
        let of_purpose = usual.kind;
        // The rest is compared within the same format.
        usual.kind = *kind;

        let mut beyond = Vec::new();
        let mut say = |step, text: String| beyond.push((step, text));
        if filter.is_some() {
            say(Step::Files, "a filter that leaves files out".into());
        }
        if *gitignore {
            say(Step::Files, "without what Git ignores".into());
        }
        // The line under the own choice names the format.
        if !own
            && *kind != of_purpose
            && let ArchiveKind::Tar(Some(stream)) = kind
        {
            say(Step::Purpose, format!("compressed with {}", stream.name()));
        }
        if *kind == ArchiveKind::Rar && *rar != RarVersion::default() && !own {
            say(Step::Compression, rar.name().into());
        }
        if self.level_name() != usual.level_name() {
            let name = self.level_name().to_lowercase();
            say(
                Step::Compression,
                if self.level() == Some(0) && name == "no compression" {
                    name
                } else {
                    format!("{name} compression")
                },
            );
        }
        if self.solid() != usual.solid() {
            let no = if self.solid() { "" } else { "no " };
            say(Step::Compression, format!("{no}solid compression"));
        }
        if *kind == ArchiveKind::Zip && *size_mode == ZipSizeMode::Classic {
            say(Step::Compression, "no ZIP64".into());
        }
        match self.format() {
            CreateFormat::SevenZip(sevenz) => {
                if let Some(bytes) = sevenz.dictionary_size {
                    let size = binary_size(bytes);
                    say(Step::Compression, format!("a dictionary of {size}"));
                }
                if let Some(bytes) = sevenz.solid_block_size {
                    let size = binary_size(bytes);
                    say(Step::Compression, format!("solid blocks of {size}"));
                }
                if let Some(count) = sevenz.threads {
                    let threads =
                        counted(count.into(), "compression thread", "compression threads");
                    say(Step::Compression, threads);
                }
                if sevenz.sfx_x64 {
                    say(Step::Compression, "a program for x64".into());
                }
            }
            CreateFormat::Tar(tar) if tar.variant != usual.tar => {
                say(
                    Step::Compression,
                    format!("the TAR format {}", tar.variant.name()),
                );
            }
            _ => {}
        }
        if self.protected() && *hide_names && kind.hides_names() {
            say(Step::Protection, "hidden names of the files".into());
        }
        if let Some(size) = self.part_size() {
            say(Step::Parts, format!("parts of {}", size_name(self, size)));
            if self.cut() != usual.cut() {
                say(Step::Parts, "one file cut into numbered pieces".into());
            }
        }
        if self.recovery() != usual.recovery() {
            say(
                Step::Parts,
                self.recovery().map_or_else(
                    || "no recovery data".into(),
                    |share| format!("{share}% recovery data"),
                ),
            );
        }
        if let Some(share) = self.spare() {
            say(
                Step::Parts,
                format!("spare parts, {}", spare_name(Some(&share))),
            );
        }
        if self.each() {
            say(Step::Save, "one archive for each item".into());
        }
        beyond
    }
}

impl NewArchive {
    /// What the short form does not show, or nothing when the purpose says it
    /// all. The form has it as a line with a button, and a screen reader says
    /// it when the form opens.
    pub(super) fn elsewhere(&self) -> Option<Elsewhere> {
        let mut beyond = self.draft.beyond_the_short_form(self.edition());
        if self.remember_password && self.draft.protected() {
            let at = beyond.partition_point(|(step, _)| *step <= Step::Protection);
            beyond.insert(at, (Step::Protection, "a remembered password".into()));
        }
        let unused = unused_sentence(&self.draft);
        let afterward = self.afterward();
        let step = beyond.first().map(|(step, _)| *step);
        let step = step
            .or_else(|| unused.is_some().then_some(Step::Purpose))
            .or_else(|| (!afterward.is_empty()).then_some(Step::Save))?;

        let choices: Vec<_> = beyond.into_iter().map(|(_, text)| text).collect();
        let set = match choices.as_slice() {
            [] => None,
            [one] => Some(format!("Also set: {one}.")),
            [first @ .., last] => Some(format!("Also set: {} and {last}.", first.join(", "))),
        };
        let afterward = Some(afterward.trim().to_owned()).filter(|text| !text.is_empty());
        let sentences: Vec<_> = [set, unused, afterward].into_iter().flatten().collect();
        Some(Elsewhere {
            step,
            text: sentences.join(" "),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use arcforge_core::archive::post_action::SourceAction;
    use arcforge_core::archive::preset::PasswordPolicy;
    use arcforge_core::archive::rar::RarRecoveryVolumes;
    use arcforge_core::archive::stream::StreamFormat;
    use arcforge_core::archive::tar::TarVariant;
    use arcforge_core::archive::{FilterRule, FilterRules, VolumeKind};

    use crate::new_archive::kinds::Effort;

    fn draft(purpose: Purpose) -> Draft {
        let mut draft = Draft::default();
        draft.choose_purpose(purpose, BuildVariant::Full.into());
        draft
    }

    fn beyond(draft: &Draft) -> Vec<(Step, String)> {
        draft.beyond_the_short_form(BuildVariant::Full.into())
    }

    fn texts(draft: &Draft) -> Vec<String> {
        beyond(draft).into_iter().map(|(_, text)| text).collect()
    }

    #[test]
    fn a_purpose_alone_has_nothing_to_add() {
        for edition in [BuildVariant::Full, BuildVariant::Free].map(Edition::from) {
            for purpose in Purpose::ALL {
                let mut draft = Draft::default();
                draft.choose_purpose(purpose, edition);
                assert!(
                    draft.beyond_the_short_form(edition).is_empty(),
                    "{purpose:?} in {edition:?}"
                );
            }
        }
        for kind in ArchiveKind::all() {
            let mut draft = draft(Purpose::Own);
            draft.choose_kind(kind);
            assert!(beyond(&draft).is_empty(), "the own choice of {kind:?}");
        }
    }

    #[test]
    fn what_the_short_form_shows_itself_is_not_said_again() {
        let mut draft = draft(Purpose::Anyone);
        draft.name = Some("Photos.zip".into());
        draft.folder = Some("/archives".into());
        draft.password = PasswordPolicy::Ask;
        assert!(beyond(&draft).is_empty());
    }

    /// Each choice that the form has no row for, on its page.
    #[test]
    fn every_choice_without_a_row_is_named_with_its_page() {
        type Choose = fn(&mut Draft);
        #[rustfmt::skip]
        let choices: [(Purpose, Choose, Step, &str); 20] = [
            (Purpose::Anyone, |it| it.filter = Some(FilterRules::new(FilterRule::Everything, None)), Step::Files, "a filter that leaves files out"),
            (Purpose::Anyone, |it| it.gitignore = true, Step::Files, "without what Git ignores"),
            (Purpose::Linux, |it| it.choose_kind(ArchiveKind::Tar(Some(StreamFormat::Gzip))), Step::Purpose, "compressed with gzip"),
            (Purpose::Repair, |it| it.rar = RarVersion::Rar4, Step::Compression, "RAR 4"),
            (Purpose::Anyone, |it| it.effort = Some(Effort::At(-1000)), Step::Compression, "fastest compression"),
            (Purpose::Anyone, |it| it.effort = Some(Effort::Store), Step::Compression, "no compression"),
            (Purpose::Repair, |it| it.solid = Some(true), Step::Compression, "solid compression"),
            (Purpose::Small, |it| it.solid = Some(false), Step::Compression, "no solid compression"),
            (Purpose::Anyone, |it| it.size_mode = ZipSizeMode::Classic, Step::Compression, "no ZIP64"),
            (Purpose::Small, |it| it.dictionary = Some(1 << 26), Step::Compression, "a dictionary of 64 MiB"),
            (Purpose::Small, |it| it.solid_block = Some(1 << 20), Step::Compression, "solid blocks of 1 MiB"),
            (Purpose::Small, |it| it.threads = Some(2), Step::Compression, "2 compression threads"),
            (Purpose::Linux, |it| it.tar = TarVariant::Ustar, Step::Compression, "the TAR format USTAR"),
            (Purpose::Small, |it| { it.password = PasswordPolicy::Ask; it.hide_names = true; }, Step::Protection, "hidden names of the files"),
            (Purpose::Anyone, |it| it.parts = Some(100_000_000), Step::Parts, "parts of 100 MB"),
            (Purpose::Repair, |it| it.recovery = Some(Some(10)), Step::Parts, "10% recovery data"),
            (Purpose::Repair, |it| it.recovery = Some(None), Step::Parts, "no recovery data"),
            (Purpose::Anyone, |it| it.each = true, Step::Save, "one archive for each item"),
            (Purpose::Own, |it| { it.choose_kind(ArchiveKind::SevenZipSfx); it.x64 = true; }, Step::Compression, "a program for x64"),
            (Purpose::Own, |it| { it.choose_kind(ArchiveKind::Rar); it.recovery = Some(Some(3)); }, Step::Parts, "3% recovery data"),
        ];
        for (purpose, choose, step, text) in choices {
            let mut draft = draft(purpose);
            choose(&mut draft);
            assert_eq!(beyond(&draft), [(step, text.to_owned())], "{purpose:?}");
        }
    }

    #[test]
    fn a_set_of_parts_says_how_it_is_cut_and_how_many_are_spare() {
        let mut draft = draft(Purpose::Anyone);
        draft.parts = Some(100_000_000);
        draft.cut = Some(VolumeKind::Numbered);
        assert_eq!(
            texts(&draft),
            ["parts of 100 MB", "one file cut into numbered pieces"]
        );
        draft.choose_purpose(Purpose::Repair, BuildVariant::Full.into());
        draft.spare = Some(RarRecoveryVolumes::Percent(10));
        assert_eq!(
            texts(&draft),
            ["parts of 100 MB", "spare parts, 10% of the parts"]
        );
    }

    #[test]
    fn a_choice_that_the_format_does_not_use_is_not_said_to_be_set() {
        let mut draft = draft(Purpose::Anyone);
        draft.dictionary = Some(1 << 26);
        draft.tar = TarVariant::Ustar;
        draft.hide_names = true;
        draft.rar = RarVersion::Rar4;
        assert!(beyond(&draft).is_empty());
    }

    #[test]
    fn the_sentence_names_the_choices_and_leads_to_the_first_page() {
        let mut creation = NewArchive::default();
        assert_eq!(creation.elsewhere(), None);

        creation.draft.parts = Some(100_000_000);
        creation.draft.effort = Some(Effort::At(-1000));
        assert_eq!(
            creation.elsewhere(),
            Some(Elsewhere {
                step: Step::Compression,
                text: "Also set: fastest compression and parts of 100 MB.".into(),
            })
        );

        creation.draft.password = PasswordPolicy::Ask;
        creation.remember_password = true;
        assert_eq!(
            creation.elsewhere().unwrap().text,
            "Also set: fastest compression, a remembered password and parts of 100 MB."
        );
    }

    /// The files that go away are said although nothing else differs.
    #[test]
    fn what_happens_afterward_and_what_is_not_used_are_said_too() {
        let mut creation = NewArchive::default();
        creation.draft.after.sources = SourceAction::Trash;
        let there = creation.elsewhere().unwrap();
        assert_eq!(there.step, Step::Save);
        assert!(
            there
                .text
                .starts_with("Afterward the packed files go to the "),
            "{}",
            there.text
        );

        let mut creation = NewArchive {
            draft: draft(Purpose::Repair),
            ..NewArchive::default()
        };
        creation.draft.recovery = Some(Some(10));
        creation.draft.chosen.recovery = true;
        creation
            .draft
            .choose_purpose(Purpose::Anyone, BuildVariant::Full.into());
        assert_eq!(
            creation.elsewhere(),
            Some(Elsewhere {
                step: Step::Purpose,
                text: "ZIP has no recovery data. This choice is not used.".into(),
            })
        );
    }
}
