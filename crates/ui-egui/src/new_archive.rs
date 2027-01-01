//! A new archive: what the user chose for it, the plan of its files, and the
//! work (#1124).
//!
//! The choices are made in one window with pages ([`pages`]), which
//! [`crate::forms`] shows. This module keeps them, plans the files in the
//! background whenever a choice changes the plan, and starts the writing.
//! While it runs the window is closed and the archive window shows the
//! progress. When it fails before anything is saved, the window comes back
//! at the page where the problem can be solved.

mod aside;
mod brief;
mod closing;
mod contents;
mod draft;
mod kinds;
mod look;
#[cfg(target_os = "macos")]
pub(super) mod macos_results;
mod order;
mod pages;
mod parts;
mod place;
mod room;
#[cfg(test)]
pub(crate) mod tests;

use std::fmt::Write as _;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::task::{Context as TaskContext, Poll, Waker};

use arcforge_core::archive::post_action::SourceAction;
use arcforge_core::archive::preset::{
    CreatePreset, NamePattern, PasswordPolicy, PresetSetting, proposed_archive_name,
};
use arcforge_core::archive::{
    ArchiveError, ArchivePassword, BatchOutput, CreateBatchPlan, CreateFormat, CreatePhase,
    CreateProgress, CreateReport, CreatedArchiveBatch, FilterRules, InputPlan, NewArchiveInputs,
    NotOpened, PlanSummary, StoredItems, escape_display,
};
use arcforge_core::settings::{Settings, ZipWriteProfile};
use arcforge_core::{Edition, EditionFeature};
use arcforge_form::Secret;
use raw_window_handle::{HasDisplayHandle, HasWindowHandle};

use super::file_access::Need;
use super::jobs::{PreparedDocument, Task, ViewMode, ViewRow};
use super::lifecycle::{
    AlertAction, AlertKind, Dismiss, NativeAlert, NativeAlertAnswer, NativeAlertFuture,
    present_alert,
};
use super::password_prompt::{
    ACCEPT, CANCEL, CONFIRM, Entered, FIELD, PasswordFuture, PasswordRequest, RememberChoice,
    Retry, new_password_aids,
};
use super::preferences::{Change, write_limit_error};
use super::preset_use::{FollowUp, Used};
use super::{ArchiveWorkspace, PickerRepaint, PresetChoice, native_path};
use aside::Aside;
use closing::Question;
pub(crate) use closing::StopWriting;
pub(crate) use contents::Contents;
use contents::ListSearch;
use draft::Draft;
pub(crate) use kinds::ArchiveKind;
use look::{Attributes, PresetFindings, PresetLook};
use order::Order;
pub(crate) use order::Protection;
pub(crate) use pages::Step;
#[cfg(feature = "native-capture")]
pub(crate) use pages::button as page_button;
#[cfg(any(test, feature = "native-capture"))]
pub(crate) use pages::key as page_key;
pub(crate) use place::{PlaceCheck, PlaceFindings};
use place::{check_name, shortened};
use room::{Room, RoomQuestion};

#[derive(Clone)]
pub(super) enum CreationPlan {
    Combined(Arc<NewArchiveInputs>),
    Separate(Arc<CreateBatchPlan>),
}

impl CreationPlan {
    /// Each archive's inputs.
    pub(super) fn for_each<'a>(&'a self, visit: &mut dyn FnMut(&'a InputPlan)) {
        match self {
            Self::Combined(plan) => visit(plan.preview()),
            Self::Separate(batch) => {
                for planned in batch.archives() {
                    visit(planned.inputs.preview());
                }
            }
        }
    }

    /// The warnings about the links the archives store, one sentence each.
    fn link_warnings(&self) -> Vec<String> {
        let mut warnings = Vec::new();
        self.for_each(&mut |plan| warnings.extend(plan.warnings()));
        warnings
    }

    /// The selected file the `index`th output (from 1) of Separate
    /// Outputs is written from, where each output holds one file.
    fn batch_file(&self, index: usize) -> Option<&Path> {
        let Self::Separate(batch) = self else {
            return None;
        };
        batch
            .archives()
            .iter()
            .filter(|planned| planned.filename.is_some())
            .nth(index.checked_sub(1)?)?
            .inputs
            .single_file()
    }
}

/// The name of an archive, and what its files have that it does not keep.
pub(super) type LeftBehind = (String, Aside<Attributes>);

struct BatchResult {
    /// The alert's title, which names what was written.
    title: String,
    paths: Vec<String>,
    message: String,
    warning: bool,
    /// The one new archive, which is there and not open.
    reveal: Option<PathBuf>,
    #[cfg(target_os = "macos")]
    selection: Vec<PathBuf>,
}

impl BatchResult {
    fn can_reveal(&self) -> bool {
        #[cfg(target_os = "macos")]
        if !self.selection.is_empty() {
            return true;
        }
        self.reveal.is_some()
    }
}

/// `text` in Windows sentence case: every word after the first that is
/// capitalized as in a title, and not a name, starts in lower case. Names
/// in capitals (ZIP, RAR, XZ, PAX) and with digits (7z, LZMA2) keep their
/// case. New Archive's titles and buttons, and those of ZIP Write Limits,
/// are in macOS and GNOME title case, which Windows writes this way (#502).
pub(super) fn windows_case(text: &str) -> String {
    const NAMES: [&str; 3] = ["Zstandard", "Brotli", "Unix"];
    let mut words = text.split(' ');
    let mut sentence = words.next().unwrap_or_default().to_owned();
    for word in words {
        sentence.push(' ');
        let mut letters = word.chars();
        let titled = letters
            .next()
            .is_some_and(|first| first.is_ascii_uppercase())
            && letters.all(|letter| !letter.is_uppercase() && !letter.is_ascii_digit());
        if titled && !NAMES.contains(&word.trim_end_matches(['…', ',', '.'])) {
            let mut chars = word.chars();
            if let Some(first) = chars.next() {
                sentence.extend(first.to_lowercase());
                sentence.push_str(chars.as_str());
            }
        } else {
            sentence.push_str(word);
        }
    }
    sentence
}

/// A menu title, or a New Archive or ZIP Write Limits label, in the
/// platform's capitalization. Write the title case; Windows lowers it.
pub(super) fn platform_case(text: &str) -> String {
    if cfg!(target_os = "windows") {
        windows_case(text)
    } else {
        text.to_owned()
    }
}

/// What New Archive does now.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
enum Stage {
    /// The window waits for the user.
    #[default]
    Open,
    /// The worker reads the chosen files. The user goes on meanwhile.
    Planning,
    /// Create was pressed: the worker checks the choices and the place.
    Checking,
    /// The name is taken, and an alert offers the next free one.
    Taken,
    /// Nothing is in the way.
    Checked,
    /// The system asks for access to the place, or the work starts.
    Starting,
    Writing,
    BatchResult,
}

/// What the plan of the files depends on. Another one means another plan.
#[derive(Clone, Debug, PartialEq)]
struct PlanKey {
    sources: Arc<Vec<PathBuf>>,
    /// One output for each item, of this type.
    each: Option<BatchOutput>,
    /// Only a ZIP has write limits.
    limits: Option<ZipWriteProfile>,
    /// What the format can hold of the files.
    stored: StoredItems,
    filter: Option<FilterRules>,
    gitignore: bool,
    name_pattern: Option<NamePattern>,
}

/// What the two password fields have.
#[derive(Debug, Default)]
enum Typed {
    #[default]
    Nothing,
    /// The repetition is not the same.
    Differs,
    Password {
        password: ArchivePassword,
        /// The same for the fields, when they are made again. The prompt of
        /// the system gives none.
        text: Option<Arc<Secret>>,
    },
}

/// Something that keeps the archive from being written.
#[derive(Clone, Debug, Eq, PartialEq)]
struct Obstacle {
    step: Step,
    text: String,
}

impl Obstacle {
    fn at(step: Step, text: &str) -> Self {
        Self {
            step,
            text: text.into(),
        }
    }
}

/// What came from the window, or from a panel of the system, after Create was
/// pressed.
enum Late {
    Event(arcforge_form::FormEvent),
    Folder(PathBuf),
}

#[derive(Default)]
pub(super) struct NewArchive {
    /// What the edition can write decides which formats are offered.
    edition: Edition,
    /// The list offers a self-extracting 7z (#120): ArcForge for Windows,
    /// outside a test.
    #[cfg(test)]
    self_extracting_host: bool,
    #[cfg(test)]
    arm64_host: bool,
    stage: Stage,
    view: pages::View,
    draft: Draft,
    write_profile: ZipWriteProfile,
    /// Shared, so that the same list is known as the same at once: there can
    /// be very many, and each frame asks.
    sources: Arc<Vec<PathBuf>>,
    /// The user wants an archive without files, to fill it later.
    empty: bool,
    /// The answers as they were when Create was pressed, from then until the
    /// archive is written or the pages are open again.
    order: Option<Order>,
    /// A person has changed an answer, so the window does not go without a
    /// question.
    touched: bool,
    /// The archive window closes, and the alert that asks about the answers.
    closing: Option<Question>,
    /// It takes effect when the pages are open again, so that they always
    /// have what the window shows. The archive never gets it.
    late: Vec<Late>,
    inputs: Option<CreationPlan>,
    summary: PlanSummary,
    contents: Arc<Contents>,
    /// What the search over a long list of files finds.
    found_files: Option<Aside<ListSearch>>,
    /// What the files have that no archive keeps.
    attributes: Option<Aside<Attributes>>,
    /// The folder of the preset and its password are still to be looked at.
    look_due: bool,
    look: Option<Aside<PresetLook>>,
    /// The folder of the preset is not there. Until another one is chosen
    /// the archive has no place.
    missing_folder: Option<PathBuf>,
    /// What `inputs` was made for, and what the worker plans now.
    planned: Option<PlanKey>,
    planning: Option<PlanKey>,
    /// Why there is no plan for `planned`, and whether other ZIP write
    /// limits can help.
    refused: Option<(String, bool)>,
    /// The files and the name pattern of a preset that gives them no names,
    /// and why.
    pattern_refused: Option<(Arc<Vec<PathBuf>>, NamePattern, String)>,
    /// Files that the last attempt could not read.
    unread: Vec<PathBuf>,
    /// Create was pressed before the plan was ready.
    create_when_ready: bool,
    /// Why the last attempt did not start or failed.
    problem: Option<Obstacle>,
    /// Whether the place can take the parts.
    room: Option<Room>,
    /// What is in the way, while the alert asks about it.
    found: PlaceFindings,
    /// The desktop can move files to the Trash.
    can_trash: bool,
    alert: Option<(NativeAlertFuture, Waker)>,
    batch_result: Option<BatchResult>,
    batch_page: usize,
    pub cancel_requested: bool,
    /// The queued job that writes it (#46).
    job: Option<arcforge_core::jobs::JobId>,
    /// The password from the two fields. It is never shown or written
    /// anywhere else, and goes when New Archive closes.
    typed: Typed,
    /// The one that the credential store has for the preset.
    stored: Option<ArchivePassword>,
    /// The prompt of the system, where the window has no password fields.
    prompting: Option<Option<Retry>>,
    password_prompt: Option<(PasswordFuture, Waker)>,
    /// The user chose to remember the password in the system's store once
    /// the archive is written.
    remember_password: bool,
    /// The saved preset that filled in the pages (#48).
    pub(super) preset: Option<Used<CreatePreset>>,
    /// The folder of the last new archive, for the list of folders.
    last_folder: Option<PathBuf>,
    /// What follows the archive that is being written (#64).
    after: Option<FollowUp>,
    /// The archive is made of what Collect Mode gathered (#103): writing it
    /// ends the mode.
    pub(super) from_collection: bool,
    /// The scenes of a native capture that did their part in this window.
    #[cfg(feature = "native-capture")]
    pub(super) captured: Vec<super::native_capture::Scene>,
}

