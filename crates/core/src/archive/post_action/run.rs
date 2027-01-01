//! The actions from the check before the work to the report after it.

use std::path::{Path, PathBuf};

use super::archived::WrittenArchive;
use super::context::{ArchiveFiles, Context};
use super::describe::{PlanLine, PlanSubject, TRASH, describe_plan};
use super::extracted;
use super::files::{Kept, Source, full_path};
use super::host::{HostFeature, Notice, PostActionHost};
use super::outputs::Outputs;
use super::plan::{
    Placeholder, PlanError, PostActionOperation, PostActionPlan, PostActionStep, ProgramArgument,
    SourceAction, shown,
};
use super::program::{PinnedProgram, Values};
use super::relocate::{self, Folder};
use super::report::{
    KeptReason, PostActionReport, SourceOutcome, SourceReport, StepOutcome, StepReport,
};
use super::work::{PostActionProgress, Work};
use crate::archive::{ArchiveSnapshot, CancellationToken, ExtractionReport, ExtractionStatus};

/// A plan that was checked against the disk and the platform before the
/// archive work starts. Nothing was changed yet, and nothing will be unless
/// the work succeeds and gives this its result.
#[derive(Debug)]
pub struct PreparedPostActions {
    plan: PostActionPlan,
    operation: PostActionOperation,
    /// The archive the operation writes or extracts; of a set, the file that
    /// opens it. Several for separate outputs.
    archives: Vec<PathBuf>,
    result: PathBuf,
    /// The folder an extraction writes to.
    written: Option<PathBuf>,
    programs: Vec<PinnedProgram>,
    folder: Option<Folder>,
    /// What the plan is about: the inputs, or the files of the archive.
    sources: Vec<PathBuf>,
    /// The files of the archive to extract, as they are now.
    archive_files: Vec<Source>,
}

impl PreparedPostActions {
    /// For an operation that writes `sources` into `archives`: one archive,
    /// or one for each source. `result` is the archive, or the folder that
    /// takes several.
    pub fn for_inputs(
        plan: &PostActionPlan,
        operation: PostActionOperation,
        sources: &[PathBuf],
        archives: &[PathBuf],
        result: &Path,
        host: &dyn PostActionHost,
    ) -> Result<Self, PlanError> {
        let mut prepared = Self::new(plan, operation, archives, result, None, host)?;
        prepared.sources = outermost(sources)?;
        if plan.sources != SourceAction::Keep {
            for archive in &prepared.archives {
                if let Some(source) = holder(&prepared.sources, archive) {
                    return Err(PlanError::invalid(format!(
                        "the archive “{}” is in “{}”, which the plan moves. Save it somewhere else",
                        shown(archive),
                        shown(source)
                    )));
                }
            }
            prepared.check_folder()?;
        }
        Ok(prepared)
    }

    /// For a saved change of an archive that adds nothing from disk.
    pub fn for_edit(
        plan: &PostActionPlan,
        archive: &Path,
        host: &dyn PostActionHost,
    ) -> Result<Self, PlanError> {
        let archives = [archive.to_owned()];
        Self::new(
            plan,
            PostActionOperation::Edit,
            &archives,
            archive,
            None,
            host,
        )
    }

    /// For the extraction of `snapshot` to the folder `destination`.
    pub fn for_extraction(
        plan: &PostActionPlan,
        snapshot: &ArchiveSnapshot,
        destination: &Path,
        host: &dyn PostActionHost,
    ) -> Result<Self, PlanError> {
        let files = snapshot.source_files();
        let archive = snapshot.path().to_owned();
        let mut prepared = Self::new(
            plan,
            PostActionOperation::Extract,
            &[archive],
            destination,
            Some(destination),
            host,
        )?;
        if plan.sources != SourceAction::Keep {
            if let Some(reason) = extracted::never_whole(snapshot) {
                return Err(PlanError::invalid(format!(
                    "this archive cannot be moved after its extraction: {reason}"
                )));
            }
            prepared.archive_files = files
                .iter()
                .cloned()
                .map(Source::archive_file)
                .collect::<Result<_, _>>()
                .map_err(PlanError::invalid)?;
        }
        prepared.sources = files;
        if plan.sources != SourceAction::Keep {
            prepared.check_folder()?;
        }
        Ok(prepared)
    }

