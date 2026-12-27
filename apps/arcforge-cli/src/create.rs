use std::fmt::Write as _;
use std::path::{Path, PathBuf};
use std::rc::Rc;

use arcforge_core::archive::cab::CAB_CREATE_POLICY;
use arcforge_core::archive::post_action::{
    ArchivedInputs, PostActionOperation, PreparedPostActions, WrittenArchive, display_path,
};
use arcforge_core::archive::preset::{
    CreateOutputs, CreatePreset, CreateRequest, Destination as Resolved, NamePattern,
    PasswordPolicy, PresetFormat, PresetLevel, ZipCompression,
};
use arcforge_core::archive::rar::{
    RAR_CREATE_POLICY, RAR_DEFAULT_LEVEL, RAR_SMALLEST_LEVEL, RarVersion, RarWriteOptions,
};
use arcforge_core::archive::sevenz::{
    SEVENZ_CREATE_POLICY, SEVENZ_DEFAULT_LEVEL, SevenZipWriteOptions,
};
use arcforge_core::archive::stream::{STREAM_CREATE_POLICY, StreamFormat, StreamWriteOptions};
use arcforge_core::archive::tar::{TarVariant, TarWriteOptions};
use arcforge_core::archive::wim::{WIM_CREATE_POLICY, WimWriteOptions};
use arcforge_core::archive::{
    ArchiveError, BatchOutput, CreateBatchPlan, CreateFormat, CreateOptions, CreatePhase,
    CreateProgress, CreateReport, CreatedFiles, InputFilter, InputLimits, InputPlan, ItemNote,
    LeftOut, NewArchiveEncryption, NewArchiveInputs, NotOpened, StreamLimits, VolumeKind,
    VolumeOptions, WorkPhase, WorkProgress, WorkProgressSink, ZipSizeMode, check_create_batch,
    check_creation, create_and_open_archive, create_archive_batch_encrypted, create_archive_files,
    escape_display, escape_message, plan_create_batch_with_names, plan_filtered_archive_inputs,
    volume_size_label,
};

use super::cli::args::Compression;
use super::cli::commands::Create;
use super::cli::usage::Usage;
use super::cli::{rules, style};
use super::filter::FilterArguments;
use super::options::{contradiction, limited, sets_zip_limits, unknown_suffix};
use super::password::{self, PasswordSource};
use super::preset::{self, PresetArguments};
use super::{
    Output, archive_error, envelope, json_output, plan_rows, post_actions, usage_error,
    warning_lines, write_metadata_policy,
};

struct Request {
    sources: Vec<PathBuf>,
    output: Destination,
    name_pattern: Option<NamePattern>,
    options: CreateOptions,
    limits: StreamLimits,
    json: bool,
    dry_run: bool,
    /// Where the new archive's password comes from; none leaves it
    /// unencrypted.
    password: PasswordSource,
    /// Encrypt the list of entries too.
    encrypt_names: bool,
    /// What stays out of the selected files and folders.
    filter: Option<InputFilter>,
    /// The plan the preset of this create gave.
    preset: Option<preset::Plan>,
    /// What follows a successful creation (`--after-*`).
    after: Option<Rc<post_actions::Actions>>,
}

impl Request {
    /// `document`, with the plan of the preset in its `data`.
    fn json_output(&self, mut document: serde_json::Value) -> Output {
        preset::Plan::add_to(self.preset.as_ref(), &mut document);
        json_output(document)
    }

    /// The plan of the preset, for the start of a dry run's text.
    fn plan_text(&self) -> String {
        let mut text = self
            .preset
            .as_ref()
            .map_or_else(String::new, |plan| plan.text().to_owned());
        if let Some(plan) = self.options.compression_plan() {
            let _ = writeln!(text, "{}", plan.description());
        }
        text
    }

    /// Whether an archive in several files is opened after it has its names:
    /// to compare it with the inputs that go, or for the revision of a volume
    /// set in the JSON.
    fn opens_volumes(&self) -> bool {
        let native = self
            .options
            .volumes()
            .is_some_and(|volumes| volumes.kind == VolumeKind::Native);
        self.json && native
            || self
                .after
                .as_ref()
                .is_some_and(|after| after.moves_sources())
    }

    /// "Encrypted with a password; the names too.", for an encrypted archive.
    fn encryption_text(&self) -> Option<&'static str> {
        match (self.password, self.encrypt_names) {
            (PasswordSource::None, _) => None,
            (_, false) => {
                Some("Encrypted with a password; the names of the entries stay readable.")
            }
            (_, true) => Some("Encrypted with a password, the names of the entries too."),
        }
    }

    /// The password and choices for the new archive, read now.
    fn encryption(&self) -> Result<Option<NewArchiveEncryption>, Output> {
        let stored = self.preset.as_ref().and_then(|plan| plan.stored.as_ref());
        if let Some(password) = stored.and_then(preset::system_password) {
            return Ok(Some(NewArchiveEncryption {
                password,
                encrypt_names: self.encrypt_names,
            }));
        }
        let password = match self.password {
            PasswordSource::None => return Ok(None),
            PasswordSource::Stdin => password::read_stdin().map_err(|error| usage_error(&error))?,
            PasswordSource::Terminal => {
                if !password::terminal_available() {
                    return Err(usage_error(if self.preset.is_some() {
                        "the password of the new archive has to be asked for, which needs a terminal. In a script use '--password-stdin'"
                    } else {
                        "'--ask-password' needs a terminal. In a script use '--password-stdin'"
                    }));
                }
                match password::ask_new("Password for the new archive: ")
                    .map_err(|error| usage_error(&error))?
                {
                    password::Typed::Password(password) => password,
                    password::Typed::Nothing => {
                        return Err(Output {
                            code: 4,
                            text: "error: no password was given; nothing was created.\n".into(),
                        });
                    }
                }
            }
        };
        Ok(Some(NewArchiveEncryption {
            password,
            encrypt_names: self.encrypt_names,
        }))
    }
}

enum Destination {
    Combined(PathBuf),
    Separate(PathBuf),
}

pub(super) fn run(create: Create) -> Output {
    let request = match request(create) {
        Ok(request) => request,
        Err(error) => return error.output(),
    };
    if let Some(plan) = &request.preset
        && !request.dry_run
        && !request.json
    {
        plan.show();
    }
    let output = match &request.output {
        Destination::Combined(path) => combined(&request, path),
        Destination::Separate(directory) => separate(&request, directory),
    };
    match &request.after {
        Some(after) => after.finish(output),
        None => output,
    }
}

