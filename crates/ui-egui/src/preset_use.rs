//! Starting an operation with a saved preset (#48): what the menus offer,
//! and what the preset gives a new archive or an extraction.
//!
//! A preset only fills in the windows that every new archive and every
//! extraction have. What the user changes there wins, and nothing is written
//! before the user starts the operation in them.

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use arcforge_core::EditionFeature;
use arcforge_core::archive::credentials::{CredentialId, CredentialKey, RememberedPasswords};
use arcforge_core::archive::post_action::{
    ArchivedInputs, PlanError, PostActionHost, PostActionOperation, PostActionPlan, PostActions,
    PreparedPostActions, SourceAction, WrittenArchive,
};
use arcforge_core::archive::preset::{
    CreatePreset, CreateRequest, DestinationPolicy, ExtractPreset, ExtractRequest, PasswordPolicy,
    Preset, PresetKind, PresetProblem, PresetSetting, ResolvedCreate, ResolvedExtract,
    ResolvedValue, UsedPreset, resolve_create, resolve_extract,
};
use arcforge_core::archive::{
    ArchiveError, ArchivePassword, ArchiveSnapshot, CancellationToken, CreateBatchPlan,
    CreateReport, FilterClock, FilterProgram, FilterRules, InputFilter, NewArchiveEncryption,
    NewArchiveInputs, NotOpened, escape_display,
};
use arcforge_core::settings::saved::Saved;
use arcforge_core::settings::{AppleDoublePolicy, Settings};

use super::ArchiveWorkspace;
use super::extract_into::ExtractionDefaults;

/// The presets a menu offers for one operation.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct PresetMenu {
    /// Their titles, in the order of Settings.
    pub titles: Vec<String>,
    /// One of them is the default, so the menu also offers none.
    pub has_default: bool,
}

/// The preset the user chose for an operation.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum PresetChoice {
    /// No preset, also where one is the default.
    Nothing,
    /// By its position in [`PresetMenu::titles`].
    Listed(usize),
}

/// The menu item that leaves out the default preset.
pub const NO_PRESET: &str = "No Preset";
/// The menu item that opens Settings at the presets.
pub const EDIT_PRESETS: &str = "Edit Presets…";

/// A preset as it was when the user started an operation with it.
#[derive(Clone, Debug)]
pub(super) struct Used<T> {
    pub name: String,
    pub values: T,
    pub approved: bool,
}

impl<T> Used<T> {
    fn layer(&self) -> UsedPreset<'_, T> {
        UsedPreset {
            name: &self.name,
            values: &self.values,
            programs_approved: self.approved,
        }
    }

    /// "Preset “Release”".
    pub fn title(&self) -> String {
        format!("Preset “{}”", escape_display(&self.name))
    }
}

impl Used<CreatePreset> {
    /// The plan for `inputs` with what was chosen for this archive.
    pub fn resolve(
        &self,
        explicit: CreatePreset,
        inputs: &[PathBuf],
        settings: &Settings,
    ) -> ResolvedCreate {
        resolve_create(
            &CreateRequest {
                explicit,
                preset: Some(self.layer()),
                inputs,
                ..CreateRequest::default()
            },
            settings,
        )
    }
}

impl Used<ExtractPreset> {
    pub fn resolve(&self, archive: &Path, settings: &Settings) -> ResolvedExtract {
        resolve_extract(
            &ExtractRequest {
                explicit: ExtractPreset::default(),
                path: None,
                password_given: false,
                preset: Some(self.layer()),
                archive,
            },
            settings,
        )
    }
}

/// The plan's words for `setting`.
pub(super) fn words(values: &[ResolvedValue], setting: PresetSetting) -> &str {
    values
        .iter()
        .find(|value| value.setting == setting)
        .map_or("", |value| &value.text)
}

/// What the filter of a preset leaves of the selected files, as a sentence.
pub(super) fn filter_sentence(
    values: &[ResolvedValue],
    filter: Option<&FilterRules>,
    gitignore: bool,
) -> Option<String> {
    let filter = filter.map(|_| format!("Filter: {}.", words(values, PresetSetting::Filter)));
    let gitignore = gitignore.then(|| "What Git ignores is left out.".to_owned());
    match (filter, gitignore) {
        (Some(filter), Some(gitignore)) => Some(format!("{filter} {gitignore}")),
        (filter, gitignore) => filter.or(gitignore),
    }
}