    fn new(
        plan: &PostActionPlan,
        operation: PostActionOperation,
        archives: &[PathBuf],
        result: &Path,
        written: Option<&Path>,
        host: &dyn PostActionHost,
    ) -> Result<Self, PlanError> {
        plan.check(operation)?;
        let needed = [
            (plan.reveal, HostFeature::Reveal),
            (plan.notify, HostFeature::Notify),
            (plan.sources == SourceAction::Trash, HostFeature::Trash),
        ];
        for (needed, feature) in needed {
            if needed && let Some(reason) = host.unavailable(feature) {
                return Err(PlanError::invalid(match feature {
                    HostFeature::Reveal => format!("the result cannot be shown: {reason}"),
                    HostFeature::Notify => format!("a notification cannot be shown: {reason}"),
                    HostFeature::Trash => format!("nothing can be moved to {TRASH}: {reason}"),
                }));
            }
        }
        let names_archive = plan.programs.iter().any(|program| {
            program
                .arguments
                .contains(&ProgramArgument::Placeholder(Placeholder::Archive))
        });
        if archives.len() > 1 && names_archive {
            return Err(PlanError::invalid(format!(
                "{} is one archive, and this writes {}. Use {}, or the list the program gets on its standard input",
                Placeholder::Archive.text(),
                archives.len(),
                Placeholder::Result.text()
            )));
        }
        let full = |path: &Path| {
            full_path(path).map_err(|error| {
                PlanError::invalid(format!("“{}” cannot be used: {error}", shown(path)))
            })
        };
        let written = written.map(full).transpose()?;
        Ok(Self {
            operation,
            archives: archives
                .iter()
                .map(|path| full(path))
                .collect::<Result<_, _>>()?,
            result: full(result)?,
            programs: plan
                .programs
                .iter()
                .map(|program| PinnedProgram::new(program, written.as_deref()))
                .collect::<Result<_, _>>()?,
            folder: match &plan.sources {
                SourceAction::Move { folder } => {
                    Some(Folder::open(folder).map_err(PlanError::invalid)?)
                }
                SourceAction::Keep | SourceAction::Trash => None,
            },
            plan: plan.clone(),
            written,
            sources: Vec::new(),
            archive_files: Vec::new(),
        })
    }

    /// The folder for the sources must not be one of them or inside one,
    /// and must not be where they are already.
    fn check_folder(&self) -> Result<(), PlanError> {
        let SourceAction::Move { folder } = &self.plan.sources else {
            return Ok(());
        };
        if let Some(source) = holder(&self.sources, folder) {
            return Err(PlanError::invalid(format!(
                "“{}” cannot be moved into itself",
                shown(source)
            )));
        }
        let real = folder.canonicalize().ok();
        let there = self.sources.iter().find(|source| {
            let parent = source
                .parent()
                .and_then(|parent| parent.canonicalize().ok());
            real.is_some() && parent == real
        });
        match there {
            Some(source) => Err(PlanError::invalid(format!(
                "“{}” is in “{}” already",
                shown(source),
                shown(folder)
            ))),
            None => Ok(()),
        }
    }

    pub fn plan(&self) -> &PostActionPlan {
        &self.plan
    }

    /// What will happen after the operation succeeds, in plain words.
    pub fn describe(&self) -> Vec<PlanLine> {
        describe_plan(
            &self.plan,
            PlanSubject {
                operation: self.operation,
                sources: &self.sources,
            },
        )
    }