/// A new archive or volume set shows its progress as a save does: the
/// entries written with their bytes, then those read back and checked.
pub(super) fn report_creation(sink: &WorkProgressSink, sample: CreateProgress) {
    let phase = match sample.phase {
        CreatePhase::Writing | CreatePhase::RecoveryVolumes | CreatePhase::Splitting => {
            WorkPhase::Writing
        }
        CreatePhase::Verifying => WorkPhase::CheckingWritten,
        CreatePhase::Opening => WorkPhase::Verifying,
        CreatePhase::Publishing => return,
    };
    sink.report(WorkProgress::step(
        phase,
        sample.entries_done,
        sample.entries_total,
        sample.bytes_done,
    ));
}

/// Check the plan for what follows, before anything is read or written.
fn prepare_post_actions(
    request: &Request,
    archives: &[PathBuf],
    result: &Path,
) -> Result<(), Output> {
    match &request.after {
        Some(after) => after.prepare(|plan, host| {
            PreparedPostActions::for_inputs(
                plan,
                PostActionOperation::Create,
                &request.sources,
                archives,
                result,
                host,
            )
        }),
        None => Ok(()),
    }
}

fn combined(request: &Request, output: &Path) -> Output {
    if let Err(refused) = prepare_post_actions(request, &[output.to_owned()], output) {
        return refused;
    }
    let input_limits = InputLimits::from(&request.limits);
    let cancel = super::interrupt::cancellation();
    // The ordinary text command never consumes the new document. Plans
    // exposed to the user or used for follow-up actions still need it.
    if let CreateFormat::Tar(options) = &request.options.format
        && request.options.volumes.is_none()
        && !request.dry_run
        && !request.json
        && request.filter.is_none()
        && request.after.is_none()
        && request.preset.is_none()
        && request.password == PasswordSource::None
        && !request.encrypt_names
    {
        let progress = super::work_progress::WorkLine::new("Creating the archive");
        let result = arcforge_core::archive::tar::create_tar_report(
            &request.sources,
            output,
            options,
            request.options.skip_problems,
            &request.limits,
            &cancel,
            &mut |sample| report_creation(progress.sink(), sample),
        );
        drop(progress);
        return match result {
            Ok((report, notes)) => show_created(
                request,
                &report,
                options.variant.create_policy().summary,
                notes,
            ),
            Err(error) => archive_error(error, false),
        };
    }
    let planned = match plan_filtered_archive_inputs(
        &request.sources,
        request.filter.as_ref(),
        &input_limits,
        &cancel,
    ) {
        Ok(plan) => plan,
        Err(error) => return archive_error(error, request.json),
    };
    // The plan as the format writes it: one that stores no links lists
    // them as left out.
    let sources = planned.for_format(&request.options.format);
    let sources = &*sources;
    let plan = sources.preview();
    let summary = plan.summary();
    if request.dry_run {
        let blocked = check_creation(
            sources,
            output,
            &request.options,
            request.password != PasswordSource::None,
            &request.limits,
            &cancel,
        )
        .err();
        // The plan maps each input to ZIP metadata. A stream stores only
        // data and a RAR archive keeps its own fields, so their policies say
        // what is kept instead.
        let policy = match request.options.format {
            CreateFormat::Cab => Some(CAB_CREATE_POLICY),
            CreateFormat::Wim(_) => Some(WIM_CREATE_POLICY),
            CreateFormat::Stream(_) => Some(STREAM_CREATE_POLICY),
            CreateFormat::Rar(_) => Some(RAR_CREATE_POLICY),
            CreateFormat::SevenZip(_) => Some(SEVENZ_CREATE_POLICY),
            CreateFormat::Tar(options) => Some(options.variant.create_policy()),
            CreateFormat::Zip => plan.metadata_policy,
        };
        let zip = request.options.format == CreateFormat::Zip;
        return if request.json {
            let mut plan_json = serde_json::to_value(plan).unwrap_or_default();
            if !zip && let Some(fields) = plan_json.as_object_mut() {
                fields.remove("metadata_policy");
                if let Some(items) = fields
                    .get_mut("items")
                    .and_then(|items| items.as_array_mut())
                {
                    for item in items.iter_mut().filter_map(|item| item.as_object_mut()) {
                        item.remove("metadata");
                    }
                }
            }
            request.json_output(serde_json::json!({
                "kind": "create-plan",
                "data": {
                    "destination": output.to_string_lossy(),
                    "options": request.options,
                    "compression_plan": request.options.compression_plan(),
                    "volumes": volume_plan(&request.options, sources, output),
                    "encrypted": request.password != PasswordSource::None,
                    "names_encrypted": request.encrypt_names,
                    "blocked": blocked,
                    "plan": plan_json,
                    "metadata_policy": policy,
                    "summary": summary,
                    "warnings": warnings(&request.options, plan),
                }
            }))
        } else {
            let mut text = request.plan_text();
            text.push_str(&plan_rows(plan, &summary, false, zip));
            if let CreateFormat::Stream(options) = request.options.format {
                let _ = writeln!(
                    text,
                    "One file as {} level {}, without a ZIP.",
                    options.format.name(),
                    options.level
                );
            }
            if let CreateFormat::Rar(options) = request.options.format {
                let _ = writeln!(text, "A {} archive.", options.summary());
            }
            if let CreateFormat::SevenZip(options) = request.options.format {
                let _ = writeln!(text, "A 7z archive with {}.", options.summary());
            }
            if let CreateFormat::Tar(options) = request.options.format {
                let _ = writeln!(text, "A TAR archive: {}.", options.summary());
            }
            if let CreateFormat::Wim(options) = request.options.format {
                let _ = writeln!(
                    text,
                    "A WIM with one image, compression: {}.",
                    options.compression.label()
                );
            }
            if let Some(volumes) = volume_text(&request.options, sources, output) {
                let _ = writeln!(text, "{volumes}");
            }
            if let Some(encryption) = request.encryption_text() {
                let _ = writeln!(text, "{encryption}");
            }
            for warning in warnings(&request.options, plan) {
                let _ = writeln!(text, "Warning: {warning}");
            }
            write_metadata_policy(&mut text, policy);
            if let Some(error) = blocked {
                let _ = writeln!(text, "{}", escape_message(&error.to_string()));
            }
            Output { code: 0, text }
        };
    }
    if let Some(after) = &request.after
        && let Err(error) = after.add_inputs(plan)
    {
        return archive_error(error, request.json);
    }
    let encryption = match request.encryption() {
        Ok(encryption) => encryption,
        Err(output) => return output,
    };
    let progress = super::work_progress::WorkLine::new(if request.options.volumes().is_some() {
        "Creating the volume set"
    } else {
        "Creating the archive"
    });
    let mut report = |sample| report_creation(progress.sink(), sample);
    let create = if request.opens_volumes() {
        create_and_open_archive
    } else {
        create_archive_files
    };
    let created = create(
        sources,
        output,
        &request.options,
        encryption.as_ref(),
        &request.limits,
        &cancel,
        &mut report,
    );
    drop(progress);
    let mut shown = match &created {
        Ok(created) if request.json => {
            let code = exit_code(created.report.is_complete());
            let snapshot = created.snapshot.as_ref();
            let mut data = serde_json::json!({
                "snapshot_id": snapshot.ok().map(|snapshot| &snapshot.id),
                "metadata_revision": snapshot.ok().map(|snapshot| &snapshot.metadata_revision),
                "encrypted": encryption.is_some(),
                "names_encrypted": request.encrypt_names,
                "report": created.report,
                "metadata_policy": created.metadata_policy,
                "warnings": warnings(&request.options, plan),
            });
            if let Some(reason) = not_opened(created) {
                data["not_opened"] = reason.to_string().into();
            }
            Output {
                code,
                ..request.json_output(serde_json::json!({"kind": "create", "data": data}))
            }
        }
        Ok(created) => show_created(
            request,
            &created.report,
            created.metadata_policy.summary,
            warnings(&request.options, plan),
        ),
        Err(error) => return archive_error(error.clone(), request.json),
    };
    if let Ok(created) = created {
        if let Some(reason) = not_opened(&created) {
            if shown.code == 0 {
                shown.code = super::post_actions::EXIT_CODE;
            }
            if !request.json {
                let _ = writeln!(
                    shown.text,
                    "The new archive was not opened again: {}.",
                    escape_message(&reason.to_string())
                );
            }
        }
        if let Some(after) = &request.after {
            after.created(created, output, encryption.as_ref());
        }
    }
    shown
}