impl NewArchive {
    /// The edition that the window was opened in.
    fn edition(&self) -> Edition {
        self.edition
    }

    /// Whether this build writes self-extracting 7z archives.
    #[inline(always)]
    fn writes_self_extracting(&self) -> bool {
        #[cfg(test)]
        return self.self_extracting_host;
        #[cfg(not(test))]
        arcforge_core::archive::WRITES_SELF_EXTRACTING
    }

    fn offers_x64(&self) -> bool {
        #[cfg(test)]
        return self.arm64_host;
        #[cfg(not(test))]
        cfg!(all(windows, target_arch = "aarch64"))
    }

    fn has(&self, feature: EditionFeature) -> bool {
        self.edition().has(feature)
    }

    pub(super) fn write_profile(&self) -> ZipWriteProfile {
        self.write_profile
    }

    /// The pages of this edition. One that writes no passwords, no parts and no
    /// recovery data has no pages for them.
    fn steps(&self) -> impl Iterator<Item = Step> {
        let protects = self.has(EditionFeature::ProtectedArchives);
        Step::ALL
            .into_iter()
            .filter(move |step| protects || !matches!(step, Step::Protection | Step::Parts))
    }

    /// The place of `step` in the list at the side.
    pub(super) fn page_of(&self, step: Step) -> usize {
        self.steps().position(|it| it == step).unwrap_or_default()
    }

    /// Neither a preset nor the last archive brings back what the edition
    /// has no page for.
    fn keep_to_the_edition(&mut self) {
        if !self.has(EditionFeature::ProtectedArchives) {
            self.draft = Draft {
                parts: None,
                cut: None,
                spare: None,
                recovery: None,
                password: PasswordPolicy::default(),
                hide_names: false,
                ..std::mem::take(&mut self.draft)
            };
        }
    }

    /// The formats this edition writes.
    fn kinds(&self) -> Vec<ArchiveKind> {
        ArchiveKind::all()
            .into_iter()
            .filter(|kind| *kind != ArchiveKind::SevenZipSfx || self.writes_self_extracting())
            .filter(|kind| {
                let draft = Draft {
                    kind: *kind,
                    ..Draft::default()
                };
                self.edition().creates(draft.format())
            })
            .collect()
    }

    fn plan_key(&self) -> PlanKey {
        let format = self.draft.format();
        PlanKey {
            sources: self.sources.clone(),
            each: self
                .draft
                .each()
                .then(|| BatchOutput::of(&format).unwrap_or_default()),
            limits: (format == CreateFormat::Zip).then_some(self.write_profile),
            stored: format.stored_items(),
            filter: self.draft.filter.clone(),
            gitignore: self.draft.gitignore,
            name_pattern: self
                .draft
                .name_pattern
                .clone()
                .filter(|_| self.refused_pattern().is_none()),
        }
    }

    /// Why the names that the preset makes for these files cannot be used.
    /// The files are planned with the usual names then.
    fn refused_pattern(&self) -> Option<&str> {
        let (sources, pattern, reason) = self.pattern_refused.as_ref()?;
        let same = *sources == self.sources && Some(pattern) == self.draft.name_pattern.as_ref();
        same.then_some(reason.as_str())
    }

    /// The name that the preset makes for one archive, or why it makes none.
    fn preset_name(&self) -> Option<Result<String, String>> {
        let pattern = self.draft.name_pattern.as_ref()?;
        let plan = arcforge_core::archive::preset::resolve_create(
            &arcforge_core::archive::preset::CreateRequest {
                explicit: CreatePreset {
                    format: Some(self.draft.kind.preset(self.draft.rar)),
                    name_pattern: Some(pattern.clone()),
                    ..CreatePreset::default()
                },
                inputs: &self.sources,
                ..Default::default()
            },
            &Settings::default(),
        );
        if let Some(name) = plan.suggested_name {
            return Some(Ok(name));
        }
        let problem = plan
            .static_problems()
            .iter()
            .find(|problem| problem.setting == PresetSetting::NamePattern);
        problem.map(|problem| Err(problem.reason.clone()))
    }

    /// Why the archive does not have the name that the preset says.
    fn pattern_problem(&self) -> Option<String> {
        if self.draft.each() {
            return self.refused_pattern().map(str::to_owned);
        }
        let own = self.draft.name.is_some();
        self.preset_name().filter(|_| !own)?.err()
    }

    /// There is something to plan that the last plan does not cover.
    fn needs_plan(&self) -> bool {
        (!self.sources.is_empty() || self.empty) && self.planned.as_ref() != Some(&self.plan_key())
    }

    /// The plan holds exactly one file, so it can become a stream.
    fn single_file(&self) -> Option<&Path> {
        match &self.inputs {
            Some(CreationPlan::Combined(plan)) => plan.single_file(),
            _ => None,
        }
    }

    /// The program that a self-extracting archive starts with, or a RAR's
    /// parts, do not go with a password in every case.
    fn password_obstacle(&self) -> Option<String> {
        let draft = &self.draft;
        if !draft.protected() {
            return None;
        }
        let kind = draft.kind;
        if kind == ArchiveKind::SevenZipSfx {
            Some("A self-extracting archive has no password: the program in it does not decrypt. A 7z has one.".into())
        } else if !kind.has_password() {
            Some(format!(
                "{} has no password. {} have one.",
                kind.name(),
                arcforge_core::archive::password_formats()
            ))
        } else if draft.hide_names && !kind.hides_names() {
            Some(format!(
                "{} cannot hide names. 7z and RAR can.",
                kind.name()
            ))
        } else if let CreateFormat::Rar(rar) = draft.format()
            && let Some(problem) = rar.encryption_problem(true)
        {
            Some(problem.into())
        } else {
            match (&self.typed, &self.stored) {
                (Typed::Password { .. }, _) | (Typed::Nothing, Some(_)) => None,
                (Typed::Nothing, None) if self.looking() => None,
                (Typed::Nothing, None) => Some("The archive has no password yet.".into()),
                (Typed::Differs, _) => Some("The two passwords are not the same.".into()),
            }
        }
    }

    /// The first thing that keeps the archive from being written, in the
    /// order of the pages. A plan that is not ready yet is none: Create
    /// waits for it.
    fn obstacle(&self) -> Option<Obstacle> {
        let at = |step, text: String| Some(Obstacle { step, text });
        if self.sources.is_empty() && !self.empty {
            return at(Step::Files, "Add files or folders first.".into());
        }
        if let Some(text) = self.no_empty_archive() {
            return at(Step::Files, text.into());
        }
        if !self.needs_plan() {
            if let Some((refused, _)) = &self.refused {
                return at(Step::Files, refused.clone());
            }
            if self.summary.added == 0 && !self.empty {
                let filters = self.draft.filter.is_some() || self.draft.gitignore;
                let text = if filters {
                    "The filter takes none of these files."
                } else {
                    "There is nothing left to pack."
                };
                return at(Step::Files, text.into());
            }
            if self.draft.kind.is_stream() && !self.draft.each() && self.single_file().is_none() {
                return at(
                    Step::Purpose,
                    format!(
                        "{} packs one file. A TAR holds several.",
                        self.draft.kind.name()
                    ),
                );
            }
        }
        if let Some(text) = self.password_obstacle() {
            return at(Step::Protection, text);
        }
        if let Some((_, Some(reason))) = &self.view.own_size
            && self.draft.part_size().is_some()
        {
            return at(Step::Parts, reason.clone());
        }
        if let Some(problem) = self.parts_problem() {
            return at(Step::Parts, problem);
        }
        if self.folder().is_none() {
            let gone = self.missing_folder().map(|it| pages::folder_is_gone(it));
            return at(
                Step::Save,
                gone.unwrap_or_else(|| "Choose a folder for the archive.".into()),
            );
        }
        if !self.draft.each()
            && let Err(reason) = check_name(&self.name(), self.in_parts())
        {
            return at(Step::Save, reason.into());
        }
        None
    }