    /// The operation wrote `archives`, in the order of the paths this was
    /// prepared with. One in several files is from now on the file that a
    /// program opens. Nothing is read or run yet.
    pub fn after_writing(mut self, archives: Vec<WrittenArchive>) -> PostActions {
        for (planned, written) in self.archives.iter_mut().zip(&archives) {
            let path = full_path(written.path()).unwrap_or_else(|_| written.path().to_owned());
            if self.result == *planned {
                self.result.clone_from(&path);
            }
            *planned = path;
        }
        let files = self
            .archives
            .iter()
            .enumerate()
            .map(|(index, path)| match archives.get(index) {
                Some(archive) if !archive.files().is_empty() => ArchiveFiles {
                    path: path.clone(),
                    files: archive.files(),
                    encrypted: archive.encrypted(),
                },
                _ => ArchiveFiles {
                    path: path.clone(),
                    files: vec![path.clone()],
                    encrypted: false,
                },
            })
            .collect();
        let hides_names = archives.iter().any(WrittenArchive::hides_names);
        let canceled = archives.iter().any(WrittenArchive::canceled);
        let mut actions = PostActions::new(self, files, Evidence::Written(archives));
        actions.hides_names = hides_names;
        if canceled {
            actions.cancel();
        }
        actions
    }

    /// The operation wrote nothing, because it failed, was stopped or had
    /// nothing to change. No action runs, and the report says `reason`.
    pub fn without_result(self, reason: &str) -> PostActions {
        let mut actions = PostActions::new(self, Vec::new(), Evidence::Written(Vec::new()));
        actions.refuse_all(reason);
        actions
    }

    /// The extraction of `snapshot` ended with `report`. After one that did
    /// not complete, no action runs.
    pub fn after_extraction(
        self,
        snapshot: &ArchiveSnapshot,
        report: &ExtractionReport,
    ) -> PostActions {
        let files = self
            .archives
            .iter()
            .map(|path| ArchiveFiles {
                path: path.clone(),
                files: self.sources.clone(),
                encrypted: snapshot.entries.iter().any(|entry| entry.encrypted),
            })
            .collect();
        let whole = extracted::check_whole(snapshot, report).and_then(|()| {
            (self.plan.sources != SourceAction::Keep)
                .then(|| Outputs::read(&self.result, report))
                .transpose()
        });
        let finished = report.status == ExtractionStatus::Completed;
        let mut actions = PostActions::new(self, files, Evidence::Extracted(whole));
        actions.hides_names = snapshot.names_encrypted() || snapshot.inside_encrypted_layer();
        #[cfg(target_os = "macos")]
        if finished && !actions.hides_names && actions.prepared.plan.reveal {
            actions.retained = report.retained.clone();
        }
        if !finished {
            actions.refuse_all("the extraction did not finish");
        }
        actions
    }
}

/// The selected paths as full paths, each once, and without those inside
/// another one: they go with it.
fn outermost(sources: &[PathBuf]) -> Result<Vec<PathBuf>, PlanError> {
    let mut paths = sources
        .iter()
        .map(|path| {
            full_path(path).map_err(|error| {
                PlanError::invalid(format!("“{}” cannot be used: {error}", shown(path)))
            })
        })
        .collect::<Result<Vec<_>, _>>()?;
    paths.sort();
    let mut outermost: Vec<PathBuf> = Vec::with_capacity(paths.len());
    for path in paths {
        // In this order, a folder comes right before what it holds.
        if outermost
            .last()
            .is_none_or(|outer| !path.starts_with(outer))
        {
            outermost.push(path);
        }
    }
    Ok(outermost)
}

/// The source that `path` is, or is inside of. Links are resolved, and
/// `path` need not exist yet.
fn holder<'a>(sources: &'a [PathBuf], path: &Path) -> Option<&'a PathBuf> {
    let real = path
        .canonicalize()
        .ok()
        .or_else(|| Some(path.parent()?.canonicalize().ok()?.join(path.file_name()?)))?;
    sources.iter().find(|source| {
        source
            .canonicalize()
            .is_ok_and(|source| real.starts_with(source))
    })
}

/// What shows that the sources can go.
#[derive(Debug)]
enum Evidence {
    Written(Vec<WrittenArchive>),
    /// Everything was extracted, or why not. The outputs are there when the
    /// plan moves the archive.
    Extracted(Result<Option<Outputs>, String>),
}

