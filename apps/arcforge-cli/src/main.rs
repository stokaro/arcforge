mod archive_warnings;
mod cli;
mod conversion;
mod create;
mod envelope;
mod filter;
mod interrupt;
mod message_export;
#[cfg(any(target_os = "linux", target_os = "macos"))]
mod midnight_commander;
#[cfg(target_os = "linux")]
mod mount;
mod on_path;
mod open_progress;
mod options;
mod password;
mod portable_cleanup;
mod post_actions;
mod preset;
mod quicklook;
mod recovery;
mod rewrite_review;
mod split_join;
mod work_progress;

use std::collections::BTreeSet;
use std::ffi::{OsStr, OsString};
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::time::Instant;

use arcforge_core::archive::post_action::{PostActionOperation, PreparedPostActions};
use arcforge_core::archive::source::NestedOpenFailure;
use arcforge_core::archive::{
    ArchiveCapability, ArchiveEdits, ArchiveError, ArchiveLimits, ArchiveSnapshot,
    CancellationToken, ChangedInputs, ChangedName, ChecksumCheckError, ChecksumList,
    ChecksumListFile, EntryId, ExtractionLimits, ExtractionOptions, ExtractionPreview,
    ExtractionReport, ExtractionSelection, ExtractionStatus, FileState, FilenamePolicy,
    GuessedName, InputAction, InputFilter, InputLimits, InputPlan, InputRequest, IntegrityMode,
    InventoryError, ItemNote, ListingLimits, ListingRequest, ListingScope, MemoryLimit,
    MetadataAction, MetadataPolicy, MetadataScope, NameChoice, NameProblem, NameState, NewFolders,
    NoteKind, OpenDiagnosis, OpenFailure, OpenRequest, OutputAction, PasswordChange, PlanSummary,
    Publication, RenameTarget, RewriteMetadataPreview, SaveTarget, SavedArchive, StagedFiles,
    StreamLimits, StreamedExtraction, TraversalBudget, archive_properties, builtin_registry,
    check_apple_double, container_listing, diagnose_open, entry_properties, escape_display,
    escape_message, export_entry, export_listing_with_progress, extract_archive_streaming,
    extract_archive_with, guessed_names_text, plan_copy, plan_inputs, plan_move, plan_new_folder,
    plan_rename, preview_archive_rewrite, preview_entry, preview_extraction_with_progress,
    scan_entries_with_progress, supports_zip_removal, write_archive_inventory,
};
use arcforge_core::{
    ArchiveOperation, Command as CoreCommand, CommandResult, diagnostics, execute,
};
use cli::commands::{Command, Export, NamesCommand, Private, Quicklook, Volumes};
use cli::usage::Usage;
use cli::{Request, System, style};
use envelope::{Document, error_output, json_output, tagged_json};
use options::{ArchiveOptions, InnerLayer, Remaining, ZIP_WRITE_LIMITS, sets_zip_limits};
use password::PasswordSource;

fn main() -> ExitCode {
    let started = Instant::now();
    let args: Vec<_> = std::env::args_os().skip(1).collect();
    let mut stdout = io::stdout().lock();
    let output = match cli::read(&args, System::CURRENT) {
        Err(mistake) => mistake.output(),
        Ok(Request::Show(text)) => cli::shown(text),
        Ok(request) => {
            // The Midnight Commander commands handle Ctrl+C themselves, as a
            // cancellation that keeps what was already extracted.
            if !request.is_midnight_commander() {
                interrupt::install(!envelope::json_requested());
            }
            let output = run(request, &mut stdout);
            if style::verbose() {
                envelope::note(&format!(
                    "Finished in {:.1} s.",
                    started.elapsed().as_secs_f64()
                ));
            }
            output
        }
    };
    interrupt::finish();
    // With a failed action after it, the archive work still has its result.
    let result = if matches!(output.code, 0 | post_actions::EXIT_CODE) {
        stdout.write_all(output.text.as_bytes())
    } else if envelope::json_requested() {
        io::stderr().lock().write_all(output.text.as_bytes())
    } else {
        let text = style::Palette::stderr().failure(&output.text);
        io::stderr().lock().write_all(text.as_bytes())
    };
    // A signal that stopped the command ends the process as it would have
    // ended it, so nothing buffered may be left.
    let _ = stdout.flush();
    interrupt::end_if_interrupted();
    if let Err(error) = result {
        if error.kind() == io::ErrorKind::BrokenPipe {
            return ExitCode::from(output.code);
        }
        let failure = envelope::as_json(Output {
            code: 1,
            text: format!("error: output failed: {error}\n"),
        });
        let _ = io::stderr().lock().write_all(failure.text.as_bytes());
        return ExitCode::FAILURE;
    }
    ExitCode::from(output.code)
}

struct Output {
    code: u8,
    text: String,
}

impl Output {
    /// A command that did its work and has nothing to say.
    fn silent() -> Self {
        Self {
            code: 0,
            text: String::new(),
        }
    }

    /// What is left of a confirmation with `--quiet`: the warnings, and what
    /// the actions after the work did when one of them failed.
    fn quiet(self) -> Self {
        self.quiet_but(&["Warning: "])
    }

    /// [`Self::quiet`], with the lines that start with one of `kept`.
    fn quiet_but(mut self, kept: &[&str]) -> Self {
        let failed = match self.code {
            0 => "",
            post_actions::EXIT_CODE => self
                .text
                .find(post_actions::REPORT)
                .map_or("", |start| &self.text[start..]),
            _ => return self,
        };
        let mut text: String = self.text[..self.text.len() - failed.len()]
            .lines()
            .filter(|line| kept.iter().any(|start| line.starts_with(start)))
            .map(|line| format!("{line}\n"))
            .collect();
        text.push_str(failed);
        self.text = text;
        self
    }
}

/// Run what the command line asks for. With JSON requested, a failure is an
/// error document whichever part of the command reported it.
fn run(request: Request, stdout: &mut dyn Write) -> Output {
    envelope::as_json(match request {
        Request::Show(text) => cli::shown(text),
        Request::Private(call) => private(call, stdout),
        Request::Run(cli) => {
            let Some(command) = cli.command else {
                return version(false);
            };
            let confirms = style::quiet() && !envelope::json_requested() && command.confirms();
            let output = dispatch(command, stdout);
            if confirms { output.quiet() } else { output }
        }
    })
}

/// The entry points ArcForge calls itself.
fn private(call: Private, stdout: &mut dyn Write) -> Output {
    #[cfg(not(any(target_os = "linux", target_os = "macos")))]
    let _ = stdout;
    match call {
        Private::EditorSaved(saved) => {
            match arcforge_core::archive::temporary::record_editor_save(
                &saved.file,
                editor_digest(&saved.digest),
                &interrupt::cancellation(),
            ) {
                Ok(_) => Output::silent(),
                Err(error) => archive_error(error, false),
            }
        }
        #[cfg(any(target_os = "linux", target_os = "macos"))]
        Private::McExtract(extract) => midnight_commander::run(extract),
        #[cfg(any(target_os = "linux", target_os = "macos"))]
        Private::McExtfs(callback) => {
            midnight_commander::extfs::callback(&callback.arguments, stdout)
        }
    }
}

fn dispatch(command: Command, stdout: &mut dyn Write) -> Output {
    use ArchiveOperation as Operation;
    let (operation, options) = match command {
        Command::Create(create) => {
            let kept = ["Warning: ", "Skipped: ", "Changed: "];
            return with_result(create::run(*create), &kept, stdout);
        }
        Command::Cleanup(cleanup) => return portable_cleanup::run(*cleanup),
        Command::Split(split) => return split_join::split(split),
        Command::Join(join) => return split_join::join(join),
        Command::Volumes(Volumes::Check(check)) => return recovery::check(&check, stdout),
        Command::Volumes(Volumes::Rebuild(rebuild)) => return recovery::rebuild(rebuild),
        Command::Repair(repair) => return recovery::repair(&repair),
        Command::Preset(command) => return preset::run(command),
        #[cfg(target_os = "linux")]
        Command::Mount(options) => return mount::run(options, stdout),
        #[cfg(not(target_os = "linux"))]
        Command::Mount(_) => unreachable!("the command line has no mount here"),
        Command::Quicklook(Quicklook::Status(report)) => return quicklook::run(report.json.json),
        #[cfg(any(target_os = "linux", target_os = "macos"))]
        Command::Mc(command) => return midnight_commander::manage(command),
        #[cfg(not(any(target_os = "linux", target_os = "macos")))]
        Command::Mc(_) => unreachable!("the command line has no mc here"),
        Command::Formats(formats) if formats.markdown.markdown => {
            return Output {
                code: 0,
                text: arcforge_core::archive::support::render_markdown(),
            };
        }
        Command::Formats(formats) => return report(CoreCommand::Formats, formats.json.json),
        Command::Doctor(doctor) => return self::doctor(doctor.json.json),
        Command::Version(asked) => return version(asked.json.json),
        Command::Commands(commands) => return cli::discovery(commands.json.json),
        Command::Completion(completion) => {
            return cli::shown(cli::script(completion.shell, &cli::tree(System::CURRENT)));
        }
        Command::Help(_) => unreachable!("help is written while the command line is read"),
        Command::List(list) => (Operation::List, options::list(*list)),
        Command::Info(info) => (Operation::Info, options::info(*info)),
        Command::Preview(preview) => (Operation::Preview, options::preview(*preview)),
        Command::Test(test) => (Operation::Test, options::test(*test)),
        Command::Hash(hash) => (Operation::Hash, options::hash(*hash)),
        Command::Inventory(inventory) => (Operation::Inventory, options::inventory(*inventory)),
        Command::Extract(extract) => (Operation::Extract, options::extract(*extract)),
        Command::Convert(convert) => (Operation::Convert, options::convert(*convert)),
        Command::Update(update) => (Operation::Update, options::update(*update)),
        Command::Delete(delete) => (Operation::Delete, options::delete(*delete)),
        Command::Rename(rename) => (Operation::Rename, options::rename(*rename)),
        Command::Move(transfer) => (
            Operation::Move,
            options::transfer(Operation::Move, *transfer),
        ),
        Command::Copy(transfer) => (
            Operation::Copy,
            options::transfer(Operation::Copy, *transfer),
        ),
        Command::Mkdir(mkdir) => (Operation::NewFolder, options::mkdir(*mkdir)),
        Command::Comment(comment) => (Operation::Comment, options::comment(*comment)),
        Command::Password(change) => (Operation::Password, options::password(*change)),
        Command::Names(NamesCommand::Preview(preview)) => {
            (Operation::FilenamePreview, options::names_preview(*preview))
        }
        Command::Names(NamesCommand::ExportProfile(export)) => (
            Operation::FilenameProfile,
            options::names_export_profile(*export),
        ),
        Command::Names(NamesCommand::Convert(convert)) => (
            Operation::ConvertFilenames,
            options::names_convert(*convert),
        ),
        Command::Export(Export::Listing(export)) => {
            (Operation::ExportListing, options::export_listing(*export))
        }
        Command::Export(Export::Entry(export)) => {
            (Operation::ExportEntry, options::export_entry(*export))
        }
        Command::Export(Export::Message(export)) => {
            (Operation::ExportMessage, options::export_message(*export))
        }
    };
    let options = match options {
        Ok(options) => options,
        Err(mistake) => return mistake.output(),
    };
    if let Some(plan) = &options.preset
        && !options.dry_run
        && !options.json
    {
        plan.show();
    }
    let after = options.after.clone();
    if let Err(refused) = options.prepare_post_actions(operation) {
        return refused;
    }
    let output = archive_operation(operation, options, stdout);
    let output = match after {
        Some(after) => after.finish(output),
        None => output,
    };
    // An extraction or an export that left out what it cannot read, or an
    // update that left out what it cannot add, has a result, which belongs on
    // stdout as that of any other.
    match operation {
        Operation::Extract | Operation::ExportMessage => {
            with_result(output, &["Warning: "], stdout)
        }
        Operation::Update | Operation::Convert => {
            with_result(output, &["Warning: ", "Skipped: ", "Changed: "], stdout)
        }
        _ => output,
    }
}

/// `output` of a command that did its work. One that left something out ends
/// with 11, and its report belongs on stdout as that of any other. With
/// `--quiet` the lines that start with one of `kept` are left.
fn with_result(output: Output, kept: &[&str], stdout: &mut dyn Write) -> Output {
    if output.code != integrity::UNVERIFIED {
        return output;
    }
    let text = if style::quiet() && !envelope::json_requested() {
        Output {
            code: post_actions::EXIT_CODE,
            ..output
        }
        .quiet_but(kept)
        .text
    } else {
        output.text
    };
    integrity::emit(stdout, &text, integrity::UNVERIFIED, String::new())
}

fn version(json: bool) -> Output {
    report(CoreCommand::Version, json)
}

/// A report about the program itself.
fn report(command: CoreCommand, json: bool) -> Output {
    let result = execute(command).expect("a report takes no archive");
    if !json {
        return Output {
            code: 0,
            text: format!("{}\n", render_text(result)),
        };
    }
    match serde_json::to_value(&result) {
        Ok(document) => json_output(document),
        Err(error) => Output {
            code: 1,
            text: format!("error: serialization failed: {error}\n"),
        },
    }
}

/// The core's report, and which afc a shell runs.
fn doctor(json: bool) -> Output {
    let programs = on_path::Programs::find(
        std::env::current_exe().ok(),
        &std::env::var_os("PATH").unwrap_or_default(),
    );
    let mut output = report(CoreCommand::Doctor, json);
    if output.code != 0 {
        return output;
    }
    if json {
        let Ok(mut document) = serde_json::from_str::<serde_json::Value>(&output.text) else {
            return output;
        };
        document["data"]["program"] = programs.json();
        return json_output(document);
    }
    output.text.push_str(&programs.text());
    output
}

/// The option that sets the most memory one decoder may take, in place of
/// the memory available when it starts.
pub(crate) const MAX_MEMORY_BYTES: &str = "--max-memory-bytes";

/// Split `--sidecar NAME=PATH` at its first `=`. Both are the platform's
/// own: a name the archive needs on Linux need not be UTF-8, and is given
/// as the bytes it has.
pub(crate) fn split_sidecar(value: &OsStr) -> Option<(OsString, PathBuf)> {
    #[cfg(unix)]
    let (name, path) = {
        use std::os::unix::ffi::OsStrExt as _;
        let bytes = value.as_bytes();
        let at = bytes.iter().position(|&byte| byte == b'=')?;
        (
            OsStr::from_bytes(&bytes[..at]).to_owned(),
            PathBuf::from(OsStr::from_bytes(&bytes[at + 1..])),
        )
    };
    #[cfg(windows)]
    let (name, path) = {
        use std::os::windows::ffi::{OsStrExt as _, OsStringExt as _};
        let wide: Vec<u16> = value.encode_wide().collect();
        let at = wide.iter().position(|&unit| unit == u16::from(b'='))?;
        (
            OsString::from_wide(&wide[..at]),
            PathBuf::from(OsString::from_wide(&wide[at + 1..])),
        )
    };
    (!name.is_empty() && !path.as_os_str().is_empty()).then_some((name, path))
}