    /// Why the archive needs files, when it has none.
    fn no_empty_archive(&self) -> Option<&'static str> {
        let needs = self.sources.is_empty() && self.draft.kind == ArchiveKind::Cab;
        needs.then_some("A CAB cannot be empty. Add files or folders first.")
    }

    /// The size of a part on the page is none, or no part can have it.
    fn size_is_wrong(&self) -> bool {
        let own = self.view.own_size.as_ref();
        own.is_some_and(|(_, reason)| reason.is_some()) || self.draft.size_problem().is_some()
    }

    /// The archive has other files beside it.
    fn in_parts(&self) -> bool {
        self.draft.part_size().is_some() || self.draft.spare().is_some()
    }

    /// The folder or the password of the preset is not known yet, and Create
    /// waits for it.
    fn looking(&self) -> bool {
        self.look_due || self.look.as_ref().is_some_and(Aside::is_waiting)
    }

    /// What the files have that no archive keeps, once it is known.
    fn extras(&self) -> Option<arcforge_core::archive::InputExtras> {
        let attributes = self
            .attributes
            .as_ref()
            .filter(|it| it.question().are_of(self));
        attributes?.answer().copied()
    }

    /// Wait for what threads look at, in a test that steps the workspace.
    #[cfg(test)]
    fn wait_for_answers(&mut self) {
        self.room.iter_mut().for_each(Aside::wait);
        self.found_files.iter_mut().for_each(Aside::wait);
        self.look.iter_mut().for_each(Aside::wait);
        self.attributes.iter_mut().for_each(Aside::wait);
    }

    /// Ask it once for the same files.
    fn look_at_the_attributes(&mut self, context: &egui::Context) {
        if let Some(attributes) = &mut self.attributes {
            attributes.poll();
        }
        let Some(plan) = self.inputs.as_ref().filter(|_| !self.needs_plan()) else {
            return;
        };
        let asked = self.attributes.as_ref();
        if !asked.is_some_and(|it| it.question().are_of(self)) {
            let question = Attributes {
                plan: plan.clone(),
                sources: self.sources.clone(),
                filter: self.draft.filter.clone(),
                gitignore: self.draft.gitignore,
            };
            self.attributes = Some(Aside::ask(question, context));
        }
    }

    /// Look for what the user typed over a long list. The page has only its
    /// first rows.
    fn search_the_list(&mut self, context: &egui::Context) {
        if let Some(found) = &mut self.found_files {
            found.poll();
        }
        let (view, query) = (self.view.list, self.view.search.as_str());
        if query.trim().is_empty() || !self.contents.is_long(view) {
            self.found_files = None;
            return;
        }
        let asked = self.found_files.as_ref().map(Aside::question);
        if asked.is_some_and(|it| it.is_for(&self.contents, view, query)) {
            return;
        }
        let question = ListSearch {
            contents: self.contents.clone(),
            plan: self.inputs.clone(),
            sources: self.sources.clone(),
            view,
            query: query.to_owned(),
            zip: self.draft.kind == ArchiveKind::Zip,
        };
        self.found_files = Some(Aside::ask(question, context));
    }

    /// Take what the preset needs and the system has.
    fn take_findings(&mut self, found: PresetFindings) {
        self.missing_folder = found
            .missing
            .filter(|it| self.draft.folder.as_ref() == Some(it));
        if !matches!(self.draft.password, PasswordPolicy::Stored(_)) {
            return;
        }
        if let Some(password) = found.password {
            self.stored = Some(password);
        } else if let Some(text) = found.no_password {
            self.draft.password = PasswordPolicy::Ask;
            self.problem = Some(Obstacle {
                step: Step::Protection,
                text,
            });
        }
    }

    /// Why the files cannot be in parts of this size.
    fn parts_problem(&self) -> Option<String> {
        self.draft
            .size_problem()
            .or_else(|| {
                let options = self.draft.options();
                match self.inputs.as_ref().filter(|_| !self.needs_plan())? {
                    CreationPlan::Combined(inputs) => options.volume_count_problem(inputs),
                    CreationPlan::Separate(batch) => batch
                        .archives()
                        .iter()
                        .filter(|archive| archive.filename.is_some())
                        .find_map(|archive| options.volume_count_problem(&archive.inputs)),
                }
            })
            .map(|problem| contents::sentence(&problem))
    }

    /// Ask whether the place can take the parts, once for each choice that
    /// matters to it.
    fn look_at_the_room(&mut self, context: &egui::Context) {
        if let Some(room) = &mut self.room {
            room.poll();
        }
        if self.stage != Stage::Open {
            return;
        }
        let question = self.room_question();
        let answered = |room: &Room| question.as_ref() == Some(room.question());
        if !self.room.as_ref().is_some_and(answered) {
            self.room = question.map(|question| Room::ask(question, context));
        }
    }

    fn room_question(&self) -> Option<RoomQuestion> {
        let Some(CreationPlan::Combined(inputs)) = &self.inputs else {
            return None;
        };
        // The other formats have no reason to give, and a look into the folder
        // can bring up the permission question of macOS, which belongs to
        // Create.
        if self.draft.kind != ArchiveKind::Wim
            || self.needs_plan()
            || self.draft.part_size().is_none()
        {
            return None;
        }
        let mut options = self.draft.options();
        options.skip_problems = self.summary.problems != 0;
        Some(RoomQuestion {
            inputs: inputs.clone(),
            folder: self.folder()?,
            extension: self.draft.kind.extension(),
            options,
            encrypted: self.draft.protected() && self.draft.kind.has_password(),
        })
    }

    /// Where the archive goes: the chosen folder, or the one of the first
    /// item, as Finder and Explorer do it. Never that one in place of a
    /// folder that is gone.
    fn folder(&self) -> Option<PathBuf> {
        if self.missing_folder().is_some() {
            return None;
        }
        self.draft.folder.clone().or_else(|| self.beside_files())
    }

    /// The chosen folder, when it is not there.
    fn missing_folder(&self) -> Option<&PathBuf> {
        let chosen = self.draft.folder.as_ref();
        self.missing_folder
            .as_ref()
            .filter(|gone| Some(*gone) == chosen)
    }

    fn beside_files(&self) -> Option<PathBuf> {
        self.sources
            .first()?
            .parent()
            .filter(|folder| folder.is_absolute())
            .map(Path::to_path_buf)
    }

    /// The name of the new file: what the user typed, what the preset says,
    /// or the name of the chosen item or of the folder it is in.
    fn name(&self) -> String {
        if let Some(name) = &self.draft.name {
            return name.clone();
        }
        let suggested = self.preset_name().and_then(Result::ok);
        let name = suggested.unwrap_or_else(|| {
            let format = self.draft.kind.preset(self.draft.rar);
            let extension = format.extension();
            if self.sources.is_empty() {
                format!("Archive.{extension}")
            } else {
                let name = proposed_archive_name(&self.sources, format);
                shortened(&name.to_string_lossy(), &extension, self.in_parts())
            }
        });
        // A preset does not know the program of a self-extracting archive.
        match (self.draft.kind, name.strip_suffix(".7z")) {
            (ArchiveKind::SevenZipSfx, Some(stem)) => format!("{stem}.exe"),
            _ => name,
        }
    }

    /// Choose the format. A name that the user typed gets its suffix.
    fn choose_kind(&mut self, kind: ArchiveKind) {
        self.change_kind(|draft, _| draft.choose_kind(kind));
    }

    fn change_kind(&mut self, change: impl FnOnce(&mut Draft, Edition)) {
        let edition = self.edition();
        let before = self.draft.kind;
        change(&mut self.draft, edition);
        if before != self.draft.kind
            && let Some(name) = self.draft.name.take()
        {
            let kinds = ArchiveKind::all();
            let at = |kind| kinds.iter().position(|other| *other == kind);
            let (from, to) = (at(before), at(self.draft.kind).unwrap_or(0));
            let name = self.with_types(&kinds, |types| types.name_for(&name, from, to));
            self.draft.name = Some(name);
        }
        self.problem = None;
    }

    /// The rule of the save panels for suffixes, over `kinds`.
    fn with_types<T>(
        &self,
        kinds: &[ArchiveKind],
        with: impl FnOnce(&arcforge_save_name::SaveTypes<'_>) -> T,
    ) -> T {
        let suffixes: Vec<_> = kinds.iter().map(|kind| kind.extension()).collect();
        let extensions: Vec<_> = suffixes.iter().map(String::as_str).collect();
        let input = self
            .single_file()
            .and_then(Path::file_name)
            .map(|name| name.to_string_lossy().into_owned());
        with(&arcforge_save_name::SaveTypes {
            extensions: &extensions,
            input: input.as_deref(),
        })
    }

    /// Take the name that the user typed. A suffix of another format chooses
    /// that format, and a name without one gets the suffix of the format on
    /// screen.
    fn type_name(&mut self, typed: &str) {
        let typed = typed.trim();
        self.problem = None;
        if typed.is_empty() {
            // The proposed name comes back.
            self.draft.name = None;
            return;
        }
        let kinds: Vec<_> = self
            .kinds()
            .into_iter()
            .filter(|kind| !kind.is_stream() || self.single_file().is_some())
            .collect();
        let Some(at) = kinds.iter().position(|kind| *kind == self.draft.kind) else {
            self.draft.name = Some(typed.to_owned());
            return;
        };
        let shown = self.name();
        let (name, chosen) = self.with_types(&kinds, |types| types.answer(typed, &shown, at));
        self.draft.name = None;
        if chosen != at {
            self.choose_kind(kinds[chosen]);
        }
        self.draft.name = Some(name);
    }

    /// What the progress line calls the output.
    fn output_name(&self) -> &'static str {
        match self.draft.kind {
            ArchiveKind::Zip => "ZIP",
            ArchiveKind::Cab => "CAB archive",
            ArchiveKind::Wim => "WIM image",
            ArchiveKind::Stream(stream) => stream.name(),
            ArchiveKind::Rar => "RAR archive",
            ArchiveKind::SevenZipSfx => "self-extracting archive",
            ArchiveKind::SevenZip => "7z archive",
            ArchiveKind::Tar(_) => "TAR archive",
        }
    }

    /// Create was pressed: until there is a result, the window lets nobody
    /// change an answer, and only Cancel works.
    pub(super) fn locked(&self) -> bool {
        self.create_when_ready || !matches!(self.stage, Stage::Open | Stage::Planning)
    }

    /// Whether its window with the pages is open.
    pub(super) fn window_open(&self) -> bool {
        !matches!(self.stage, Stage::Writing | Stage::BatchResult)
    }

    pub(super) fn planning(&self) -> bool {
        self.stage == Stage::Planning
    }

    pub(super) fn checking(&self) -> bool {
        self.stage == Stage::Checking
    }

    pub(super) fn writing(&self) -> bool {
        self.stage == Stage::Writing
    }

    /// The queued job that writes it.
    pub(super) fn job(&self) -> Option<arcforge_core::jobs::JobId> {
        self.job.filter(|_| self.writing())
    }

    pub(super) fn alert_open(&self) -> bool {
        self.alert.is_some()
    }

    pub(super) fn password_prompt_open(&self) -> bool {
        self.password_prompt.is_some()
    }

    /// An alert, a panel or the prompt of the system belongs to its window.
    pub(super) fn asking(&self) -> bool {
        self.window_open()
            && (self.stage == Stage::Taken
                || self.prompting.is_some()
                || self.alert.is_some()
                || self.closing.is_some())
    }

    /// Nothing is read, checked, asked or written.
    #[cfg(feature = "native-capture")]
    pub(super) fn settled(&self) -> bool {
        self.stage == Stage::Open
            && !self.create_when_ready
            && !self.asking()
            && !self.looking()
            && !self.room.as_ref().is_some_and(Aside::is_waiting)
            && !self.attributes.as_ref().is_some_and(Aside::is_waiting)
            && !self.found_files.as_ref().is_some_and(Aside::is_waiting)
            && (self.sources.is_empty() || !self.needs_plan())
    }

    /// The alert that the platform shows now.
    #[cfg(feature = "native-capture")]
    pub(super) fn shown_alert(&self, appearance: super::Appearance) -> Option<NativeAlert> {
        self.alert.as_ref()?;
        self.offer(appearance, false)
    }

    // The Mac split ZIP alert proposes one stem for the complete set.
    // Neither accepting it nor dismissing it can remove an earlier volume.
    #[cfg(target_os = "macos")]
    fn split_zip_question(&self) -> bool {
        self.order.as_ref().is_some_and(|order| {
            order.is_one()
                && order.kind == ArchiveKind::Zip
                && order
                    .options
                    .volumes()
                    .is_some_and(|parts| parts.kind == arcforge_core::archive::VolumeKind::Native)
        })
    }

    /// The answers of the question about a name, in the order of its
    /// buttons.
    fn answers(&self) -> Vec<Answer> {
        let mut answers = vec![Answer::SaveAs];
        #[cfg(target_os = "macos")]
        if self.split_zip_question() {
            return answers;
        }
        if self.order.as_ref().is_some_and(|order| !order.is_one()) {
            return answers;
        }
        // One finished archive is not in the way: another name is enough.
        let parts = |order: &Order| order.options.volumes().is_some();
        if self.can_trash && self.order.as_ref().is_some_and(parts) {
            answers.push(Answer::Trash);
        }
        answers.push(Answer::Rename);
        answers
    }

    /// The alert that is on screen or due: a name that is taken, or the
    /// result of several archives.
    fn offer(&self, appearance: super::Appearance, scroll: bool) -> Option<NativeAlert> {
        match self.stage {
            Stage::Taken => {
                let name = |path: &Path| {
                    path.file_name()
                        .map_or_else(String::new, |name| native_path::bounded(Path::new(name)))
                };
                let free = name(self.found.free.as_deref()?);
                let order = self.order.as_ref()?;
                let taken = self.found.taken.len();
                let named = || {
                    let named = self.found.taken.iter().take(3);
                    let named: Vec<_> = named.map(|path| format!("“{}”", name(path))).collect();
                    let more = match taken - named.len() {
                        0 => String::new(),
                        more => format!(" and {more} more"),
                    };
                    format!("{}{more}", named.join(", "))
                };
                let one = order.is_one();
                let (question, detail) = if !one {
                    let (names, them) = if taken == 1 {
                        ("1 name is taken.".to_owned(), "it")
                    } else {
                        (
                            format!(
                                "{} are taken.",
                                super::counted(taken as u64, "name", "names")
                            ),
                            "them",
                        )
                    };
                    (
                        names,
                        format!(
                            "{}. ArcForge does not replace {them}. The new archives can have free names, such as “{free}”.",
                            named()
                        ),
                    )
                } else if order.options.volumes().is_some() {
                    (
                        "Parts of an earlier archive are in the way.".to_owned(),
                        format!(
                            "{}. They would be read as parts of the new archive. It can be saved as “{free}”.",
                            named()
                        ),
                    )
                } else {
                    (
                        format!("“{}” is there already.", name(self.found.taken.first()?)),
                        format!(
                            "ArcForge does not replace it. The new archive can be saved as “{free}”."
                        ),
                    )
                };
                #[cfg(target_os = "macos")]
                let (question, detail) = if self.split_zip_question() {
                    (
                        "An archive already has this name.".to_owned(),
                        format!(
                            "The destination already contains {}. Use “{free}” and the same new name for all its parts. Existing files will stay unchanged.",
                            named()
                        ),
                    )
                } else {
                    (question, detail)
                };
                Some(alert(
                    question,
                    detail,
                    None,
                    self.answers()
                        .into_iter()
                        .map(|answer| match answer {
                            Answer::SaveAs if !one => (platform_case("Use Free Names"), 'U'),
                            #[cfg(target_os = "macos")]
                            Answer::SaveAs if self.split_zip_question() => {
                                ("Use Free Name".into(), 'U')
                            }
                            Answer::SaveAs => (format!("Save as “{free}”"), 'S'),
                            Answer::Trash => (platform_case(super::relocation::MOVE_TO_TRASH), 'T'),
                            Answer::Rename => (platform_case("Change Name…"), 'N'),
                        })
                        .collect(),
                    AlertKind::Question,
                    Dismiss::Cancel,
                    appearance,
                ))
            }
            Stage::BatchResult => {
                let result = self.batch_result.as_ref()?;
                let page_size = if scroll { 256 } else { 5 };
                let pages = result.paths.len().div_ceil(page_size).max(1);
                let rows = result
                    .paths
                    .iter()
                    .skip(self.batch_page * page_size)
                    .take(page_size)
                    .map(|path| {
                        if scroll {
                            escape_display(path)
                        } else {
                            native_path::bounded(Path::new(path))
                        }
                    })
                    .collect::<Vec<_>>()
                    .join("\n");
                let mut detail = result.message.clone();
                if !scroll && !rows.is_empty() {
                    let _ = write!(detail, "\n\n{rows}");
                }
                let mut actions = Vec::new();
                if result.can_reveal() {
                    let key = if cfg!(windows) { 'l' } else { 'F' };
                    actions.push((super::open_failure::reveal_label().to_owned(), key));
                }
                if pages > 1 {
                    let _ = write!(detail, "\n\nPage {} of {pages}", self.batch_page + 1);
                    let (label, key) = if self.batch_page + 1 == pages {
                        ("First Page", if result.can_reveal() { 'P' } else { 'F' })
                    } else {
                        ("Next Page", 'N')
                    };
                    actions.push((platform_case(label), key));
                }
                Some(alert(
                    result.title.clone(),
                    detail,
                    (scroll && !rows.is_empty()).then_some(rows),
                    actions,
                    if result.warning {
                        AlertKind::Warning
                    } else {
                        AlertKind::Question
                    },
                    if cfg!(target_os = "macos") && !result.paths.is_empty() {
                        Dismiss::Done
                    } else {
                        Dismiss::Ok
                    },
                    appearance,
                ))
            }
            _ => None,
        }
    }
}

