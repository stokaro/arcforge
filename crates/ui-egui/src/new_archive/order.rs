//! The answers of New Archive as they were when Create was pressed.
//!
//! The check of the place, the question about a name that is taken and the
//! job itself work only on this copy. Whatever changes in the window after
//! that, or in what it was made from, does not reach the archive.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use arcforge_core::archive::post_action::PostActionPlan;
use arcforge_core::archive::preset::CreatePreset;
use arcforge_core::archive::{ArchiveError, ArchivePassword, CreateOptions, NewArchiveEncryption};

use super::draft::Draft;
use super::kinds::ArchiveKind;
use super::place::{PlaceFindings, check_name};
use super::{CreationPlan, NewArchive, Obstacle, Step, Typed};

/// What the answers ask for, together with what the archive gets. The two can
/// only be read as one ([`Self::encryption`]), so nobody writes an archive
/// that was to have a password without it.
#[derive(Clone, Default)]
pub(crate) struct Protection {
    files: bool,
    names: bool,
    encryption: Option<Arc<NewArchiveEncryption>>,
}

impl Protection {
    /// The archive has no password.
    #[cfg(test)]
    pub(crate) fn none() -> Self {
        Self::default()
    }

    #[cfg(test)]
    pub(crate) fn with(encryption: NewArchiveEncryption) -> Self {
        Self {
            files: true,
            names: encryption.encrypt_names,
            encryption: Some(Arc::new(encryption)),
        }
    }

    pub(super) fn of(draft: &Draft, password: Option<ArchivePassword>) -> Self {
        let files = draft.protected();
        let names = files && draft.hide_names;
        let encryption = password
            .filter(|_| files && draft.kind.has_password())
            .map(|password| {
                Arc::new(NewArchiveEncryption {
                    password,
                    encrypt_names: names && draft.kind.hides_names(),
                })
            });
        Self {
            files,
            names,
            encryption,
        }
    }

    /// The archive is to have a password.
    pub(crate) fn is_asked(&self) -> bool {
        self.files
    }

    /// The names of its files are secret.
    pub(crate) fn hides_names(&self) -> bool {
        self.names
    }

    /// What the archive is encrypted with. An error when the answers ask for
    /// more than there is.
    pub(crate) fn encryption(&self) -> Result<Option<&NewArchiveEncryption>, ArchiveError> {
        let refuse = |reason: &str| Err(ArchiveError::Unsupported(reason.into()));
        match &self.encryption {
            _ if !self.files => Ok(None),
            None => refuse("the archive was to have a password, and there is none"),
            Some(encryption) if self.names && !encryption.encrypt_names => {
                refuse("the names of the files were to be hidden, and this archive shows them")
            }
            Some(encryption) => Ok(Some(encryption)),
        }
    }
}

#[derive(Clone)]
pub(super) struct Order {
    pub kind: ArchiveKind,
    /// What the progress line calls the output.
    pub output: &'static str,
    pub inputs: CreationPlan,
    pub sources: Arc<Vec<PathBuf>>,
    folder: PathBuf,
    /// The name of the new file. `None` for one archive for each item.
    name: Option<String>,
    /// With the parts, and with whether files that cannot be packed are left
    /// out, as the sentence beside Create says.
    pub options: CreateOptions,
    pub protection: Protection,
    pub after: PostActionPlan,
    /// The parts of a set lie beside the first one.
    pub several_files: bool,
    /// What the progress line says when the work starts.
    pub message: String,
    pub remember: CreatePreset,
    pub remember_password: bool,
    /// It was not known yet what the files have that the archive does not
    /// keep, so the report says it.
    pub unsaid: bool,
}

impl Order {
    /// The new file, or the folder that takes one archive for each item. The
    /// name is checked each time, so that it never leads out of the folder.
    pub(super) fn destination(&self) -> Result<PathBuf, Obstacle> {
        let Some(name) = &self.name else {
            return Ok(self.folder.clone());
        };
        check_name(name, self.several_files).map_err(|reason| Obstacle::at(Step::Save, reason))?;
        Ok(self.folder.join(name))
    }

    /// Whether the archive gets one name, and not one for each item.
    pub(super) fn is_one(&self) -> bool {
        self.name.is_some()
    }

    /// The suffix of the one new file, without its dot.
    pub(super) fn suffix(&self) -> Option<String> {
        self.is_one().then(|| self.kind.extension())
    }

    /// The folder that the archive goes to.
    pub(super) fn folder(&self) -> &Path {
        &self.folder
    }

    /// Take the free names that the question offered.
    pub(super) fn rename(&mut self, found: &PlaceFindings) -> Result<(), ArchiveError> {
        match &self.inputs {
            CreationPlan::Separate(batch) => {
                self.inputs = CreationPlan::Separate(Arc::new(batch.renamed(&found.names)?));
            }
            CreationPlan::Combined(_) => {
                let free = found.free.as_deref().and_then(Path::file_name);
                if let Some(name) = free {
                    self.name = Some(name.to_string_lossy().into_owned());
                }
            }
        }
        Ok(())
    }

    /// Why the job must not start, whatever the check of the place said.
    pub(super) fn refusal(&self) -> Option<Obstacle> {
        let protection = self.protection.encryption().map(|_| ());
        protection
            .map_err(|error| {
                let reason = super::contents::sentence(&error.to_string());
                Obstacle::at(Step::Protection, &reason)
            })
            .and_then(|()| self.destination().map(|_| ()))
            .err()
    }
}

impl NewArchive {
    /// The answers as they are now, when nothing keeps them from being
    /// written.
    pub(super) fn order(&self) -> Result<Order, Obstacle> {
        if let Some(obstacle) = self.obstacle() {
            return Err(obstacle);
        }
        let inputs = self.inputs.clone().filter(|_| !self.needs_plan());
        let inputs =
            inputs.ok_or_else(|| Obstacle::at(Step::Files, "The files are not read yet."))?;
        let folder = self
            .folder()
            .ok_or_else(|| Obstacle::at(Step::Save, "Choose a folder for the archive."))?;
        let draft = &self.draft;
        let password = match (&self.typed, &self.stored) {
            (Typed::Password { password, .. }, _) | (Typed::Nothing, Some(password)) => {
                Some(password.share())
            }
            _ => None,
        };
        let mut options = draft.options();
        options.skip_problems = self.summary.problems != 0;
        let order = Order {
            kind: draft.kind,
            output: self.output_name(),
            inputs,
            sources: self.sources.clone(),
            folder,
            name: (!draft.each()).then(|| self.name()),
            protection: Protection::of(draft, password),
            after: draft.after.clone(),
            several_files: draft.part_size().is_some() || draft.spare().is_some(),
            message: if draft.kind.is_stream() {
                "Compressing file…".into()
            } else {
                format!("Creating {}…", self.output_name())
            },
            remember: draft.to_remember(),
            remember_password: self.remember_password,
            unsaid: self.extras().is_none() && !self.sources.is_empty(),
            options,
        };
        match order.refusal() {
            Some(obstacle) => Err(obstacle),
            None => Ok(order),
        }
    }
}