/// Plan the inputs of `update`, and save the plan unless it is a dry run.
/// Inputs that cannot be added stop the save unless --skip-problems is given.
fn update_archive(
    snapshot: &ArchiveSnapshot,
    options: &ArchiveOptions,
    filter: Option<&InputFilter>,
    cancel: &CancellationToken,
) -> Output {
    let no_removed = BTreeSet::new();
    let no_folders = NewFolders::new();
    let no_files = StagedFiles::new();
    let no_edits = ArchiveEdits {
        removed: &no_removed,
        renamed: &Default::default(),
        utf8: &Default::default(),
        archive_comment: None,
        new_folders: &no_folders,
        files: &no_files,
    };
    let request = InputRequest {
        sources: &options.sources,
        destination: options
            .destination
            .as_deref()
            .unwrap_or_default()
            .trim_end_matches('/'),
        mode: options.mode,
        filter,
    };
    let plan = match plan_inputs(
        snapshot,
        no_edits,
        &request,
        &InputLimits::from(&options.stream_limits),
        cancel,
    ) {
        Ok(plan) => plan,
        Err(error) => return archive_error(error, options.json),
    };
    let summary = plan.summary();
    let blocked = summary.problems > 0 && !options.skip_problems;
    if options.dry_run && (!options.has_save_target() || blocked || !plan.changes_archive()) {
        return update_plan_output(snapshot, &plan, &summary, None, options.json);
    }
    if blocked {
        if options.json {
            return error_output(
                4,
                serde_json::json!({
                    "error": {"kind": "input_problems", "count": summary.problems},
                    "plan": plan,
                    "summary": summary,
                }),
            );
        }
        let text = format!(
            "{}error: {} of the paths cannot be added as asked; nothing was saved.\n\
             Use --skip-problems to save the other changes, or --dry-run to review the plan.\n",
            plan_text(&plan, &summary, true),
            summary.problems,
        );
        return Output { code: 4, text };
    }
    if !plan.changes_archive() {
        if options.expected_rewrite.is_some() {
            return filename_commands::save_operation_error(
                snapshot,
                ArchiveError::RewriteReviewChanged {
                    stage_warnings: Vec::new(),
                },
                options.json,
            );
        }
        return if options.json {
            json_output(serde_json::json!({
                "kind": "update",
                "data": {"changed": false, "summary": summary},
            }))
        } else {
            Output {
                code: 0,
                text: format!(
                    "Nothing to change; no archive was written. {}\n",
                    summary_text(&summary)
                ),
            }
        };
    }
    if let Some(after) = &options.after
        && let Err(error) = after.add_inputs(&plan)
    {
        return archive_error(error, options.json);
    }
    let mut plan = plan;
    let mut changes = ChangedInputs::default();
    let saved = loop {
        let mut removed = BTreeSet::new();
        let mut files = StagedFiles::new();
        let mut new_folders = NewFolders::new();
        plan.stage(&mut removed, &mut files, &mut new_folders);
        let edits = ArchiveEdits {
            removed: &removed,
            new_folders: &new_folders,
            files: &files,
            ..no_edits
        };
        if options.dry_run {
            return match options.rewrite_preview(snapshot, edits, cancel) {
                Ok(rewrite) => {
                    update_plan_output(snapshot, &plan, &summary, Some(rewrite), options.json)
                }
                Err(error) => {
                    filename_commands::save_operation_error(snapshot, error, options.json)
                }
            };
        }
        let error = match options.save_edits(snapshot, edits, cancel) {
            Ok(saved) => break Some(saved),
            Err(error) => error,
        };
        // A save that the user reviewed is not changed.
        let next = if options.skip_problems && options.expected_rewrite.is_none() {
            plan.after_change(&error, &mut changes, cancel)
        } else {
            Ok(None)
        };
        plan = match next {
            Ok(Some(next)) => next,
            Ok(None) => {
                return filename_commands::save_operation_error(snapshot, error, options.json);
            }
            Err(error) => return archive_error(error, options.json),
        };
        if !plan.changes_archive() {
            break None;
        }
    };
    update_saved(&plan, &changes, saved.as_ref(), options.json)
}

/// What `update` did, with what it could not add or found changed.
fn update_saved(
    plan: &InputPlan,
    changes: &ChangedInputs,
    saved: Option<&SavedArchive>,
    json: bool,
) -> Output {
    let summary = plan.summary();
    let left_out: Vec<_> = plan.left_out().collect();
    let notes: Vec<_> = changes
        .paths()
        .map(|path| ItemNote {
            path: path.to_owned(),
            note: NoteKind::Changed,
        })
        .collect();
    let code = create::exit_code(left_out.is_empty() && notes.is_empty());
    if json {
        let mut data = serde_json::json!({
            "changed": saved.is_some(),
            "summary": summary,
            "left_out": left_out,
            "notes": notes,
        });
        if let Some(saved) = saved {
            data["report"] = serde_json::json!(saved.report);
        }
        return Output {
            code,
            ..json_output(serde_json::json!({"kind": "update", "data": data}))
        };
    }
    let missing = create::left_out_lines(left_out.iter(), notes.iter());
    let Some(saved) = saved else {
        return Output {
            code,
            text: format!(
                "{missing}Nothing to change; no archive was written. {}\n",
                summary_text(&summary)
            ),
        };
    };
    let report = &saved.report;
    let mut text = saved_text(
        format!(
            "Saved {} ({} added, {} replaced, {} deleted, {} folders added).",
            escape_display(&report.destination),
            report.files_added,
            report.files_replaced,
            report.entries_removed,
            report.folders_added + report.folders_created,
        ),
        saved,
    );
    text.push_str(&missing);
    text.push_str(&create::missing_line(
        left_out.len(),
        "The archive was saved",
    ));
    Output { code, text }
}

fn update_plan_output(
    snapshot: &ArchiveSnapshot,
    plan: &InputPlan,
    summary: &PlanSummary,
    rewrite: Option<RewriteMetadataPreview>,
    json: bool,
) -> Output {
    if json {
        return rewrite_review::plan_json(
            "update-plan",
            serde_json::json!({"plan": plan, "summary": summary}),
            rewrite,
        );
    }
    let mut text = plan_text(plan, summary, false);
    write_metadata_policy(&mut text, plan.metadata_policy);
    if let Some(rewrite) = rewrite {
        text.push_str(&rewrite_review::text(snapshot, &rewrite));
    }
    Output { code: 0, text }
}

/// One line per planned item, then the counts. With `problems_only`, only
/// the items that stop the save.
fn plan_text(plan: &InputPlan, summary: &PlanSummary, problems_only: bool) -> String {
    plan_rows(plan, summary, problems_only, true)
}

/// The plan's rows and summary; `zip_metadata` adds what each row's disk
/// metadata becomes in a ZIP record.
fn plan_rows(
    plan: &InputPlan,
    summary: &PlanSummary,
    problems_only: bool,
    zip_metadata: bool,
) -> String {
    use std::fmt::Write as _;

    let mut text = String::new();
    for item in &plan.items {
        let (verb, note) = match &item.action {
            InputAction::Skip { reason } if problems_only && !reason.is_problem() => continue,
            _ if problems_only && !matches!(item.action, InputAction::Skip { .. }) => continue,
            InputAction::Add => (
                "add",
                item.link
                    .as_ref()
                    .map(|link| format!("link to {}", link.target)),
            ),
            InputAction::Replace { .. } => ("replace", None),
            InputAction::Merge => ("merge", None),
            InputAction::Keep { reason } => ("keep", Some(reason.to_string())),
            InputAction::Delete { .. } => ("delete", None),
            InputAction::Skip { reason } => ("skip", Some(reason.to_string())),
        };
        text.push_str(&format!("{verb:<8} {}", escape_display(&item.path)));
        if let Some(note) = note {
            text.push_str(&format!(" ({})", escape_display(&note)));
        }
        if zip_metadata && let Some(metadata) = item.metadata_description() {
            let _ = write!(text, " · {metadata}");
        }
        text.push('\n');
    }
    if !problems_only {
        text.push_str(&summary_text(summary));
        text.push('\n');
        if let Some((count, name)) = plan.composed_names() {
            let names = if count == 1 {
                "1 name is".to_owned()
            } else {
                format!("{count} names are")
            };
            let _ = writeln!(
                text,
                "{names} stored with composed accents, such as “{}”. macOS takes both forms for the same name.",
                escape_display(name)
            );
        }
    }
    text
}

fn rewrite_metadata_output(
    snapshot: &ArchiveSnapshot,
    edits: ArchiveEdits<'_>,
    options: &ArchiveOptions,
    cancel: &CancellationToken,
) -> Output {
    match options.rewrite_preview(snapshot, edits, cancel) {
        Ok(preview) => rewrite_review::output(snapshot, &preview, options.json),
        Err(error) => filename_commands::save_operation_error(snapshot, error, options.json),
    }
}

fn write_metadata_policy(text: &mut String, policy: Option<MetadataPolicy>) {
    use std::fmt::Write as _;

    let Some(policy) = policy else {
        return;
    };
    let mut previous_scope = None;
    for group in policy.groups {
        let scope = match group.scope {
            MetadataScope::DiskInputs => "disk inputs",
            MetadataScope::RetainedEntries => "retained ZIP records",
            MetadataScope::ReplacedEntries => "replaced ZIP records",
            MetadataScope::ConvertedEntries => "converted ZIP records",
            MetadataScope::ExtractionOutputs => "extraction outputs",
        };
        if previous_scope != Some(group.scope) {
            let _ = writeln!(text, "Metadata for {scope}");
            previous_scope = Some(group.scope);
        }
        for rule in group.rules {
            let action = match rule.action {
                MetadataAction::Preserve => "Preserve",
                MetadataAction::Transform => "Transform",
                MetadataAction::Drop => "Drop",
                MetadataAction::Unsupported => "Unsupported",
            };
            let _ = writeln!(text, "  {action} · {}", rule.description);
        }
    }
}

fn summary_text(summary: &PlanSummary) -> String {
    let mut text = format!(
        "{} to add, {} to replace, {} to delete, {} kept, {} skipped",
        summary.added, summary.replaced, summary.deleted, summary.kept, summary.skipped
    );
    if summary.problems > 0 {
        text.push_str(&format!(" ({} cannot be added)", summary.problems));
    }
    text.push('.');
    text
}

/// Read and check the checksum list of `hash --check` before the archive
/// opens. The list is read a line at a time, so it can be of any length;
/// the file stays open, and the check reads it twice more.
fn read_checksum_file(
    path: &Path,
    cancel: &CancellationToken,
    json: bool,
) -> Result<ChecksumList<ChecksumListFile>, Output> {
    let file = std::fs::File::open(path)
        .map_err(|error| usage_error(&format!("could not read --check: {error}")))?;
    ChecksumList::from_file(file, cancel).map_err(|error| match error {
        ChecksumCheckError::List(error) => {
            usage_error(&format!("--check {}: {error}", path.display()))
        }
        ChecksumCheckError::Archive(error) => archive_error(error, json),
    })
}