/// The actions after an operation that succeeded. Each runs once; one that
/// did not succeed can be tried again, and one that did never is.
#[derive(Debug)]
pub struct PostActions {
    prepared: PreparedPostActions,
    archives: Vec<ArchiveFiles>,
    evidence: Evidence,
    report: PostActionReport,
    /// Why nothing runs at all.
    refused: Option<String>,
    hides_names: bool,
    #[cfg(target_os = "macos")]
    retained: Option<crate::archive::RetainedOutputs>,
}

impl PostActions {
    fn new(prepared: PreparedPostActions, archives: Vec<ArchiveFiles>, evidence: Evidence) -> Self {
        let steps = prepared
            .plan
            .steps()
            .into_iter()
            .map(|step| StepReport {
                step,
                outcome: StepOutcome::NotRun {
                    reason: "it did not start yet".into(),
                },
                attempts: 0,
                program: None,
                sources: Vec::new(),
            })
            .collect();
        Self {
            prepared,
            archives,
            evidence,
            report: PostActionReport { steps },
            refused: None,
            hides_names: false,
            #[cfg(target_os = "macos")]
            retained: None,
        }
    }

    fn refuse_all(&mut self, reason: &str) {
        self.refused = Some(reason.to_owned());
        for step in &mut self.report.steps {
            step.outcome = StepOutcome::NotRun {
                reason: reason.to_owned(),
            };
        }
    }

    /// The user stopped the operation, but its result was complete already.
    /// Nothing runs after it then, and nothing can be tried again.
    pub fn cancel(&mut self) {
        self.refuse_all("you stopped the work before it");
    }

    /// Whether nothing will run, whatever is tried.
    pub fn is_refused(&self) -> bool {
        self.refused.is_some()
    }

    pub fn report(&self) -> &PostActionReport {
        &self.report
    }

    pub fn plan(&self) -> &PostActionPlan {
        &self.prepared.plan
    }

    pub fn operation(&self) -> PostActionOperation {
        self.prepared.operation
    }

    /// The archives the operation wrote or extracted, the file that opens
    /// it for each.
    pub fn archives(&self) -> &[PathBuf] {
        &self.prepared.archives
    }

    /// The files and folders the actions read, move or write to.
    pub fn paths(&self) -> impl Iterator<Item = &Path> {
        let folder = match &self.prepared.plan.sources {
            SourceAction::Move { folder } => Some(folder),
            SourceAction::Keep | SourceAction::Trash => None,
        };
        let prepared = &self.prepared;
        (prepared.archives.iter().chain(&prepared.sources))
            .chain(folder)
            .map(PathBuf::as_path)
    }

    /// Whether an archive keeps its list of names secret. The reasons in the
    /// report can have such names, so a log must leave them out.
    pub fn hides_names(&self) -> bool {
        self.hides_names
    }

    /// The actions that can be tried again: those that did not succeed and
    /// that another try can still do.
    pub fn retryable(&self) -> Vec<PostActionStep> {
        if self.refused.is_some() {
            return Vec::new();
        }
        let partial = matches!(self.evidence, Evidence::Extracted(Err(_)));
        self.report
            .steps
            .iter()
            .filter(|step| step.outcome != StepOutcome::Succeeded)
            .map(|step| step.step)
            .filter(|step| !(partial && *step == PostActionStep::Sources))
            .collect()
    }

    /// Run every action that has not succeeded, in order. It blocks, and
    /// `progress` is called on the same thread. A cancel stops the action
    /// that runs and starts no other.
    pub fn run(
        &mut self,
        host: &dyn PostActionHost,
        cancel: &CancellationToken,
        progress: &mut dyn FnMut(PostActionProgress),
    ) -> &PostActionReport {
        for step in self.prepared.plan.steps() {
            self.perform(step, host, cancel, progress);
        }
        &self.report
    }

    /// Try one action again. One that succeeded is left alone, and so are
    /// the sources that were already moved.
    pub fn retry(
        &mut self,
        step: PostActionStep,
        host: &dyn PostActionHost,
        cancel: &CancellationToken,
        progress: &mut dyn FnMut(PostActionProgress),
    ) -> &PostActionReport {
        self.perform(step, host, cancel, progress);
        &self.report
    }