/// What the worker does for a new archive while it plans the inputs: it
/// looks at the folder, and into the credential store.
pub(super) struct CreationLook {
    pub folder: Option<PathBuf>,
    /// Where the password of the archive is, when it needs one now.
    pub password: Option<(RememberedPasswords, CredentialId)>,
}

/// What the worker found for a new archive.
#[derive(Default)]
pub(super) struct CreationFindings {
    /// Why the folder cannot be used.
    pub folder: Option<String>,
    pub password: Option<ArchivePassword>,
    /// Why there is no password from the store.
    pub no_password: Option<String>,
    /// What the files have that the archive does not keep.
    pub extras: arcforge_core::archive::InputExtras,
}

impl CreationLook {
    pub fn run(&self) -> CreationFindings {
        let gone = self.folder.as_ref().filter(|folder| !folder.is_dir());
        let mut found = CreationFindings {
            folder: gone.map(|folder| {
                format!(
                    "The folder {} is not there. The archive goes to the folder of the files.",
                    super::native_path::display(folder)
                )
            }),
            ..CreationFindings::default()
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

/// The filter for the files of a new archive. The rules were checked when
/// the operation started.
pub(super) fn input_filter(
    rules: Option<&FilterRules>,
    gitignore: bool,
) -> Result<Option<InputFilter>, ArchiveError> {
    let program = rules.map(compile).transpose()?;
    Ok((program.is_some() || gitignore).then(|| InputFilter {
        program,
        clock: FilterClock::system(),
        gitignore,
    }))
}

pub(super) fn compile(rules: &FilterRules) -> Result<FilterProgram, ArchiveError> {
    FilterProgram::compile(rules).map_err(|error| ArchiveError::Unsupported(error.to_string()))
}

/// The actions after an operation. The worker checks them before the work,
/// and leaves them here ready to run once the operation succeeded.
#[derive(Clone)]
pub(super) struct FollowUp {
    plan: PostActionPlan,
    host: Arc<dyn PostActionHost + Send + Sync>,
    sources: Vec<PathBuf>,
    ready: Arc<Mutex<Option<PostActions>>>,
}

impl FollowUp {
    pub fn new(
        plan: PostActionPlan,
        host: Arc<dyn PostActionHost + Send + Sync>,
        sources: Vec<PathBuf>,
    ) -> Self {
        Self {
            plan,
            host,
            sources,
            ready: Arc::default(),
        }
    }

    /// The files and folders the actions move, and where to.
    pub fn paths(&self) -> impl Iterator<Item = &Path> {
        self.sources
            .iter()
            .map(PathBuf::as_path)
            .chain(self.folder())
    }

    /// The folder the sources go to.
    pub fn folder(&self) -> Option<&Path> {
        match &self.plan.sources {
            SourceAction::Move { folder } => Some(folder),
            SourceAction::Keep | SourceAction::Trash => None,
        }
    }

    fn before_creating(
        &self,
        archives: &[PathBuf],
        result: &Path,
    ) -> Result<PreparedPostActions, ArchiveError> {
        PreparedPostActions::for_inputs(
            &self.plan,
            PostActionOperation::Create,
            &self.sources,
            archives,
            result,
            &*self.host,
        )
        .map_err(refused)
    }

    /// Check the plan for one new archive of `inputs`.
    pub fn before_one(
        &self,
        inputs: &NewArchiveInputs,
        archive: &Path,
    ) -> Result<Prepared<'_>, ArchiveError> {
        Ok(Prepared {
            after: self,
            actions: self.before_creating(&[archive.to_path_buf()], archive)?,
            inputs: vec![(
                archive.to_path_buf(),
                ArchivedInputs::new(inputs.preview())?,
            )],
        })
    }

    /// Check the plan for an archive of each input in `folder`. An input
    /// that gets no archive stays where it is.
    pub fn before_each(
        &self,
        batch: &CreateBatchPlan,
        folder: &Path,
    ) -> Result<Prepared<'_>, ArchiveError> {
        let inputs = batch
            .archives()
            .iter()
            .filter_map(|planned| Some((folder.join(planned.filename.as_ref()?), &planned.inputs)))
            .map(|(path, inputs)| Ok((path, ArchivedInputs::new(inputs.preview())?)))
            .collect::<Result<Vec<_>, ArchiveError>>()?;
        let archives: Vec<_> = inputs.iter().map(|(path, _)| path.clone()).collect();
        Ok(Prepared {
            after: self,
            actions: self.before_creating(&archives, folder)?,
            inputs,
        })
    }

    pub fn before_extracting(
        &self,
        snapshot: &ArchiveSnapshot,
        destination: &Path,
    ) -> Result<PreparedPostActions, ArchiveError> {
        PreparedPostActions::for_extraction(&self.plan, snapshot, destination, &*self.host)
            .map_err(refused)
    }

    pub fn leave(&self, actions: PostActions) {
        if let Ok(mut ready) = self.ready.lock() {
            *ready = Some(actions);
        }
    }

    pub fn take(&self) -> Option<PostActions> {
        self.ready.lock().ok()?.take()
    }
}

/// Actions that were checked before the archives are written.
pub(super) struct Prepared<'a> {
    after: &'a FollowUp,
    actions: PreparedPostActions,
    inputs: Vec<(PathBuf, ArchivedInputs)>,
}