fn archive_operation(
    operation: ArchiveOperation,
    mut options: ArchiveOptions,
    stdout: &mut dyn Write,
) -> Output {
    let cancel = interrupt::cancellation();
    let mut checksums = match options.checksums.take() {
        Some(path) => match read_checksum_file(&path, &cancel, options.json) {
            Ok(list) => Some((path, list)),
            Err(output) => return output,
        },
        None => None,
    };
    if operation == ArchiveOperation::Extract {
        match streamed_extraction(&options, &cancel) {
            Ok(output) => {
                archive_warnings::unused_files(archive_warnings::given_files(operation, &options));
                return output;
            }
            Err(since) => options.since = since,
        }
    }
    let automatic = FilenamePolicy::default();
    let opening_policy = if operation == ArchiveOperation::FilenamePreview {
        &automatic
    } else {
        &options.policy
    };
    let mut snapshot = if options.scan_entries {
        let progress = open_progress::TerminalProgress::new();
        let scanned = scan_entries_with_progress(
            &options.path,
            opening_policy,
            &options.limits,
            &cancel,
            progress.sink(),
        );
        progress.clear();
        match scanned {
            Ok(snapshot) => snapshot,
            Err(error) => return archive_error(error, options.json),
        }
    } else {
        match open_with_password(operation, &options, opening_policy, &cancel) {
            Ok(snapshot) => snapshot,
            Err(output) => return output,
        }
    };
    options.charge_open(&snapshot);
    if style::verbose() {
        let capabilities = snapshot.capabilities();
        envelope::note(&format!(
            "Opened {} as {} with {}.",
            escape_display(&snapshot.source),
            capabilities.format.label,
            capabilities.provider
        ));
    }
    if options
        .metadata_revision
        .as_ref()
        .is_some_and(|expected| expected != &snapshot.metadata_revision)
    {
        return archive_error(ArchiveError::SourceChanged, options.json);
    }
    if let Some(path) = options.filename_profile.as_deref() {
        let policy = match arcforge_core::archive::load_filename_profile(path, &snapshot, &cancel) {
            Ok(policy) => policy,
            Err(error) => return filename_commands::profile_error(error, options.json),
        };
        if operation == ArchiveOperation::FilenamePreview {
            options.policy = policy;
        } else {
            let progress = open_progress::TerminalProgress::new();
            let read = arcforge_core::archive::reinterpret_with_progress(
                &snapshot,
                &policy,
                &cancel,
                progress.sink(),
            );
            progress.clear();
            snapshot = match read {
                Ok(snapshot) => snapshot,
                Err(error) => return archive_error(error, options.json),
            };
        }
    }
    if let Some(capability) = operation.capability()
        && let Err(error) = snapshot.require(capability)
    {
        return archive_error(error, options.json);
    }
    let mut affected = None;
    if operation != ArchiveOperation::Update
        && let Some(program) = &options.filter.program
    {
        let found = match filter::Affected::find(program, &snapshot, &cancel) {
            Ok(found) => found,
            Err(error) => return archive_error(error, options.json),
        };
        if options.filter.list {
            return found.list(&snapshot, options.json, options.csv, stdout);
        }
        if let Some(note) = found.undecided_note() {
            envelope::note(&note);
        }
        if operation == ArchiveOperation::List {
            snapshot
                .entries
                .retain(|entry| found.entries.contains(&entry.id));
        } else if found.entries.is_empty() {
            return filter::nothing_taken(operation.name(), options.json);
        } else {
            options.entries = found.entries.iter().copied().collect();
        }
        affected = Some(found);
    }
    let warnings = archive_warnings::of(operation, &options, &snapshot);
    let given = archive_warnings::given_files(operation, &options);
    let output = match operation {
        ArchiveOperation::FilenamePreview => {
            filename_commands::preview(snapshot, &options, &cancel)
        }
        ArchiveOperation::FilenameProfile => {
            filename_commands::export_profile(&snapshot, &options, &cancel)
        }
        ArchiveOperation::ConvertFilenames => {
            filename_commands::convert(&snapshot, &options, &cancel)
        }
        ArchiveOperation::Convert => conversion::run(&snapshot, &options, &cancel, stdout),
        ArchiveOperation::Inventory => {
            match write_archive_inventory(&snapshot, &options.limits, &cancel, stdout) {
                Ok(()) => Output {
                    code: 0,
                    text: String::new(),
                },
                Err(InventoryError::Archive(error)) => archive_error(error, true),
                Err(InventoryError::Output(error)) => Output {
                    code: 1,
                    text: format!(
                        "error: inventory output failed: {}\n",
                        escape_display(&error.to_string())
                    ),
                },
            }
        }
        ArchiveOperation::ExportEntry => {
            let view_revision = options
                .view_revision
                .as_deref()
                .expect("required for entry export");
            let destination = options
                .output
                .as_deref()
                .expect("required for entry export");
            let mut warnings = Vec::new();
            match export_entry(
                &snapshot,
                options.entries[0],
                view_revision,
                destination,
                &options.stream_limits,
                &cancel,
                &mut warnings,
            ) {
                Ok(entry) if !options.json => {
                    let name = snapshot.entry(entry.entry_id).map_or_else(
                        || format!("entry {}", entry.entry_id),
                        |entry| format!("“{}”", entry.name.shown()),
                    );
                    let mut text = format!(
                        "Wrote {name} to {} ({} bytes).",
                        escape_display(&destination.to_string_lossy()),
                        entry.bytes_written
                    );
                    if entry.crc32_verified {
                        text.push_str(" Data verified.");
                    }
                    text.push('\n');
                    text.push_str(&warning_lines(&warnings));
                    Output { code: 0, text }
                }
                Ok(entry) => Output {
                    code: 0,
                    text: envelope::json_line(
                        "export-entry",
                        serde_json::json!({
                            "entry_id":entry.entry_id,"view_revision":view_revision,
                            "bytes_written":entry.bytes_written,"crc32_verified":entry.crc32_verified,
                            "warnings":warnings
                        }),
                    ),
                },
                Err(error) => archive_error_with_warnings(error, options.json, &warnings),
            }
        }
        ArchiveOperation::ExportMessage => {
            let selection = selection(&mut options, affected.is_some());
            message_export::run(&snapshot, &selection, &options, &cancel)
        }
        ArchiveOperation::List if options.csv => {
            listing_csv::output(listing_csv::write_listing(&snapshot, stdout))
        }
        ArchiveOperation::List if options.container => {
            tagged_json("container", container_listing(&snapshot))
        }
        ArchiveOperation::List if options.json => {
            let entries = std::mem::take(&mut snapshot.entries);
            let fields = match serde_json::to_value(&snapshot) {
                Ok(serde_json::Value::Object(fields)) => fields,
                _ => unreachable!("a snapshot serializes to an object"),
            };
            stream_json(
                &Document::new(
                    "list",
                    WithMember {
                        fields,
                        key: "entries",
                        value: &entries,
                    },
                ),
                stdout,
            )
        }
        ArchiveOperation::List => {
            // ZIP lists its method number; another provider, its codec,
            // or a dash where an entry has none.
            let zip = snapshot.capabilities().provider.starts_with("zip");
            let filter = affected
                .as_ref()
                .map(|affected| format!("Filter: {}\n", affected.summary()))
                .unwrap_or_default();
            let mut text = format!(
                "Snapshot: {}\nMetadata revision: {}\n{filter}ID\tSize\tPacked\tMethod\tName status\tName\n",
                snapshot.id, snapshot.metadata_revision
            );
            for entry in &snapshot.entries {
                use std::fmt::Write;
                let _ = writeln!(
                    text,
                    "{}\t{}\t{}\t{}\t{:?}\t{}",
                    entry.id,
                    entry
                        .recorded_size()
                        .map_or_else(|| "?".into(), |size| size.to_string()),
                    entry
                        .recorded_packed_size()
                        .map_or_else(|| "?".into(), |size| size.to_string()),
                    match entry.container.codec.as_deref() {
                        _ if zip => entry.compression_method.to_string(),
                        Some(codec) => codec.to_owned(),
                        None => "-".into(),
                    },
                    entry.name.state,
                    entry.name.shown()
                );
                if let Some(candidate) = entry.name.selected_candidate {
                    let _ = writeln!(text, "  Selected name evidence: {candidate}");
                }
                if matches!(entry.name.state, NameState::Conflict | NameState::Invalid) {
                    for candidate in &entry.name.candidates {
                        let _ = writeln!(
                            text,
                            "  Name candidate {}={}: {}",
                            entry.id,
                            candidate.id,
                            escape_display(&candidate.display)
                        );
                    }
                }
            }
            Output { code: 0, text }
        }
        ArchiveOperation::ExportListing => {
            let mut request = ListingRequest::all(&snapshot);
            if !options.entries.is_empty() {
                request.scope = ListingScope::Selection;
                request.entry_ids = options.entries;
            }
            // The user ran the command: the export has no entry, size or
            // time limit unless a script sets one, and then it gets what
            // the open left of the read and time limits.
            let limits = ListingLimits {
                max_entries: usize::try_from(options.limits.max_entries).unwrap_or(usize::MAX),
                max_read_bytes: options.limits.max_read_bytes,
                operation_timeout: options.limits.operation_timeout,
                ..ListingLimits::user_started()
            };
            let progress = work_progress::WorkLine::new("Exporting the listing");
            let exported = export_listing_with_progress(
                &snapshot,
                &request,
                options.format,
                options.output.as_deref().expect("validated listing path"),
                &limits,
                &cancel,
                progress.sink(),
            );
            progress.clear();
            match exported {
                Ok(report) if options.json => {
                    json_output(serde_json::json!({"kind":"export-listing","data":report}))
                }
                Ok(report) => Output {
                    code: 0,
                    text: format!(
                        "Exported {} records ({} bytes; {} scope). Payload integrity was not tested.\n",
                        report.records,
                        report.bytes_written,
                        report.scope.as_str()
                    ),
                },
                Err(error) => archive_error(error, options.json),
            }
        }
        ArchiveOperation::Info => {
            let capabilities = snapshot.capabilities();
            let format = &capabilities.format;
            let selected: BTreeSet<_> = options.entries.iter().copied().collect();
            // The selected entries' AppleDouble files, and those that
            // describe them, are read so that their properties say what
            // they hold. Without --entry nothing is read, so a listing of a
            // large archive stays quick.
            if !selected.is_empty() && snapshot.has_apple_double() {
                let members = selected.iter().flat_map(|&id| {
                    std::iter::once(id).chain(snapshot.apple_double_describing(id).iter().copied())
                });
                let progress = work_progress::WorkLine::new("Reading macOS metadata");
                let checked = check_apple_double(
                    &snapshot,
                    members.collect::<Vec<_>>(),
                    &options.stream_limits,
                    &cancel,
                    progress.sink(),
                );
                progress.clear();
                if let Err(error) = checked {
                    return archive_error(error, options.json);
                }
            }
            let properties =
                match archive_properties(&snapshot, &BTreeSet::new(), &selected, &cancel) {
                    Ok(value) => value,
                    Err(error) => return archive_error(error, options.json),
                };
            let entries: Vec<_> = snapshot
                .entries
                .iter()
                .filter(|entry| selected.is_empty() || selected.contains(&entry.id))
                .map(|entry| entry_properties(&snapshot, entry))
                .collect();
            let provisional = snapshot
                .entries
                .iter()
                .filter(|entry| entry.name.state == NameState::Provisional)
                .count();
            let unresolved = snapshot
                .entries
                .iter()
                .filter(|entry| {
                    matches!(entry.name.state, NameState::Conflict | NameState::Invalid)
                })
                .count();
            let encrypted = snapshot
                .entries
                .iter()
                .filter(|entry| entry.encrypted)
                .count();
            // A format that records no size, such as gzip, has no total;
            // it is never shown as 0.
            let uncompressed = snapshot
                .entries
                .iter()
                .all(|entry| entry.recorded_size().is_some())
                .then_some(snapshot.uncompressed_size);
            // Whether the desktop app offers Direct Mode for the archive
            // (#102), from the same rules.
            let direct_mode = snapshot.direct_mode();
            // Read-only means no edit can be staged, whether or not the
            // format can be created.
            let editable = format.operations.iter().any(|operation| {
                matches!(
                    operation,
                    ArchiveCapability::Delete
                        | ArchiveCapability::Rename
                        | ArchiveCapability::EditComment
                        | ArchiveCapability::NewFolder
                        | ArchiveCapability::AddFiles
                        | ArchiveCapability::CopyEntries
                        | ArchiveCapability::ChangePassword
                )
            });
            if options.json {
                let serde_json::Value::Object(fields) = serde_json::json!({
                    "snapshot_id":snapshot.id,"metadata_revision":snapshot.metadata_revision,"source":snapshot.source,"format":format.id,
                    "entry_count":snapshot.entries.len(),"compressed_size":snapshot.compressed_size,"uncompressed_size":uncompressed,
                    "provisional_names":provisional,"conflicting_or_invalid_names":unresolved,"encrypted_entries":encrypted,
                    "comment_hex":snapshot.comment_hex,"warnings":snapshot.warnings,"filename_policy":snapshot.policy,"providers":diagnostics().providers,
                    "capabilities":capabilities,
                    "location":snapshot.location,"nesting_path":snapshot.nesting_path(" › "),
                    "classic_zip_delete_copy":supports_zip_removal(&snapshot),
                    "direct_mode":direct_mode,
                    "properties":properties,
                }) else {
                    unreachable!("an object literal");
                };
                stream_json(
                    &Document::new(
                        "info",
                        WithMember {
                            fields,
                            key: "entry_properties",
                            value: &entries,
                        },
                    ),
                    stdout,
                )
            } else {
                Output {
                    code: 0,
                    text: format!(
                        "Archive: {}\n{}Snapshot: {}\nMetadata revision: {}\nFormat: {}\nProvider: {}\nOperations: {}\nEntries: {}\nUncompressed bytes: {}\nCompressed entry bytes: {}\nProvisional names: {provisional}\nConflicting or invalid names: {unresolved}\nEncrypted entries: {encrypted}\nSelected records: {}\nSelected original bytes: {}\nVolumes: {}\nHeader encryption: {}\nPayload integrity: not verified\nRead-only: {}\nDirect Mode: {}\n",
                        escape_display(&snapshot.source),
                        location_lines(&snapshot),
                        snapshot.id,
                        snapshot.metadata_revision,
                        format.label,
                        capabilities.provider,
                        format
                            .operations
                            .iter()
                            .copied()
                            .map(ArchiveCapability::name)
                            .collect::<Vec<_>>()
                            .join(", "),
                        snapshot.entries.len(),
                        uncompressed.map_or_else(|| "Unknown".into(), |bytes| bytes.to_string()),
                        snapshot.compressed_size,
                        properties.selection.records,
                        properties.selection.original_bytes,
                        properties
                            .volume_count
                            .map_or_else(|| "Unknown".into(), |count| count.to_string()),
                        properties
                            .header_encrypted
                            .map_or_else(|| "Unknown".into(), |encrypted| encrypted.to_string()),
                        match &capabilities.read_only {
                            Some(reason) => format!("yes: {}", escape_display(reason)),
                            None if editable => "no".into(),
                            None => "yes".into(),
                        },
                        match &direct_mode.reason {
                            Some(reason) => format!("not available: {}", escape_display(reason)),
                            None => "available".into(),
                        },
                    ) + &properties
                        .format_details
                        .iter()
                        .map(|detail| {
                            format!("{}: {}\n", detail.label, escape_display(&detail.value))
                        })
                        .collect::<String>()
                        + &entries
                            .iter()
                            .filter_map(apple_double_text)
                            .collect::<String>(),
                }
            }
        }
        ArchiveOperation::Preview => preview_output(
            &snapshot,
            options.entries[0],
            &options.limits,
            &cancel,
            options.json,
        ),
        ArchiveOperation::Hash if checksums.is_some() => integrity::check(
            &snapshot,
            checksums.as_mut().expect("a list was read"),
            options.remaining,
            &cancel,
            options.json,
            stdout,
        ),
        ArchiveOperation::Test | ArchiveOperation::Hash => integrity::report(
            &snapshot,
            &options.entries.into_iter().collect(),
            if operation == ArchiveOperation::Test {
                IntegrityMode::Test
            } else {
                IntegrityMode::Sha256
            },
            options.expected_sha256.as_deref(),
            options.remaining,
            &cancel,
            options.json,
            stdout,
        ),
        ArchiveOperation::Extract => {
            options.extraction.selected_by_rule = affected.is_some();
            options.extraction.check_password = true;
            let selection = selection(&mut options, affected.is_some());
            let destination = options
                .output
                .as_deref()
                .expect("validated output directory");
            let limits = ExtractionLimits {
                stream: options.stream_limits.clone(),
                ..ExtractionLimits::default()
            };
            if let Some(after) = &options.after
                && let Err(refused) = after.prepare(|plan, host| {
                    PreparedPostActions::for_extraction(plan, &snapshot, destination, host)
                })
            {
                return refused;
            }
            if options.dry_run {
                extraction_preview_output(
                    &snapshot,
                    &selection,
                    destination,
                    (&options.extraction, &limits),
                    &cancel,
                    options.json,
                    options.preset.as_ref(),
                )
            } else {
                extraction_output(
                    &snapshot,
                    &selection,
                    destination,
                    (&options.extraction, &limits),
                    &cancel,
                    (options.json, options.after.as_deref()),
                    options.preset.as_ref(),
                )
            }
        }
        ArchiveOperation::Delete => {
            let removed: BTreeSet<EntryId> = options.entries.iter().copied().collect();
            let edits = ArchiveEdits {
                removed: &removed,
                renamed: &Default::default(),
                utf8: &Default::default(),
                archive_comment: None,
                new_folders: &NewFolders::new(),
                files: &arcforge_core::archive::NO_STAGED_FILES,
            };
            if options.dry_run {
                return rewrite_metadata_output(&snapshot, edits, &options, &cancel);
            }
            let result = options.save_edits(&snapshot, edits, &cancel);
            match result {
                Ok(saved) if options.json => {
                    json_output(serde_json::json!({"kind":"delete","data":saved.report}))
                }
                Ok(saved) => Output {
                    code: 0,
                    text: saved_text(
                        format!(
                            "Saved {} ({} removed, {} retained).",
                            escape_display(&saved.report.destination),
                            saved.report.entries_removed,
                            saved.report.entries_retained,
                        ),
                        &saved,
                    ),
                },
                Err(error) => save_error(error, options.json),
            }
        }
        ArchiveOperation::Rename => {
            let target = options.folders.first().map_or_else(
                || RenameTarget::Entry(options.entries[0]),
                |folder| RenameTarget::Folder(folder),
            );
            let removed = BTreeSet::new();
            let renamed = match plan_rename(
                &snapshot,
                &removed,
                target,
                options.name.as_deref().expect("validated basename"),
                &cancel,
            ) {
                Ok(renamed) => renamed,
                Err(error) => {
                    return filename_commands::save_operation_error(&snapshot, error, options.json);
                }
            };
            let edits = ArchiveEdits {
                removed: &removed,
                renamed: &renamed,
                utf8: &Default::default(),
                archive_comment: None,
                new_folders: &NewFolders::new(),
                files: &arcforge_core::archive::NO_STAGED_FILES,
            };
            if options.dry_run {
                return rewrite_metadata_output(&snapshot, edits, &options, &cancel);
            }
            let result = options.save_edits(&snapshot, edits, &cancel);
            match result {
                Ok(saved) if options.json => {
                    json_output(serde_json::json!({"kind":"rename","data":saved.report}))
                }
                Ok(saved) => Output {
                    code: 0,
                    text: saved_text(
                        format!(
                            "Saved {} ({} renamed).",
                            escape_display(&saved.report.destination),
                            saved.report.entries_renamed,
                        ),
                        &saved,
                    ),
                },
                Err(error) => {
                    filename_commands::save_operation_error(&snapshot, error, options.json)
                }
            }
        }
        ArchiveOperation::Move => {
            let targets = options
                .entries
                .iter()
                .map(|id| RenameTarget::Entry(*id))
                .chain(
                    options
                        .folders
                        .iter()
                        .map(|folder| RenameTarget::Folder(folder)),
                )
                .collect::<Vec<_>>();
            let removed = BTreeSet::new();
            let no_edits = ArchiveEdits {
                removed: &removed,
                renamed: &Default::default(),
                utf8: &Default::default(),
                archive_comment: None,
                new_folders: &NewFolders::new(),
                files: &arcforge_core::archive::NO_STAGED_FILES,
            };
            let plan = match plan_move(
                &snapshot,
                no_edits,
                &targets,
                options
                    .destination
                    .as_deref()
                    .expect("validated destination"),
                &cancel,
            ) {
                Ok(plan) => plan,
                Err(error) => {
                    return filename_commands::save_operation_error(&snapshot, error, options.json);
                }
            };
            let edits = ArchiveEdits {
                renamed: &plan.renamed,
                ..no_edits
            };
            if options.dry_run {
                return rewrite_metadata_output(&snapshot, edits, &options, &cancel);
            }
            let result = options.save_edits(&snapshot, edits, &cancel);
            match result {
                Ok(saved) if options.json => {
                    json_output(serde_json::json!({"kind":"move","data":saved.report}))
                }
                Ok(saved) => Output {
                    code: 0,
                    text: saved_text(
                        format!(
                            "Saved {} ({} moved).",
                            escape_display(&saved.report.destination),
                            saved.report.entries_renamed,
                        ),
                        &saved,
                    ),
                },
                Err(error) => {
                    filename_commands::save_operation_error(&snapshot, error, options.json)
                }
            }
        }
        ArchiveOperation::Copy => copy_entries(&snapshot, &options, &cancel),
        ArchiveOperation::Update => {
            let filter = std::mem::take(&mut options.filter).into_input();
            update_archive(&snapshot, &options, filter.as_ref(), &cancel)
        }
        ArchiveOperation::NewFolder => {
            let removed = BTreeSet::new();
            let no_folders = NewFolders::new();
            let no_edits = ArchiveEdits {
                removed: &removed,
                renamed: &Default::default(),
                utf8: &Default::default(),
                archive_comment: None,
                new_folders: &no_folders,
                files: &arcforge_core::archive::NO_STAGED_FILES,
            };
            let folder = match plan_new_folder(
                &snapshot,
                no_edits,
                options.destination.as_deref().unwrap_or_default(),
                options.name.as_deref().expect("validated name"),
                &cancel,
            ) {
                Ok(folder) => folder,
                Err(error) => {
                    return filename_commands::save_operation_error(&snapshot, error, options.json);
                }
            };
            let edits = ArchiveEdits {
                new_folders: &NewFolders::from([folder]),
                ..no_edits
            };
            if options.dry_run {
                return rewrite_metadata_output(&snapshot, edits, &options, &cancel);
            }
            let result = options.save_edits(&snapshot, edits, &cancel);
            match result {
                Ok(saved) if options.json => {
                    json_output(serde_json::json!({"kind":"mkdir","data":saved.report}))
                }
                Ok(saved) => Output {
                    code: 0,
                    text: saved_text(
                        format!(
                            "Saved {} ({} folder added).",
                            escape_display(&saved.report.destination),
                            saved.report.folders_created,
                        ),
                        &saved,
                    ),
                },
                Err(error) => {
                    filename_commands::save_operation_error(&snapshot, error, options.json)
                }
            }
        }
        ArchiveOperation::Comment => {
            let comment = options
                .archive_comment
                .as_deref()
                .expect("validated comment");
            let edits = ArchiveEdits {
                removed: &BTreeSet::new(),
                renamed: &Default::default(),
                utf8: &Default::default(),
                archive_comment: Some(comment),
                new_folders: &NewFolders::new(),
                files: &arcforge_core::archive::NO_STAGED_FILES,
            };
            if options.dry_run {
                return rewrite_metadata_output(&snapshot, edits, &options, &cancel);
            }
            let result = options.save_edits(&snapshot, edits, &cancel);
            match result {
                Ok(saved) if options.json => {
                    json_output(serde_json::json!({"kind":"comment","data":saved.report}))
                }
                Ok(saved) => Output {
                    code: 0,
                    text: saved_text(
                        format!(
                            "Saved {} (archive comment {}).",
                            escape_display(&saved.report.destination),
                            if !saved.report.archive_comment_changed {
                                "unchanged"
                            } else if comment.is_empty() {
                                "removed"
                            } else {
                                "replaced"
                            },
                        ),
                        &saved,
                    ),
                },
                Err(error) => {
                    filename_commands::save_operation_error(&snapshot, error, options.json)
                }
            }
        }
        ArchiveOperation::Password => change_password(&snapshot, &options, &cancel),
        ArchiveOperation::Create | ArchiveOperation::PortableCleanup => {
            unreachable!("{} has its own path", operation.name())
        }
    };
    let output = archive_warnings::after(output, &warnings, stdout);
    archive_warnings::unused_files(given);
    output
}