/// An answer to the question about a name that is taken.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Answer {
    SaveAs,
    /// Move the parts of the earlier archive away.
    Trash,
    Rename,
}

fn alert(
    question: String,
    detail: String,
    details: Option<String>,
    actions: Vec<(String, char)>,
    kind: AlertKind,
    dismiss: Dismiss,
    appearance: super::Appearance,
) -> NativeAlert {
    NativeAlert {
        question,
        detail,
        details,
        actions: actions
            .into_iter()
            .map(|(label, access_key)| AlertAction {
                label: label.into(),
                access_key,
            })
            .collect(),
        close_requested: None,
        loses_data: false,
        destructive: None,
        document_close: false,
        kind,
        dismiss,
        appearance,
    }
}

impl NewArchive {
    fn add_sources(&mut self, paths: Vec<PathBuf>) {
        let sources = Arc::make_mut(&mut self.sources);
        sources.extend(paths);
        sources.sort();
        sources.dedup();
        self.empty = false;
        self.view.list = Default::default();
        self.problem = None;
    }

    /// Fill in the pages with a preset. The files and a typed name stay.
    fn fill_in(&mut self, preset: Used<CreatePreset>) {
        let plan = preset.resolve(CreatePreset::default(), &[], &Settings::default());
        let name = self.draft.name.take();
        self.draft = Draft::of_preset(&preset.values, &plan.options);
        self.keep_to_the_edition();
        self.stored = None;
        self.look = None;
        self.look_due = true;
        self.view.own_size = None;
        self.preset = Some(preset);
        if let Some(name) = name {
            self.type_name(&name);
        }
    }

    /// Start with the choices of the last new archive. Another edition may
    /// have made it.
    fn start_with(&mut self, last: &CreatePreset) {
        let plan = arcforge_core::archive::preset::resolve_create(
            &arcforge_core::archive::preset::CreateRequest {
                explicit: last.clone(),
                ..Default::default()
            },
            &Settings::default(),
        );
        if self.edition().creates(plan.options.format) && plan.static_problems().is_empty() {
            self.draft = Draft {
                // It is one of the folders to choose, not the first one.
                folder: None,
                // Nobody chose this for the new archive.
                chosen: Default::default(),
                ..Draft::of_preset(last, &plan.options)
            };
            self.keep_to_the_edition();
        }
    }

    /// Show `text` on the page `step`, with everything as it was.
    fn fail(&mut self, step: Step, text: String) {
        self.stage = Stage::Open;
        self.order = None;
        self.create_when_ready = false;
        self.job = None;
        self.cancel_requested = false;
        self.view.steps = true;
        self.view.step = step;
        self.problem = Some(Obstacle { step, text });
    }
}

impl ArchiveWorkspace {
    /// New Archive with the preset of `choice`, or with the default one. A
    /// preset that cannot be used opens in its window instead.
    pub(super) fn request_new_archive(
        &mut self,
        choice: Option<PresetChoice>,
        context: &egui::Context,
    ) {
        if !self.has(EditionFeature::Creating) {
            return;
        }
        self.preset_left_out = None;
        let Ok(preset) = self.creation_preset(choice) else {
            return;
        };
        self.next_preset = preset;
        self.request_transition(super::lifecycle::Transition::NewArchive, context);
    }

    /// Start New Archive with a file manager's selection. The desktop gives
    /// this request an empty, idle archive workspace.
    #[cfg(any(windows, target_os = "linux", target_os = "macos"))]
    pub fn new_archive_from_files(&mut self, paths: Vec<PathBuf>, context: &egui::Context) {
        if !paths.is_empty() && self.document.is_none() && self.workspace_idle() {
            self.request_new_archive(None, context);
            self.creation_sources_picked(Some(paths));
            // Nobody has answered anything yet.
            if let Some(creation) = &mut self.new_archive {
                creation.touched = false;
            }
        }
    }

    /// The window of New Archive is open or about to open.
    pub fn new_archive_window_open(&self) -> bool {
        self.new_archive
            .as_ref()
            .is_some_and(NewArchive::window_open)
    }

    /// The archive window is empty, and nothing runs or went wrong in it.
    pub fn has_nothing_to_show(&self) -> bool {
        self.document.is_none()
            && self.new_archive.is_none()
            && self.error.is_none()
            && self.workspace_idle()
    }