/// 11 when the archive misses something that was asked for, as for an
/// extraction.
pub(super) fn exit_code(complete: bool) -> u8 {
    if complete {
        0
    } else {
        super::integrity::UNVERIFIED
    }
}

/// A line for each item that is not in the archive, and for each that is
/// there in another way than on disk.
pub(super) fn left_out_lines<'a>(
    left_out: impl Iterator<Item = &'a LeftOut>,
    notes: impl Iterator<Item = &'a ItemNote>,
) -> String {
    let mut text = String::new();
    for item in left_out {
        let _ = writeln!(
            text,
            "Skipped: {} ({})",
            escape_display(&item.path),
            escape_message(&item.reason.to_string())
        );
    }
    for item in notes {
        let _ = writeln!(
            text,
            "Changed: {} ({})",
            escape_display(&item.path),
            item.note
        );
    }
    text
}

/// "The archive was created without 7 items.", if some are missing.
pub(super) fn missing_line(left_out: usize, archives: &str) -> String {
    let items = match left_out {
        0 => return String::new(),
        1 => "1 item".to_owned(),
        count => format!("{count} items"),
    };
    format!("{archives} without {items}. Each “Skipped” line above says why.\n")
}

/// Why the archive is there but was not opened, when this was tried.
fn not_opened(created: &CreatedFiles) -> Option<&NotOpened> {
    created
        .snapshot
        .as_ref()
        .err()
        .filter(|reason| !matches!(reason, NotOpened::NotAsked))
}

/// What a dry run says of the volumes: their size, about how many there
/// are, and the names of the first and the last one of that many.
fn volume_plan(
    options: &CreateOptions,
    inputs: &NewArchiveInputs,
    output: &Path,
) -> Option<serde_json::Value> {
    let volumes = options.volumes()?;
    let estimate = options.volume_estimate(inputs)?;
    let name = |index| {
        options
            .volume_name(output, index, estimate.volumes)
            .map(|path| path.to_string_lossy().into_owned())
    };
    Some(serde_json::json!({
        "size": volumes.size,
        "kind": volumes.kind,
        "count": estimate.volumes,
        "fewer_when_compressed": estimate.compressed,
        "first": name(1),
        "last": name(estimate.volumes),
    }))
}

/// "Volumes of at most 100 MB: up to 12, from Backup.7z.001 on."
fn volume_text(
    options: &CreateOptions,
    inputs: &NewArchiveInputs,
    output: &Path,
) -> Option<String> {
    let volumes = options.volumes()?;
    let estimate = options.volume_estimate(inputs)?;
    let count = match (estimate.volumes, estimate.compressed) {
        (1, _) => "one".to_owned(),
        (count, true) => format!("up to {count}"),
        (count, false) => format!("about {count}"),
    };
    let name = |index| {
        options
            .volume_name(output, index, estimate.volumes)
            .and_then(|path| Some(escape_display(&path.file_name()?.to_string_lossy())))
    };
    let names = match (name(1), name(estimate.volumes)) {
        (Some(first), Some(last)) if first != last => format!(", {first} to {last}"),
        (Some(only), _) => format!(", {only}"),
        _ => String::new(),
    };
    Some(format!(
        "Volumes of at most {}: {count}{names}.",
        volume_size_label(volumes.size)
    ))
}

fn show_created(
    request: &Request,
    report: &CreateReport,
    policy: &str,
    warnings: Vec<String>,
) -> Output {
    let mut text = match request.options.format {
        CreateFormat::Cab => format!(
            "Created {} with {} stored files ({} bytes).\n",
            escape_display(&report.destination),
            report.files,
            report.bytes_written,
        ),
        CreateFormat::Wim(wim) => format!(
            "Created {} with {} (WIM, compression: {}, {} bytes).\n",
            escape_display(&report.destination),
            contents(report),
            wim.compression.label(),
            report.bytes_written,
        ),
        CreateFormat::Zip => format!(
            "Created {} with {} ({} bytes).\n",
            escape_display(&report.destination),
            contents(report),
            report.bytes_written
        ),
        CreateFormat::Stream(stream) => format!(
            "Created {} from one file: {} level {}, {} bytes.\n",
            escape_display(&report.destination),
            stream.format.name(),
            stream.level,
            report.bytes_written
        ),
        CreateFormat::SevenZip(sevenz) => format!(
            "Created {} with {} (7z, {}, {} bytes).\n",
            escape_display(&report.destination),
            contents(report),
            sevenz.summary(),
            report.bytes_written
        ),
        CreateFormat::Rar(rar) => format!(
            "Created {} with {}: {}, {} bytes.\n",
            escape_display(&report.destination),
            contents(report),
            rar.summary(),
            report.bytes_written
        ),
        CreateFormat::Tar(tar) => format!(
            "Created {} with {}: TAR {}, {} bytes.\n",
            escape_display(&report.destination),
            contents(report),
            tar.summary(),
            report.bytes_written
        ),
    };
    if let Some(program) = &report.self_extracting {
        let _ = writeln!(
            text,
            "It starts with {} for {} Windows ({} bytes, SHA-256 {}); the 7z archive starts at byte {}. Run it to extract into a new folder beside it.",
            program.program,
            match program.architecture.as_str() {
                "aarch64" => "Arm64",
                _ => "x64",
            },
            program.program_bytes,
            program.program_sha256,
            program.archive_offset
        );
    }
    if report.volumes.len() > 1 {
        let _ = writeln!(text, "Volumes:");
        for volume in &report.volumes {
            let _ = writeln!(text, "  {}", escape_display(&volume.to_string_lossy()));
        }
    }
    if !report.recovery_volumes.is_empty() {
        let _ = writeln!(text, "Recovery volumes:");
        for volume in &report.recovery_volumes {
            let _ = writeln!(text, "  {}", escape_display(&volume.to_string_lossy()));
        }
    }
    if let Some(encryption) = request.encryption_text() {
        let _ = writeln!(text, "{encryption}");
    }
    for warning in warnings {
        let _ = writeln!(text, "Warning: {warning}");
    }
    text.push_str(&left_out_lines(report.left_out.iter(), report.notes.iter()));
    if report.skipped != 0 {
        let _ = writeln!(text, "Skipped {} inputs.", report.skipped);
    }
    let _ = writeln!(text, "{}", policy);
    text.push_str(&warning_lines(&report.post_commit_warnings));
    text.push_str(&missing_line(
        report.left_out.len(),
        "The archive was created",
    ));
    Output {
        code: exit_code(report.is_complete()),
        text,
    }
}