    fn perform(
        &mut self,
        step: PostActionStep,
        host: &dyn PostActionHost,
        cancel: &CancellationToken,
        progress: &mut dyn FnMut(PostActionProgress),
    ) {
        let Some(at) = self.report.steps.iter().position(|one| one.step == step) else {
            return;
        };
        if self.refused.is_some() || self.report.steps[at].outcome == StepOutcome::Succeeded {
            return;
        }
        if let Some(reason) = self.held_back(step, cancel) {
            let report = &mut self.report.steps[at];
            // What an earlier try found out stays in the report.
            if report.attempts == 0 {
                report.outcome = StepOutcome::NotRun { reason };
            }
            return;
        }
        self.report.steps[at].attempts += 1;
        let mut forward = |work| progress(PostActionProgress { step, work });
        let mut work = Work::new(cancel, &mut forward);
        match step {
            PostActionStep::Program { index } => {
                let archive = &self.archives[0].path;
                let prepared = &self.prepared;
                let values = Values {
                    archive,
                    result: &prepared.result,
                    operation: prepared.operation.name(),
                };
                let context = Context::new(
                    prepared.operation,
                    &self.archives,
                    &prepared.result,
                    &prepared.sources,
                );
                let (outcome, program) = prepared.programs[index].run(
                    &values,
                    context.to_json(),
                    prepared.written.as_deref(),
                    &mut work,
                );
                self.report.steps[at].outcome = outcome;
                self.report.steps[at].program = program;
            }
            PostActionStep::Sources => {
                let before = std::mem::take(&mut self.report.steps[at].sources);
                let sources = self.move_sources(&before, host, &mut work);
                self.report.steps[at].outcome = sources_outcome(&sources);
                self.report.steps[at].sources = sources;
            }
            PostActionStep::Reveal => {
                let shown: Vec<PathBuf> = match (&self.prepared.operation, &self.evidence) {
                    #[cfg(target_os = "macos")]
                    (PostActionOperation::Extract, _) => self
                        .retained
                        .as_ref()
                        .and_then(|files| files.files(&self.prepared.result))
                        .filter(|files| !files.is_empty())
                        .unwrap_or_else(|| vec![self.prepared.result.clone()]),
                    #[cfg(not(target_os = "macos"))]
                    (PostActionOperation::Extract, _) => vec![self.prepared.result.clone()],
                    #[cfg(target_os = "macos")]
                    (PostActionOperation::Create, Evidence::Written(written)) => written
                        .iter()
                        .flat_map(WrittenArchive::published_files)
                        .cloned()
                        .collect(),
                    _ => self
                        .archives
                        .iter()
                        .map(|archive| archive.path.clone())
                        .collect(),
                };
                self.report.steps[at].outcome = outcome_of(host.reveal(&shown));
            }
            PostActionStep::Notify => {
                let notice = self.notice();
                let shown = host.notify(&notice, cancel);
                self.report.steps[at].outcome = match shown {
                    Err(_) if cancel.is_cancelled() => StepOutcome::Cancelled,
                    shown => outcome_of(shown),
                };
            }
        }
    }

    /// Why `step` must not start now.
    fn held_back(&self, step: PostActionStep, cancel: &CancellationToken) -> Option<String> {
        let before = match step {
            PostActionStep::Program { index } => index,
            PostActionStep::Sources => self.prepared.programs.len(),
            PostActionStep::Reveal | PostActionStep::Notify => 0,
        };
        let failed = self
            .report
            .steps
            .iter()
            .take(before)
            .find(|report| report.outcome != StepOutcome::Succeeded);
        if cancel.is_cancelled() {
            return Some("you stopped the actions before it".into());
        }
        let PostActionStep::Program { index } = failed?.step else {
            return None;
        };
        Some(format!(
            "“{}” runs before it and did not succeed",
            shown(&self.prepared.programs[index].action.program)
        ))
    }