    pub(super) fn begin_new_archive(&mut self) {
        if !self.has(EditionFeature::Creating) {
            return;
        }
        self.cancel_worker();
        let remembered = self.stored.last_new_archive();
        let mut creation = NewArchive {
            edition: self.edition_now(),
            write_profile: self.zip_write_profile,
            last_folder: remembered
                .as_ref()
                .and_then(|last| match &last.destination {
                    Some(arcforge_core::archive::preset::DestinationPolicy::Folder(folder)) => {
                        Some(folder.clone())
                    }
                    _ => None,
                }),
            ..NewArchive::default()
        };
        creation.view.steps = self.stored.new_archive_steps();
        if let Some(preset) = self.next_preset.take() {
            creation.fill_in(preset);
        } else if let Some(last) = remembered {
            creation.start_with(&last);
        }
        if let Some(text) = self.preset_left_out.take() {
            creation.problem = Some(Obstacle {
                step: Step::Files,
                text,
            });
        }
        self.new_archive = Some(creation);
    }

    /// The files that were chosen, dropped or shared. `None` is a canceled
    /// panel.
    pub(super) fn creation_sources_picked(&mut self, paths: Option<Vec<PathBuf>>) {
        if let (Some(creation), Some(paths)) = (&mut self.new_archive, paths) {
            if creation.order.is_some() {
                let event = arcforge_form::FormEvent::Files(paths);
                creation.late.push(Late::Event(event));
            } else {
                creation.create_when_ready = false;
                creation.touched = true;
                creation.add_sources(paths);
            }
        }
    }

    /// The folder from the panel of the page Save.
    pub(super) fn creation_folder_picked(&mut self, folder: Option<PathBuf>) {
        if let (Some(creation), Some(folder)) = (&mut self.new_archive, folder) {
            if creation.order.is_some() {
                creation.late.push(Late::Folder(folder));
            } else {
                creation.create_when_ready = false;
                creation.touched = true;
                creation.draft.folder = Some(folder);
                creation.missing_folder = None;
                creation.problem = None;
            }
        }
    }

    /// Plan the files again when a choice asks for it, and show what New
    /// Archive asks outside its window.
    pub(super) fn service_creation<W: HasWindowHandle + HasDisplayHandle + ?Sized>(
        &mut self,
        parent: &W,
        context: &egui::Context,
    ) {
        self.ask_about_the_answers(parent, context);
        // The question says that nothing is written, so nothing goes on
        // under it. The check can end meanwhile.
        if self
            .new_archive
            .as_ref()
            .is_some_and(|it| it.closing.is_some())
        {
            return;
        }
        self.apply_late_answers(context);
        self.plan_creation(context);
        self.look_at_the_preset(context);
        if let Some(creation) = &mut self.new_archive {
            creation.look_at_the_room(context);
            creation.look_at_the_attributes(context);
            creation.search_the_list(context);
        }
        self.say_what_was_left_behind();
        match &mut self.new_archive {
            Some(creation) if creation.stage == Stage::Checked => self.start_creation(context),
            // The choices may have changed again since Create was pressed.
            Some(creation)
                if creation.stage == Stage::Open
                    && creation.create_when_ready
                    && !creation.needs_plan()
                    && !creation.looking() =>
            {
                creation.create_when_ready = false;
                self.finish_creation(context);
            }
            _ => {}
        }
        if self
            .new_archive
            .as_ref()
            .is_some_and(|creation| creation.prompting.is_some())
        {
            self.service_creation_password(parent, context);
            return;
        }
        let Some(creation) = &mut self.new_archive else {
            return;
        };
        let scroll = self.native_input_review.is_some();
        if creation.alert.is_none() {
            let Some(alert) = creation.offer(self.appearance, scroll) else {
                return;
            };
            #[cfg(test)]
            super::alert_inventory::record_offered(&alert, scroll);
            // Only a result has rows to scroll.
            let presenter = if scroll && alert.details.is_some() {
                &mut self.native_input_review
            } else {
                &mut self.native_alerts
            };
            let Some(future) = present_alert(presenter, alert, parent) else {
                let reason = "the system shows no alert".to_owned();
                self.answer_creation_alert(NativeAlertAnswer::Unavailable(reason), context);
                return;
            };
            creation.alert = Some((
                future,
                Waker::from(Arc::new(PickerRepaint(context.clone()))),
            ));
        }
        let Some((future, waker)) = &mut creation.alert else {
            return;
        };
        if let Poll::Ready(answer) = future.as_mut().poll(&mut TaskContext::from_waker(waker)) {
            self.answer_creation_alert(answer, context);
            context.request_repaint();
        }
    }

    /// The pages are open again: they take what came meanwhile.
    fn apply_late_answers(&mut self, context: &egui::Context) {
        let Some(creation) = &mut self.new_archive else {
            return;
        };
        if creation.locked() {
            return;
        }
        for late in std::mem::take(&mut creation.late) {
            match late {
                Late::Event(event) => self.apply_new_archive_event(event, context),
                Late::Folder(folder) => self.creation_folder_picked(Some(folder)),
            }
        }
    }

    /// Send the chosen files to the worker, unless their plan is ready or on
    /// its way.
    fn plan_creation(&mut self, context: &egui::Context) {
        let Some(creation) = &mut self.new_archive else {
            return;
        };
        if !matches!(creation.stage, Stage::Open | Stage::Planning) {
            return;
        }
        let key = creation.plan_key();
        if creation.sources.is_empty() && !creation.empty || creation.planned.as_ref() == Some(&key)
        {
            return;
        }
        if creation.stage == Stage::Planning && creation.planning.as_ref() == Some(&key) {
            return;
        }
        let task = Task::PlanCreation {
            sources: key.sources.to_vec(),
            separate: key.each,
            unlimited: key.limits.is_none(),
            stored: key.stored,
            filter: key.filter.clone(),
            gitignore: key.gitignore,
            name_pattern: key.name_pattern.clone(),
            unread: creation.unread.clone(),
        };
        creation.planning = Some(key);
        creation.stage = Stage::Planning;
        let previous = self.current;
        self.submit(task, true, "Reading the files…", context);
        if (self.current.is_none() || self.current == previous)
            && let Some(creation) = &mut self.new_archive
        {
            // Without an end the window would wait forever.
            creation.stage = Stage::Open;
            creation.planned = creation.planning.take();
            creation.refused = Some((
                self.error
                    .clone()
                    .unwrap_or_else(|| "The files could not be read.".into()),
                false,
            ));
        }
        context.request_repaint();
    }

    /// Look at the folder and into the store for passwords, once there are
    /// files that need them.
    fn look_at_the_preset(&mut self, context: &egui::Context) {
        let Some(creation) = &mut self.new_archive else {
            return;
        };
        if creation.look_due && (creation.empty || !creation.sources.is_empty()) {
            creation.look_due = false;
            let password = match &creation.draft.password {
                PasswordPolicy::Stored(id) if creation.stored.is_none() => {
                    self.credentials.clone().map(|store| (store, id.clone()))
                }
                _ => None,
            };
            let folder = creation.draft.folder.clone();
            let needed = password.is_some() || folder.is_some();
            creation.look = needed.then(|| Aside::ask(PresetLook { folder, password }, context));
        }
        if let Some(look) = &mut creation.look {
            look.poll();
            if !look.is_waiting() {
                let found = look.take().unwrap_or_default();
                creation.look = None;
                creation.take_findings(found);
            }
        }
    }

    /// Create was pressed before it was known what the archive does not
    /// keep, and now the archive is there.
    fn say_what_was_left_behind(&mut self) {
        let Some((_, attributes)) = &mut self.left_behind else {
            return;
        };
        attributes.poll();
        if attributes.is_waiting() {
            return;
        }
        let Some((label, mut attributes)) = self.left_behind.take() else {
            return;
        };
        let text = pages::left_behind(attributes.take().unwrap_or_default());
        if !text.is_empty() {
            let mut said = self.error.take().map_or_else(String::new, |it| it + " ");
            let _ = write!(said, "“{label}” was created.{text}");
            self.error = Some(said);
        }
    }

    pub(super) fn creation_plan_ready(
        &mut self,
        inputs: CreationPlan,
        summary: PlanSummary,
        contents: Contents,
    ) {
        let Some(creation) = &mut self.new_archive else {
            return;
        };
        creation.stage = Stage::Open;
        creation.planned = creation.planning.take();
        creation.refused = None;
        creation.contents = Arc::new(contents);
        creation.inputs = Some(inputs);
        creation.summary = summary;
        self.status = format!("New archive: {}.", creation.contents.summary());
    }

    pub(super) fn creation_planning_failed(&mut self, error: &ArchiveError) {
        let Some(creation) = &mut self.new_archive else {
            return;
        };
        creation.stage = Stage::Open;
        let waited = std::mem::take(&mut creation.create_when_ready);
        let planned = creation.planning.take();
        if error == &ArchiveError::Cancelled {
            // Stop in the archive window ends New Archive, as it did.
            self.cancel_new_archive();
            return;
        }
        // The usual names always work, and the page Save says why it has them.
        // Create stops there: nobody has seen these names yet.
        if let (Some(key), ArchiveError::InvalidDestination(reason)) = (&planned, error)
            && let (Some(_), Some(pattern)) = (key.each, &key.name_pattern)
        {
            creation.pattern_refused = Some((key.sources.clone(), pattern.clone(), reason.clone()));
            creation.planned = None;
            if waited {
                creation.view.steps = true;
                creation.view.step = Step::Save;
            }
            return;
        }
        let limited = matches!(error, ArchiveError::LimitExceeded(_))
            && planned.as_ref().is_some_and(|key| key.limits.is_some());
        let text = if limited {
            write_limit_error(error)
        } else {
            native_path::archive_error(error)
        };
        creation.planned = planned;
        creation.inputs = None;
        creation.summary = PlanSummary::default();
        creation.contents = Arc::default();
        creation.refused = Some((text, limited));
        self.status = "The files for the new archive could not be read.".into();
    }

    /// Create was pressed.
    pub(super) fn finish_creation(&mut self, context: &egui::Context) {
        let Some(creation) = &mut self.new_archive else {
            return;
        };
        // The prompt for the password is one of the answers.
        if !matches!(creation.stage, Stage::Open | Stage::Planning) || creation.prompting.is_some()
        {
            return;
        }
        if let Some(obstacle) = creation.obstacle() {
            creation.create_when_ready = false;
            creation.view.steps = true;
            creation.view.step = obstacle.step;
            return;
        }
        creation.problem = None;
        if creation.needs_plan() || creation.looking() {
            creation.create_when_ready = true;
            return;
        }
        creation.create_when_ready = false;
        match creation.order() {
            Ok(order) => {
                creation.order = Some(order.clone());
                self.open_place(&order, context);
            }
            Err(obstacle) => creation.fail(obstacle.step, obstacle.text),
        }
    }