/// "3 files and 2 folders", with the links apart when the archive stores
/// any.
fn contents(report: &CreateReport) -> String {
    if report.links == 0 {
        format!("{} files and {} folders", report.files, report.folders)
    } else {
        format!(
            "{} files, {} links and {} folders",
            report.files, report.links, report.folders
        )
    }
}

/// The warnings about the links each output of Separate Outputs stores.
fn batch_warnings(plan: &CreateBatchPlan) -> Vec<String> {
    plan.archives()
        .iter()
        .flat_map(|planned| planned.inputs.preview().warnings())
        .collect()
}

/// Warnings about the chosen format, and about the links the archive
/// stores, that do not stop the creation. A link warning quotes its path
/// and target with their special characters escaped already, so the text
/// prints it as it is.
fn warnings(options: &CreateOptions, plan: &InputPlan) -> Vec<String> {
    let mut warnings: Vec<String> = match options.format {
        CreateFormat::Rar(rar) => rar.warning().map(str::to_owned).into_iter().collect(),
        _ => Vec::new(),
    };
    warnings.extend(plan.warnings());
    warnings
}

/// One ZIP, or with a stream `--format` one compressed file, for each
/// selected input (#379).
fn separate(request: &Request, directory: &Path) -> Output {
    let input_limits = InputLimits::from(&request.limits);
    let cancel = super::interrupt::cancellation();
    let output = match BatchOutput::of(&request.options.format) {
        Ok(output) => output,
        Err(error) => return archive_error(error, request.json),
    };
    let plan = match plan_create_batch_with_names(
        &request.sources,
        output,
        request.name_pattern.as_ref(),
        request.filter.as_ref(),
        &input_limits,
        &cancel,
    ) {
        Ok(plan) => plan,
        Err(error) => return archive_error(error, request.json),
    };
    // The archives, and the inputs of each. An input without one is kept.
    let planned: Result<Vec<_>, ArchiveError> = plan
        .archives()
        .iter()
        .filter_map(|planned| {
            let path = directory.join(planned.filename.as_ref()?);
            Some(ArchivedInputs::new(planned.inputs.preview()).map(|inputs| (path, inputs)))
        })
        .collect();
    let planned = match planned {
        Ok(planned) => planned,
        Err(error) => return archive_error(error, request.json),
    };
    let archives: Vec<PathBuf> = planned.iter().map(|(path, _)| path.clone()).collect();
    if let Err(refused) = prepare_post_actions(request, &archives, directory) {
        return refused;
    }
    // A stream stores no time or permissions, so its plan leaves out what
    // each input's would become in a ZIP record, as for one stream.
    let zip = output == BatchOutput::Zip;
    if request.dry_run {
        let blocked = check_create_batch(
            &plan,
            directory,
            &request.options,
            request.password != PasswordSource::None,
            &request.limits,
            &cancel,
        )
        .err();
        if request.json {
            let mut plan_json = serde_json::to_value(&plan).unwrap_or_default();
            if let Some(archives) = plan_json["archives"].as_array_mut() {
                for (planned, archive) in plan.archives().iter().zip(archives) {
                    let Some(name) = &planned.filename else {
                        continue;
                    };
                    let path = directory.join(name);
                    archive["volumes"] =
                        volume_plan(&request.options, &planned.inputs, &path).into();
                }
            }
            if !zip {
                let items = plan_json["archives"]
                    .as_array_mut()
                    .into_iter()
                    .flatten()
                    .filter_map(|planned| planned["inputs"]["items"].as_array_mut())
                    .flatten();
                for item in items.filter_map(|item| item.as_object_mut()) {
                    item.remove("metadata");
                }
            }
            return request.json_output(serde_json::json!({
                "kind": "create-batch-plan",
                "data": {
                    "directory": directory.to_string_lossy(),
                    "options": request.options,
                    "compression_plan": request.options.compression_plan(),
                    "encrypted": request.password != PasswordSource::None,
                    "blocked": blocked,
                    "plan": plan_json,
                    "warnings": batch_warnings(&plan),
                },
            }));
        }
        let mut text = request.plan_text();
        for planned in plan.archives() {
            match &planned.filename {
                Some(name) => {
                    let path = directory.join(name);
                    let _ = writeln!(text, "{}", escape_display(&path.to_string_lossy()));
                    if let Some(volumes) = volume_text(&request.options, &planned.inputs, &path) {
                        let _ = writeln!(text, "{volumes}");
                    }
                }
                None => text.push_str("No archive for this input.\n"),
            }
            text.push_str(&plan_rows(
                planned.inputs.preview(),
                &planned.summary,
                false,
                zip,
            ));
        }
        if let CreateFormat::Stream(options) = request.options.format {
            let _ = writeln!(
                text,
                "Each file on its own as {} level {}, without a ZIP. A folder cannot be one.",
                options.format.name(),
                options.level
            );
        }
        if let Some(encryption) = request.encryption_text() {
            let _ = writeln!(text, "{encryption}");
        }
        for warning in batch_warnings(&plan) {
            let _ = writeln!(text, "Warning: {warning}");
        }
        write_metadata_policy(&mut text, Some(plan.metadata_policy));
        if let Some(error) = blocked {
            let _ = writeln!(text, "{}", escape_message(&error.to_string()));
        }
        return Output { code: 0, text };
    }
    let encryption = match request.encryption() {
        Ok(encryption) => encryption,
        Err(output) => return output,
    };
    let progress = super::work_progress::WorkLine::new(match output {
        BatchOutput::Zip => "Creating the archives",
        BatchOutput::Stream(_) => "Compressing the files",
    });
    let created = create_archive_batch_encrypted(
        &plan,
        directory,
        &request.options,
        encryption.as_ref(),
        &request.limits,
        &cancel,
        &mut |sample| report_creation(progress.sink(), sample.current),
    );
    drop(progress);
    if let (Err(ArchiveError::CreateBatchIncomplete { .. }), Some(after)) =
        (&created, &request.after)
    {
        after.stopped("not every archive was written");
    }
    if let (Ok(batch), Some(after)) = (&created, &request.after) {
        after.wrote_all(
            planned
                .into_iter()
                .zip(&batch.archives)
                .map(|((path, inputs), report)| {
                    WrittenArchive::open_created(
                        report,
                        &path,
                        encryption.as_ref(),
                        inputs,
                        &cancel,
                    )
                })
                .collect(),
        );
    }
    match created {
        Ok(batch) if request.json => {
            let code = exit_code(batch.left_out().next().is_none());
            let mut data = serde_json::to_value(batch).unwrap_or_default();
            data["encrypted"] = encryption.is_some().into();
            data["warnings"] = batch_warnings(&plan).into();
            Output {
                code,
                ..request.json_output(serde_json::json!({"kind": "create-batch", "data": data}))
            }
        }
        Ok(batch) => {
            let mut text = String::new();
            if !batch.destination_verified {
                text.push_str("The destination folder could no longer be verified. These are the paths used when saving.\n");
            }
            let left_out = batch.left_out().count();
            let missing = left_out_lines(
                batch.left_out(),
                batch.archives.iter().flat_map(|report| &report.notes),
            );
            for report in batch.archives {
                let volumes = match report.volumes.len() {
                    0 | 1 => String::new(),
                    count => format!(" in {count} volumes"),
                };
                let _ = writeln!(
                    text,
                    "Created {}{volumes} ({} bytes).",
                    escape_display(&report.destination),
                    report.bytes_written
                );
                text.push_str(&warning_lines(&report.post_commit_warnings));
            }
            if let Some(encryption) = request.encryption_text() {
                let _ = writeln!(text, "{encryption}");
            }
            for warning in batch_warnings(&plan) {
                let _ = writeln!(text, "Warning: {warning}");
            }
            text.push_str(&missing);
            if batch.skipped != 0 {
                let _ = writeln!(text, "Skipped {} inputs.", batch.skipped);
            }
            let _ = writeln!(text, "{}", batch.metadata_policy.summary);
            text.push_str(&missing_line(left_out, "The archives were created"));
            Output {
                code: exit_code(left_out == 0),
                text,
            }
        }
        Err(error) => archive_error(error, request.json),
    }
}