impl Prepared<'_> {
    /// The archive of [`FollowUp::before_one`], open or not.
    pub fn wrote(
        self,
        report: &CreateReport,
        snapshot: Result<ArchiveSnapshot, NotOpened>,
        planned: &Path,
        encryption: Option<&NewArchiveEncryption>,
    ) {
        let inputs = self.inputs.into_iter().map(|(_, inputs)| inputs).next();
        let written = WrittenArchive::created(
            report,
            snapshot,
            planned,
            encryption,
            inputs.unwrap_or_default(),
        );
        self.after.leave(self.actions.after_writing(vec![written]));
    }

    /// `reports` are those of the archives, in the order of their inputs.
    pub fn wrote_each(
        self,
        reports: &[CreateReport],
        encryption: Option<&NewArchiveEncryption>,
        cancel: &CancellationToken,
    ) {
        let archives = self
            .inputs
            .into_iter()
            .zip(reports)
            .map(|((path, inputs), report)| {
                WrittenArchive::open_created(report, &path, encryption, inputs, cancel)
            })
            .collect();
        self.after.leave(self.actions.after_writing(archives));
    }
}

fn refused(error: PlanError) -> ArchiveError {
    ArchiveError::PostActions(error.to_string())
}

/// Why a preset cannot be used at all, and whether that is only because
/// nobody allowed its programs. What depends on this computer, such as a
/// folder that is gone, leads to a question instead.
fn unusable(
    problems: &[PresetProblem],
    filter: Option<&FilterRules>,
    unapproved: bool,
) -> Option<(String, bool)> {
    if let Some(problem) = problems.first() {
        return Some((format!("{problem}."), false));
    }
    if let Some(Err(error)) = filter.map(FilterProgram::compile) {
        let error = error.to_string();
        let reason = format!("Filter: {}.", error.trim_end_matches('.'));
        return Some((reason, false));
    }
    unapproved.then(|| {
        let reason = "It came from another computer and runs programs. Allow them on the page Afterward first.";
        (reason.to_owned(), true)
    })
}

impl ArchiveWorkspace {
    fn listed_presets(&self, kind: PresetKind) -> impl Iterator<Item = (&Saved<Preset>, &Preset)> {
        self.presets
            .items()
            .iter()
            .filter_map(|item| Some((item, item.value.as_ref().ok()?)))
            .filter(move |(_, preset)| preset.kind() == kind)
    }

    /// Where the preset with `id` is among the presets of `kind` a menu
    /// offers: what [`PresetChoice::Listed`] takes.
    pub(super) fn listed_preset_index(&self, kind: PresetKind, id: &str) -> Option<usize> {
        self.listed_presets(kind)
            .position(|(item, _)| item.id == id)
    }

    /// The presets a menu offers for `kind`: none in an edition without
    /// them, which leaves the saved ones and the default as they are.
    pub(super) fn preset_menu(&self, kind: PresetKind) -> PresetMenu {
        if !self.has(EditionFeature::Automation) {
            return PresetMenu::default();
        }
        let default = self.stored.default_preset_id(kind);
        let mut menu = PresetMenu::default();
        for (item, _) in self.listed_presets(kind) {
            let name = escape_display(&item.name);
            let is_default = default == Some(item.id.as_str());
            menu.has_default |= is_default;
            menu.titles.push(match (is_default, cfg!(windows)) {
                (false, _) => name.to_string(),
                (true, true) => format!("{name} (default)"),
                (true, false) => format!("{name} (Default)"),
            });
        }
        menu
    }