    /// Get access to the place, which the check reads and the writer fills.
    fn open_place(&mut self, order: &Order, context: &egui::Context) {
        let destination = match order.destination() {
            Ok(destination) => destination,
            Err(obstacle) => {
                if let Some(creation) = &mut self.new_archive {
                    creation.fail(obstacle.step, obstacle.text);
                }
                return;
            }
        };
        // The other files of a set lie beside the first one.
        let mut needs = vec![if !order.is_one() {
            Need::change_folder(&destination, "save the new archives there")
        } else if order.several_files {
            let folder = destination.parent().unwrap_or(&destination);
            Need::change_folder(folder, "save the parts there")
        } else {
            Need::save(&destination)
        }];
        if let Some(creation) = &mut self.new_archive {
            creation.stage = Stage::Starting;
        }
        let after = match self.follow_up(&order.after, &order.sources) {
            Ok(after) => after,
            Err(reason) => {
                if let Some(creation) = &mut self.new_archive {
                    creation.fail(Step::Save, reason);
                }
                return;
            }
        };
        if let Some(folder) = after.as_ref().and_then(FollowUp::folder) {
            needs.push(Need::change_folder(folder, "move the files there"));
        }
        self.with_access(needs, context, move |workspace, allowed, context| {
            if allowed {
                workspace.check_creation(Vec::new(), context);
            } else if let Some(creation) = &mut workspace.new_archive {
                creation.fail(
                    Step::Save,
                    "ArcForge may not write there. Choose another folder.".into(),
                );
            }
        });
    }

    /// Let the worker check the choices and the place, after it moved
    /// `trash` out of the way.
    fn check_creation(&mut self, trash: Vec<PathBuf>, context: &egui::Context) {
        let host = self.post_action_host();
        let Some(creation) = &mut self.new_archive else {
            return;
        };
        // New Archive was canceled while the system asked for access, and may
        // have been started again since.
        let Some(order) = creation.order.clone() else {
            return;
        };
        let destination = match order.destination() {
            Ok(destination) => destination,
            Err(obstacle) => return creation.fail(obstacle.step, obstacle.text),
        };
        let task = Task::CheckCreation {
            encrypted: order.protection.is_asked(),
            place: Some(Box::new(PlaceCheck {
                destination,
                #[cfg(target_os = "macos")]
                original_name: creation.split_zip_question().then(|| creation.name()),
                suffix: order.suffix(),
                several: match &order.inputs {
                    CreationPlan::Separate(batch) => Some(batch.clone()),
                    CreationPlan::Combined(_) => None,
                },
                options: order.options.clone(),
                trash: host.filter(|_| !trash.is_empty()).map(|host| (host, trash)),
            })),
            inputs: order.inputs,
            options: order.options,
        };
        creation.stage = Stage::Checking;
        let previous = self.current;
        self.submit(task, true, "Checking the new archive…", context);
        if (self.current.is_none() || self.current == previous)
            && let Some(creation) = &mut self.new_archive
        {
            let reason = self.error.clone();
            creation.fail(
                Step::Save,
                reason.unwrap_or_else(|| "The place could not be checked.".into()),
            );
        }
    }

    /// The choices can be written. A name that is taken is a question.
    pub(super) fn creation_checked(&mut self, found: PlaceFindings) {
        let can_trash = self.post_action_host().is_some_and(|host| {
            host.unavailable(arcforge_core::archive::post_action::HostFeature::Trash)
                .is_none()
        });
        let Some(creation) = &mut self.new_archive else {
            return;
        };
        if creation.stage != Stage::Checking {
            return;
        }
        if found.free.is_some() {
            creation.found = found;
            creation.can_trash = can_trash;
            creation.stage = Stage::Taken;
        } else {
            creation.stage = Stage::Checked;
        }
    }

    fn answer_creation_alert(&mut self, answer: NativeAlertAnswer, context: &egui::Context) {
        let Some(creation) = &mut self.new_archive else {
            return;
        };
        creation.alert = None;
        if creation.stage == Stage::BatchResult {
            self.close_batch_result(answer, context);
            return;
        }
        if creation.stage != Stage::Taken {
            return;
        }
        let found = std::mem::take(&mut creation.found);
        let chosen = match answer {
            NativeAlertAnswer::Action(index) => creation.answers().get(index).copied(),
            _ => None,
        };
        #[cfg(target_os = "macos")]
        let split_zip = creation.split_zip_question();
        match (chosen, &mut creation.order) {
            (Some(Answer::SaveAs), Some(order)) => {
                if let Err(error) = order.rename(&found) {
                    let reason = contents::sentence(&native_path::archive_error(&error));
                    return creation.fail(Step::Save, reason);
                }
                // Recheck the proposal while retaining the original draft
                // for Escape and for any subsequent free name.
                #[cfg(target_os = "macos")]
                if split_zip {
                    return self.check_creation(Vec::new(), context);
                }
                if order.is_one()
                    && let Some(name) = found.free.as_deref().and_then(Path::file_name)
                {
                    // The pages show it too when the work fails.
                    creation.draft.name = Some(name.to_string_lossy().into_owned());
                }
                self.start_creation(context);
                return;
            }
            (Some(Answer::Trash), Some(_)) => return self.check_creation(found.taken, context),
            (Some(Answer::Rename), _) => {
                creation.view.steps = true;
                creation.view.step = Step::Save;
            }
            #[cfg(target_os = "macos")]
            (None, _)
                if split_zip
                    && creation.view.steps
                    && matches!(answer, NativeAlertAnswer::Cancel) =>
            {
                creation.view.step = Step::Save;
            }
            _ => {}
        }
        creation.stage = Stage::Open;
        creation.order = None;
        if let NativeAlertAnswer::Unavailable(reason) = answer {
            eprintln!("arcforge: {}", escape_display(&reason));
            creation.fail(
                Step::Save,
                "There is a file with this name. Choose another one.".into(),
            );
        }
    }

    fn close_batch_result(&mut self, answer: NativeAlertAnswer, context: &egui::Context) {
        let Some(creation) = &mut self.new_archive else {
            return;
        };
        #[cfg(target_os = "macos")]
        if matches!(answer, NativeAlertAnswer::Action(0))
            && let Some(result) = &mut creation.batch_result
            && !result.selection.is_empty()
        {
            let files = std::mem::take(&mut result.selection);
            self.new_archive = None;
            if let Some(desktop) = self.help.desktop.clone() {
                self.on_helper_thread("arcforge-reveal", context, move || {
                    desktop.reveal_files(&files).map_err(|error| {
                        format!("The saved files could not be shown in Finder. {error}")
                    })
                });
            }
            return;
        }
        let reveal = creation.batch_result.as_mut().map(|it| it.reveal.take());
        if let Some(path) = reveal.flatten() {
            self.new_archive = None;
            if let (NativeAlertAnswer::Action(_), Some(desktop)) =
                (&answer, self.help.desktop.clone())
            {
                self.on_helper_thread("arcforge-reveal", context, move || {
                    desktop.reveal(&path).map_err(|error| {
                        let name = super::archive_label(&path);
                        format!("“{name}” could not be shown: {error}")
                    })
                });
            }
            return;
        }
        if let NativeAlertAnswer::Action(_) = answer {
            let paths = creation
                .batch_result
                .as_ref()
                .map_or(0, |result| result.paths.len());
            let size = if self.native_input_review.is_some() {
                256
            } else {
                5
            };
            creation.batch_page = (creation.batch_page + 1) % paths.div_ceil(size).max(1);
            return;
        }
        if let NativeAlertAnswer::Unavailable(reason) = answer
            && let Some(result) = &creation.batch_result
        {
            eprintln!(
                "arcforge: could not show the New Archive result: {}",
                escape_display(&reason)
            );
            eprintln!("arcforge: {}", result.message);
            for path in &result.paths {
                eprintln!("arcforge: {}", escape_display(path));
            }
            let first = result.paths.first().map_or_else(String::new, |path| {
                format!(
                    " First saved file: {}.",
                    native_path::bounded(Path::new(path))
                )
            });
            self.error = Some(format!(
                "The New Archive result was written to the log.{first}"
            ));
        }
        self.new_archive = None;
    }

    /// The checks are done: write what was checked.
    fn start_creation(&mut self, context: &egui::Context) {
        let Some(creation) = &mut self.new_archive else {
            return;
        };
        let Some(order) = creation.order.clone() else {
            creation.stage = Stage::Open;
            return;
        };
        creation.stage = Stage::Starting;
        match self.follow_up(&order.after, &order.sources) {
            Ok(after) => self.create(order, after, context),
            Err(reason) => {
                if let Some(creation) = &mut self.new_archive {
                    creation.fail(Step::Save, reason);
                }
            }
        }
    }

    fn create(&mut self, order: Order, after: Option<FollowUp>, context: &egui::Context) {
        let Some(creation) = &mut self.new_archive else {
            return;
        };
        let destination = match (order.refusal(), order.destination()) {
            (None, Ok(destination)) => destination,
            (Some(obstacle), _) | (_, Err(obstacle)) => {
                return creation.fail(obstacle.step, obstacle.text);
            }
        };
        creation.after.clone_from(&after);
        let Order {
            inputs,
            sources,
            options,
            protection,
            message,
            remember,
            ..
        } = order;
        // It reads its inputs and writes the destination: another job
        // that writes either waits for it, and the window's worker stays
        // free (#46).
        let mut claims = arcforge_core::jobs::Claims::default().write(&destination);
        for source in sources.iter() {
            claims = claims.read(source);
        }
        let label = super::archive_label(&destination);
        let operation = super::operations::Operation::Create {
            label: label.clone(),
            task: Some(Box::new(Task::Create {
                inputs,
                destination,
                options,
                protection,
                mode: self.preferred_view,
                after,
            })),
        };
        match self.submit_operation(operation, &format!("Create “{label}”"), claims, context) {
            Ok((id, _)) => {
                self.error = None;
                self.status =
                    if self.operations.state(id) == Some(arcforge_core::jobs::JobState::Queued) {
                        format!("“{label}” waits for the operations before it.")
                    } else {
                        message
                    };
                if let Some(creation) = &mut self.new_archive {
                    creation.stage = Stage::Writing;
                    creation.job = Some(id);
                }
                self.save_setting(Change::LastNewArchive(Box::new(remember)), context);
            }
            Err(reason) => {
                if let Some(creation) = &mut self.new_archive {
                    creation.fail(Step::Save, reason);
                }
            }
        }
    }