/// Where the new archives go, as the command says it.
fn destination(create: &mut Create) -> Result<Option<Destination>, Usage> {
    let all_inputs = |create: &mut Create| {
        if let Some(first) = create.archive.take() {
            create.inputs.insert(0, first);
        }
    };
    let output = if let Some(folder) = create.each.take() {
        all_inputs(create);
        Some(Destination::Separate(folder))
    } else if create.preset_destination.preset_destination {
        if create.preset.preset.is_none() && create.preset.preset_file.is_none() {
            return Err(Usage::prerequisite(
                "'--preset-destination' needs '--preset' or '--preset-file'",
            )
            .about("--preset-destination"));
        }
        all_inputs(create);
        None
    } else {
        let archive = create.archive.take().ok_or_else(|| {
            Usage::missing("'create' needs the new archive, and what to put into it")
                .about("<archive>")
        })?;
        Some(Destination::Combined(archive))
    };
    if create.inputs.is_empty() {
        return Err(Usage::missing(match &output {
            Some(Destination::Combined(archive)) => format!(
                "'create' needs at least one file or folder to put into {}",
                display_path(archive)
            ),
            _ => "'create' needs at least one file or folder".to_owned(),
        })
        .about("<input>..."));
    }
    Ok(output)
}

/// The format of the new archive, unless only the preset has it, and where
/// it is from, for an error. A name without a format in it needs `--format`.
fn chosen_format(
    format: Option<PresetFormat>,
    preset: Option<PresetFormat>,
    output: Option<&Destination>,
) -> Result<Option<PresetFormat>, Usage> {
    if let (Some(Destination::Combined(path)), Some((format, from))) = (
        output,
        format
            .map(|format| (format, "--format"))
            .or_else(|| preset.map(|format| (format, "--preset"))),
    ) {
        contradiction(format, path, from)?;
    }
    if format.is_some() || preset.is_some() {
        return Ok(format);
    }
    match output {
        Some(Destination::Combined(path)) => match PresetFormat::of_file_name(path) {
            Some(format) if format.writes() => Ok(Some(format)),
            Some(format) => Err(Usage::invalid(format!(
                "ArcForge reads {} and does not write it",
                format.name()
            ))
            .about("<archive>")
            .next("Run 'afc help formats' for the formats of new archives.")),
            None => Err(unknown_suffix(path)),
        },
        Some(Destination::Separate(_)) => Err(Usage::missing(
            "'--each' needs '--format', such as zip or gzip, because it names no archive",
        )
        .about("--format")),
        // The preset names the folder, and the settings the format.
        None => Ok(None),
    }
}