    /// The preset for new archives at `index` in the menus, ready to fill in
    /// the pages, or why it cannot be used.
    pub(super) fn usable_creation_preset(
        &self,
        index: usize,
    ) -> Option<Result<Used<CreatePreset>, String>> {
        if !self.has(EditionFeature::Automation) {
            return None;
        }
        let (item, preset) = self.listed_presets(PresetKind::Create).nth(index)?;
        let Preset::Create(values) = preset else {
            return None;
        };
        let used = Used {
            name: item.name.clone(),
            values: values.clone(),
            approved: self.stored.preset_programs_approved(item),
        };
        Some(match self.creation_preset_problem(&used) {
            None => Ok(used),
            Some((reason, _)) => Err(format!(
                "The preset “{}” cannot be used. {reason}",
                escape_display(&used.name)
            )),
        })
    }

    /// The names of the presets of `kind`, as a menu has them.
    pub(super) fn preset_names(&self, kind: PresetKind) -> Vec<String> {
        if !self.has(EditionFeature::Automation) {
            return Vec::new();
        }
        self.listed_presets(kind)
            .map(|(item, _)| escape_display(&item.name))
            .collect()
    }

    fn creation_preset_problem(&self, used: &Used<CreatePreset>) -> Option<(String, bool)> {
        let plan = used.resolve(CreatePreset::default(), &[], &self.stored);
        unusable(
            plan.static_problems(),
            plan.filter.as_ref(),
            !plan.unapproved_programs.is_empty(),
        )
    }

    /// The preset for an operation: the one of `choice`, or the default.
    /// One that cannot be used opens in its window with the reason, unless
    /// it is the default: that one must not keep the user from working.
    fn used_preset<T>(
        &mut self,
        kind: PresetKind,
        choice: Option<PresetChoice>,
        values: impl Fn(&Preset) -> Option<T>,
        problem: impl Fn(&Self, &Used<T>) -> Option<(String, bool)>,
    ) -> Result<Option<Used<T>>, ()> {
        if !self.has(EditionFeature::Automation) {
            return Ok(None);
        }
        let item = match choice {
            Some(PresetChoice::Nothing) => None,
            Some(PresetChoice::Listed(index)) => self.listed_presets(kind).nth(index),
            None => {
                let default = self.stored.default_preset_id(kind);
                self.listed_presets(kind)
                    .find(|(item, _)| default == Some(item.id.as_str()))
            }
        };
        let Some((item, preset)) = item else {
            return Ok(None);
        };
        let Some(values) = values(preset) else {
            return Ok(None);
        };
        let id = item.id.clone();
        let used = Used {
            name: item.name.clone(),
            values,
            approved: self.stored.preset_programs_approved(item),
        };
        let Some((reason, unapproved)) = problem(self, &used) else {
            return Ok(Some(used));
        };
        let reason = format!(
            "The preset “{}” cannot be used. {reason}",
            escape_display(&used.name)
        );
        if choice.is_none() {
            self.preset_left_out = Some(reason);
            return Ok(None);
        }
        self.show_preset_problem(id, reason, unapproved);
        Err(())
    }

    /// The preset of a new archive, or `Err` when the chosen one cannot be
    /// used and its window says why.
    pub(super) fn creation_preset(
        &mut self,
        choice: Option<PresetChoice>,
    ) -> Result<Option<Used<CreatePreset>>, ()> {
        self.used_preset(
            PresetKind::Create,
            choice,
            |preset| match preset {
                Preset::Create(values) => Some(values.clone()),
                Preset::Extract(_) => None,
            },
            Self::creation_preset_problem,
        )
    }

    pub(super) fn extraction_preset(
        &mut self,
        choice: Option<PresetChoice>,
    ) -> Result<Option<Used<ExtractPreset>>, ()> {
        self.used_preset(
            PresetKind::Extract,
            choice,
            |preset| match preset {
                Preset::Extract(values) => Some(values.clone()),
                Preset::Create(_) => None,
            },
            |workspace, used| {
                let plan = used.resolve(Path::new("archive"), &workspace.stored);
                unusable(
                    plan.static_problems(),
                    plan.filter.as_ref(),
                    !plan.unapproved_programs.is_empty(),
                )
            },
        )
    }

    /// The actions of `plan`, or why they cannot run here.
    pub(super) fn follow_up(
        &self,
        plan: &PostActionPlan,
        sources: &[PathBuf],
    ) -> Result<Option<FollowUp>, String> {
        if plan.is_empty() {
            return Ok(None);
        }
        let host = self
            .post_action_host()
            .ok_or("ArcForge cannot do anything after an operation on this desktop.")?;
        Ok(Some(FollowUp::new(plan.clone(), host, sources.to_vec())))
    }