    /// The check of the choices, or the writing, failed before anything was
    /// saved. The window shows why on the page that can solve it.
    pub(super) fn review_creation_problem(&mut self, error: &ArchiveError) {
        let Some(creation) = &mut self.new_archive else {
            return;
        };
        let order = creation.order.as_ref();
        let text = match (error, order) {
            // What the system says has no name in it. A file that cannot be
            // read has an error of its own.
            (ArchiveError::Io(reason), Some(order)) => format!(
                "ArcForge could not write to the folder {}: {}",
                native_path::display(order.folder()),
                escape_display(reason)
            ),
            _ if creation.draft.kind == ArchiveKind::Zip => write_limit_error(error),
            _ => native_path::archive_error(error),
        };
        let unprotected = |order: &Order| order.protection.encryption().is_err();
        let step = match error {
            _ if order.is_some_and(unprotected) => Step::Protection,
            ArchiveError::LimitExceeded(_)
            | ArchiveError::MemoryNeeded { .. }
            | ArchiveError::EncoderMemoryNeeded { .. } => Step::Compression,
            ArchiveError::VolumeTooSmall { .. } => Step::Parts,
            ArchiveError::Io(_)
            | ArchiveError::DestinationExists(_)
            | ArchiveError::EarlierVolumes { .. }
            | ArchiveError::InvalidDestination(_)
            | ArchiveError::DestinationNotWritable { .. }
            | ArchiveError::DestinationChanged
            | ArchiveError::FolderNotGranted { .. }
            | ArchiveError::InsufficientSpace { .. }
            | ArchiveError::SaveNotPublished { .. }
            | ArchiveError::SpoolSpace { .. }
            | ArchiveError::PostActions(_) => Step::Save,
            _ => Step::Files,
        };
        creation.fail(step, contents::sentence(&text));
        if let ArchiveError::InputUnavailable { path, .. } = error {
            creation.unread.push(path.into());
        }
        // The files may have changed since they were read.
        if step == Step::Files {
            creation.planned = None;
        }
        self.status = "The new archive was not created.".into();
    }

    /// Ask for the password twice in the prompt of the system, where the
    /// window has no fields for it.
    fn service_creation_password<W: HasWindowHandle + HasDisplayHandle + ?Sized>(
        &mut self,
        parent: &W,
        context: &egui::Context,
    ) {
        let Some(creation) = &mut self.new_archive else {
            return;
        };
        let Some(retry) = creation.prompting else {
            return;
        };
        const UNAVAILABLE: &str = "ArcForge cannot show a password prompt on this desktop. Use afc create with --ask-password.";
        if creation.password_prompt.is_none() {
            let Some(present) = &mut self.native_passwords else {
                creation.prompting = None;
                creation.fail(Step::Protection, UNAVAILABLE.into());
                return;
            };
            let detail = if creation.draft.hide_names {
                "The password encrypts the files and their names. Without it, nobody can list or open them, and a forgotten password cannot be recovered."
            } else {
                "The password encrypts the files' contents; their names stay visible. A forgotten password cannot be recovered."
            };
            let request = PasswordRequest {
                heading: "Enter a password for the new archive.".into(),
                detail: retry.map_or(detail, Retry::text).into(),
                retry: retry.is_some(),
                field: FIELD,
                confirm: Some(CONFIRM),
                accept: ACCEPT,
                cancel: CANCEL,
                appearance: self.appearance,
                close_requested: None,
                // A remembered password belongs to one archive.
                remember: self
                    .credentials
                    .as_ref()
                    .filter(|_| !creation.draft.each())
                    .map(|store| RememberChoice {
                        label: store.kind().remember_label(),
                        checked: creation.remember_password,
                    }),
                aids: Some(new_password_aids()),
            };
            creation.password_prompt = Some((
                present(request, super::lifecycle::AlertParent::of(parent)),
                Waker::from(Arc::new(PickerRepaint(context.clone()))),
            ));
        }
        let Some((future, waker)) = &mut creation.password_prompt else {
            return;
        };
        let Poll::Ready(answer) = future.as_mut().poll(&mut TaskContext::from_waker(waker)) else {
            return;
        };
        creation.password_prompt = None;
        context.request_repaint();
        if let super::password_prompt::PasswordAnswer::Unavailable(reason) = &answer {
            eprintln!("arcforge: the password prompt could not be shown: {reason}");
            creation.prompting = None;
            creation.fail(Step::Protection, UNAVAILABLE.into());
            return;
        }
        let remember = answer.remember() && self.credentials.is_some();
        creation.prompting = match answer.entered(true) {
            Some(Entered::Password(password)) => {
                creation.typed = Typed::Password {
                    password,
                    text: None,
                };
                creation.remember_password = remember;
                creation.problem = None;
                None
            }
            Some(Entered::Empty) => Some(Some(Retry::Empty)),
            Some(Entered::Mismatch) => Some(Some(Retry::Mismatch)),
            // The password from before stays.
            None => None,
        };
    }

    /// The actions to run after the archive that was just written.
    pub(super) fn creation_actions(
        &self,
    ) -> Option<arcforge_core::archive::post_action::PostActions> {
        self.new_archive.as_ref()?.after.as_ref()?.take()
    }

    /// Whether New Archive shows the progress of job `id`.
    pub(super) fn presents_creation(&self, id: arcforge_core::jobs::JobId) -> bool {
        self.new_archive
            .as_ref()
            .is_some_and(|creation| creation.writing() && creation.job == Some(id))
    }

    /// Stop the creation New Archive shows. `false` without one.
    pub(super) fn cancel_creation_job(&mut self) -> bool {
        let Some(creation) = &mut self.new_archive else {
            return false;
        };
        let Some(id) = creation.job.filter(|_| creation.writing()) else {
            return false;
        };
        creation.cancel_requested = true;
        self.status = "Cancellation requested; waiting for the creation result…".into();
        self.cancel_operation(id);
        true
    }

    /// The creation job `id` ended. New Archive shows its result while it
    /// still presents it; otherwise the status line says how it ended.
    /// Returns how it ended and whether it is over.
    pub(super) fn finish_creation_job(
        &mut self,
        id: arcforge_core::jobs::JobId,
        label: &str,
        canceled: bool,
        result: Result<super::jobs::Completed, ArchiveError>,
    ) -> (arcforge_core::jobs::JobOutcome, bool) {
        use super::jobs::Completed;
        use arcforge_core::jobs::JobOutcome;
        let from_collection = self
            .new_archive
            .as_ref()
            .is_some_and(|creation| creation.from_collection);
        let outcome = match &result {
            Ok(_) => JobOutcome::Completed,
            Err(ArchiveError::Cancelled) => JobOutcome::Canceled,
            Err(_) if canceled => JobOutcome::Canceled,
            Err(_) => JobOutcome::Failed,
        };
        if !self.presents_creation(id) {
            self.status = match outcome {
                JobOutcome::Completed => format!("Created “{label}”."),
                JobOutcome::Canceled => format!("The creation of “{label}” was canceled."),
                JobOutcome::Failed => format!("“{label}” was not created."),
            };
            if let Err(error) = &result
                && outcome == JobOutcome::Failed
            {
                self.error = Some(native_path::archive_error(error));
            }
            return (outcome, true);
        }
        if result.is_ok()
            && let Some(creation) = &mut self.new_archive
            && creation.order.as_ref().is_some_and(|order| order.unsaid)
        {
            let attributes = creation.attributes.take();
            self.left_behind = attributes.map(|it| (label.to_owned(), it));
        }
        match result {
            Ok(Completed::CreatedBatch(batch)) => {
                self.hold_creation_actions();
                self.creation_batch_finished(batch);
                if from_collection {
                    self.collection_written();
                }
            }
            Ok(Completed::Created {
                report,
                path,
                mode,
                view,
            }) => {
                self.hold_creation_actions();
                self.creation_finished(report, &path, mode, view);
                if from_collection {
                    self.collection_written();
                }
            }
            Ok(_) => {}
            Err(ArchiveError::Cancelled) => self.cancel_new_archive(),
            Err(ArchiveError::CreateBatchIncomplete {
                published,
                destination_verified,
                cause,
            }) => self.creation_batch_stopped(published, destination_verified, &cause),
            Err(error) => self.review_creation_problem(&error),
        }
        (outcome, true)
    }

    pub(super) fn cancel_new_archive(&mut self) {
        let creation = self.new_archive.take();
        // Nobody waits for the files or for the check anymore.
        if creation.is_some_and(|it| it.planning() || it.checking()) {
            self.cancel_worker();
        }
        self.status = "New Archive canceled.".into();
    }

    pub(super) fn show_creation_progress(
        &mut self,
        sample: CreateProgress,
        number: Option<(usize, usize)>,
    ) {
        if self
            .new_archive
            .as_ref()
            .is_none_or(|creation| creation.cancel_requested)
        {
            return;
        }
        let order = self
            .new_archive
            .as_ref()
            .and_then(|creation| creation.order.as_ref());
        if let Some(order) = order
            && let ArchiveKind::Stream(stream) = order.kind
        {
            // Separate Outputs names the file being compressed and counts
            // the files.
            let file = match (number, &order.inputs) {
                (Some((index, _)), plan) => plan.batch_file(index),
                (None, CreationPlan::Combined(plan)) => plan.single_file(),
                (None, CreationPlan::Separate(_)) => None,
            };
            self.status = stream_progress(
                sample,
                stream.name(),
                file.and_then(Path::file_name),
                number,
            );
            return;
        }
        let phase = match sample.phase {
            CreatePhase::Writing => "Writing",
            CreatePhase::Verifying => "Verifying",
            CreatePhase::Splitting => "Splitting",
            CreatePhase::RecoveryVolumes => {
                self.status = format!(
                    "Writing {} · {} of {} read",
                    super::counted(sample.entries_total, "spare part", "spare parts"),
                    super::format_bytes(sample.bytes_done),
                    super::format_bytes(sample.bytes_total)
                );
                return;
            }
            CreatePhase::Publishing => "Saving",
            // The counts start again with each step, so there are none.
            CreatePhase::Opening => {
                self.status = "The archive was created. Opening it…".into();
                return;
            }
        };
        let output = order.map_or("ZIP", |order| order.output);
        let zip = number.map_or_else(
            || output.into(),
            |(index, total)| format!("ZIP {index} of {total}"),
        );
        self.status = format!(
            "{phase} {zip} · {} of {} entries · {} of {}",
            sample.entries_done,
            sample.entries_total,
            super::format_bytes(sample.bytes_done),
            super::format_bytes(sample.bytes_total)
        );
    }

