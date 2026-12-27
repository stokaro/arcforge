//! What New Archive finds out beside the plan of the files: whether the
//! folder of a preset is there, its password, and what the files have that
//! the archive does not keep.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use arcforge_core::archive::credentials::{CredentialId, CredentialKey, RememberedPasswords};
use arcforge_core::archive::{
    ArchivePassword, CancellationToken, FilterRules, InputAction, InputExtras,
};

use super::aside::Question;
use super::{CreationPlan, NewArchive};

/// Asked once for each preset that fills in the pages. It is no part of the
/// plan: the files can be read already when the preset is chosen.
pub(super) struct PresetLook {
    pub folder: Option<PathBuf>,
    /// Where the password of the archive is, when it needs one now.
    pub password: Option<(RememberedPasswords, CredentialId)>,
}

#[derive(Default)]
pub(super) struct PresetFindings {
    /// The folder is not there.
    pub missing: Option<PathBuf>,
    pub password: Option<ArchivePassword>,
    /// Why there is no password from the store.
    pub no_password: Option<String>,
}

impl Question for PresetLook {
    type Answer = PresetFindings;
    const THREAD: &'static str = "arcforge-preset-look";

    fn answer(&self, _cancel: &CancellationToken) -> PresetFindings {
        let mut found = PresetFindings {
            missing: self.folder.clone().filter(|folder| !folder.is_dir()),
            ..PresetFindings::default()
        };
        if let Some((store, id)) = &self.password {
            match store.find(&CredentialKey::for_preset(id)) {
                Ok(Some(password)) => found.password = Some(password),
                Ok(None) => {
                    found.no_password = Some(format!(
                        "The password of the preset is not in {} any more.",
                        store.kind().name()
                    ));
                }
                Err(error) => {
                    eprintln!("arcforge: the password of a preset: {error}");
                    found.no_password = Some(format!(
                        "{} did not give the password of the preset.",
                        store.kind().title()
                    ));
                }
            }
        }
        found
    }
}

/// Reading the attributes takes longer than the plan of many files, so
/// nothing waits for it, and another format does not ask again.
pub(crate) struct Attributes {
    pub(super) plan: CreationPlan,
    pub(super) sources: Arc<Vec<PathBuf>>,
    pub(super) filter: Option<FilterRules>,
    pub(super) gitignore: bool,
}

impl Attributes {
    /// Whether these are the files that `creation` packs now.
    pub(super) fn are_of(&self, creation: &NewArchive) -> bool {
        self.sources == creation.sources
            && self.filter == creation.draft.filter
            && self.gitignore == creation.draft.gitignore
    }
}

impl Question for Attributes {
    type Answer = InputExtras;
    const THREAD: &'static str = "arcforge-attributes";

    fn answer(&self, cancel: &CancellationToken) -> InputExtras {
        let mut files: Vec<&Path> = Vec::new();
        self.plan.for_each(&mut |plan| {
            let kept = plan
                .items
                .iter()
                .filter(|item| !matches!(item.action, InputAction::Skip { .. }));
            files.extend(kept.filter_map(|item| item.source.as_deref()));
        });
        InputExtras::of(files, cancel).unwrap_or_default()
    }
}