/// Save the archive with a new password for every file, or without one.
fn change_password(
    snapshot: &ArchiveSnapshot,
    options: &ArchiveOptions,
    cancel: &CancellationToken,
) -> Output {
    let new_password = options.new_password.expect("validated new password");
    if options.encrypt_names.is_some() && snapshot.capabilities().format.id != "7z" {
        return usage_error(
            "the password command changes filename encryption only for 7z archives",
        );
    }
    let change = match new_password.read() {
        Ok(Some(change)) => change,
        Ok(None) => {
            return Output {
                code: 4,
                text: "error: no password was given; nothing was saved.\n".into(),
            };
        }
        Err(error) => return usage_error(&error),
    };
    let change = match (change, options.encrypt_names) {
        (PasswordChange::Set(password), Some(encrypt_names)) => PasswordChange::SetWithNames {
            password,
            encrypt_names,
        },
        (change, _) => change,
    };
    let files = StagedFiles {
        password: Some(change),
        ..StagedFiles::new()
    };
    let edits = ArchiveEdits {
        removed: &BTreeSet::new(),
        renamed: &Default::default(),
        utf8: &Default::default(),
        archive_comment: None,
        new_folders: &NewFolders::new(),
        files: &files,
    };
    if options.dry_run {
        return rewrite_metadata_output(snapshot, edits, options, cancel);
    }
    match options.save_edits(snapshot, edits, cancel) {
        Ok(saved) if options.json => {
            json_output(serde_json::json!({"kind":"password","data":saved.report}))
        }
        Ok(saved) => Output {
            code: 0,
            text: saved_text(
                format!("Saved {}.", escape_display(&saved.report.destination)),
                &saved,
            ),
        },
        Err(error) => filename_commands::save_operation_error(snapshot, error, options.json),
    }
}

fn preview_output(
    snapshot: &ArchiveSnapshot,
    entry: u64,
    limits: &ArchiveLimits,
    cancel: &CancellationToken,
    json: bool,
) -> Output {
    match preview_entry(snapshot, entry, limits, cancel) {
        Ok(preview) if json => json_output(
            serde_json::json!({"kind":"preview","data":{"snapshot_id":snapshot.id,"metadata_revision":snapshot.metadata_revision,"preview":preview}}),
        ),
        Ok(preview) => {
            let rendered = if let Some(text) = preview.text {
                text.split('\n')
                    .map(escape_display)
                    .collect::<Vec<_>>()
                    .join("\n")
            } else {
                format!("Hex: {}", preview.data_hex)
            };
            Output {
                code: 0,
                text: format!(
                    "Snapshot: {}\nMetadata revision: {}\nEntry: {entry}\nBytes: {}\nData verified: {}\n{rendered}\n",
                    snapshot.id,
                    snapshot.metadata_revision,
                    preview.bytes.len(),
                    preview.crc32_verified
                ),
            }
        }
        Err(error) => archive_error(error, json),
    }
}

/// The step an extraction or its review shows on a progress line: only
/// reading the AppleDouble members first, which writes nothing and can take
/// long in a solid archive.
fn metadata_step(
    sample: &arcforge_core::archive::ExtractionProgress,
) -> Option<arcforge_core::archive::WorkProgress> {
    (sample.phase == arcforge_core::archive::ExtractionPhase::ReadingMetadata).then(|| {
        arcforge_core::archive::WorkProgress::step(
            arcforge_core::archive::WorkPhase::Entries,
            sample.completed_entries,
            sample.total_entries,
            sample.bytes_written,
        )
    })
}

/// Show [`metadata_step`] on `line`, and clear it when another phase starts.
fn show_metadata_step(
    line: &work_progress::WorkLine,
) -> impl FnMut(arcforge_core::archive::ExtractionProgress) + '_ {
    move |sample| match metadata_step(&sample) {
        Some(step) => line.sink().report(step),
        None => line.clear(),
    }
}

/// Extract a whole TAR, raw or compressed, into a new folder as it is
/// read, without opening it first (#871): a compressed TAR is decoded once.
/// `None` when the command needs the opened archive: a selection, a filter,
/// `--inner`, a review, a layout or placement that plans every entry, an
/// expected revision, a filename profile, a password, a script's read or
/// time budget, or actions after the extraction. An archive that streaming
/// does not take, or that fails before anything is written, is opened as
/// usual, which also gives the open's own diagnosis. That open gets the state that
/// the file had before the attempt: when it changed since, it is not damaged.
fn streamed_extraction(
    options: &ArchiveOptions,
    cancel: &CancellationToken,
) -> Result<Output, Option<FileState>> {
    let destination = options.output.as_deref().ok_or(None)?;
    let needs_index = options.scan_entries
        || options.dry_run
        || !options.entries.is_empty()
        || options.filter.program.is_some()
        || options.filter.list
        || !options.inner.is_empty()
        || options.after.is_some()
        || options.metadata_revision.is_some()
        || options.filename_profile.is_some()
        || options.password != PasswordSource::None
        || options.budget.time.is_some()
        || options.budget.read_bytes.is_some();
    if needs_index {
        return Err(None);
    }
    let since = FileState::of(&options.path).ok();
    let budget =
        options
            .budget
            .traversal(&options.limits, options.traversal_limits.clone(), cancel);
    let mut request = OpenRequest::new(&options.policy, &options.limits, &budget);
    request.since = since;
    request.open_as = options.open_as.as_deref();
    request.sidecars = Some(options.beside());
    let limits = ExtractionLimits {
        stream: options.stream_limits.clone(),
        ..ExtractionLimits::default()
    };
    let streamed = extract_archive_streaming(
        &options.path,
        &request,
        destination,
        &options.extraction,
        &limits,
        cancel,
        &mut |_| {},
    );
    let Ok(StreamedExtraction::Extracted(streamed)) = streamed else {
        return Err(request.since);
    };
    if style::verbose() {
        envelope::note(&format!(
            "Extracted {} as it was read, without opening it first.",
            escape_display(&options.path.to_string_lossy())
        ));
    }
    Ok(extraction_report_output(
        &streamed.snapshot_id,
        &streamed.metadata_revision,
        streamed.report,
        options.json,
        options.preset.as_ref(),
    ))
}

/// The entries to extract: what a filter took, those given by ID, or all.
fn selection(options: &mut ArchiveOptions, filtered: bool) -> ExtractionSelection {
    let entries = std::mem::take(&mut options.entries);
    if entries.is_empty() {
        ExtractionSelection::All
    } else if filtered {
        // A folder the filter takes came with what it contains.
        ExtractionSelection::ExactEntries(entries)
    } else {
        ExtractionSelection::Entries(entries)
    }
}

fn extraction_output(
    snapshot: &ArchiveSnapshot,
    selection: &ExtractionSelection,
    destination: &Path,
    (options, limits): (&ExtractionOptions, &ExtractionLimits),
    cancel: &CancellationToken,
    (json, after): (bool, Option<&post_actions::Actions>),
    plan: Option<&preset::Plan>,
) -> Output {
    let line = work_progress::WorkLine::counting("Reading macOS metadata", "._ files");
    let extracted = extract_archive_with(
        snapshot,
        selection,
        destination,
        options,
        limits,
        cancel,
        &mut show_metadata_step(&line),
    );
    drop(line);
    match extracted {
        Ok(report) => {
            if let Some(after) = after {
                after.extracted(snapshot, &report);
            }
            extraction_report_output(
                &snapshot.id,
                &snapshot.metadata_revision,
                report,
                json,
                plan,
            )
        }
        Err(error) => {
            let hint = matches!(
                error,
                ArchiveError::UnsafeEntryPath { .. } | ArchiveError::PathCollision { .. }
            )
            .then(|| names_hint(snapshot, selection, destination, (options, limits), cancel))
            .flatten()
            .filter(|_| !json);
            let mut output = filename_commands::operation_error(snapshot, error, json);
            output.text.push_str(hint.as_deref().unwrap_or_default());
            output
        }
    }
}

fn extraction_preview_output(
    snapshot: &ArchiveSnapshot,
    selection: &ExtractionSelection,
    destination: &Path,
    (options, limits): (&ExtractionOptions, &ExtractionLimits),
    cancel: &CancellationToken,
    json: bool,
    plan: Option<&preset::Plan>,
) -> Output {
    let line = work_progress::WorkLine::counting("Reading macOS metadata", "._ files");
    let previewed = preview_extraction_with_progress(
        snapshot,
        selection,
        destination,
        options,
        limits,
        cancel,
        &mut show_metadata_step(&line),
    );
    drop(line);
    let mut preview = match previewed {
        Ok(preview) => preview,
        Err(error) => return filename_commands::operation_error(snapshot, error, json),
    };
    if let Some(choice) = plan.and_then(|plan| plan.unasked_metadata) {
        preview.cannot_ask_apple_double(choice);
    }
    if json {
        let mut document = serde_json::json!({"kind":"extract_preview","data":preview});
        preset::Plan::add_to(plan, &mut document);
        return json_output(document);
    }
    let mut text = plan.map_or_else(String::new, |plan| plan.text().to_owned());
    text.push_str(&preview_text(&preview));
    Output { code: 0, text }
}

fn preview_text(preview: &ExtractionPreview) -> String {
    use arcforge_core::archive::{ExtractionPermissionsAction, ExtractionTimeAction};
    use std::fmt::Write;
    let mut text = format!(
        "Snapshot: {}\nMetadata revision: {}\nDestination: {}\nNew files and folders: {}\n",
        preview.snapshot_id,
        preview.metadata_revision,
        escape_display(&preview.destination),
        preview.created,
    );
    for item in &preview.items {
        let action = match &item.action {
            OutputAction::Merge => "merge".to_owned(),
            OutputAction::Replace => "replace".to_owned(),
            OutputAction::KeepBoth { written } => {
                format!("keep both as {}", escape_display(written))
            }
            OutputAction::Skip { reason } => format!("skip ({})", skip_reason(*reason)),
            OutputAction::Blocked { reason } => format!("blocked ({})", block_reason(*reason)),
        };
        let _ = writeln!(
            text,
            "{}{}: {action}",
            escape_display(&item.path),
            if item.directory { "/" } else { "" },
        );
    }
    for name in &preview.changed_names {
        text.push_str(&changed_name_line(name));
    }
    text.push_str(&relative_line(preview.relative_paths, "destination"));
    text.push_str(&guessed_line(&preview.guessed_names));
    for item in &preview.apple_double {
        use arcforge_core::archive::AppleDoubleAction;
        let action = match &item.action {
            AppleDoubleAction::Apply => format!("apply to {}", described(&item.describes)),
            AppleDoubleAction::Keep { written } => {
                format!("keep as file {}", escape_display(written))
            }
            AppleDoubleAction::Skip { reason } => format!("leave out ({})", reason.label()),
        };
        let _ = writeln!(
            text,
            "macOS metadata {}: {action}",
            escape_display(&item.path)
        );
    }
    if let Some(entries) = &preview.metadata {
        for entry in entries {
            let time = match entry.metadata.modification_time {
                ExtractionTimeAction::Restore { utc_seconds } => {
                    format!("restore modification time (Unix second {utc_seconds} UTC)")
                }
                ExtractionTimeAction::RestoreLocal { utc_seconds } => {
                    format!(
                        "restore modification time (Unix second {utc_seconds} UTC, if the archive has the local time of this computer)"
                    )
                }
                ExtractionTimeAction::Unsupported { .. } => {
                    "directory modification time unsupported on this platform".to_owned()
                }
                ExtractionTimeAction::Unknown => "modification time unknown".to_owned(),
            };
            let permissions = match entry.metadata.permissions {
                ExtractionPermissionsAction::Restore {
                    source_mode,
                    safe_mode,
                } if source_mode != safe_mode => {
                    format!("restore permissions {safe_mode:04o} of {source_mode:04o}")
                }
                ExtractionPermissionsAction::Restore { safe_mode, .. } => {
                    format!("restore permissions {safe_mode:04o}")
                }
                ExtractionPermissionsAction::Unknown => "archive permissions unknown".to_owned(),
                ExtractionPermissionsAction::Unsupported { source_mode } => {
                    format!("archive permissions {source_mode:04o} unsupported on this platform")
                }
            };
            let _ = writeln!(
                text,
                "Metadata for {}: {time}; {permissions}",
                escape_display(&entry.path)
            );
        }
    }
    write_metadata_policy(&mut text, preview.metadata_policy);
    text.push_str(&warning_lines(&preview.warnings));
    if preview.blocked == 0 {
        text.push_str("Nothing is blocked; extraction can run with these options.\n");
    } else {
        let _ = writeln!(
            text,
            "Blocked: {}. Choose another action for them with --if-exists, --folders or --choice PATH=ACTION.",
            preview.blocked,
        );
    }
    text
}

/// How many paths lost the start, or the parts, that no path below `place` has.
fn relative_line(paths: u64, place: &str) -> String {
    match paths {
        0 => String::new(),
        count => format!(
            "Paths made relative to the {place}: {count} (without the first /, a drive, or empty, . and .. parts)\n"
        ),
    }
}

/// Show which names were used, within the same limit as the name preview.
fn guessed_line(names: &[GuessedName]) -> String {
    use std::fmt::Write;
    let Some(mut text) = guessed_names_text(names) else {
        return String::new();
    };
    text.push('\n');
    for name in names.iter().take(LISTED_NAMES) {
        let _ = writeln!(text, "Used “{}”.", escape_display(&name.path));
    }
    if names.len() > LISTED_NAMES {
        let _ = writeln!(text, "And {} more.", names.len() - LISTED_NAMES);
    }
    if names.iter().any(|name| name.two_names) {
        text.push_str(
            "Run 'afc names preview' to see both names and use --entry-name to choose one.\n",
        );
    }
    if names.iter().any(|name| !name.two_names) {
        text.push_str("To change the encoding, extract again with --filename-encoding.\n");
    }
    text
}

const LISTED_NAMES: usize = 10;