/// Refuse an option that does nothing for `format`.
fn check_options(create: &Create, format: PresetFormat, each: bool) -> Result<(), Usage> {
    let given = [
        ("compression", create.compression.is_some()),
        ("size", create.size.is_some()),
        ("level", create.level.is_some()),
        ("tar-format", create.tar_format.is_some()),
        ("solid", create.solid),
        ("dictionary-size", create.dictionary_size.is_some()),
        ("threads", create.threads.is_some()),
        ("solid-block-size", create.solid_block_size.is_some()),
        ("self-extracting", create.self_extracting.is_some()),
        ("volume-size", create.volume_size.is_some()),
        ("volume-kind", create.volume_kind.is_some()),
        ("recovery-record", create.recovery_record.is_some()),
        ("recovery-volumes", create.recovery_volumes.is_some()),
        // No limits is what every other format has too.
        (
            "zip-write-limits",
            sets_zip_limits(create.zip.zip_write_limits),
        ),
        ("each", each),
    ];
    for (option, given) in given {
        if given && !rules::applies(option, format) {
            return Err(Usage::conflict(format!(
                "'--{option}' does not apply to {}. It is for {}",
                format.name(),
                rules::listed(&rules::formats(option), "and")
            ))
            .about(format!("--{option}")));
        }
    }
    if let Some(compression) = create.compression {
        let fits = match format {
            PresetFormat::Wim => compression.wim().is_some(),
            _ => compression.zip(None).is_some(),
        };
        if !fits {
            return Err(Usage::conflict(format!(
                "'--compression {}' does not apply to {}. A ZIP takes deflate, stored, bzip2 or lzma, and a WIM stored, xpress or lzx",
                compression.name(),
                format.name()
            ))
            .about("--compression"));
        }
    }
    let Some(level) = create.level else {
        return Ok(());
    };
    let range = || {
        let (name, levels) = match create.compression {
            Some(method @ Compression::Bzip2) if format == PresetFormat::Zip => (
                method.name().to_owned(),
                Some("1 to 9, default 9".to_owned()),
            ),
            Some(method @ Compression::Lzma) if format == PresetFormat::Zip => (
                method.name().to_owned(),
                Some("1 to 9, default 6".to_owned()),
            ),
            _ => (format.name(), rules::levels(format)),
        };
        Usage::invalid(format!(
            "the level of {name} is {}",
            levels.unwrap_or_default()
        ))
        .about("--level")
    };
    match level {
        PresetLevel::Smallest if format != PresetFormat::Rar(RarVersion::Rar5) => {
            return Err(range());
        }
        PresetLevel::Number(level)
            if !format
                .levels()
                .is_some_and(|levels| levels.contains(&level)) =>
        {
            return Err(range());
        }
        _ => {}
    }
    if create.compression == Some(Compression::Stored) {
        return Err(Usage::conflict(
            "'--compression stored' compresses nothing, so '--level' does not apply",
        )
        .about("--level"));
    }
    // A 7z Copy block can group whole files without compressing them.
    if format != PresetFormat::SevenZip && create.solid && level == PresetLevel::Number(0) {
        return Err(Usage::conflict(
            "'--solid' needs a level above 0. Level 0 stores each file as it is",
        )
        .about("--solid"));
    }
    Ok(())
}

/// What `create` asks for, without a preset.
fn create_format(create: &Create, format: PresetFormat) -> Result<CreateFormat, Usage> {
    let number = |default: u8| match create.level {
        None => default,
        Some(PresetLevel::Smallest) => RAR_SMALLEST_LEVEL,
        Some(PresetLevel::Number(level)) => {
            u8::try_from(level).expect("the level is in the format's range")
        }
    };
    let stream = |format: StreamFormat| StreamWriteOptions {
        format,
        level: match create.level {
            Some(PresetLevel::Number(level)) => level,
            _ => format.default_level().unwrap_or(0),
        },
    };
    Ok(match format {
        PresetFormat::Zip => CreateFormat::Zip,
        PresetFormat::Cab => CreateFormat::Cab,
        PresetFormat::Wim => CreateFormat::Wim(WimWriteOptions {
            compression: create
                .compression
                .and_then(Compression::wim)
                .unwrap_or_default(),
        }),
        PresetFormat::SevenZip => CreateFormat::SevenZip(SevenZipWriteOptions {
            level: number(SEVENZ_DEFAULT_LEVEL),
            solid: create.solid,
            self_extracting: create.self_extracting.is_some(),
            sfx_x64: create.self_extracting == Some(crate::cli::commands::SfxTarget::X64),
            dictionary_size: create.dictionary_size,
            threads: create.threads,
            solid_block_size: create.solid_block_size,
        }),
        PresetFormat::Rar(version) => {
            if create.recovery_volumes.is_some() && create.volume_size.is_none() {
                return Err(Usage::prerequisite(
                    "'--recovery-volumes' is about a volume set and needs '--volume-size'",
                )
                .about("--recovery-volumes"));
            }
            let rar = RarWriteOptions {
                version,
                level: number(RAR_DEFAULT_LEVEL),
                solid: create.solid,
                volume_size: create.volume_size,
                recovery_record: create.recovery_record,
                recovery_volumes: create.recovery_volumes,
            };
            let encrypted = PasswordSource::from(create.encryption) != PasswordSource::None;
            if let Some(problem) = rar
                .encryption_problem(encrypted)
                .map(str::to_owned)
                .or_else(|| rar.recovery_problem())
            {
                return Err(Usage::conflict(problem));
            }
            CreateFormat::Rar(rar)
        }
        PresetFormat::Stream(format) => CreateFormat::Stream(stream(format)),
        PresetFormat::Tar(compression) => CreateFormat::Tar(TarWriteOptions {
            variant: create.tar_format.unwrap_or(TarVariant::Pax),
            compression: compression.map(stream),
        }),
    })
}

fn request(mut create: Create) -> Result<Request, Usage> {
    let preset = PresetArguments::from(create.preset.clone());
    let preset = preset.is_used().then(|| preset.load()).transpose()?;
    let in_volumes = create.volume_size.is_some()
        || preset
            .as_ref()
            .is_some_and(|preset| preset.volume_size().is_some());
    let numbered = if in_volumes && create.each.is_none() {
        numbered_volumes(&mut create)?
    } else {
        false
    };
    let output = destination(&mut create)?;
    let each = matches!(output, Some(Destination::Separate(_)));
    if let Some(preset) = &preset {
        return with_preset(create, output, numbered, preset);
    }
    let format = chosen_format(create.format, None, output.as_ref())?
        .expect("without a preset the format is known");
    note_format(&create, format);
    check_options(&create, format, each)?;
    check_numbered(numbered, format, output.as_ref())?;
    let password = PasswordSource::from(create.encryption);
    let encrypt_names = create.encryption.encrypt_names;
    if encrypt_names && password == PasswordSource::None {
        return Err(Usage::prerequisite(
            "'--encrypt-names' needs a password: add '--ask-password' or '--password-stdin'",
        )
        .about("--encrypt-names"));
    }
    let mut options = CreateOptions {
        format: create_format(&create, format)?,
        skip_problems: create.skip_problems,
        ..CreateOptions::default()
    };
    if let CreateFormat::SevenZip(seven) = options.format
        && let Some((setting, reason)) = seven.tuning_problems().next()
    {
        return Err(Usage::invalid(reason.to_owned())
            .about(format!("--{}", setting.key().replace('_', "-"))));
    }
    if let Some(size) = create.size {
        options.size_mode = size;
    }
    set_volumes(&create, numbered, &mut options)?;
    if format == PresetFormat::Zip {
        let level = match create.level {
            Some(PresetLevel::Number(level)) => {
                Some(u8::try_from(level).expect("the level is in the range of ZIP"))
            }
            _ => None,
        };
        options.compression = create
            .compression
            .unwrap_or(Compression::Deflate)
            .zip(level)
            .expect("the method is one of a ZIP");
    }
    if password != PasswordSource::None
        && let Some(problem) = options.format.encryption_problem(encrypt_names)
    {
        return Err(Usage::conflict(problem));
    }
    // A create has no write limits unless the command sets them: like
    // extraction, it is work the user started, with progress, and it stops
    // when interrupted. --zip-write-limits chooses another profile for a ZIP,
    // and a limit option changes one value of it.
    let base = if options.format == CreateFormat::Zip {
        create.zip.zip_write_limits.unwrap_or_default().limits()
    } else {
        StreamLimits::user_started()
    };
    Ok(Request {
        output: output.expect("without a preset the destination is given"),
        options,
        limits: limited(base, create.work, create.memory, create.entry_limits),
        json: create.json.json,
        dry_run: create.dry_run,
        password,
        encrypt_names,
        filter: FilterArguments::new(create.filter, create.gitignore.gitignore, false)
            .finish()?
            .into_input(),
        preset: None,
        name_pattern: None,
        after: post_actions::Options::from(create.after)
            .into_actions(create.json.json, create.dry_run)?,
        sources: create.inputs,
    })
}