    fn move_sources(
        &mut self,
        before: &[SourceReport],
        host: &dyn PostActionHost,
        work: &mut Work<'_>,
    ) -> Vec<SourceReport> {
        match &mut self.evidence {
            Evidence::Written(archives) => {
                let mut reports = Vec::with_capacity(self.prepared.sources.len());
                for path in &self.prepared.sources {
                    let earlier = before.iter().find(|report| report.path == *path);
                    let outcome = match earlier {
                        Some(earlier) if !earlier.outcome.kept() => earlier.outcome.clone(),
                        _ => {
                            let copy = earlier.and_then(|report| left_copy(&report.outcome));
                            move_input(&self.prepared, archives, path, copy, host, work)
                        }
                    };
                    reports.push(SourceReport {
                        path: path.clone(),
                        outcome,
                    });
                }
                reports
            }
            Evidence::Extracted(whole) => {
                let files = &self.prepared.archive_files;
                let outcomes = match whole {
                    Err(reason) => {
                        let kept = Kept::new(KeptReason::Incomplete, reason.clone());
                        files.iter().map(|_| relocate::keep(&kept)).collect()
                    }
                    Ok(outputs) => match outputs
                        .iter()
                        .try_for_each(|outputs| outputs.check_unchanged(work))
                    {
                        Ok(()) => move_archive(&self.prepared, files, before, host, work),
                        Err(kept) => keep_archive(files, before, &kept),
                    },
                };
                files
                    .iter()
                    .zip(outcomes)
                    .map(|(file, outcome)| SourceReport {
                        path: file.path.clone(),
                        outcome,
                    })
                    .collect()
            }
        }
    }

    /// The notification names the archive and says whether an action before
    /// it needs attention.
    fn notice(&self) -> Notice {
        let name = |path: &Path| format!("“{}”", shown(path.file_name().map_or(path, Path::new)));
        let (title, done) = match self.prepared.operation {
            PostActionOperation::Create if self.archives.len() > 1 => (
                "Archives created",
                format!("{} archives are ready", self.archives.len()),
            ),
            PostActionOperation::Create => (
                "Archive created",
                format!("{} is ready", name(&self.archives[0].path)),
            ),
            PostActionOperation::Update | PostActionOperation::Edit => (
                "Archive saved",
                format!("{} is saved", name(&self.archives[0].path)),
            ),
            PostActionOperation::Extract => (
                "Archive extracted",
                format!(
                    "{} was extracted to {}",
                    name(&self.archives[0].path),
                    name(&self.prepared.result)
                ),
            ),
        };
        let unfinished = self
            .report
            .steps
            .iter()
            .filter(|step| {
                step.step != PostActionStep::Notify && step.outcome != StepOutcome::Succeeded
            })
            .count();
        Notice {
            title: title.into(),
            body: match unfinished {
                0 => format!("{done}."),
                1 => format!("{done}, but one action after it was not done."),
                more => format!("{done}, but {more} actions after it were not done."),
            },
        }
    }
}

fn outcome_of(result: Result<(), String>) -> StepOutcome {
    match result {
        Ok(()) => StepOutcome::Succeeded,
        Err(reason) => StepOutcome::Failed { reason },
    }
}

fn left_copy(outcome: &SourceOutcome) -> Option<PathBuf> {
    match outcome {
        SourceOutcome::Kept { copy, .. } => copy.clone(),
        _ => None,
    }
}

fn act(
    prepared: &PreparedPostActions,
    sources: &[Source],
    host: &dyn PostActionHost,
    work: &mut Work<'_>,
) -> Vec<SourceOutcome> {
    match &prepared.folder {
        Some(folder) => relocate::move_together(sources, folder, work),
        None => relocate::trash_together(sources, host, work),
    }
}