/// The path in the archive, the new path, and why the first cannot be used.
fn changed_name_line(name: &ChangedName) -> String {
    format!(
        "New name: {} as {} ({})\n",
        escape_display(&name.path),
        escape_display(&name.written),
        match name.problem {
            NameProblem::NotAllowed => "the name is not allowed there",
            NameProblem::TooLong => "the name is too long",
            NameProblem::Taken => "another item has this name",
            NameProblem::SameFolder => "the disk takes both for one folder",
            NameProblem::GoesWith => "the file it describes has a new name",
        }
    )
}

/// What an extraction without `--names stop` would write, after that option
/// ended this one. A path that no name fixes, such as one that leaves the
/// folder, has no such hint.
fn names_hint(
    snapshot: &ArchiveSnapshot,
    selection: &ExtractionSelection,
    destination: &Path,
    (options, limits): (&ExtractionOptions, &ExtractionLimits),
    cancel: &CancellationToken,
) -> Option<String> {
    if options.names == NameChoice::Change {
        return None;
    }
    let options = ExtractionOptions {
        names: NameChoice::Change,
        ..options.clone()
    };
    let preview = preview_extraction_with_progress(
        snapshot,
        selection,
        destination,
        &options,
        limits,
        cancel,
        &mut |_| {},
    )
    .ok()?;
    if preview.changed_names.is_empty() {
        return None;
    }
    let mut text = String::new();
    for name in preview.changed_names.iter().take(LISTED_NAMES) {
        text.push_str(&changed_name_line(name));
    }
    if let Some(more) = preview
        .changed_names
        .len()
        .checked_sub(LISTED_NAMES)
        .filter(|&more| more > 0)
    {
        text.push_str(&format!("And {more} more.\n"));
    }
    text.push_str(
        "Nothing was written. Without --names stop, the command extracts with the new names.\n",
    );
    Some(text)
}

/// The count of links an extraction created, when it created any.
fn links_line(report: &ExtractionReport) -> String {
    if report.links_created == 0 {
        String::new()
    } else {
        format!("Links created: {}\n", report.links_created)
    }
}

fn skip_reason(reason: arcforge_core::archive::SkipReason) -> &'static str {
    use arcforge_core::archive::SkipReason as R;
    match reason {
        R::Chosen => "chosen",
        R::NotNewer => "existing file is as new",
        R::TimeUnknown => "time cannot be compared",
        R::InSkippedFolder => "folder skipped",
        R::Layout => "layout",
        R::Duplicate => "an earlier entry has the same name",
        R::LinkTargetOutside => "link target is outside the destination",
        R::LinkTargetUnsupported => "link target cannot be written safely",
        R::LinkNotCreated => "the system did not create the link",
        R::UnsafePath => "its path leads out of the destination or is too long",
        R::SpecialFile => "devices and FIFOs are not created",
        R::UnknownType => "the entry type has no file to create",
        R::LinkUnresolved => "the hard link names no file in the archive",
        R::Superseded => "a later entry has the same path",
        R::MacMetadataFolder => "it held only macOS metadata, which is applied or left out",
        R::NotRead => "the entry could not be read. See its details for the reason",
        R::Damaged => "the data is damaged",
    }
}

fn block_reason(reason: arcforge_core::archive::BlockReason) -> &'static str {
    use arcforge_core::archive::BlockReason as R;
    match reason {
        R::Exists => "exists",
        R::FolderInTheWay => "a folder has this name",
        R::NotAFolder => "a file or link has this name",
        R::SourceArchive => "it is the archive being extracted",
        R::StageUnavailable => {
            "it cannot be replaced without a protected staging folder on this file system"
        }
    }
}

/// The last line of an extraction that lacks `left_out` entries.
fn left_out_ending(report: &ExtractionReport, left_out: u64) -> String {
    let entries = if left_out == 1 {
        "1 entry".to_owned()
    } else {
        format!("{left_out} entries")
    };
    let why = if report.unread() == left_out {
        " that ArcForge cannot read."
    } else {
        ". Each “Skipped” line above says why."
    };
    let nothing = if report.wrote_something() {
        ""
    } else {
        "Nothing was extracted. "
    };
    format!("{nothing}Extraction finished without {entries}{why}")
}

fn extraction_report_output(
    snapshot_id: &str,
    metadata_revision: &str,
    mut report: ExtractionReport,
    json: bool,
    plan: Option<&preset::Plan>,
) -> Output {
    if let Some(choice) = plan.and_then(|plan| plan.unasked_metadata) {
        report.could_not_ask_apple_double(choice);
    }
    if report.status == ExtractionStatus::Completed {
        let left_out = report.left_out();
        let code = if report.is_complete() {
            0
        } else {
            integrity::UNVERIFIED
        };
        let mut ending = match left_out {
            0 if report.contents_in_doubt => {
                "Extraction finished, but the archive is damaged, so the contents of the extracted files can be wrong."
                    .to_owned()
            }
            0 if report.archive_damage.is_some() => {
                "Extraction finished, but the archive is damaged, so entries may be missing."
                    .to_owned()
            }
            0 if report.crc32_verified && report.files_written > 0 => {
                "Extraction completed. Data verified for all extracted files.".to_owned()
            }
            0 => "Extraction completed.".to_owned(),
            _ => left_out_ending(&report, left_out),
        };
        if left_out > 0 && report.contents_in_doubt {
            ending.push_str(
                " The archive is damaged, so the contents of the extracted files can be wrong.",
            );
        } else if left_out > 0 && report.archive_damage.is_some() {
            ending.push_str(" The archive is damaged, so more entries may be missing.");
        }
        let completed = match report.finished() {
            (finished, planned) if finished == planned => finished.to_string(),
            (finished, planned) => format!("{finished} of {planned}"),
        };
        return if json {
            let mut document = serde_json::json!({"kind":"extract","data":{
                "snapshot_id":snapshot_id,
                "metadata_revision":metadata_revision,
                "report":report,
            }});
            preset::Plan::add_to(plan, &mut document);
            Output {
                code,
                ..json_output(document)
            }
        } else {
            Output {
                code,
                text: format!(
                    "Snapshot: {}\nMetadata revision: {}\nDestination: {}\nCompleted entries: {}\nFiles written: {}\n{}Directories created: {}\nBytes written: {}\n{}{}{}\n",
                    snapshot_id,
                    metadata_revision,
                    escape_display(&report.destination),
                    completed,
                    report.files_written,
                    links_line(&report),
                    report.directories_created,
                    report.bytes_written,
                    placement_lines(&report),
                    warning_lines(&report.warnings),
                    ending,
                ),
            }
        };
    }
    // A cancelled extraction reports the status the process ends with.
    let code = if report.status == ExtractionStatus::Cancelled {
        interrupt::cancelled_exit()
    } else {
        4
    };
    if json {
        return error_output(
            code,
            serde_json::json!({
                "error":report.error,
                "snapshot_id":snapshot_id,
                "metadata_revision":metadata_revision,
                "extraction":report,
            }),
        );
    }
    let status = if report.status == ExtractionStatus::Cancelled {
        "canceled"
    } else {
        "failed"
    };
    let reason = report
        .error
        .as_ref()
        .map(ToString::to_string)
        .unwrap_or_else(|| "operation did not complete".into());
    let (finished, planned) = report.finished();
    let mut text = format!(
        "error: extraction {status}: {}\nRetained output: {}\nCompleted entries: {} of {}\nFiles written: {}\n{}Directories created: {}\nBytes written: {}\n",
        escape_display(&reason),
        escape_display(&report.destination),
        finished,
        planned,
        report.files_written,
        links_line(&report),
        report.directories_created,
        report.bytes_written,
    );
    text.push_str(&placement_lines(&report));
    if let Some(entry) = &report.incomplete {
        use std::fmt::Write;
        if entry.replacing {
            let _ = writeln!(
                text,
                "Incomplete entry: {} {} (the existing file was not replaced)",
                entry.entry_id,
                escape_display(&entry.path),
            );
        } else {
            let _ = writeln!(
                text,
                "Incomplete entry: {} {} ({} bytes; not verified)",
                entry.entry_id,
                escape_display(&entry.path),
                entry.bytes_written,
            );
        }
    }
    text.push_str(&warning_lines(&report.warnings));
    text.push_str("Created files remain in the destination; extraction did not complete.\n");
    Output { code, text }
}

/// Lines for merged folders, replaced, renamed and skipped outputs, when
/// there are any.
fn placement_lines(report: &ExtractionReport) -> String {
    use std::fmt::Write;
    let mut text = String::new();
    if report.directories_merged != 0 {
        let _ = writeln!(text, "Folders merged: {}", report.directories_merged);
    }
    for replaced in &report.replaced {
        let _ = writeln!(text, "Replaced: {}", escape_display(&replaced.path));
    }
    for renamed in &report.kept_both {
        let _ = writeln!(
            text,
            "Kept both: {} as {}",
            escape_display(&renamed.path),
            escape_display(&renamed.written)
        );
    }
    for name in &report.changed_names {
        text.push_str(&changed_name_line(name));
    }
    text.push_str(&relative_line(report.relative_paths, "destination"));
    text.push_str(&guessed_line(&report.guessed_names));
    if report.relative_links > 0 {
        let _ = writeln!(
            text,
            "Links made relative to the destination: {} (their targets start at the top of a file system)",
            report.relative_links
        );
    }
    for skipped in &report.skipped {
        let _ = writeln!(
            text,
            "Skipped: {} ({})",
            escape_display(&skipped.path),
            skip_reason(skipped.reason)
        );
    }
    text.push_str(&apple_double_lines(&report.apple_double));
    if let Some(metadata) = &report.metadata {
        let _ = writeln!(
            text,
            "Modification times restored: {}",
            metadata.modification_times_restored
        );
        let _ = writeln!(
            text,
            "Permission modes restored: {}",
            metadata.permissions_restored
        );
        if metadata.files_without_time > 0 {
            let _ = writeln!(
                text,
                "Files without a usable time in the archive: {} (they have the time of the extraction)",
                metadata.files_without_time
            );
        }
    }
    if let Some(policy) = report.metadata_policy {
        let _ = writeln!(text, "{}", policy.summary);
    }
    text
}

/// The item an AppleDouble member describes, for a report line.
fn described(path: &str) -> String {
    if path.is_empty() {
        "the destination folder".to_owned()
    } else {
        escape_display(path)
    }
}

/// One line for each AppleDouble member: what was applied to which item,
/// the file it was kept as, or why it was left out.
fn apple_double_lines(outcomes: &[arcforge_core::archive::AppleDoubleOutcome]) -> String {
    use arcforge_core::archive::AppleDoubleResult;
    use std::fmt::Write;
    let mut text = String::new();
    for outcome in outcomes {
        let path = escape_display(&outcome.path);
        match &outcome.result {
            AppleDoubleResult::Applied {
                applied,
                not_applied,
            } => {
                let applied = if applied.is_empty() {
                    "nothing".to_owned()
                } else {
                    applied
                        .iter()
                        .map(|name| escape_display(name))
                        .collect::<Vec<_>>()
                        .join(", ")
                };
                let _ = write!(
                    text,
                    "macOS metadata {path}: applied {applied} to {}",
                    described(&outcome.describes)
                );
                if !not_applied.is_empty() {
                    let rest = not_applied
                        .iter()
                        .map(|item| format!("{} ({})", escape_display(&item.name), item.reason))
                        .collect::<Vec<_>>()
                        .join(", ");
                    let _ = write!(text, "; not applied: {rest}");
                }
                text.push('\n');
            }
            AppleDoubleResult::Kept { written } => {
                let _ = writeln!(
                    text,
                    "macOS metadata {path}: kept as file {}",
                    escape_display(written)
                );
            }
            AppleDoubleResult::Skipped { reason } => {
                let _ = writeln!(text, "macOS metadata {path}: left out ({})", reason.label());
            }
        }
    }
    text
}

/// One `Warning:` line for each problem that did not stop an operation.
fn warning_lines(warnings: &[String]) -> String {
    warnings
        .iter()
        .map(|warning| format!("Warning: {}\n", escape_display(warning)))
        .collect()
}

/// A JSON object of `fields` and one more member, `key`, whose value is
/// serialized as it is written instead of being built in memory first.
/// The members keep the sorted order of `fields`.
struct WithMember<'a, T: ?Sized> {
    fields: serde_json::Map<String, serde_json::Value>,
    key: &'static str,
    value: &'a T,
}

impl<T: serde::Serialize + ?Sized> serde::Serialize for WithMember<'_, T> {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        use serde::ser::SerializeMap;
        let mut map = serializer.serialize_map(Some(self.fields.len() + 1))?;
        let mut pending = Some(self.value);
        // A field of the same name, such as an emptied list, is replaced.
        for (key, value) in self
            .fields
            .iter()
            .filter(|(key, _)| key.as_str() != self.key)
        {
            if key.as_str() > self.key
                && let Some(member) = pending.take()
            {
                map.serialize_entry(self.key, member)?;
            }
            map.serialize_entry(key, value)?;
        }
        if let Some(member) = pending {
            map.serialize_entry(self.key, member)?;
        }
        map.end()
    }
}

/// Write `document` to standard output while it is serialized. A listing
/// has a record for every entry, and building the whole text first held a
/// million entries several times over in memory.
fn stream_json(document: &impl serde::Serialize, stdout: &mut dyn Write) -> Output {
    stream_output(stdout, |writer| {
        serde_json::to_writer_pretty(&mut *writer, document).map_err(io::Error::from)?;
        writer.write_all(b"\n")
    })
}

fn stream_output(
    stdout: &mut dyn Write,
    write: impl FnOnce(&mut dyn Write) -> io::Result<()>,
) -> Output {
    let mut writer = io::BufWriter::with_capacity(1 << 16, stdout);
    let written = write(&mut writer).and_then(|()| writer.flush());
    match written {
        Ok(()) => Output {
            code: 0,
            text: String::new(),
        },
        // A reader that stops early, such as `head`, is not a failure.
        Err(error) if error.kind() == io::ErrorKind::BrokenPipe => Output {
            code: 0,
            text: String::new(),
        },
        Err(error) => Output {
            code: 1,
            text: format!(
                "error: output failed: {}\n",
                escape_display(&error.to_string())
            ),
        },
    }
}

impl ArchiveOptions {
    /// Charge the open of `snapshot` to the script's budget: the operation
    /// that follows gets only what is left of its read and time limits.
    fn charge_open(&mut self, snapshot: &ArchiveSnapshot) {
        self.remaining = self.budget.after_open(snapshot);
        if let Some(time) = self.remaining.time {
            self.limits.operation_timeout = time;
            self.stream_limits.operation_timeout = time;
        }
        if let Some(bytes) = self.remaining.read_bytes {
            self.limits.max_read_bytes = bytes;
            self.stream_limits.max_read_bytes = bytes;
        }
    }

    /// Check the plan of a save before the archive opens. An extraction
    /// needs the archive for that and checks its own.
    fn prepare_post_actions(&self, operation: ArchiveOperation) -> Result<(), Output> {
        let Some(after) = &self.after else {
            return Ok(());
        };
        let target = match self.publication {
            Publication::ReplaceSource => &self.path,
            _ => self.output.as_ref().unwrap_or(&self.path),
        };
        match operation {
            ArchiveOperation::Extract => Ok(()),
            ArchiveOperation::Update => after.prepare(|plan, host| {
                PreparedPostActions::for_inputs(
                    plan,
                    PostActionOperation::Update,
                    &self.sources,
                    std::slice::from_ref(target),
                    target,
                    host,
                )
            }),
            _ => after.prepare(|plan, host| PreparedPostActions::for_edit(plan, target, host)),
        }
    }

    fn rewrite_preview(
        &self,
        snapshot: &ArchiveSnapshot,
        edits: ArchiveEdits<'_>,
        cancel: &CancellationToken,
    ) -> Result<RewriteMetadataPreview, ArchiveError> {
        preview_archive_rewrite(
            snapshot,
            edits,
            self.save_target(),
            self.save_limits(snapshot)?,
            cancel,
        )
    }

    fn save_edits(
        &self,
        snapshot: &ArchiveSnapshot,
        edits: ArchiveEdits<'_>,
        cancel: &CancellationToken,
    ) -> Result<arcforge_core::archive::SavedArchive, ArchiveError> {
        let saved = rewrite_review::save(
            snapshot,
            edits,
            self.save_target(),
            self.save_limits(snapshot)?,
            cancel,
            self.expected_rewrite.as_deref(),
        )?;
        if let Some(after) = &self.after {
            after.wrote(&saved.snapshot);
        }
        Ok(saved)
    }