    /// What an extraction does with the members that hold macOS metadata, or
    /// whether it asks.
    pub(super) fn extraction_apple_double(&self) -> AppleDoublePolicy {
        self.extraction
            .preset
            .as_ref()
            .and_then(|preset| preset.used.values.apple_double)
            .unwrap_or(self.apple_double_policy)
    }

    /// The folder the preset of the next extraction writes to, unless it
    /// asks.
    pub(super) fn extraction_preset_parent(&self) -> Option<PathBuf> {
        let used = self.next_extraction_preset.as_ref()?;
        let archive = self.document.as_ref()?.snapshot.path();
        match used.values.destination.as_ref()? {
            DestinationPolicy::Ask => None,
            // The file of an archive inside another one is a private copy.
            DestinationPolicy::Beside if self.levels.is_nested() => None,
            DestinationPolicy::Beside => archive.parent().map(Path::to_path_buf),
            DestinationPolicy::Folder(folder) => Some(folder.clone()),
        }
    }

    /// The form remembers its choices while ArcForge runs. Those of a
    /// preset are not among them.
    pub(super) fn forget_extraction_preset(&mut self) {
        if let Some(preset) = self.extraction.preset.take() {
            self.extraction_defaults = preset.before;
        }
    }

    /// Fill in the form with the preset the user chose for this extraction.
    pub(super) fn fill_in_extraction_preset(&mut self) -> Option<ExtractionPreset> {
        let used = self.next_extraction_preset.take()?;
        let archive = self.document.as_ref()?.snapshot.path();
        let preset = ExtractionPreset {
            resolved: used.resolve(archive, &self.stored),
            nested: self.levels.is_nested(),
            before: self.extraction_defaults.clone(),
            password_refused: false,
            used,
        };
        let values = &preset.used.values;
        let form = &mut self.extraction_defaults;
        form.files = values.existing_files.unwrap_or(form.files);
        form.folders = values.existing_folders.unwrap_or(form.folders);
        form.flatten = values.flat.unwrap_or(form.flatten);
        form.skip_empty_folders = values.skip_empty_folders.unwrap_or(form.skip_empty_folders);
        Some(preset)
    }

    /// What the form says about the preset it was filled in with, or why
    /// the default one was left out.
    pub(super) fn extraction_preset_note(&self) -> Option<String> {
        match &self.extraction.preset {
            Some(preset) => Some(preset.note()),
            None => self.preset_left_out.clone(),
        }
    }

    /// The name under which the credential store has the password of the
    /// preset that the extraction uses, until the archive refused it.
    pub(super) fn extraction_preset_password(&self) -> Option<CredentialId> {
        let preset = self.extraction.preset.as_ref()?;
        match &preset.used.values.password {
            Some(PasswordPolicy::Stored(id))
                if self.extraction.open && !preset.password_refused =>
            {
                Some(id.clone())
            }
            _ => None,
        }
    }

    /// The archive does not open with the password of the preset, so this
    /// extraction asks for one.
    pub(super) fn extraction_preset_password_refused(&mut self) {
        if let Some(preset) = &mut self.extraction.preset {
            preset.password_refused = true;
        }
    }
}

/// The preset an extraction form was filled in with.
#[derive(Clone)]
pub(super) struct ExtractionPreset {
    pub used: Used<ExtractPreset>,
    resolved: ResolvedExtract,
    /// The archive is inside another one, so there is no file of its own to
    /// move.
    nested: bool,
    /// The choices the form remembered before.
    before: ExtractionDefaults,
    /// The archive does not open with the password of the preset.
    password_refused: bool,
}

impl ExtractionPreset {
    pub fn plan(&self) -> PostActionPlan {
        let mut plan = self.resolved.after.clone();
        if self.nested {
            plan.sources = SourceAction::Keep;
        }
        plan
    }

    /// What the form says about the preset, as sentences.
    pub fn note(&self) -> String {
        let values = &self.resolved.values;
        let mut note = format!("{}.", self.used.title());
        if let Some(filter) = filter_sentence(values, self.resolved.filter.as_ref(), false) {
            note.push(' ');
            note.push_str(&filter);
        }
        if !self.resolved.after.is_empty() {
            note.push_str(" Afterward: ");
            note.push_str(words(values, PresetSetting::After));
            if self.nested && self.resolved.after.sources != SourceAction::Keep {
                note.push_str(" The archive is inside another one, so it stays where it is.");
            }
        }
        note
    }
}