/// Write the archive in the volumes that the command asks for. A RAR has
/// them in its format already.
fn set_volumes(create: &Create, numbered: bool, options: &mut CreateOptions) -> Result<(), Usage> {
    let Some(size) = create.volume_size else {
        return match create.volume_kind {
            Some(_) => Err(Usage::prerequisite(
                "'--volume-kind' is about the volumes of an archive and needs '--volume-size'",
            )
            .about("--volume-kind")),
            None => Ok(()),
        };
    };
    if !matches!(options.format, CreateFormat::Rar(_)) {
        options.volumes = Some(VolumeOptions {
            size,
            kind: create
                .volume_kind
                .or(numbered.then_some(VolumeKind::Numbered))
                .or(options.format.volume_kinds().first().copied())
                .unwrap_or(VolumeKind::Numbered),
        });
    }
    match options.volumes_problem() {
        Some(problem) => Err(Usage::invalid(problem).about("--volume-size")),
        None => Ok(()),
    }
}

/// Whether the command names the archive as its first numbered volume, such as
/// `name.zip.001`. The archive is `name.zip` then, which says the format.
fn numbered_volumes(create: &mut Create) -> Result<bool, Usage> {
    let first = |path: &&PathBuf| path.extension().is_some_and(|number| number == "001");
    let Some(path) = create.archive.as_ref().filter(first) else {
        return Ok(false);
    };
    let archive = path.with_extension("");
    if create.volume_kind == Some(VolumeKind::Native) {
        return Err(Usage::conflict(format!(
            "“{}” is the name of a numbered volume, and '--volume-kind native' writes others. Leave the option out, or name the archive “{}”",
            display_path(path),
            display_path(&archive)
        ))
        .about("--volume-kind"));
    }
    create.archive = Some(archive);
    Ok(true)
}

/// Refuse the name of a numbered volume for a RAR, whose format has other
/// names for its volumes.
fn check_numbered(
    numbered: bool,
    format: PresetFormat,
    output: Option<&Destination>,
) -> Result<(), Usage> {
    match output {
        Some(Destination::Combined(path)) if numbered && matches!(format, PresetFormat::Rar(_)) => {
            Err(Usage::invalid(format!(
                "a RAR numbers its volumes in another way, such as name.part1.rar: name the archive “{}”",
                display_path(path)
            ))
            .about("<archive>"))
        }
        _ => Ok(()),
    }
}

/// The method beside a preset, which keeps Deflate and Stored of a ZIP: a
/// WIM made with a preset uses LZX.
fn preset_compression(given: Option<Compression>) -> Result<Option<ZipCompression>, Usage> {
    let Some(given) = given else { return Ok(None) };
    given.preset().map(Some).ok_or_else(|| {
        let instead = if given.wim().is_some() {
            "A WIM made with a preset uses lzx"
        } else {
            "A ZIP made with a preset uses deflate or stored"
        };
        Usage::conflict(format!(
            "'--compression {}' is not part of a preset. {instead}",
            given.name()
        ))
        .about("--compression")
    })
}

/// With `--verbose`, say which format the name chose.
fn note_format(create: &Create, format: PresetFormat) {
    if create.format.is_none() && style::verbose() {
        envelope::note(&format!("The name says the format: {}.", format.label()));
    }
}

/// The options given beside a preset, resolved with it.
fn with_preset(
    create: Create,
    output: Option<Destination>,
    numbered: bool,
    preset: &preset::Loaded,
) -> Result<Request, Usage> {
    let each = matches!(output, Some(Destination::Separate(_)));
    let format = chosen_format(create.format, preset.format(), output.as_ref())?;
    if let Some(format) = format.filter(|_| preset.format().is_none()) {
        note_format(&create, format);
    }
    if let Some(format) = format.or(preset.format()) {
        check_numbered(numbered, format, output.as_ref())?;
    }
    let filter = FilterArguments::new(create.filter.clone(), create.gitignore.gitignore, false);
    let given = PasswordSource::from(create.encryption);
    let (resolved, plan) = preset.create(
        CreateRequest {
            explicit: CreatePreset {
                format,
                compression: preset_compression(create.compression)?,
                level: create.level,
                zip64: create.size.map(|size| size == ZipSizeMode::AllowZip64),
                tar_format: create.tar_format,
                solid: create.solid.then_some(true),
                dictionary_size: create.dictionary_size,
                threads: create.threads,
                solid_block_size: create.solid_block_size,
                volume_size: create.volume_size,
                volume_kind: create
                    .volume_kind
                    .or(numbered.then_some(VolumeKind::Numbered)),
                recovery_record: create.recovery_record,
                recovery_volumes: create.recovery_volumes,
                outputs: output.as_ref().map(|output| match output {
                    Destination::Combined(_) => CreateOutputs::One,
                    Destination::Separate(_) => CreateOutputs::Each,
                }),
                filter: filter.chosen_rules()?,
                gitignore: create.gitignore.gitignore.then_some(true),
                encrypt_names: create.encryption.encrypt_names.then_some(true),
                after: post_actions::Options::from(create.after.clone()).into_plan()?,
                ..CreatePreset::default()
            },
            path: output.map(|output| match output {
                Destination::Combined(path) | Destination::Separate(path) => path,
            }),
            password_given: given != PasswordSource::None,
            zip_limits: create.zip.zip_write_limits,
            preset: None,
            inputs: &create.inputs,
        },
        create.dry_run,
    )?;
    check_options(&create, PresetFormat::of(&resolved.options.format), each)?;
    let base = if resolved.options.format == CreateFormat::Zip {
        resolved.zip_limits.limits()
    } else {
        StreamLimits::user_started()
    };
    let output = match (resolved.destination, resolved.outputs) {
        (Resolved::Path(path), CreateOutputs::One) => Destination::Combined(path),
        (Resolved::Path(path), CreateOutputs::Each) => Destination::Separate(path),
        (Resolved::Ask, _) => {
            return Err(Usage::missing(
                "the preset asks for the destination: name the new archive first, or use '--each' with a folder",
            )
            .about("--preset-destination"));
        }
    };
    let mut filter = FilterArguments::default();
    filter.resolve(resolved.filter, resolved.gitignore);
    let mut after = post_actions::Options::default();
    after.resolve(resolved.after);
    Ok(Request {
        output,
        options: CreateOptions {
            skip_problems: create.skip_problems,
            ..resolved.options
        },
        limits: limited(base, create.work, create.memory, create.entry_limits),
        json: create.json.json,
        dry_run: create.dry_run,
        password: match (given, resolved.password) {
            (PasswordSource::None, PasswordPolicy::Ask | PasswordPolicy::Stored(_)) => {
                PasswordSource::Terminal
            }
            (given, _) => given,
        },
        encrypt_names: resolved.encrypt_names,
        filter: filter.finish()?.into_input(),
        preset: Some(plan),
        name_pattern: resolved.name_pattern,
        after: after.into_actions(create.json.json, create.dry_run)?,
        sources: create.inputs,
    })
}