    /// The limits of a save of `snapshot`: the ones the command set. Every
    /// format honors the --max-* options, but a ZIP write profile is for the
    /// ZIP provider's saves only, ZIP and ZIP64, so another format refuses a
    /// profile that sets limits rather than ignore them.
    fn save_limits(&self, snapshot: &ArchiveSnapshot) -> Result<&StreamLimits, ArchiveError> {
        if sets_zip_limits(self.zip_profile) && snapshot.capabilities().provider != "zip-rs" {
            return Err(ArchiveError::Unsupported(format!(
                "{ZIP_WRITE_LIMITS} standard and large-archives set limits for a ZIP only, and this archive is not a ZIP; no-limits, the default, is accepted, and a --max-* option sets a limit on any save"
            )));
        }
        Ok(&self.stream_limits)
    }

    /// The validated destination of delete, rename and convert-filenames.
    fn save_target(&self) -> SaveTarget<'_> {
        match self.publication {
            Publication::ReplaceSource => SaveTarget::ReplaceSource,
            Publication::ReplaceExisting => {
                let output = self.output.as_deref().expect("validated ZIP output");
                // --overwrite creates a missing file, like a confirmed name
                // from a Save panel. Exclusive creation still refuses a race.
                match std::fs::symlink_metadata(output) {
                    Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                        SaveTarget::NewFile(output)
                    }
                    _ => SaveTarget::ReplaceExisting(output),
                }
            }
            Publication::NewFile => {
                SaveTarget::NewFile(self.output.as_deref().expect("validated ZIP output"))
            }
        }
    }
}

/// Classify a save failure for scripts. Every error returned before the
/// commit point leaves the source and any existing destination unchanged; a
/// verified output that could not be published remains at `recovery_path`.
fn save_outcome(error: &ArchiveError) -> &'static str {
    match error {
        ArchiveError::SaveNotPublished { .. } => "recoverable",
        _ => "unchanged",
    }
}

/// A successful save's text report, followed by any warning about the
/// published file.
pub(crate) fn saved_text(summary: String, saved: &arcforge_core::archive::SavedArchive) -> String {
    let report = &saved.report;
    let mut text = summary;
    if report.retained_crc32_verified && report.entries_retained > 0 {
        text.push_str(" Retained data verified.");
    }
    text.push('\n');
    if let Some(encryption) = &report.encryption {
        text.push_str(&encryption.summary());
        text.push_str(".\n");
    }
    if report.source_revalidated {
        text.push_str("The archive changed on disk after it was opened, but its entries and headers did not, so it was saved.\n");
    }
    if let Some(policy) = report.metadata_policy {
        text.push_str(policy.summary);
        text.push('\n');
    }
    let files = |count: usize| {
        if count == 1 {
            "1 kept file was".to_owned()
        } else {
            format!("{count} kept files were")
        }
    };
    if report.retained_unverified > 0 {
        let count = report.retained_unverified;
        let them = if count == 1 { "it" } else { "them" };
        let files = files(count);
        text.push_str(&match saved.snapshot.capabilities().format.id.as_str() {
            "asar" => format!(
                "{files} copied without a check, because the archive has no SHA-256 for {them}.\n"
            ),
            "rar" => format!(
                "{files} copied without decoding, and the archive has no recovery record to check {them} against; Test checks {them}.\n"
            ),
            _ => format!(
                "{files} copied without decoding, so no checksum was compared; Test checks {them}.\n"
            ),
        });
    } else if report.retained_copied > 0 {
        text.push_str(&format!(
            "{} copied without decoding; the source's recovery record found no damage.\n",
            files(report.retained_copied)
        ));
    }
    text.push_str(&warning_lines(&report.post_commit_warnings));
    text
}

fn save_error(error: ArchiveError, json: bool) -> Output {
    if !json {
        let mut output = archive_error(error.clone(), false);
        if save_outcome(&error) == "unchanged" {
            output
                .text
                .push_str("error: no archive was replaced or created.\n");
        }
        return output;
    }
    error_output(
        operation_exit_code(&error),
        serde_json::json!({"error":error, "outcome":save_outcome(&error)}),
    )
}

/// Whether `operation` reads the data of entries, so an encrypted entry
/// needs the password.
const fn reads_entry_data(operation: ArchiveOperation) -> bool {
    matches!(
        operation,
        ArchiveOperation::Preview
            | ArchiveOperation::Extract
            | ArchiveOperation::ExportEntry
            | ArchiveOperation::ExportMessage
            | ArchiveOperation::Test
            | ArchiveOperation::Hash
    )
}

/// Whether `operation` saves the archive again, which checks its encrypted
/// files with the password, or writes them with it (#507, #77).
const fn saves_with_password(operation: ArchiveOperation) -> bool {
    matches!(
        operation,
        ArchiveOperation::Delete
            | ArchiveOperation::Rename
            | ArchiveOperation::Move
            | ArchiveOperation::Copy
            | ArchiveOperation::NewFolder
            | ArchiveOperation::Comment
            | ArchiveOperation::Password
            | ArchiveOperation::ConvertFilenames
            | ArchiveOperation::Update
    )
}

/// Open the archive with the password the flags provide. With
/// `--ask-password` the terminal is asked when the headers are encrypted,
/// or when an entry the operation reads or a save writes again is, and
/// asked again after a wrong password, at most
/// [`password::TERMINAL_ATTEMPTS`] times. Only the password given for this
/// command is tried; nothing is guessed. Each
/// `--inner` archive is opened as [`open_inner`] says.
fn open_with_password(
    operation: ArchiveOperation,
    options: &ArchiveOptions,
    policy: &FilenamePolicy,
    cancel: &CancellationToken,
) -> Result<ArchiveSnapshot, Output> {
    let name = options.path.file_name().map_or_else(
        || options.path.to_string_lossy(),
        |name| name.to_string_lossy(),
    );
    let prompt = format!("Password for “{}”: ", escape_display(&name));
    let terminal = options.password == PasswordSource::Terminal;
    // A preset's password in the credential store, read when the archive
    // turns out to need one, and once.
    let mut stored = options
        .preset
        .as_ref()
        .and_then(|plan| plan.stored.as_ref());
    let mut given = match options.password {
        PasswordSource::Stdin => Some(password::read_stdin().map_err(|error| usage_error(&error))?),
        PasswordSource::Terminal if !password::terminal_available() => {
            return Err(usage_error(
                "'--ask-password' needs a terminal. In a script use '--password-stdin'",
            ));
        }
        _ => None,
    };
    let mut attempts = 0;
    // One budget for everything this invocation opens: the selected file,
    // each detection and each --inner layer. A retry draws on what is left.
    // It has no limit unless a script sets --max-read-bytes or
    // --time-limit-seconds; the operation then gets what the chain left.
    let budget =
        options
            .budget
            .traversal(&options.limits, options.traversal_limits.clone(), cancel);
    let snapshot = loop {
        let progress = open_progress::TerminalProgress::new();
        let mut request = OpenRequest::new(policy, &options.limits, &budget);
        request.open_as = options.open_as.as_deref();
        request.password = given.as_ref();
        request.progress = progress.sink().clone();
        request.sidecars = Some(options.beside());
        request.since.clone_from(&options.since);
        let opened = builtin_registry().open_request(&options.path, &request);
        progress.clear();
        match opened {
            Ok(snapshot) => break snapshot,
            Err(error)
                if (terminal || stored.is_some())
                    && attempts < password::TERMINAL_ATTEMPTS
                    && match &error {
                        ArchiveError::PasswordRequired { .. } => given.is_none(),
                        ArchiveError::WrongPassword { .. } => true,
                        _ => false,
                    } =>
            {
                if let Some(id) = stored.take() {
                    given = preset::system_password(id);
                    continue;
                }
                if matches!(error, ArchiveError::WrongPassword { .. }) {
                    let diagnosis = diagnose_open(&options.path, &error);
                    password::say(&diagnosis.failure.summary(&name))
                        .map_err(|error| usage_error(&error))?;
                }
                attempts += 1;
                match password::ask(&prompt).map_err(|error| usage_error(&error))? {
                    password::Typed::Password(typed) => given = Some(typed),
                    password::Typed::Nothing => {
                        return Err(open_failure(&options.path, error, options.json));
                    }
                }
            }
            Err(error) => return Err(open_failure(&options.path, error, options.json)),
        }
    };
    // Opening an --inner entry reads the entry's data.
    let uses_password = reads_entry_data(operation)
        || saves_with_password(operation)
        || conversion::opens_encrypted_payload(operation, options)
        || !options.inner.is_empty();
    if uses_password
        && let Some(id) = stored
        && snapshot.password_status().takes_password()
        && let Some(password) = preset::system_password(id)
    {
        match snapshot.unlock(&password, None, cancel) {
            Ok(()) => given = Some(password),
            Err(error @ ArchiveError::WrongPassword { .. }) if terminal => {
                let diagnosis = diagnose_open(&options.path, &error);
                password::say(&diagnosis.failure.summary(&name))
                    .map_err(|error| usage_error(&error))?;
            }
            Err(error) => return Err(archive_error(error, options.json)),
        }
    }
    if terminal && uses_password && snapshot.password_status().takes_password() {
        let mut wrong = None;
        while attempts < password::TERMINAL_ATTEMPTS {
            attempts += 1;
            let password::Typed::Password(typed) =
                password::ask(&prompt).map_err(|error| usage_error(&error))?
            else {
                // A password change cannot proceed without the old password.
                // Stop here instead of prompting for a new one after Ctrl+C.
                if operation == ArchiveOperation::Password {
                    return Err(archive_error(
                        ArchiveError::PasswordRequired { entry_id: None },
                        options.json,
                    ));
                }
                // Other operations report each encrypted entry as needing
                // the password.
                return open_inner(snapshot, operation, options, policy, &budget, given);
            };
            match snapshot.unlock(&typed, None, cancel) {
                Ok(()) => return open_inner(snapshot, operation, options, policy, &budget, given),
                Err(error @ ArchiveError::WrongPassword { .. }) => {
                    let diagnosis = diagnose_open(&options.path, &error);
                    password::say(&diagnosis.failure.summary(&name))
                        .map_err(|error| usage_error(&error))?;
                    wrong = Some(error);
                }
                Err(error) => return Err(archive_error(error, options.json)),
            }
        }
        if let Some(error) = wrong {
            return Err(archive_error(error, options.json));
        }
    }
    open_inner(snapshot, operation, options, policy, &budget, given)
}

/// Open each `--inner` entry as an archive, inside the one before it,
/// under the invocation's budget. The result is read-only.
///
/// Each layer is first tried with the password the layer before took, if
/// any: with `--password-stdin` that one password is all there is. With
/// `--ask-password` a layer that needs another one, for its headers or for
/// the entries the next layer or the operation reads, asks for it, naming
/// the layer, at most [`password::TERMINAL_ATTEMPTS`] times.
fn open_inner(
    mut snapshot: ArchiveSnapshot,
    operation: ArchiveOperation,
    options: &ArchiveOptions,
    policy: &FilenamePolicy,
    budget: &TraversalBudget,
    mut password: Option<arcforge_core::archive::ArchivePassword>,
) -> Result<ArchiveSnapshot, Output> {
    let terminal = options.password == PasswordSource::Terminal;
    for (index, layer) in options.inner.iter().enumerate() {
        if options.traversal_limits.max_decoded_bytes != u64::MAX
            && !matches!(
                snapshot.capabilities().provider.as_str(),
                "zip-rs" | "sevenz-rust2"
            )
        {
            let error = ArchiveError::Unsupported(
                "--max-inner-decoded-bytes requires a ZIP or 7z containing the inner entry".into(),
            );
            let failure = NestedOpenFailure {
                error,
                diagnosis: None,
            };
            return Err(inner_failure(&snapshot, index, layer, failure, options));
        }
        let label = layer_label(&snapshot, layer);
        let prompt = format!("Password for {label}: ");
        let mut attempts = 0;
        let mut typed = false;
        let child = loop {
            let mut request = OpenRequest::new(policy, &options.limits, budget);
            request.open_as = layer.open_as.as_deref();
            request.password = password.as_ref();
            request.spool_limit = options.max_spool_bytes;
            let progress = open_progress::TerminalProgress::new();
            request.progress = progress.sink().clone();
            let opened = builtin_registry().open_nested_diagnosed(&snapshot, layer.entry, &request);
            progress.clear();
            let failure = match opened {
                Ok(child) => break child,
                Err(failure) => *failure,
            };
            match &failure.error {
                error @ (ArchiveError::PasswordRequired { .. }
                | ArchiveError::WrongPassword { .. })
                    if terminal && attempts < password::TERMINAL_ATTEMPTS =>
                {
                    // The password the layer before took is tried without
                    // a word; only one typed for this layer is called wrong.
                    if typed && let ArchiveError::WrongPassword { evidence, .. } = error {
                        password::say(&wrong_password_line(&label, *evidence))
                            .map_err(|error| usage_error(&error))?;
                    }
                    attempts += 1;
                    match password::ask(&prompt).map_err(|error| usage_error(&error))? {
                        password::Typed::Password(entered) => {
                            password = Some(entered);
                            typed = true;
                        }
                        password::Typed::Nothing => {
                            return Err(inner_failure(&snapshot, index, layer, failure, options));
                        }
                    }
                }
                _ => {
                    return Err(inner_failure(&snapshot, index, layer, failure, options));
                }
            }
        };
        // Open headers and encrypted entries: the next layer's entry, or
        // the entries the operation reads, need the password.
        let reads_data = index + 1 < options.inner.len()
            || reads_entry_data(operation)
            || conversion::opens_encrypted_payload(operation, options);
        if terminal && reads_data && child.password_status().takes_password() {
            let mut wrong = None;
            let mut tries = 0;
            loop {
                if tries == password::TERMINAL_ATTEMPTS {
                    if let Some(error) = wrong {
                        return Err(archive_error(error, options.json));
                    }
                    break;
                }
                tries += 1;
                let password::Typed::Password(entered) =
                    password::ask(&prompt).map_err(|error| usage_error(&error))?
                else {
                    // Cancelled: the operation reports each encrypted entry
                    // as needing the password.
                    break;
                };
                match child.unlock(&entered, None, budget.cancellation()) {
                    Ok(()) => {
                        password = Some(entered);
                        break;
                    }
                    Err(error @ ArchiveError::WrongPassword { .. }) => {
                        if let ArchiveError::WrongPassword { evidence, .. } = &error {
                            password::say(&wrong_password_line(&label, *evidence))
                                .map_err(|error| usage_error(&error))?;
                        }
                        wrong = Some(error);
                    }
                    Err(error) => return Err(archive_error(error, options.json)),
                }
            }
        }
        snapshot = child;
    }
    Ok(snapshot)
}

/// An `--inner` layer as a prompt or a message names it: entry 0 (“b.rar”)
/// of “a.zip”, or of “a.zip › b.zip” further in.
fn layer_label(parent: &ArchiveSnapshot, layer: &InnerLayer) -> String {
    let inside = escape_display(&parent.nesting_path(" › "));
    match parent.entry(layer.entry) {
        Some(entry) => format!(
            "entry {} (“{}”) of “{inside}”",
            layer.entry,
            entry.name.shown()
        ),
        None => format!("entry {} of “{inside}”", layer.entry),
    }
}

/// What the terminal says after a typed password for `label` was wrong.
fn wrong_password_line(label: &str, evidence: arcforge_core::archive::PasswordEvidence) -> String {
    match evidence {
        arcforge_core::archive::PasswordEvidence::CheckValue => {
            format!("The password for {label} is not correct.")
        }
        arcforge_core::archive::PasswordEvidence::Checksum => {
            format!("{label} could not be decrypted with this password.")
        }
    }
}

