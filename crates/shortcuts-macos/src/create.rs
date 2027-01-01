//! Create Archive: one archive in the chosen folder.

use std::path::{Path, PathBuf};

use arcforge_core::archive::preset::{
    CreateOutputs, CreatePreset, CreateRequest as Plan, PasswordPolicy, Preset, PresetFormat,
    PresetLevel, proposed_archive_name, resolve_create,
};
use arcforge_core::archive::{
    CreateFormat, CreatePhase, FilterClock, FilterProgram, InputFilter, InputLimits, StreamLimits,
    create_archive_files, earlier_volumes, escape_display, plan_filtered_archive_inputs,
};

use crate::{CreateRequest, Failure, IfExists, Job, Outcome};

pub(crate) fn run(request: &CreateRequest, job: &Job) -> Result<Outcome, Failure> {
    if request.inputs.is_empty() {
        return Err(Failure::invalid(
            "Choose at least one file or folder to put into the archive.",
        ));
    }
    folder(&request.folder)?;
    let settings = crate::settings(request.settings.as_deref(), request.preset.as_deref())?;
    let mut explicit = CreatePreset::default();
    if let Some(name) = &request.format {
        explicit.format = Some(PresetFormat::parse(name).ok_or_else(|| {
            Failure::invalid(format!(
                "ArcForge does not know the format “{}”.",
                escape_display(name)
            ))
        })?);
    }
    explicit.level = request.level.map(PresetLevel::Number);
    let presets = settings.presets();
    let used = match request.preset.as_deref() {
        None => None,
        Some(name) => {
            let saved = presets.named(name).ok_or_else(|| {
                Failure::new(
                    "preset",
                    format!(
                        "There is no preset named “{}”. Check its name in ArcForge's settings.",
                        escape_display(name)
                    ),
                )
            })?;
            match &saved.value {
                Ok(Preset::Create(values)) => Some(arcforge_core::archive::preset::UsedPreset {
                    name,
                    values,
                    programs_approved: settings.preset_programs_approved(saved),
                }),
                Ok(Preset::Extract(_)) => {
                    return Err(Failure::new(
                        "preset",
                        format!(
                            "“{}” is a preset for extracting. Choose a preset for new archives.",
                            escape_display(name)
                        ),
                    ));
                }
                Err(reason) => {
                    return Err(Failure::new(
                        "preset",
                        format!(
                            "The preset “{}” cannot be used: {reason}.",
                            escape_display(name)
                        ),
                    ));
                }
            }
        }
    };
    // The action's folder replaces the preset's destination. The name
    // follows the format, so the plan is made with a stand-in first.
    let resolved = resolve_create(
        &Plan {
            explicit,
            path: Some(request.folder.join("Archive")),
            password_given: false,
            zip_limits: None,
            preset: used,
            inputs: &request.inputs,
        },
        &settings,
    );
    let preset_name = request.preset.as_deref().unwrap_or_default();
    if !resolved.after.is_empty() || !resolved.unapproved_programs.is_empty() {
        return Err(Failure::new(
            "preset",
            format!(
                "The preset “{}” has steps after the archive is written, such as running a program or moving the files. The Shortcuts action does not run them: use a preset without them, and add the steps to the shortcut.",
                escape_display(preset_name)
            ),
        ));
    }
    if resolved.password != PasswordPolicy::None {
        return Err(Failure::new(
            "password_unavailable",
            format!(
                "The preset “{}” protects the archive with a password. The Shortcuts actions cannot read saved passwords yet, so they do not create encrypted archives.",
                escape_display(preset_name)
            ),
        ));
    }
    if resolved.outputs == CreateOutputs::Each {
        return Err(Failure::new(
            "preset",
            format!(
                "The preset “{}” makes one archive for each item. The action makes one archive: use Repeat with Each in the shortcut instead.",
                escape_display(preset_name)
            ),
        ));
    }
    let problems = resolved.problems(None);
    if !problems.is_empty() {
        let problems: Vec<_> = problems.iter().map(ToString::to_string).collect();
        return Err(Failure::new(
            "invalid_argument",
            crate::sentence(&problems.join(". ")),
        ));
    }
    let format = PresetFormat::of(&resolved.options.format);
    if !crate::edition().creates(resolved.options.format) {
        return Err(Failure::new(
            "edition",
            format!(
                "{} archives are made by ArcForge Pro. Choose ZIP or TAR.",
                format.label()
            ),
        ));
    }
    let name = match &request.name {
        Some(name) => {
            crate::plain_name(name, "archive")?;
            name.into()
        }
        None => proposed_archive_name(&request.inputs, format),
    };
    let suffix = format.extension().len() + 1;
    // The files of a set have other names than the archive.
    let has_volumes = |path: &Path| {
        earlier_volumes(path, &resolved.options).is_ok_and(|volumes| !volumes.is_empty())
    };
    let destination = destination(
        &request.folder,
        &name,
        suffix,
        request.if_exists,
        &has_volumes,
    )?;

    let filter = resolved
        .filter
        .as_ref()
        .map(|rules| {
            FilterProgram::compile(rules)
                .map_err(|error| Failure::invalid(crate::sentence(&error.to_string())))
        })
        .transpose()?;
    let filter = (filter.is_some() || resolved.gitignore).then(|| InputFilter {
        program: filter,
        clock: FilterClock::system(),
        gitignore: resolved.gitignore,
    });
    let limits = if resolved.options.format == CreateFormat::Zip {
        resolved.zip_limits.limits()
    } else {
        StreamLimits::user_started()
    };
    let plan = plan_filtered_archive_inputs(
        &request.inputs,
        filter.as_ref(),
        &InputLimits::from(&limits),
        job.token(),
    )?;
    // Links a ZIP or TAR stores with a target out of the archive.
    let link_warnings = plan
        .for_format(&resolved.options.format)
        .preview()
        .warnings();
    let created = create_archive_files(
        &plan,
        &destination,
        &resolved.options,
        None,
        &limits,
        job.token(),
        &mut |progress| {
            let phase = match progress.phase {
                CreatePhase::Writing | CreatePhase::RecoveryVolumes => 0,
                CreatePhase::Verifying
                | CreatePhase::Splitting
                | CreatePhase::Publishing
                | CreatePhase::Opening => 1,
            };
            let (done, total) = if progress.bytes_total > 0 {
                (progress.bytes_done, progress.bytes_total)
            } else {
                (progress.entries_done, progress.entries_total)
            };
            job.report(phase, 2, done, total);
        },
    )?;
    let report = &created.report;
    let archive = report.file_to_open(&destination);
    let mut outputs: Vec<PathBuf> = if report.volumes.len() > 1 {
        report.volumes.clone()
    } else {
        vec![archive.to_owned()]
    };
    outputs.extend(report.recovery_volumes.iter().cloned());
    let contents = if report.links == 0 {
        format!(
            "{} and {}",
            count(report.files, "file", "files"),
            count(report.folders, "folder", "folders"),
        )
    } else {
        format!(
            "{}, {} and {}",
            count(report.files, "file", "files"),
            count(report.links, "link", "links"),
            count(report.folders, "folder", "folders"),
        )
    };
    let mut message = format!(
        "Created “{}” with {contents} ({} bytes).",
        escape_display(&archive.file_name().unwrap_or_default().to_string_lossy()),
        report.bytes_written,
    );
    if report.skipped != 0 {
        message.push_str(&format!(
            " The filter left out {}.",
            count(report.skipped, "item", "items")
        ));
    }
    for warning in link_warnings.iter().chain(&report.post_commit_warnings) {
        message.push(' ');
        message.push_str(&crate::sentence(warning));
    }
    Ok(Outcome::completed(message, outputs))
}