    pub(super) fn creation_batch_finished(&mut self, batch: CreatedArchiveBatch) {
        let title = format!(
            "Created {}.",
            batch_outputs(batch.output, batch.archives.len())
        );
        let mut message = title.clone();
        if batch.skipped != 0 {
            let _ = write!(
                message,
                " Skipped {}.",
                super::counted(batch.skipped as u64, "item", "items")
            );
        }
        let left_out = contents::left_out_text(batch.left_out());
        let changed = contents::changed_text(batch.archives.iter().flat_map(CreateReport::changed));
        for text in left_out.iter().chain(&changed) {
            message.push(' ');
            message.push_str(text);
        }
        let flush_failed = batch
            .archives
            .iter()
            .any(|report| !report.post_commit_warnings.is_empty());
        if flush_failed {
            message.push_str(" Some archive directory entries could not be flushed after saving.");
        }
        if !batch.destination_verified {
            message.push_str(" The destination folder could no longer be verified. These are the paths used when saving.");
        }
        let links = self
            .new_archive
            .as_ref()
            .and_then(|creation| creation.order.as_ref())
            .map(|order| order.inputs.link_warnings())
            .unwrap_or_default();
        if !links.is_empty() {
            message.push(' ');
            message.push_str(&link_warning_text(&links));
        }
        self.status = title;
        self.error = None;
        self.show_creation_batch_result(
            batch.output,
            batch.archives,
            batch.destination_verified,
            message,
            flush_failed || !links.is_empty() || left_out.is_some() || changed.is_some(),
        );
    }

    pub(super) fn creation_batch_stopped(
        &mut self,
        published: Vec<CreateReport>,
        destination_verified: bool,
        cause: &ArchiveError,
    ) {
        let output = self
            .new_archive
            .as_ref()
            .and_then(|creation| creation.order.as_ref())
            .and_then(|order| BatchOutput::of(&order.options.format).ok())
            .unwrap_or_default();
        let status = format!(
            "Saved {} before stopping.",
            batch_outputs(output, published.len())
        );
        let reason = match cause {
            ArchiveError::InputUnavailable { path, reason } => format!(
                "{} {}",
                native_path::display(Path::new(path)),
                escape_display(reason)
            ),
            cause => native_path::archive_error(cause),
        };
        let mut message = format!("{status} These are the paths used when saving.\n\n{reason}");
        if !destination_verified {
            message.push_str("\nThe destination folder could no longer be verified.");
        }
        if published
            .iter()
            .any(|report| !report.post_commit_warnings.is_empty())
        {
            message.push_str("\nSome archive directory entries could not be flushed after saving.");
        }
        self.status = status;
        self.error = Some(reason);
        self.show_creation_batch_result(output, published, destination_verified, message, true);
    }

    fn show_creation_batch_result(
        &mut self,
        output: BatchOutput,
        reports: Vec<CreateReport>,
        destination_verified: bool,
        message: String,
        warning: bool,
    ) {
        #[cfg(target_os = "macos")]
        let (paths, selection) = macos_results::saved_files(
            self.new_archive
                .as_ref()
                .and_then(|creation| creation.order.as_ref()),
            reports,
            destination_verified && self.help.desktop.is_some(),
            self.error.is_some(),
        );
        #[cfg(not(target_os = "macos"))]
        let paths = reports
            .into_iter()
            .map(|report| report.destination)
            .collect();
        self.new_archive = Some(NewArchive {
            stage: Stage::BatchResult,
            batch_result: Some(BatchResult {
                title: platform_case(match output {
                    BatchOutput::Zip => "New ZIP Archives",
                    BatchOutput::Stream(_) => "New Compressed Files",
                }),
                paths,
                message,
                warning: warning || !destination_verified,
                reveal: None,
                #[cfg(target_os = "macos")]
                selection,
            }),
            ..NewArchive::default()
        });
    }

    /// The new archive has its name, and was not opened after that. `moves`
    /// says that its files were to go away then.
    fn show_unopened_archive(
        &mut self,
        path: &Path,
        reason: &NotOpened,
        moves: bool,
        #[cfg(target_os = "macos")] report: &CreateReport,
    ) {
        let mut message = match reason {
            NotOpened::Failed(error) => format!(
                "It could not be opened. {}",
                contents::sentence(&native_path::archive_error(error))
            ),
            _ => "It was not opened, because you canceled that.".to_owned(),
        };
        // After a failure the actions run, and say themselves what stays.
        if moves && !matches!(reason, NotOpened::Failed(_)) {
            message.push_str(" The packed files stay where they are.");
        }
        let result = BatchResult {
            title: format!("“{}” was created.", super::archive_label(path)),
            paths: Vec::new(),
            message,
            warning: matches!(reason, NotOpened::Failed(_)),
            reveal: self.help.desktop.is_some().then(|| path.to_path_buf()),
            #[cfg(target_os = "macos")]
            selection: Vec::new(),
        };
        #[cfg(target_os = "macos")]
        let mut result = result;
        #[cfg(target_os = "macos")]
        if report.volumes.len() > 1 || !report.recovery_volumes.is_empty() {
            let files = macos_results::all_parts(report, path);
            result.paths = files
                .iter()
                .map(|file| file.display().to_string())
                .collect();
            if result.reveal.take().is_some() {
                result.selection = files;
            }
        }
        self.new_archive = Some(NewArchive {
            stage: Stage::BatchResult,
            batch_result: Some(result),
            ..NewArchive::default()
        });
    }

    pub(super) fn creation_finished(
        &mut self,
        report: CreateReport,
        path: &std::path::Path,
        mode: ViewMode,
        view: Result<(Arc<PreparedDocument>, Vec<ViewRow>), NotOpened>,
    ) {
        let creation = self.new_archive.take();
        let remember = creation
            .as_ref()
            .and_then(|creation| creation.order.as_ref())
            .is_some_and(|it| it.remember_password && it.protection.is_asked());
        // The links the archive stores with a warning, said again after
        // the save.
        let links = creation
            .as_ref()
            .and_then(|creation| creation.order.as_ref())
            .filter(|order| order.options.format.stores_links())
            .map(|order| order.inputs.link_warnings())
            .unwrap_or_default();
        let left_out = contents::left_out_text(report.left_out.iter());
        match view {
            Ok((document, rows)) if self.next_generation() => {
                self.reset_document_view();
                self.comment_draft = None;
                self.forget_open_failure();
                self.path_input = path.as_os_str().to_owned();
                if remember {
                    self.remember_password(path, document.snapshot.password_for_reopen());
                }
                self.install_document(document, rows, String::new(), mode);
                let mut warnings = Vec::new();
                if !report.post_commit_warnings.is_empty() {
                    warnings.push(super::sentences(&report.post_commit_warnings));
                }
                warnings.extend(left_out);
                warnings.extend(contents::changed_text(report.changed()));
                if !links.is_empty() {
                    warnings.push(link_warning_text(&links));
                }
                self.error = (!warnings.is_empty()).then(|| warnings.join(" "));
            }
            Err(reason) => {
                let order = creation.and_then(|creation| creation.order);
                let moves = order.is_some_and(|it| it.after.sources != SourceAction::Keep);
                self.show_unopened_archive(
                    path,
                    &reason,
                    moves,
                    #[cfg(target_os = "macos")]
                    &report,
                );
            }
            Ok(_) => {}
        }
        let created = if report.volumes.len() > 1 {
            format!(
                "{} and {}",
                super::archive_label(path),
                super::counted(report.volumes.len() as u64 - 1, "more part", "more parts")
            )
        } else {
            super::archive_label(path)
        };
        let entries = (report.files + report.links + report.folders) as u64;
        let mut contents = super::counted(entries, "entry", "entries");
        if report.links != 0 {
            let _ = write!(
                contents,
                " · {}",
                super::counted(report.links as u64, "link", "links")
            );
        }
        self.status = format!(
            "Created {created} · {contents} · {}",
            super::format_bytes(report.bytes_written)
        );
        if !report.left_out.is_empty() {
            let _ = write!(self.status, " · {} left out", report.left_out.len());
        }
        if !report.recovery_volumes.is_empty() {
            let _ = write!(
                self.status,
                " · {}",
                super::counted(
                    report.recovery_volumes.len() as u64,
                    "spare part",
                    "spare parts"
                )
            );
        }
    }
}

/// The warnings about stored links for a review or a result: the first
/// few in full, then how many more there are. Each row of the review
/// names its link and the reason.
fn link_warning_text(warnings: &[String]) -> String {
    const SHOWN: usize = 3;
    let mut text = super::sentences(&warnings[..warnings.len().min(SHOWN)]);
    if warnings.len() > SHOWN {
        let _ = write!(
            text,
            " {} more {} warnings.",
            warnings.len() - SHOWN,
            if warnings.len() - SHOWN == 1 {
                "link has"
            } else {
                "links have"
            }
        );
    }
    text
}

/// `count` outputs of Separate Outputs, as in "2 ZIP archives" or "1 gzip
/// file".
fn batch_outputs(output: BatchOutput, count: usize) -> String {
    match output {
        BatchOutput::Zip => super::counted(count as u64, "ZIP archive", "ZIP archives"),
        BatchOutput::Stream(format) => format!(
            "{count} {} {}",
            format.name(),
            if count == 1 { "file" } else { "files" }
        ),
    }
}

/// The status line while one file is compressed: the phase, the share of
/// the file done and the bytes, so a long compression shows it is moving.
/// Separate Outputs adds which file of how many it is.
fn stream_progress(
    sample: CreateProgress,
    format: &str,
    file: Option<&std::ffi::OsStr>,
    number: Option<(usize, usize)>,
) -> String {
    let file = file.map_or_else(
        || "the file".into(),
        |name| escape_display(&name.to_string_lossy()),
    );
    let of = number.map_or_else(String::new, |(index, total)| {
        format!(", {index} of {total}")
    });
    let phase = match sample.phase {
        CreatePhase::Writing => format!("Compressing {file} as {format}{of}"),
        CreatePhase::Verifying | CreatePhase::RecoveryVolumes => {
            format!("Verifying the {format} file{of}")
        }
        CreatePhase::Splitting => format!("Splitting the {format} file{of}"),
        CreatePhase::Publishing => return format!("Saving the {format} file{of}…"),
        CreatePhase::Opening => return "The file was created. Opening it…".into(),
    };
    let percent = if sample.bytes_total == 0 {
        100
    } else {
        (u128::from(sample.bytes_done.min(sample.bytes_total)) * 100
            / u128::from(sample.bytes_total)) as u64
    };
    format!(
        "{phase} · {percent}% · {} of {}",
        super::format_bytes(sample.bytes_done),
        super::format_bytes(sample.bytes_total)
    )
}