/// The lines `info` prints for a selected entry that is an AppleDouble
/// file or has one: what it describes and what it holds, or which members
/// carry its macOS metadata.
fn apple_double_text(entry: &arcforge_core::archive::EntryProperties) -> Option<String> {
    use arcforge_core::archive::{AppleDoubleContent, AppleDoubleTarget};
    if let Some(member) = &entry.apple_double {
        let describes = if member.describes.is_empty() {
            "the folder the archive was made from".to_owned()
        } else {
            escape_display(&member.describes)
        };
        let target = match &member.target {
            AppleDoubleTarget::Entry { entry_id } => format!("entry {entry_id}"),
            AppleDoubleTarget::Root => "the extraction's folder".into(),
            AppleDoubleTarget::ImplicitFolder => "a folder without an entry of its own".into(),
            AppleDoubleTarget::Missing => "no matching item".into(),
            AppleDoubleTarget::Ambiguous { items, members } => format!(
                "ambiguous: {} items, {} AppleDouble files",
                items.len(),
                members.len()
            ),
        };
        let mut text = format!(
            "Entry {}: AppleDouble file for {describes} ({target}); {}",
            entry.id,
            member.content.label()
        );
        if let AppleDoubleContent::Metadata { summary } = &member.content {
            let mut parts = Vec::new();
            if summary.finder_info {
                parts.push("Finder info".to_owned());
            }
            if summary.resource_fork_bytes > 0 {
                parts.push(format!(
                    "resource fork ({} bytes)",
                    summary.resource_fork_bytes
                ));
            }
            for attribute in &summary.attributes {
                parts.push(format!(
                    "{} ({} bytes)",
                    escape_display(&attribute.name),
                    attribute.bytes
                ));
            }
            parts.extend(summary.other_records.iter().cloned());
            if !parts.is_empty() {
                text.push_str(": ");
                text.push_str(&parts.join(", "));
            }
        }
        text.push('\n');
        return Some(text);
    }
    (!entry.apple_double_members.is_empty()).then(|| {
        let ids: Vec<String> = entry
            .apple_double_members
            .iter()
            .map(ToString::to_string)
            .collect();
        format!(
            "Entry {}: macOS metadata named in AppleDouble entries {}\n",
            entry.id,
            ids.join(", ")
        )
    })
}

/// Where an archive was read from, for `info`: the archives it is inside,
/// how it was read when that was not the whole file by its signature, and
/// the other ways to read it.
fn location_lines(snapshot: &ArchiveSnapshot) -> String {
    let Some(location) = &snapshot.location else {
        return String::new();
    };
    let mut text = String::new();
    if location.is_nested() {
        text.push_str(&format!(
            "Inside: {}\n",
            escape_display(&snapshot.nesting_path(" › "))
        ));
    }
    if let Some(layer) = location.current() {
        let interpretation = &layer.interpretation;
        if !layer.alternatives.is_empty()
            || interpretation.confidence != arcforge_core::archive::source::Confidence::Signature
        {
            text.push_str(&format!(
                "Opened as: {} ({})\nEvidence: {}\n",
                interpretation.description(),
                interpretation.id,
                escape_display(&interpretation.evidence)
            ));
        }
        if !layer.alternatives.is_empty() {
            text.push_str(&format!(
                "Can also open as: {}\n",
                layer
                    .alternatives
                    .iter()
                    .map(|item| format!("{} ({})", item.description(), item.id))
                    .collect::<Vec<_>>()
                    .join(", ")
            ));
        }
        if let Some(count) = layer.neighbors {
            text.push_str(&format!(
                "Similar names: {count} files are named like the parts of one file, and this one is an archive by itself. --open-as split joins them.\n"
            ));
        }
    }
    text
}

/// Say which `--inner` entry did not open, inside which archive, and why.
fn inner_failure(
    parent: &ArchiveSnapshot,
    index: usize,
    layer: &InnerLayer,
    failure: NestedOpenFailure,
    options: &ArchiveOptions,
) -> Output {
    let NestedOpenFailure { error, diagnosis } = failure;
    let code = operation_exit_code(&error);
    let inside = parent.nesting_path(" › ");
    let name = parent
        .entry(layer.entry)
        .map(|entry| entry.name.display.clone());
    if options.json {
        let mut data = serde_json::json!({
            "error": error,
            "inner": {"index": index, "entry_id": layer.entry, "name": name, "inside": inside},
        });
        if let Some(diagnosis) = diagnosis {
            data["open_failure"] = serde_json::json!(diagnosis);
        }
        return error_output(code, data);
    }
    // What is known by name and not read says more than that no reader took it.
    let reason = match &diagnosis {
        Some(OpenDiagnosis {
            failure: failure @ OpenFailure::UnsupportedFormat { .. },
            ..
        }) => failure.summary(name.as_deref().unwrap_or_default()),
        _ => error.to_string(),
    };
    let mut text = format!(
        "error: {} did not open as an archive: {}\n",
        layer_label(parent, layer),
        escape_message(&reason)
    );
    if let ArchiveError::InterpretationRequired {
        interpretations, ..
    } = &error
    {
        text.push_str(&interpretation_hint(
            &format!("--inner {}=", layer.entry),
            interpretations,
        ));
    }
    // A layer that needs a password after --ask-password was cancelled at
    // its prompt; the flag is no news to the user.
    if let Some(hint) = error_hint(&error)
        && options.password == PasswordSource::None
    {
        text.push_str(&hint);
    }
    Output { code, text }
}

/// How to choose among `interpretations` with `flag`, one per line.
fn interpretation_hint(
    flag: &str,
    interpretations: &[arcforge_core::archive::Interpretation],
) -> String {
    let mut text = String::from("Choose one:\n");
    for item in interpretations {
        text.push_str(&format!(
            "  {flag}{}    {}\n",
            item.id,
            escape_display(&item.evidence)
        ));
    }
    text
}

/// What RAR's recovery data can do for an archive that did not open (#83):
/// rebuild a set's volumes from its recovery volumes, or repair a damaged
/// archive from its recovery record. The desktop offers the same actions.
fn recovery_hint(path: &Path, failure: &arcforge_core::archive::OpenFailure) -> &'static str {
    use arcforge_core::archive::{OpenFailure, UnsupportedLayout};
    match failure {
        OpenFailure::UnsupportedLayout {
            layout: UnsupportedLayout::RarRecoveryVolume,
        } => {
            "Check the set with 'afc volumes check', and rebuild its missing or damaged volumes with 'afc volumes rebuild'.\n"
        }
        OpenFailure::MissingSidecar { kind, .. }
            if kind.starts_with("volume")
                && arcforge_core::archive::rar::recovery_volumes_beside(path) =>
        {
            "Recovery volumes of the set are beside it: rebuild the missing volume with 'afc volumes rebuild'.\n"
        }
        OpenFailure::BrokenArchive { format: "RAR", .. } => {
            "If the archive has a recovery record, 'afc repair <rar> -o <file>' writes a repaired copy.\n"
        }
        _ => "",
    }
}

/// Say why the archive did not open, from its content, with an exit code
/// for each case (#150).
fn open_failure(path: &Path, error: ArchiveError, json: bool) -> Output {
    let diagnosis = diagnose_open(path, &error);
    let code = if error == ArchiveError::Cancelled {
        interrupt::cancelled_exit()
    } else {
        diagnosis.failure.exit_code()
    };
    if json {
        return error_output(
            code,
            serde_json::json!({"error": error, "open_failure": diagnosis}),
        );
    }
    let name = path
        .file_name()
        .map_or_else(|| path.to_string_lossy(), |name| name.to_string_lossy());
    let mut text = format!(
        "error: {}\n{}\n",
        escape_display(&diagnosis.failure.summary(&name)),
        escape_display(&diagnosis.explanation())
    );
    if diagnosis.failure.can_scan() {
        text.push_str("Use --scan-entries to list and extract the entries that are there.\n");
    }
    if let Some(format) = diagnosis.failure.contents_format() {
        text.push_str(&format!("List the files in it with --open-as {format}.\n"));
    }
    if let Some(hint) = error_hint(&error) {
        text.push_str(&hint);
    }
    if let ArchiveError::InterpretationRequired {
        interpretations, ..
    } = &error
    {
        text.push_str(&interpretation_hint("--open-as ", interpretations));
    }
    text.push_str(recovery_hint(path, &diagnosis.failure));
    text.push_str(&format!(
        "Technical detail: {}\n",
        escape_display(&diagnosis.technical)
    ));
    Output { code, text }
}

fn archive_error(error: ArchiveError, json: bool) -> Output {
    archive_error_with_warnings(error, json, &[])
}

/// What to do next, for an error the user can resolve: how to give a
/// password, how to see why items are blocked, or a larger volume size. A
/// blocked item can have a reason the error does not name, such as a
/// replacement that cannot be staged, which the review explains.
fn error_hint(error: &ArchiveError) -> Option<String> {
    match error {
        ArchiveError::PasswordRequired { .. } => Some(
            "Give the password with --ask-password, or with --password-stdin in a script.\n"
                .into(),
        ),
        ArchiveError::DamagedOrEncrypted { .. } => Some(
            "If the file has a password, give it with --ask-password, or with --password-stdin in a script.\n"
                .into(),
        ),
        ArchiveError::OutputConflicts { .. } => Some(
            "Run the command with --dry-run to see why each item is blocked, and choose another action with --if-exists, --folders or --choice PATH=ACTION.\n".into(),
        ),
        ArchiveError::VolumeTooSmall { .. } => Some("Give a larger --volume-size.\n".into()),
        ArchiveError::EncoderMemoryNeeded { needed, .. } => Some(format!(
            "Give a lower --level, or {MAX_MEMORY_BYTES} {needed} or more.\n"
        )),
        ArchiveError::MissingSidecar {
            reference, native, ..
        } if !reference.is_empty() => Some(format!(
            "If it is elsewhere or named differently, give it with --sidecar {}.\n",
            sidecar_argument(native, reference)
        )),
        ArchiveError::SidecarDenied {
            reference,
            native,
            selectable: true,
            ..
        } if !reference.is_empty() => Some(format!(
            "To use the file itself, give it with --sidecar {}.\n",
            sidecar_argument(native, reference)
        )),
        _ => memory_hint(error).map(|hint| format!("{hint}\n")),
    }
}

/// How to let a decoder take the memory `error` says it needs: the option
/// with that amount. The desktop asks instead.
pub(crate) fn memory_hint(error: &ArchiveError) -> Option<String> {
    let ArchiveError::MemoryNeeded { needed, limit } = error else {
        return None;
    };
    Some(match limit {
        MemoryLimit::Available { .. } | MemoryLimit::Unmeasured { .. } => format!(
            "To decode it anyway, give {MAX_MEMORY_BYTES} {needed}; the system may then page memory to disk."
        ),
        MemoryLimit::Allowed { .. }
        | MemoryLimit::Background { .. }
        | MemoryLimit::Unasked { .. } => {
            format!("To decode it, give {MAX_MEMORY_BYTES} {needed} or more.")
        }
    })
}

/// The exit code for a failed archive operation: 2 for a volume size too
/// small for a set, as for another option that cannot be used, 7 for a
/// layout ArcForge does not read, as for such a format, 14 for a
/// wrong password, 15 for a password that was needed and not given, 16 for
/// a file that needs --open-as or --inner ID=, 17 for a missing file the
/// archive needs beside it, 18 for one that was refused, the status the
/// shell sees when a signal stopped it (130 for Ctrl+C, 143 for SIGTERM,
/// 129 for SIGHUP), else 4.
fn operation_exit_code(error: &ArchiveError) -> u8 {
    match error {
        ArchiveError::VolumeTooSmall { .. } => 2,
        ArchiveError::UnsupportedLayout(_) => 7,
        ArchiveError::WrongPassword { .. } => 14,
        ArchiveError::PasswordRequired { .. } => 15,
        ArchiveError::InterpretationRequired { .. } => 16,
        ArchiveError::MissingSidecar { .. } => 17,
        ArchiveError::SidecarDenied { .. } => 18,
        ArchiveError::Cancelled => interrupt::cancelled_exit(),
        _ => 4,
    }
}

fn archive_error_with_warnings(error: ArchiveError, json: bool, warnings: &[String]) -> Output {
    let code = operation_exit_code(&error);
    if json {
        let mut data = serde_json::json!({"error":error});
        if !warnings.is_empty() {
            data["warnings"] = serde_json::json!(warnings);
        }
        return error_output(code, data);
    }
    let text = format!(
        "error: {}\n{}{}",
        escape_message(&error.to_string()),
        error_hint(&error).unwrap_or_default(),
        warning_lines(warnings)
    );
    Output { code, text }
}

fn render_text(result: CommandResult) -> String {
    match result {
        CommandResult::Version(info) => format!("{} {} ({})", info.name, info.version, info.stage),
        CommandResult::Commands(_) => unreachable!("the command line lists its own commands"),
        CommandResult::Doctor(report) => format!(
            "ArcForge {} ({})\nReady for archive operations: {}\nArchive providers: {}\nSupported archive formats: {}\nFormat records: {} ({} offered, {} pending; see formats)\nCodec libraries: {}\n{}",
            report.application.version,
            report.application.stage,
            report.ready_for_archive_operations,
            report.archive_provider_count,
            report.supported_archive_formats.join(", "),
            report.format_support.records,
            report.format_support.offered.len(),
            report.format_support.pending,
            backend_summary(&report.backends),
            report.scope
        ),
        CommandResult::Formats(report) => render_formats(&report),
    }
}

/// The codec libraries' self-checks in one line: those that failed, with
/// the reason, or that every one passed.
fn backend_summary(backends: &[arcforge_core::archive::backends::BackendStatus]) -> String {
    use arcforge_core::archive::backends::BackendState;
    let failed: Vec<String> = backends
        .iter()
        .filter_map(|backend| match &backend.state {
            BackendState::Ok => None,
            BackendState::Failed(reason) => Some(format!("{} failed ({reason})", backend.id)),
        })
        .collect();
    if failed.is_empty() {
        format!("{} checked, all passed", backends.len())
    } else {
        failed.join("; ")
    }
}

/// One line per format record: its summary status, provider and either
/// the operations it offers here or the issues that own it.
fn render_formats(report: &arcforge_core::archive::support::SupportReport) -> String {
    use std::fmt::Write;
    let mut text = format!(
        "Format support ({} version {}); --json for every record, --markdown for the page\n{:<18} {:<12} {:<9} Operations or issues\n",
        report.schema, report.version, "Format", "Status", "Provider"
    );
    for format in &report.formats {
        let record = format.record;
        let detail = if record.operations.is_empty() {
            record
                .pending
                .iter()
                .map(|issue| format!("#{issue}"))
                .collect::<Vec<_>>()
                .join(", ")
        } else {
            record
                .operations
                .iter()
                .filter(|operation| operation.status.offered())
                .map(|operation| match operation.status {
                    arcforge_core::archive::support::SupportStatus::Verified => {
                        operation.operation.name().to_owned()
                    }
                    status => format!("{} ({})", operation.operation.name(), status.name()),
                })
                .collect::<Vec<_>>()
                .join(", ")
        };
        let _ = writeln!(
            text,
            "{:<18} {:<12} {:<9} {}",
            record.id,
            format.summary.name(),
            record.provider.unwrap_or("-"),
            detail
        );
        for unavailable in &format.unavailable_here {
            let _ = writeln!(
                text,
                "  {} is unavailable here: {}",
                unavailable.operation.name(),
                unavailable.reason
            );
        }
    }
    let _ = writeln!(text, "\nNative preview hosts");
    for host in report.preview_hosts {
        let detail = if host.formats.is_empty() {
            host.pending
                .iter()
                .map(|issue| format!("#{issue}"))
                .collect::<Vec<_>>()
                .join(", ")
        } else {
            host.formats.join(", ")
        };
        let _ = writeln!(
            text,
            "{:<18} {:<12} {:<9} {}",
            host.id,
            host.status.name(),
            host.source.name(),
            detail
        );
    }
    text.trim_end().to_owned()
}

/// The bytes of a digest that the command line accepted.
fn editor_digest(value: &str) -> [u8; 32] {
    let mut digest = [0; 32];
    for (index, byte) in digest.iter_mut().enumerate() {
        *byte = u8::from_str_radix(&value[index * 2..index * 2 + 2], 16)
            .expect("the parser accepts only 64 hexadecimal digits");
    }
    digest
}

/// Something that only the run of a command finds out and that is still a
/// mistake in how it was called.
fn usage_error(message: &str) -> Output {
    Usage::from(message).output()
}