/// Compare one input with its archive and move it.
fn move_input(
    prepared: &PreparedPostActions,
    archives: &mut [WrittenArchive],
    path: &Path,
    copy: Option<PathBuf>,
    host: &dyn PostActionHost,
    work: &mut Work<'_>,
) -> SourceOutcome {
    let Some(archive) = archives.iter_mut().find(|archive| archive.knows(path)) else {
        return relocate::keep(&Kept::new(
            KeptReason::Incomplete,
            format!("“{}” is not in the archive", shown(path)),
        ));
    };
    let compared = archive.compare(path, work).and_then(|source| {
        // The comparison can take long. The archive must still be there.
        archive.check_unchanged(work)?;
        Ok(source)
    });
    match (compared, copy) {
        (Ok(source), Some(copy)) => relocate::finish_copy(&source, copy, work),
        (Ok(source), None) => act(prepared, &[source], host, work)
            .pop()
            .unwrap_or_else(|| relocate::keep(&Kept::cancelled())),
        (Err(kept), copy) => SourceOutcome::Kept {
            reason: kept.reason,
            detail: kept.detail,
            copy,
            unfinished_copy: kept.unfinished_copy,
        },
    }
}

/// Move every file of an extracted archive. A retry leaves alone what an
/// earlier try moved.
fn move_archive(
    prepared: &PreparedPostActions,
    files: &[Source],
    before: &[SourceReport],
    host: &dyn PostActionHost,
    work: &mut Work<'_>,
) -> Vec<SourceOutcome> {
    let mut outcomes: Vec<Option<SourceOutcome>> = files
        .iter()
        .map(|file| {
            let earlier = before.iter().find(|report| report.path == file.path)?;
            match left_copy(&earlier.outcome) {
                Some(copy) => Some(relocate::finish_copy(file, copy, work)),
                None if !earlier.outcome.kept() => Some(earlier.outcome.clone()),
                None => None,
            }
        })
        .collect();
    let waiting: Vec<Source> = files
        .iter()
        .zip(&outcomes)
        .filter(|(_, outcome)| outcome.is_none())
        .map(|(file, _)| file.clone())
        .collect();
    if !waiting.is_empty() {
        let mut moved = act(prepared, &waiting, host, work).into_iter();
        for outcome in outcomes.iter_mut().filter(|outcome| outcome.is_none()) {
            *outcome = moved.next();
        }
    }
    outcomes
        .into_iter()
        .map(|outcome| outcome.unwrap_or_else(|| relocate::keep(&Kept::cancelled())))
        .collect()
}

/// Keep the files of an archive that are still at their place. An earlier
/// try can have moved some of a set, or left a copy.
fn keep_archive(files: &[Source], before: &[SourceReport], kept: &Kept) -> Vec<SourceOutcome> {
    files
        .iter()
        .map(|file| {
            let earlier = before.iter().find(|report| report.path == file.path);
            match earlier.map(|report| &report.outcome) {
                Some(SourceOutcome::Kept {
                    copy,
                    unfinished_copy,
                    ..
                }) => SourceOutcome::Kept {
                    reason: kept.reason,
                    detail: kept.detail.clone(),
                    copy: copy.clone(),
                    unfinished_copy: unfinished_copy.clone(),
                },
                Some(moved) => moved.clone(),
                None => relocate::keep(kept),
            }
        })
        .collect()
}

fn sources_outcome(sources: &[SourceReport]) -> StepOutcome {
    let kept: Vec<_> = sources
        .iter()
        .filter_map(|source| match &source.outcome {
            SourceOutcome::Kept { reason, detail, .. } => Some((*reason, detail)),
            _ => None,
        })
        .collect();
    let Some((_, detail)) = kept.first() else {
        return StepOutcome::Succeeded;
    };
    if kept
        .iter()
        .any(|(reason, _)| *reason == KeptReason::Cancelled)
    {
        return StepOutcome::Cancelled;
    }
    let count = match (kept.len(), sources.len()) {
        (_, 1) => "it was kept".to_owned(),
        (kept, all) if kept == all => format!("all {all} items were kept"),
        (1, all) => format!("1 of {all} items was kept"),
        (kept, all) => format!("{kept} of {all} items were kept"),
    };
    StepOutcome::Failed {
        reason: format!("{count}: {detail}"),
    }
}