/// Shortcuts on macOS 27 can give the extension a /.nofollow URL. Keep
/// the exact path for access and publication. Only the message names the
/// folder the user picked.
pub(crate) fn display_folder(folder: &Path) -> String {
    let path = folder.to_string_lossy();
    let displayed = path
        .strip_prefix("/.nofollow")
        .filter(|rest| rest.starts_with('/'));
    escape_display(displayed.unwrap_or(&path))
}

/// The chosen folder has to exist; the action makes no folders.
pub(crate) fn folder(folder: &Path) -> Result<(), Failure> {
    match std::fs::metadata(folder) {
        Ok(metadata) if metadata.is_dir() => Ok(()),
        Ok(_) => Err(Failure::invalid(format!(
            "“{}” is not a folder.",
            display_folder(folder)
        ))),
        Err(error) => Err(Failure::new(
            "io",
            format!(
                "ArcForge cannot reach the folder “{}”: {error}.",
                display_folder(folder)
            ),
        )),
    }
}

/// The path of the new item `name` in `folder`, or a numbered name for
/// Keep Both, which also passes over a path that `used` says cannot be
/// used. Whether the path exists is checked again when it is written: the core
/// never replaces what appears there in between.
pub(crate) fn destination(
    folder: &Path,
    name: &std::ffi::OsStr,
    suffix: usize,
    if_exists: IfExists,
    used: &dyn Fn(&Path) -> bool,
) -> Result<PathBuf, Failure> {
    let taken = |name: &std::ffi::OsStr| folder.join(name).symlink_metadata().is_ok();
    let free = match if_exists {
        IfExists::Stop if taken(name) => {
            return Err(Failure::new(
                "destination_exists",
                format!(
                    "“{}” already exists in “{}”. Nothing was written. Choose another name, or turn on Keep Both.",
                    escape_display(&name.to_string_lossy()),
                    display_folder(folder)
                ),
            ));
        }
        IfExists::Stop => Some(name.to_owned()),
        IfExists::KeepBoth => {
            crate::numbered(name, suffix, |name| taken(name) || used(&folder.join(name)))
        }
    };
    let free = free.ok_or_else(|| {
        Failure::new(
            "destination_exists",
            format!(
                "Every name up to “{} 1000” is taken in “{}”.",
                escape_display(&name.to_string_lossy()),
                display_folder(folder)
            ),
        )
    })?;
    Ok(folder.join(free))
}

pub(crate) fn count(number: usize, one: &str, many: &str) -> String {
    format!("{number} {}", if number == 1 { one } else { many })
}
