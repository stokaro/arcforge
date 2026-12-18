use std::collections::BTreeSet;
use std::ffi::{OsStr, OsString};
use std::fmt::Write as _;
use std::path::{Path, PathBuf};
use std::rc::Rc;

use arcforge_core::archive::cab::CAB_CREATE_POLICY;
use arcforge_core::archive::post_action::{
    ArchivedInputs, PostActionOperation, PreparedPostActions, WrittenArchive,
};
use arcforge_core::archive::preset::{
    CreateOutputs, CreatePreset, CreateRequest, Destination as Resolved, PasswordPolicy,
    PresetFormat, PresetLevel, ZipCompression,
};
use arcforge_core::archive::rar::{
    RAR_CREATE_POLICY, RAR_DEFAULT_LEVEL, RAR_LEVELS, RAR_SMALLEST_CHOICE, RAR_SMALLEST_LEVEL,
    RarRecoveryVolumes, RarVersion, RarWriteOptions,
};
use arcforge_core::archive::sevenz::{
    SEVENZ_CREATE_POLICY, SEVENZ_DEFAULT_LEVEL, SEVENZ_LEVELS, SevenZipWriteOptions,
};
use arcforge_core::archive::stream::{STREAM_CREATE_POLICY, StreamFormat, StreamWriteOptions};
use arcforge_core::archive::tar::{TarVariant, TarWriteOptions};
use arcforge_core::archive::wim::{WIM_CREATE_POLICY, WimCompression, WimWriteOptions};
use arcforge_core::archive::{
    ArchiveError, BatchOutput, CreateCompression, CreateFormat, CreateOptions, CreatePhase,
    CreateProgress, InputFilter, InputLimits, NewArchiveEncryption, StreamLimits, WorkPhase,
    WorkProgress, WorkProgressSink, ZIP_DEFLATE_LEVELS, ZipSizeMode, check_create_batch,
    check_creation, create_archive_batch_encrypted, create_archive_encrypted, escape_display,
    plan_create_batch, plan_filtered_archive_inputs,
};
use arcforge_core::settings::ZipWriteProfile;

use super::filter::FilterArguments;
use super::password::{self, PasswordSource};
use super::post_actions;
use super::preset::{self, PresetArguments};
use super::{
    Output, STREAM_LIMIT_OPTIONS, ZIP_WRITE_LIMITS, archive_error, json_output, plan_rows,
    set_stream_limit, sets_zip_limits, usage_error, write_metadata_policy, zip_write_profile,
};