/// The `NAME=PATH` argument a `--sidecar` hint shows, so that it can be
/// pasted into a shell as one argument. On Unix the name gives its own
/// bytes back in a POSIX shell: as it is when it holds only characters a
/// shell takes as they are, otherwise quoted as `$'…'`, with a byte that
/// is not UTF-8 or not printable as `\xNN`. On Windows the name is shown
/// as text, and the whole argument is quoted when cmd or PowerShell would
/// split or change it: PowerShell splits `"a b"=PATH` after the quote.
#[cfg(unix)]
fn sidecar_argument(native: &OsStr, reference: &str) -> String {
    format!("{}=PATH", sidecar_name_argument(native, reference))
}

#[cfg(not(unix))]
fn sidecar_argument(native: &OsStr, reference: &str) -> String {
    let _ = native;
    // A Windows file name cannot contain a double quote.
    let text = format!("{}=PATH", escape_display(reference));
    if text
        .chars()
        .any(|c| c.is_whitespace() || "&|<>^%!();,'`$@{}#".contains(c))
    {
        format!("\"{text}\"")
    } else {
        text
    }
}

#[cfg(unix)]
fn sidecar_name_argument(native: &OsStr, reference: &str) -> String {
    use std::os::unix::ffi::OsStrExt as _;
    let bytes = native.as_bytes();
    if bytes.is_empty() {
        return escape_display(reference);
    }
    let plain = |byte: &u8| byte.is_ascii_alphanumeric() || b"._+-,@%:/".contains(byte);
    if bytes.iter().all(plain) {
        return String::from_utf8_lossy(bytes).into_owned();
    }
    let mut quoted = String::from("$'");
    for chunk in bytes.utf8_chunks() {
        for character in chunk.valid().chars() {
            match character {
                '\'' => quoted.push_str("\\'"),
                '\\' => quoted.push_str("\\\\"),
                character if character.is_control() => {
                    let mut buffer = [0; 4];
                    for byte in character.encode_utf8(&mut buffer).bytes() {
                        quoted.push_str(&format!("\\x{byte:02x}"));
                    }
                }
                character => quoted.push(character),
            }
        }
        for byte in chunk.invalid() {
            quoted.push_str(&format!("\\x{byte:02x}"));
        }
    }
    quoted.push('\'');
    quoted
}

/// What the program does with a command line.
#[cfg(test)]
fn run_line(args: &[&std::ffi::OsStr], stdout: &mut dyn Write) -> Output {
    let args: Vec<_> = args.iter().map(|&argument| argument.to_owned()).collect();
    match cli::read(&args, System::CURRENT) {
        Ok(request) => run(request, stdout),
        Err(mistake) => mistake.output(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use arcforge_core::archive::DownloadMarkOutcome;
    use arcforge_core::archive::IncompleteExtractionEntry;

    #[test]
    fn guessed_filenames_are_listed_up_to_the_preview_limit() {
        let names = (0..12)
            .map(|index| GuessedName {
                entry_id: index,
                path: format!("item-{index}.txt"),
                encoding: Some(arcforge_core::archive::FilenameEncoding::Cp437),
                two_names: false,
            })
            .collect::<Vec<_>>();
        let line = guessed_line(&names);
        assert!(line.contains("item-9.txt"), "{line}");
        assert!(!line.contains("item-10.txt"));
        assert!(line.contains("And 2 more."), "{line}");
        assert!(line.contains("--filename-encoding"));
        assert!(guessed_line(&[]).is_empty());
    }

    #[test]
    fn editor_saved_requires_the_completed_digest_and_ignores_ordinary_files() {
        let mut output = Vec::new();
        let mut code = |args: &[&str]| {
            let args: Vec<_> = args.iter().map(OsStr::new).collect();
            run_line(&args, &mut output).code
        };
        assert_eq!(code(&["editor-saved", "ordinary-file.txt"]), 2);
        assert_eq!(code(&["editor-saved", "ordinary-file.txt", "wrong"]), 2);
        let digest = "7f".repeat(32);
        assert_eq!(editor_digest(&digest), [127; 32]);
        assert_eq!(code(&["editor-saved", "ordinary-file.txt", &digest]), 0);
    }

    /// Reading the `._` files before an extraction or its review is shown
    /// with the files read and the bytes decoded; the other phases are not.
    #[test]
    fn reading_macos_metadata_is_the_step_an_extraction_shows() {
        use arcforge_core::archive::{ExtractionPhase, ExtractionProgress, WorkPhase};
        let sample = |phase| ExtractionProgress {
            phase,
            completed_entries: 2,
            total_entries: 5,
            bytes_written: 3 * 1024 * 1024,
            total_bytes: 0,
            current_entry: Some(7),
        };
        let step = metadata_step(&sample(ExtractionPhase::ReadingMetadata)).unwrap();
        assert_eq!(
            (step.phase, step.done, step.total, step.bytes),
            (WorkPhase::Entries, 2, 5, 3 * 1024 * 1024)
        );
        assert_eq!(
            work_progress::status_line("Reading macOS metadata", "._ files", &step),
            "Reading macOS metadata… 2 of 5 ._ files, 3.0 MiB"
        );
        for phase in [
            ExtractionPhase::Checking,
            ExtractionPhase::Extracting,
            ExtractionPhase::Finalizing,
        ] {
            assert_eq!(metadata_step(&sample(phase)), None);
        }
    }

    /// `--sidecar NAME=PATH` keeps both as the platform has them: on Unix a
    /// name that is not UTF-8 is given as its bytes.
    #[test]
    fn a_sidecar_name_is_split_at_its_first_equals_sign_as_given() {
        assert_eq!(
            split_sidecar(OsStr::new("set.part2.rar=/tmp/a=b")),
            Some(("set.part2.rar".into(), PathBuf::from("/tmp/a=b")))
        );
        assert_eq!(split_sidecar(OsStr::new("=path")), None);
        assert_eq!(split_sidecar(OsStr::new("name=")), None);
        assert_eq!(split_sidecar(OsStr::new("name")), None);
        #[cfg(unix)]
        {
            use std::os::unix::ffi::OsStrExt as _;
            let (name, path) =
                split_sidecar(OsStr::from_bytes(b"set-\xff.part2.rar=moved")).unwrap();
            assert_eq!(name.as_bytes(), b"set-\xff.part2.rar");
            assert_eq!(path, PathBuf::from("moved"));
        }
    }

    /// A `--sidecar` hint gives a name a POSIX shell takes back as the
    /// same bytes: plain names as they are, others as `$'…'` (#84 review).
    #[cfg(unix)]
    #[test]
    fn a_sidecar_hint_quotes_a_name_for_the_shell() {
        use std::os::unix::ffi::OsStrExt as _;
        let argument = |bytes: &[u8]| sidecar_name_argument(OsStr::from_bytes(bytes), "shown");
        assert_eq!(argument(b"set.part2.rar"), "set.part2.rar");
        assert_eq!(argument(b"my set.part2.rar"), "$'my set.part2.rar'");
        assert_eq!(argument(b"set-\xff.rar.002"), "$'set-\\xff.rar.002'");
        assert_eq!(argument(b"it's\\a\n.r00"), "$'it\\'s\\\\a\\x0a.r00'");
        assert_eq!(
            argument("caf\u{e9}.part2.rar".as_bytes()),
            "$'caf\u{e9}.part2.rar'"
        );
    }

    #[test]
    fn a_streamed_member_replaces_its_field_and_keeps_the_sorted_order() {
        let serde_json::Value::Object(fields) = serde_json::json!({"a": 1, "entries": [], "z": 2})
        else {
            unreachable!("an object literal");
        };
        let document = Document::new(
            "list",
            WithMember {
                fields,
                key: "entries",
                value: &[3, 4],
            },
        );
        assert_eq!(
            serde_json::to_string(&document).unwrap(),
            r#"{"data":{"a":1,"entries":[3,4],"z":2},"kind":"list","schema_version":2}"#
        );
        let mut written = Vec::new();
        assert_eq!(stream_json(&document, &mut written).code, 0);
        let parsed: serde_json::Value = serde_json::from_slice(&written).unwrap();
        assert_eq!(parsed["data"]["entries"], serde_json::json!([3, 4]));
    }

    #[test]
    fn a_blocked_extraction_points_to_the_review() {
        let error = ArchiveError::OutputConflicts {
            count: 1,
            paths: vec!["target".into()],
        };
        let output = archive_error(error, false);
        assert_eq!(output.code, 4);
        assert!(output.text.contains("\"target\""), "{}", output.text);
        assert!(output.text.contains("--dry-run"), "{}", output.text);
    }

    #[test]
    fn failed_and_cancelled_extraction_reports_keep_retained_output_details() {
        for (status, error) in [
            (ExtractionStatus::Cancelled, ArchiveError::Cancelled),
            (
                ExtractionStatus::Failed,
                ArchiveError::InvalidArchive("CRC mismatch".into()),
            ),
        ] {
            let report = ExtractionReport {
                destination: "retained output".into(),
                destination_created: true,
                status,
                entries_planned: 2,
                completed_entries: vec![0],
                files_written: 1,
                links_created: 0,
                directories_created: 1,
                directories_merged: 0,
                replaced: Vec::new(),
                kept_both: Vec::new(),
                changed_names: Vec::new(),
                guessed_names: Vec::new(),
                relative_paths: 0,
                relative_links: 0,
                outputs: Vec::new(),
                #[cfg(target_os = "macos")]
                retained: None,
                skipped: Vec::new(),
                damage: None,
                archive_damage: None,
                contents_in_doubt: false,
                bytes_written: 23,
                crc32_verified: false,
                incomplete: Some(IncompleteExtractionEntry {
                    entry_id: 1,
                    path: "folder/pending.txt".into(),
                    bytes_written: 3,
                    replacing: false,
                }),
                error: Some(error),
                download_mark: DownloadMarkOutcome::NotStored,
                metadata: None,
                metadata_policy: None,
                warnings: vec!["the destination cannot store the mark".into()],
                apple_double: Vec::new(),
            };
            let expected = serde_json::to_value(&report).unwrap();
            let output = extraction_report_output("snapshot", "revision", report, true, None);
            // Without a signal, a cancelled extraction reports 130, as
            // after Ctrl+C.
            let code = if status == ExtractionStatus::Cancelled {
                130
            } else {
                4
            };
            assert_eq!(output.code, code);
            let value: serde_json::Value = serde_json::from_str(&output.text).unwrap();
            assert_eq!(value["kind"], "error");
            assert_eq!(value["data"]["exit_code"], code);
            assert_eq!(value["data"]["extraction"], expected);
            assert_eq!(value["data"]["error"], expected["error"]);
            assert_eq!(value["data"]["snapshot_id"], "snapshot");
            assert_eq!(value["data"]["extraction"]["download_mark"], "not_stored");
        }
    }

    #[test]
    fn extraction_text_names_the_file_whose_flush_failed() {
        let report = ExtractionReport {
            destination: "share/output".into(),
            destination_created: true,
            status: ExtractionStatus::Failed,
            entries_planned: 3,
            completed_entries: vec![0],
            files_written: 1,
            links_created: 0,
            directories_created: 0,
            directories_merged: 0,
            replaced: Vec::new(),
            kept_both: Vec::new(),
            changed_names: Vec::new(),
            guessed_names: Vec::new(),
            relative_paths: 0,
            relative_links: 0,
            outputs: Vec::new(),
            #[cfg(target_os = "macos")]
            retained: None,
            skipped: Vec::new(),
            damage: None,
            archive_damage: None,
            contents_in_doubt: false,
            bytes_written: 11,
            crc32_verified: false,
            incomplete: Some(IncompleteExtractionEntry {
                entry_id: 1,
                path: "b.txt".into(),
                bytes_written: 6,
                replacing: false,
            }),
            error: Some(ArchiveError::Io(
                "\"b.txt\" could not be flushed to the network volume: Disk quota exceeded".into(),
            )),
            download_mark: DownloadMarkOutcome::Absent,
            metadata: None,
            metadata_policy: None,
            warnings: Vec::new(),
            apple_double: Vec::new(),
        };
        let output = extraction_report_output("snapshot", "revision", report, false, None);
        assert_eq!(output.code, 4);
        for line in [
            "error: extraction failed: archive I/O failed: \"b.txt\" could not be flushed to the network volume: Disk quota exceeded\n",
            "Completed entries: 1 of 3\n",
            "Incomplete entry: 1 b.txt (6 bytes; not verified)\n",
        ] {
            assert!(output.text.contains(line), "{}", output.text);
        }
        assert!(!output.text.contains("Data verified"), "{}", output.text);
    }

    #[test]
    fn extraction_text_prints_each_warning_on_its_own_line() {
        let report = |status| ExtractionReport {
            destination: "output".into(),
            destination_created: true,
            status,
            entries_planned: 1,
            completed_entries: vec![0],
            files_written: 1,
            links_created: 0,
            directories_created: 0,
            directories_merged: 0,
            replaced: Vec::new(),
            kept_both: Vec::new(),
            changed_names: Vec::new(),
            guessed_names: Vec::new(),
            relative_paths: 0,
            relative_links: 0,
            outputs: Vec::new(),
            #[cfg(target_os = "macos")]
            retained: None,
            skipped: Vec::new(),
            damage: None,
            archive_damage: None,
            contents_in_doubt: false,
            bytes_written: 4,
            crc32_verified: true,
            incomplete: None,
            error: (status == ExtractionStatus::Failed)
                .then(|| ArchiveError::InvalidArchive("CRC mismatch".into())),
            download_mark: DownloadMarkOutcome::NotStored,
            metadata: None,
            metadata_policy: None,
            warnings: vec!["the destination cannot store the mark".into()],
            apple_double: Vec::new(),
        };
        for status in [ExtractionStatus::Completed, ExtractionStatus::Failed] {
            let output =
                extraction_report_output("snapshot", "revision", report(status), false, None);
            assert!(
                output
                    .text
                    .contains("\nWarning: the destination cannot store the mark\n"),
                "{}",
                output.text
            );
        }
    }
}
mod filename_commands;
mod integrity;
mod listing_csv;

/// `copy`: stage copies of the selected files and folders in `--to` and save.
fn copy_entries(
    snapshot: &ArchiveSnapshot,
    options: &ArchiveOptions,
    cancel: &CancellationToken,
) -> Output {
    let targets = options
        .entries
        .iter()
        .map(|id| RenameTarget::Entry(*id))
        .chain(
            options
                .folders
                .iter()
                .map(|folder| RenameTarget::Folder(folder)),
        )
        .collect::<Vec<_>>();
    let removed = BTreeSet::new();
    let no_edits = ArchiveEdits {
        removed: &removed,
        renamed: &Default::default(),
        utf8: &Default::default(),
        archive_comment: None,
        new_folders: &NewFolders::new(),
        files: &arcforge_core::archive::NO_STAGED_FILES,
    };
    let destination = options
        .destination
        .as_deref()
        .expect("validated destination");
    let plan = match plan_copy(snapshot, no_edits, &targets, destination, cancel) {
        Ok(plan) => plan,
        Err(error) => {
            return filename_commands::save_operation_error(snapshot, error, options.json);
        }
    };
    let files = StagedFiles {
        copied: plan.copied,
        ..StagedFiles::new()
    };
    let edits = ArchiveEdits {
        files: &files,
        new_folders: &plan.new_folders,
        ..no_edits
    };
    if options.dry_run {
        return rewrite_metadata_output(snapshot, edits, options, cancel);
    }
    let result = options
        .save_edits(snapshot, edits, cancel)
        .map(|saved| (saved, plan.top));
    match result {
        Ok((saved, top)) if options.json => json_output(serde_json::json!({
            "kind": "copy",
            "data": {
                "report": saved.report,
                "copies": top.iter().map(|path| &**path).collect::<Vec<_>>(),
            },
        })),
        Ok((saved, top)) => {
            let mut text = String::new();
            for path in &top {
                text.push_str(&format!("Copy: {}\n", escape_display(path)));
            }
            text.push_str(&format!(
                "Saved {} ({} copied).",
                escape_display(&saved.report.destination),
                saved.report.entries_copied,
            ));
            Output {
                code: 0,
                text: saved_text(text, &saved),
            }
        }
        Err(error) => filename_commands::save_operation_error(snapshot, error, options.json),
    }
}