#[cfg(test)]
mod tests {
    use std::ffi::OsString;

    use super::super::cli::{self, System, commands::Command};
    use super::*;

    #[test]
    fn a_preset_keeps_only_the_methods_of_a_zip() {
        assert_eq!(
            preset_compression(Some(Compression::Stored)).unwrap(),
            Some(ZipCompression::Stored)
        );
        assert_eq!(preset_compression(None).unwrap(), None);
        for method in [Compression::Xpress, Compression::Lzx] {
            let refused = preset_compression(Some(method)).unwrap_err();
            assert_eq!(refused.argument.as_deref(), Some("--compression"));
            assert!(
                refused
                    .message
                    .contains("A WIM made with a preset uses lzx")
            );
        }
        for method in [Compression::Bzip2, Compression::Lzma] {
            let refused = preset_compression(Some(method)).unwrap_err();
            assert!(refused.message.contains("uses deflate or stored"));
        }
    }

    #[test]
    fn raw_decoders_are_not_tar_formats() {
        for name in ["tar.deflate", "tar.lzma2", "tar.lzma"] {
            assert!(
                refused(&["--format", name, "a.out", "a"]).contains("'--format' takes"),
                "{name}"
            );
        }
    }

    /// The request of `afc create ARGS`, or what is wrong with it.
    fn create(args: &[&str]) -> Result<Request, String> {
        let args: Vec<OsString> = std::iter::once(&"create")
            .chain(args)
            .map(OsString::from)
            .collect();
        let parsed = match cli::read(&args, System::CURRENT) {
            Ok(cli::Request::Run(parsed)) => parsed,
            Ok(_) => panic!("{args:?} is not a command"),
            Err(error) => return Err(error.output().text),
        };
        let Some(Command::Create(create)) = parsed.command else {
            panic!("{args:?} is not a create");
        };
        request(*create).map_err(|error| error.output().text)
    }

    fn limits(args: &[&str]) -> StreamLimits {
        create(args).unwrap().limits
    }

    fn refused(args: &[&str]) -> String {
        match create(args) {
            Err(error) => error,
            Ok(_) => panic!("{args:?} was accepted"),
        }
    }

    #[test]
    fn a_create_has_no_write_limits_unless_the_command_sets_them() {
        let zip = limits(&["a.zip", "a"]);
        assert_eq!(zip.max_entries, u64::MAX);
        assert_eq!(zip.max_entry_bytes, u64::MAX);
        assert_eq!(zip.operation_timeout, std::time::Duration::MAX);
        for format in ["zip", "7z", "rar", "rar4", "gzip", "tar", "tar.gz"] {
            let open = limits(&["--format", format, "a.out", "a"]);
            assert_eq!(open.max_entry_bytes, u64::MAX, "{format}");
            assert_eq!(open.max_total_bytes, u64::MAX, "{format}");
            assert_eq!(open.max_entries, u64::MAX, "{format}");
            assert_eq!(open.max_read_bytes, u64::MAX, "{format}");
        }
        // --zip-write-limits chooses one of the desktop's profiles for a ZIP.
        let standard = StreamLimits::default();
        let chosen = limits(&["--zip-write-limits", "standard", "a.zip", "a"]);
        assert_eq!(chosen.max_entries, standard.max_entries);
        assert_eq!(chosen.max_entry_bytes, standard.max_entry_bytes);
        assert_eq!(chosen.max_total_bytes, standard.max_total_bytes);
        assert_eq!(chosen.max_read_bytes, standard.max_read_bytes);
        assert_eq!(chosen.operation_timeout, standard.operation_timeout);
        let large = limits(&["--zip-write-limits", "large-archives", "a.zip", "a"]);
        assert_eq!(large.max_entries, u64::MAX);
        assert_eq!(large.max_entry_bytes, 16 << 30);
        let none = limits(&["--zip-write-limits", "no-limits", "a.zip", "a"]);
        assert_eq!(none.max_entries, u64::MAX);
        // A limit flag changes one value of the profile, before or after it.
        let changed = limits(&[
            "--max-entries",
            "5",
            "--zip-write-limits",
            "standard",
            "a.zip",
            "a",
        ]);
        assert_eq!(changed.max_entries, 5);
        assert_eq!(changed.max_entry_bytes, standard.max_entry_bytes);
        assert!(
            refused(&["--zip-write-limits", "large", "a.zip", "a"])
                .contains("no-limits, standard or large-archives")
        );
        // Another format refuses a profile that sets limits, which it would
        // not apply, and accepts no-limits, the default, which asks for none.
        for format in ["7z", "rar", "tar"] {
            for profile in ["standard", "large-archives"] {
                assert!(
                    refused(&[
                        "--zip-write-limits",
                        profile,
                        "--format",
                        format,
                        "a.out",
                        "a",
                    ])
                    .contains("'--zip-write-limits' does not apply to"),
                    "{format} {profile}"
                );
            }
            let none = limits(&[
                "--zip-write-limits",
                "no-limits",
                "--format",
                format,
                "a.out",
                "a",
            ]);
            for value in [
                none.max_entries,
                none.max_entry_bytes,
                none.max_total_bytes,
                none.max_read_bytes,
            ] {
                assert_eq!(value, u64::MAX, "{format}");
            }
            assert_eq!(none.operation_timeout, std::time::Duration::MAX);
        }
        let set = limits(&["--max-entry-bytes", "4", "--format", "rar", "a.rar", "a"]);
        assert_eq!(set.max_entry_bytes, 4);
        assert_eq!(set.max_total_bytes, u64::MAX);
    }
}