struct Request {
    sources: Vec<PathBuf>,
    output: Destination,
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
        self.preset
            .as_ref()
            .map_or_else(String::new, |plan| plan.text().to_owned())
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
                        "the password of the new archive has to be asked for, which needs a terminal; in a script use --password-stdin"
                    } else {
                        "--ask-password needs a terminal; in a script use --password-stdin"
                    }));
                }
                match password::ask_new("Password for the new archive: ")
                    .map_err(|error| usage_error(&error))?
                {
                    password::Typed::Password(password) => password,
                    password::Typed::Nothing => {
                        return Err(Output {
                            code: 4,
                            text: "arcforge-cli: no password was given; nothing was created.\n"
                                .into(),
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

pub(super) fn run(args: &[OsString]) -> Output {
    let request = match parse(args) {
        Ok(request) => request,
        Err(error) => return usage_error(&error),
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
        CreatePhase::Writing | CreatePhase::RecoveryVolumes => WorkPhase::Writing,
        CreatePhase::Verifying => WorkPhase::CheckingWritten,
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
    let sources = match plan_filtered_archive_inputs(
        &request.sources,
        request.filter.as_ref(),
        &input_limits,
        &cancel,
    ) {
        Ok(plan) => plan,
        Err(error) => return archive_error(error, request.json),
    };
    let plan = sources.preview();
    let summary = plan.summary();
    if request.dry_run {
        let blocked = check_creation(
            &sources,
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
                    "encrypted": request.password != PasswordSource::None,
                    "names_encrypted": request.encrypt_names,
                    "blocked": blocked,
                    "plan": plan_json,
                    "metadata_policy": policy,
                    "summary": summary,
                    "warnings": warnings(&request.options, output),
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
            if let Some(encryption) = request.encryption_text() {
                let _ = writeln!(text, "{encryption}");
            }
            for warning in warnings(&request.options, output) {
                let _ = writeln!(text, "Warning: {}", escape_display(&warning));
            }
            write_metadata_policy(&mut text, policy);
            if let Some(error) = blocked {
                let _ = writeln!(text, "{}", escape_display(&error.to_string()));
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
    let volumes = matches!(
        &request.options.format,
        CreateFormat::Rar(rar) if rar.volume_size.is_some()
    );
    let progress = super::work_progress::WorkLine::new(if volumes {
        "Creating the volume set"
    } else {
        "Creating the archive"
    });
    let created = create_archive_encrypted(
        &sources,
        output,
        &request.options,
        encryption.as_ref(),
        &request.limits,
        &cancel,
        &mut |sample| report_creation(progress.sink(), sample),
    );
    drop(progress);
    if let (Ok(created), Some(after)) = (&created, &request.after) {
        after.wrote(&created.snapshot);
    }
    match created {
        Ok(created) if request.json => request.json_output(serde_json::json!({
            "kind": "create",
            "data": {
                "snapshot_id": created.snapshot.id,
                "metadata_revision": created.snapshot.metadata_revision,
                "encrypted": encryption.is_some(),
                "names_encrypted": request.encrypt_names,
                "report": created.report,
                "metadata_policy": created.metadata_policy,
                "warnings": warnings(&request.options, output),
            },
        })),
        Ok(created) => {
            let report = created.report;
            let mut text = match request.options.format {
                CreateFormat::Cab => format!(
                    "Created {} with {} stored files ({} bytes).\n",
                    escape_display(&report.destination),
                    report.files,
                    report.bytes_written,
                ),
                CreateFormat::Wim(wim) => format!(
                    "Created {} with {} files and {} folders (WIM, compression: {}, {} bytes).\n",
                    escape_display(&report.destination),
                    report.files,
                    report.folders,
                    wim.compression.label(),
                    report.bytes_written,
                ),
                CreateFormat::Zip => format!(
                    "Created {} with {} files and {} folders ({} bytes).\n",
                    escape_display(&report.destination),
                    report.files,
                    report.folders,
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
                    "Created {} with {} files and {} folders (7z, {}, {} bytes).\n",
                    escape_display(&report.destination),
                    report.files,
                    report.folders,
                    sevenz.summary(),
                    report.bytes_written
                ),
                CreateFormat::Rar(rar) => format!(
                    "Created {} with {} files and {} folders: {}, {} bytes.\n",
                    escape_display(&report.destination),
                    report.files,
                    report.folders,
                    rar.summary(),
                    report.bytes_written
                ),
                CreateFormat::Tar(tar) => format!(
                    "Created {} with {} files and {} folders: TAR {}, {} bytes.\n",
                    escape_display(&report.destination),
                    report.files,
                    report.folders,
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
            for warning in warnings(&request.options, output) {
                let _ = writeln!(text, "Warning: {}", escape_display(&warning));
            }
            if report.skipped != 0 {
                let _ = writeln!(text, "Skipped {} inputs.", report.skipped);
            }
            let _ = writeln!(text, "{}", created.metadata_policy.summary);
            for warning in &report.post_commit_warnings {
                let _ = writeln!(text, "{}", escape_display(warning));
            }
            Output { code: 0, text }
        }
        Err(error) => archive_error(error, request.json),
    }
}

/// Warnings about the chosen format and the name of `output` that do not
/// stop the creation.
fn warnings(options: &CreateOptions, output: &Path) -> Vec<String> {
    let mut warnings = Vec::new();
    if let CreateFormat::Rar(rar) = options.format {
        warnings.extend(rar.warning().map(str::to_owned));
    }
    let format = PresetFormat::of(&options.format);
    if let Some(suffix) = format.suffix_of_another(output) {
        warnings.push(format!(
            "the name ends in .{suffix}, but the format is {} (.{})",
            format.label(),
            format.extension()
        ));
    }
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
    let plan = match plan_create_batch(
        &request.sources,
        output,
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
                    "encrypted": request.password != PasswordSource::None,
                    "blocked": blocked,
                    "plan": plan_json,
                },
            }));
        }
        let mut text = request.plan_text();
        for planned in plan.archives() {
            match &planned.filename {
                Some(name) => {
                    let path = directory.join(name);
                    let _ = writeln!(text, "{}", escape_display(&path.to_string_lossy()));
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
        write_metadata_policy(&mut text, Some(plan.metadata_policy));
        if let Some(error) = blocked {
            let _ = writeln!(text, "{}", escape_display(&error.to_string()));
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
    if let (Ok(_), Some(after)) = (&created, &request.after) {
        after.wrote_all(
            planned
                .into_iter()
                .map(|(path, inputs)| WrittenArchive::open(&path, inputs, &cancel))
                .collect(),
        );
    }
    match created {
        Ok(batch) if request.json => {
            let mut data = serde_json::to_value(batch).unwrap_or_default();
            data["encrypted"] = encryption.is_some().into();
            request.json_output(serde_json::json!({"kind": "create-batch", "data": data}))
        }
        Ok(batch) => {
            let mut text = String::new();
            if !batch.destination_verified {
                text.push_str("The destination folder could no longer be verified. These are the paths used when saving.\n");
            }
            for report in batch.archives {
                let _ = writeln!(
                    text,
                    "Created {} ({} bytes).",
                    escape_display(&report.destination),
                    report.bytes_written
                );
                for warning in &report.post_commit_warnings {
                    let _ = writeln!(text, "{}", escape_display(warning));
                }
            }
            if let Some(encryption) = request.encryption_text() {
                let _ = writeln!(text, "{encryption}");
            }
            if batch.skipped != 0 {
                let _ = writeln!(text, "Skipped {} inputs.", batch.skipped);
            }
            let _ = writeln!(text, "{}", batch.metadata_policy.summary);
            Output { code: 0, text }
        }
        Err(error) => archive_error(error, request.json),
    }
}

fn parse(args: &[OsString]) -> Result<Request, String> {
    let mut args = args.iter();
    let mut sources = Vec::new();
    let mut output = None;
    let mut options = CreateOptions::default();
    let mut limit_flags = Vec::new();
    let mut zip_profile = None;
    let mut stored = None;
    let mut wim_compression = None;
    let mut level = None;
    // `--level smallest`: ArcForge's level past RAR's Best, for RAR 5 only.
    let mut smallest = false;
    let mut format = None;
    let mut size = false;
    let mut solid = false;
    let mut self_extracting = false;
    let mut tar_format = None;
    let mut volume_size = None;
    let mut recovery_record = None;
    let mut recovery_volumes = None;
    let mut json = false;
    let mut dry_run = false;
    let mut password = PasswordSource::None;
    let mut encrypt_names = false;
    let mut filter = FilterArguments::default();
    let mut preset = PresetArguments::default();
    let mut after = post_actions::Options::default();
    let mut seen = BTreeSet::new();
    while let Some(argument) = args.next() {
        if argument == "--" {
            sources.extend(args.map(PathBuf::from));
            break;
        }
        if !argument.as_encoded_bytes().starts_with(b"-") {
            sources.push(PathBuf::from(argument));
            continue;
        }
        let flag = argument
            .to_str()
            .ok_or_else(|| "use -- before an option-like input path".to_owned())?;
        if after.take(flag, &mut args)? {
            continue;
        }
        if !FilterArguments::REPEATABLE.contains(&flag) && !seen.insert(flag) {
            return Err(format!("{flag} may be used once"));
        }
        let mut value = || {
            args.next()
                .filter(|value| !value.as_encoded_bytes().starts_with(b"-"))
                .map(OsString::as_os_str)
                .ok_or_else(|| format!("{flag} requires a value"))
        };
        match flag {
            "--json" => json = true,
            "--dry-run" => dry_run = true,
            "--skip-problems" => options.skip_problems = true,
            "--solid" => solid = true,
            "--self-extracting" => self_extracting = true,
            "--encrypt-names" => encrypt_names = true,
            "--ask-password" | "--password-stdin" => {
                password.choose(PasswordSource::from_flag(flag).expect("a password flag"))?;
            }
            "--output" | "--separate-into" => {
                if output.is_some() {
                    return Err("choose either --output ZIP or --separate-into DIR".into());
                }
                let path = PathBuf::from(value()?);
                if path.as_os_str().is_empty() {
                    return Err(format!("{flag} requires a path"));
                }
                output = Some(if flag == "--output" {
                    Destination::Combined(path)
                } else {
                    Destination::Separate(path)
                });
            }
            "--format" => format = Some(create_format(value()?.to_str())?),
            "--tar-format" => {
                tar_format = Some(match value()?.to_str() {
                    Some("ustar") => TarVariant::Ustar,
                    Some("pax") => TarVariant::Pax,
                    Some("gnu") => TarVariant::Gnu,
                    _ => return Err("--tar-format must be ustar, pax or gnu".into()),
                });
            }
            "--volume-size" => volume_size = Some(parse_volume_size(value()?.to_str())?),
            "--recovery-record" => {
                recovery_record = Some(parse_recovery_record(value()?.to_str())?);
            }
            "--recovery-volumes" => {
                recovery_volumes = Some(parse_recovery_volumes(value()?.to_str())?);
            }
            "--compression" => {
                let name = value()?.to_str().unwrap_or_default();
                wim_compression = WimCompression::from_id(name);
                stored = match (name, wim_compression) {
                    ("stored", _) => Some(true),
                    ("deflate", _) => Some(false),
                    (_, Some(_)) => None,
                    _ => {
                        return Err(
                            "--compression must be stored or deflate, or for a WIM stored, xpress or lzx"
                                .into(),
                        );
                    }
                };
            }
            "--level" => {
                let text = value()?.to_str();
                smallest = text == Some("smallest");
                level = if smallest {
                    None
                } else {
                    Some(
                        text.and_then(|text| text.parse::<u32>().ok())
                            .ok_or_else(|| "--level must be an integer or smallest".to_owned())?,
                    )
                };
            }
            "--size" => {
                size = true;
                options.size_mode = match value()?.to_str() {
                    Some("classic") => ZipSizeMode::Classic,
                    Some("auto") => ZipSizeMode::AllowZip64,
                    _ => return Err("--size must be classic or auto".into()),
                };
            }
            "--list-affected" => {
                return Err("create lists what goes into the archive with --dry-run".into());
            }
            _ if let Some(takes_value) = PresetArguments::takes_value(flag) => {
                let value = match takes_value {
                    true => value()?,
                    false => OsStr::new(""),
                };
                preset.set(flag, value)?;
            }
            _ if let Some(takes_value) = FilterArguments::takes_value(flag) => {
                let value = match takes_value {
                    true => value()?,
                    false => OsStr::new(""),
                };
                filter.set(flag, value)?;
            }
            _ if STREAM_LIMIT_OPTIONS.contains(&flag) => limit_flags.push((flag, value()?)),
            ZIP_WRITE_LIMITS => zip_profile = Some(zip_write_profile(value()?)?),
            _ => return Err(format!("unknown create option {flag:?}")),
        }
    }

    if preset.is_used() && self_extracting {
        return Err(
            "--self-extracting is not part of a preset; use --format 7z without --preset".into(),
        );
    }
    // `stored` is a choice of both formats; the other two belong to a WIM.
    let only_wim = wim_compression.is_some() && stored.is_none();
    if preset.is_used() && only_wim {
        return Err(
            "--compression xpress and lzx are not part of a preset; a WIM made with one uses lzx"
                .into(),
        );
    }
    if only_wim && !matches!(format, Some(Requested::Wim)) {
        return Err("--compression xpress and lzx apply to a WIM only (--format wim)".into());
    }
    if preset.is_used() {
        let chosen = Chosen {
            values: CreatePreset {
                format: format.map(PresetFormat::from),
                compression: stored.map(|stored| {
                    if stored {
                        ZipCompression::Stored
                    } else {
                        ZipCompression::Deflate
                    }
                }),
                level: level
                    .map(PresetLevel::Number)
                    .or(smallest.then_some(PresetLevel::Smallest)),
                zip64: size.then_some(options.size_mode == ZipSizeMode::AllowZip64),
                tar_format,
                solid: solid.then_some(true),
                volume_size,
                recovery_record,
                recovery_volumes,
                outputs: output.as_ref().map(|output| match output {
                    Destination::Combined(_) => CreateOutputs::One,
                    Destination::Separate(_) => CreateOutputs::Each,
                }),
                filter: filter.chosen_rules()?,
                gitignore: filter.wants_inputs().then_some(true),
                encrypt_names: encrypt_names.then_some(true),
                after: after.into_plan()?,
                ..CreatePreset::default()
            },
            output,
            zip_profile,
            limit_flags,
            password,
            skip_problems: options.skip_problems,
            json,
            dry_run,
        };
        return chosen.with_preset(preset, sources);
    }
    if sets_zip_limits(zip_profile) && !matches!(format, None | Some(Requested::Zip)) {
        return Err(format!(
            "{ZIP_WRITE_LIMITS} standard and large-archives set limits for a ZIP only; another format accepts no-limits and has no write limits unless a --max-* option sets one"
        ));
    }
    if tar_format.is_some() && !matches!(format, Some(Requested::Tar(_))) {
        return Err("--tar-format applies to TAR formats only (--format tar, tar.gz, ...)".into());
    }
    if solid && !matches!(format, Some(Requested::Rar(_) | Requested::SevenZip)) {
        return Err("--solid applies to RAR and 7z only".into());
    }
    if self_extracting && !matches!(format, Some(Requested::SevenZip)) {
        return Err("--self-extracting writes a 7z archive: add --format 7z".into());
    }
    if self_extracting && password != PasswordSource::None {
        return Err(
            "a self-extracting archive cannot have a password: the program that unpacks it does not decrypt"
                .into(),
        );
    }
    if volume_size.is_some() && !matches!(format, Some(Requested::Rar(_))) {
        return Err("--volume-size writes RAR volume sets only (--format rar or rar4)".into());
    }
    if recovery_record.is_some() && !matches!(format, Some(Requested::Rar(_))) {
        return Err("--recovery-record applies to RAR only (--format rar or rar4)".into());
    }
    if recovery_volumes.is_some()
        && !(matches!(format, Some(Requested::Rar(RarVersion::Rar5))) && volume_size.is_some())
    {
        return Err(
            "--recovery-volumes needs a RAR 5 volume set (--format rar with --volume-size)".into(),
        );
    }
    if smallest && !matches!(format, Some(Requested::Rar(RarVersion::Rar5))) {
        return Err(format!(
            "--level smallest packs RAR 5 only (--format rar): {RAR_SMALLEST_CHOICE}"
        ));
    }
    if encrypt_names && password == PasswordSource::None {
        return Err(
            "--encrypt-names needs a password: add --ask-password or --password-stdin".into(),
        );
    }
    match format {
        None | Some(Requested::Zip) => {
            options.compression = if stored == Some(true) {
                if level.is_some() {
                    return Err("--level applies only to Deflate".into());
                }
                CreateCompression::Stored
            } else {
                CreateCompression::Deflate {
                    level: match level {
                        None => 6,
                        Some(level) => u8::try_from(level)
                            .ok()
                            .filter(|level| ZIP_DEFLATE_LEVELS.contains(level))
                            .ok_or_else(|| "--level must be an integer from 1 to 9".to_owned())?,
                    },
                }
            };
        }
        Some(Requested::Cab) => {
            if stored.is_some() || level.is_some() || size {
                return Err("CAB stores files without compression. Omit --compression, --level, and --size.".into());
            }
            if matches!(output, Some(Destination::Separate(_))) {
                return Err(SEPARATE_FORMATS.into());
            }
            options.format = CreateFormat::Cab;
        }
        Some(Requested::Wim) => {
            if stored == Some(false) || level.is_some() || size {
                return Err(
                    "a WIM takes --compression stored, xpress or lzx, and no --level or --size"
                        .into(),
                );
            }
            if matches!(output, Some(Destination::Separate(_))) {
                return Err(SEPARATE_FORMATS.into());
            }
            options.format = CreateFormat::Wim(WimWriteOptions {
                compression: wim_compression.unwrap_or_default(),
            });
        }
        Some(Requested::SevenZip) => {
            if stored.is_some() || size {
                return Err(
                    "--compression and --size apply to ZIP only; 7z --level 0 stores".into(),
                );
            }
            if matches!(output, Some(Destination::Separate(_))) {
                return Err(SEPARATE_FORMATS.into());
            }
            let level = match level {
                None => SEVENZ_DEFAULT_LEVEL,
                Some(level) => u8::try_from(level)
                    .ok()
                    .filter(|level| SEVENZ_LEVELS.contains(level))
                    .ok_or_else(|| "7z --level must be an integer from 0 to 9".to_owned())?,
            };
            options.format = CreateFormat::SevenZip(SevenZipWriteOptions {
                level,
                solid,
                self_extracting,
            });
        }
        Some(Requested::Rar(version)) => {
            if stored.is_some() || size {
                return Err(
                    "--compression and --size apply to ZIP only; RAR --level 0 stores".into(),
                );
            }
            if matches!(output, Some(Destination::Separate(_))) {
                return Err(SEPARATE_FORMATS.into());
            }
            let level = match level {
                None if smallest => RAR_SMALLEST_LEVEL,
                None => RAR_DEFAULT_LEVEL,
                Some(level) => u8::try_from(level)
                    .ok()
                    .filter(|level| RAR_LEVELS.contains(level))
                    .ok_or_else(|| {
                        format!(
                            "RAR --level must be an integer from {} to {}",
                            RAR_LEVELS.start(),
                            RAR_LEVELS.end()
                        )
                    })?,
            };
            if solid && level == 0 {
                return Err(
                    "--solid needs --level 1 to 5; level 0 stores each file as it is".into(),
                );
            }
            let rar = RarWriteOptions {
                version,
                level,
                solid,
                volume_size,
                recovery_record,
                recovery_volumes,
            };
            if let Some(problem) = rar.encryption_problem(password != PasswordSource::None) {
                return Err(problem.trim_end_matches('.').to_owned());
            }
            if let Some(problem) = rar.recovery_problem() {
                return Err(problem.trim_end_matches('.').to_owned());
            }
            options.format = CreateFormat::Rar(rar);
        }
        Some(Requested::Stream(stream)) => {
            if stored.is_some() || size {
                return Err("--compression and --size apply to ZIP only".into());
            }
            let levels = stream.levels().unwrap_or(0..=0);
            let level = level.unwrap_or_else(|| stream.default_level().unwrap_or(0));
            if !levels.contains(&level) {
                return Err(if levels.start() == levels.end() {
                    format!("{} offers --level {} only", stream.name(), levels.start())
                } else {
                    format!(
                        "{} --level must be an integer from {} to {}",
                        stream.name(),
                        levels.start(),
                        levels.end()
                    )
                });
            }
            options.format = CreateFormat::Stream(StreamWriteOptions {
                format: stream,
                level,
            });
        }
        Some(Requested::Tar(compression)) => {
            if stored.is_some() || size {
                return Err(
                    "--compression and --size apply to ZIP only; choose the TAR's compression with --format, such as tar.gz".into(),
                );
            }
            if matches!(output, Some(Destination::Separate(_))) {
                return Err(SEPARATE_FORMATS.into());
            }
            let compression = match compression {
                None if level.is_some() => {
                    return Err(
                        "--level needs a compressed TAR format, such as tar.gz or tar.xz".into(),
                    );
                }
                None => None,
                Some(stream) => {
                    let levels = stream.levels().unwrap_or(0..=0);
                    let level = level.unwrap_or_else(|| stream.default_level().unwrap_or(0));
                    if !levels.contains(&level) {
                        return Err(format!(
                            "{} --level must be an integer from {} to {}",
                            stream.name(),
                            levels.start(),
                            levels.end()
                        ));
                    }
                    Some(StreamWriteOptions {
                        format: stream,
                        level,
                    })
                }
            };
            options.format = CreateFormat::Tar(TarWriteOptions {
                variant: tar_format.unwrap_or(TarVariant::Pax),
                compression,
            });
        }
    }
    if password != PasswordSource::None
        && let Some(problem) = options.format.encryption_problem(encrypt_names)
    {
        return Err(problem);
    }
    // A create has no write limits unless the command sets them: like
    // extraction, it is work the user started, with progress, and it stops
    // when interrupted. --zip-write-limits chooses another profile for a ZIP,
    // and a limit flag changes one value of it.
    let mut limits = if options.format == CreateFormat::Zip {
        zip_profile.unwrap_or_default().limits()
    } else {
        StreamLimits::user_started()
    };
    for (flag, value) in limit_flags {
        set_stream_limit(&mut limits, flag, value)?;
    }
    Ok(Request {
        sources,
        output: output
            .ok_or_else(|| "create requires --output ZIP or --separate-into DIR".to_owned())?,
        options,
        limits,
        json,
        dry_run,
        password,
        encrypt_names,
        filter: filter.finish()?.into_input(),
        preset: None,
        after: after.into_actions(json, dry_run)?,
    })
}

/// The options given beside a preset.
struct Chosen<'a> {
    values: CreatePreset,
    output: Option<Destination>,
    zip_profile: Option<ZipWriteProfile>,
    limit_flags: Vec<(&'a str, &'a OsStr)>,
    password: PasswordSource,
    skip_problems: bool,
    json: bool,
    dry_run: bool,
}

impl Chosen<'_> {
    fn with_preset(
        self,
        preset: PresetArguments,
        sources: Vec<PathBuf>,
    ) -> Result<Request, String> {
        let (resolved, plan) = preset.load()?.create(
            CreateRequest {
                explicit: self.values,
                path: self.output.map(|output| match output {
                    Destination::Combined(path) | Destination::Separate(path) => path,
                }),
                password_given: self.password != PasswordSource::None,
                zip_limits: self.zip_profile,
                preset: None,
                inputs: &sources,
            },
            self.dry_run,
        )?;
        let zip = resolved.options.format == CreateFormat::Zip;
        if sets_zip_limits(self.zip_profile) && !zip {
            return Err(format!(
                "{ZIP_WRITE_LIMITS} standard and large-archives set limits for a ZIP only, and the preset makes another format"
            ));
        }
        let mut limits = if zip {
            resolved.zip_limits.limits()
        } else {
            StreamLimits::user_started()
        };
        for (flag, value) in self.limit_flags {
            set_stream_limit(&mut limits, flag, value)?;
        }
        let output = match (resolved.destination, resolved.outputs) {
            (Resolved::Path(path), CreateOutputs::One) => Destination::Combined(path),
            (Resolved::Path(path), CreateOutputs::Each) => Destination::Separate(path),
            (Resolved::Ask, _) => {
                return Err(
                    "the preset asks for the destination: add --output ARCHIVE or --separate-into DIR"
                        .into(),
                );
            }
        };
        let mut filter = FilterArguments::default();
        filter.resolve(resolved.filter, resolved.gitignore);
        let mut after = post_actions::Options::default();
        after.resolve(resolved.after);
        Ok(Request {
            sources,
            output,
            options: CreateOptions {
                skip_problems: self.skip_problems,
                ..resolved.options
            },
            limits,
            json: self.json,
            dry_run: self.dry_run,
            password: match (self.password, resolved.password) {
                (PasswordSource::None, PasswordPolicy::Ask | PasswordPolicy::Stored(_)) => {
                    PasswordSource::Terminal
                }
                (given, _) => given,
            },
            encrypt_names: resolved.encrypt_names,
            filter: filter.finish()?.into_input(),
            preset: Some(plan),
            after: after.into_actions(self.json, self.dry_run)?,
        })
    }
}

const SEPARATE_FORMATS: &str =
    "--separate-into writes a ZIP, or with a stream --format a compressed file, for each input";

impl From<Requested> for PresetFormat {
    fn from(requested: Requested) -> Self {
        match requested {
            Requested::Zip => Self::Zip,
            Requested::Cab => Self::Cab,
            Requested::Wim => Self::Wim,
            Requested::Rar(version) => Self::Rar(version),
            Requested::SevenZip => Self::SevenZip,
            Requested::Stream(stream) => Self::Stream(stream),
            Requested::Tar(stream) => Self::Tar(stream),
        }
    }
}

enum Requested {
    Zip,
    Cab,
    Wim,
    Rar(RarVersion),
    SevenZip,
    Stream(StreamFormat),
    /// A TAR, raw or in the stream.
    Tar(Option<StreamFormat>),
}

/// The compression a TAR format name asks for: `tar`, `tar.gz`, `tgz`,
/// `tar.xz` and the like.
fn tar_format(text: &str) -> Option<Result<Option<StreamFormat>, String>> {
    let short = [
        ("tgz", StreamFormat::Gzip),
        ("tbz2", StreamFormat::Bzip2),
        ("txz", StreamFormat::Xz),
        ("tzst", StreamFormat::Zstd),
    ];
    let stream = if text == "tar" {
        return Some(Ok(None));
    } else if let Some(&(_, format)) = short.iter().find(|(name, _)| *name == text) {
        format
    } else {
        let suffix = text.strip_prefix("tar.")?;
        StreamFormat::automatic().find(|format| format.extension() == suffix)?
    };
    Some(if stream.writes() {
        Ok(Some(stream))
    } else {
        Err(format!(
            "ArcForge reads TARs in {}s and does not write them",
            stream.label()
        ))
    })
}

/// `zip`, `cab`, `wim`, `7z`, `rar` (RAR 5), `rar4`, a TAR format, or a stream
/// format this build writes.
fn create_format(text: Option<&str>) -> Result<Requested, String> {
    let text = text.unwrap_or_default();
    match text {
        "zip" => return Ok(Requested::Zip),
        "cab" => return Ok(Requested::Cab),
        "wim" => return Ok(Requested::Wim),
        "7z" => return Ok(Requested::SevenZip),
        "rar" | "rar5" => return Ok(Requested::Rar(RarVersion::Rar5)),
        "rar4" => return Ok(Requested::Rar(RarVersion::Rar4)),
        _ => {}
    }
    if let Some(tar) = tar_format(text) {
        return tar.map(Requested::Tar);
    }
    let writable: Vec<_> = StreamFormat::ALL
        .into_iter()
        .filter(|format| format.writes())
        .collect();
    match StreamFormat::ALL
        .into_iter()
        .find(|format| format.id() == text)
    {
        Some(format) if format.writes() => Ok(Requested::Stream(format)),
        Some(format) => Err(format!(
            "ArcForge reads {}s and does not write them",
            format.label()
        )),
        None => Err(format!(
            "--format must be zip, cab, wim, 7z, rar, rar4, tar, tar.gz, tar.bz2, tar.xz, tar.zst, tar.lz, tar.br, tar.zz, {}",
            writable
                .iter()
                .map(|format| format.id())
                .collect::<Vec<_>>()
                .join(", ")
        )),
    }
}

/// `--recovery-record`: a percent of the archive, 1 to 100, with or
/// without `%`, as `rar -rr3%` and `-rr3` give it.
fn parse_recovery_record(text: Option<&str>) -> Result<u8, String> {
    text.map(|text| text.strip_suffix('%').unwrap_or(text))
        .and_then(|text| text.parse::<u8>().ok())
        .filter(|percent| (1..=100).contains(percent))
        .ok_or_else(|| "--recovery-record must be a percent from 1 to 100, such as 3%".into())
}

/// `--recovery-volumes`: a count, or a percent of the volumes with `%`, as
/// `rar -rv2` and `-rv10%` give it.
fn parse_recovery_volumes(text: Option<&str>) -> Result<RarRecoveryVolumes, String> {
    let problem = || {
        "--recovery-volumes must be a count such as 2, or a percent of the volumes from 1% to 100%"
            .to_owned()
    };
    let text = text.ok_or_else(problem)?;
    match text.strip_suffix('%') {
        Some(percent) => percent
            .parse::<u8>()
            .ok()
            .filter(|percent| (1..=100).contains(percent))
            .map(RarRecoveryVolumes::Percent)
            .ok_or_else(problem),
        None => text
            .parse::<u16>()
            .ok()
            .filter(|count| *count >= 1)
            .map(RarRecoveryVolumes::Count)
            .ok_or_else(problem),
    }
}

/// `--volume-size`: bytes, or a number with k, m or g for 1,000, 1,000,000
/// or 1,000,000,000 bytes as `rar -v` reads them, or with KiB, MiB or GiB
/// for powers of 1,024.
fn parse_volume_size(text: Option<&str>) -> Result<u64, String> {
    parse_size(text, "--volume-size")
}

/// A positive byte count for `flag`, with an optional unit as
/// [`parse_volume_size`] reads it.
pub(super) fn parse_size(text: Option<&str>, flag: &str) -> Result<u64, String> {
    let invalid = || {
        format!(
            "{flag} must be a positive number of bytes, optionally with k, m, g, KiB, MiB or GiB"
        )
    };
    let text = text.ok_or_else(invalid)?.trim();
    let split = text
        .find(|character: char| !character.is_ascii_digit())
        .unwrap_or(text.len());
    let (digits, unit) = text.split_at(split);
    let unit_size: u64 = match unit.to_ascii_lowercase().as_str() {
        "" | "b" => 1,
        "k" | "kb" => 1_000,
        "m" | "mb" => 1_000_000,
        "g" | "gb" => 1_000_000_000,
        "kib" => 1 << 10,
        "mib" => 1 << 20,
        "gib" => 1 << 30,
        _ => return Err(invalid()),
    };
    digits
        .parse::<u64>()
        .ok()
        .and_then(|count| count.checked_mul(unit_size))
        .filter(|&size| size > 0)
        .ok_or_else(invalid)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn raw_decoders_are_not_tar_formats() {
        for name in ["tar.deflate", "tar.lzma2"] {
            assert!(tar_format(name).is_none(), "{name}");
        }
        assert!(tar_format("tar.lzma").unwrap().is_err());
    }

    fn limits(args: &[&str]) -> StreamLimits {
        let args: Vec<OsString> = args.iter().map(OsString::from).collect();
        parse(&args).unwrap().limits
    }

    fn refused(args: &[&str]) -> String {
        let args: Vec<OsString> = args.iter().map(OsString::from).collect();
        match parse(&args) {
            Err(error) => error,
            Ok(_) => panic!("{args:?} was accepted"),
        }
    }

    #[test]
    fn a_create_has_no_write_limits_unless_the_command_sets_them() {
        let zip = limits(&["--output", "a.zip", "--", "a"]);
        assert_eq!(zip.max_entries, u64::MAX);
        assert_eq!(zip.max_entry_bytes, u64::MAX);
        assert_eq!(zip.operation_timeout, std::time::Duration::MAX);
        for format in ["zip", "7z", "rar", "rar4", "gzip", "tar", "tar.gz"] {
            let open = limits(&["--output", "a.out", "--format", format, "--", "a"]);
            assert_eq!(open.max_entry_bytes, u64::MAX, "{format}");
            assert_eq!(open.max_total_bytes, u64::MAX, "{format}");
            assert_eq!(open.max_entries, u64::MAX, "{format}");
            assert_eq!(open.max_read_bytes, u64::MAX, "{format}");
        }
        // --zip-write-limits chooses one of the desktop's profiles for a ZIP.
        let standard = StreamLimits::default();
        let chosen = limits(&[
            "--zip-write-limits",
            "standard",
            "--output",
            "a.zip",
            "--",
            "a",
        ]);
        assert_eq!(chosen.max_entries, standard.max_entries);
        assert_eq!(chosen.max_entry_bytes, standard.max_entry_bytes);
        assert_eq!(chosen.max_total_bytes, standard.max_total_bytes);
        assert_eq!(chosen.max_read_bytes, standard.max_read_bytes);
        assert_eq!(chosen.operation_timeout, standard.operation_timeout);
        let large = limits(&[
            "--zip-write-limits",
            "large-archives",
            "--output",
            "a.zip",
            "--",
            "a",
        ]);
        assert_eq!(large.max_entries, u64::MAX);
        assert_eq!(large.max_entry_bytes, 16 << 30);
        let none = limits(&[
            "--zip-write-limits",
            "no-limits",
            "--output",
            "a.zip",
            "--",
            "a",
        ]);
        assert_eq!(none.max_entries, u64::MAX);
        // A limit flag changes one value of the profile, before or after it.
        let changed = limits(&[
            "--max-entries",
            "5",
            "--zip-write-limits",
            "standard",
            "--output",
            "a.zip",
            "--",
            "a",
        ]);
        assert_eq!(changed.max_entries, 5);
        assert_eq!(changed.max_entry_bytes, standard.max_entry_bytes);
        assert!(
            refused(&[
                "--zip-write-limits",
                "large",
                "--output",
                "a.zip",
                "--",
                "a"
            ])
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
                        "--output",
                        "a.out",
                        "--",
                        "a",
                    ])
                    .contains("set limits for a ZIP only"),
                    "{format} {profile}"
                );
            }
            let none = limits(&[
                "--zip-write-limits",
                "no-limits",
                "--format",
                format,
                "--output",
                "a.out",
                "--",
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
        let set = limits(&[
            "--max-entry-bytes",
            "4",
            "--output",
            "a.rar",
            "--format",
            "rar",
            "--",
            "a",
        ]);
        assert_eq!(set.max_entry_bytes, 4);
        assert_eq!(set.max_total_bytes, u64::MAX);
    }
}
