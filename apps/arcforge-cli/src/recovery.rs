//! `check-volumes`, `rebuild-volumes` and `repair`: RAR recovery volumes
//! and recovery records (#83), as RAR's `rc` and `r` commands use them.

use std::ffi::OsString;
use std::fmt::Write as _;
use std::io::Write;
use std::path::PathBuf;

use arcforge_core::archive::rar::{
    RebuildReport, RepairReport, VolumeCondition, VolumeSetCheck, check_rar_volume_set,
    rebuild_rar_volume_set, repair_rar,
};
use arcforge_core::archive::{ArchiveError, ArchivePassword};

use super::integrity::{DAMAGED, emit};
use super::password::{self, PasswordSource};
use super::{Output, archive_error, escape_display, json_output, usage_error};

/// `check-volumes VOLUME [--json]`,
/// `rebuild-volumes VOLUME [--output DIR] [--json]` and
/// `repair RAR --output FILE [--ask-password | --password-stdin] [--json]`.
///
/// A check's report goes to stdout whatever it found, as `test`'s does; the
/// exit code says whether a volume is missing or damaged.
pub(super) fn run(command: &str, args: &[OsString], stdout: &mut dyn Write) -> Output {
    let mut input = None;
    let mut output = None;
    let mut json = false;
    let mut password = PasswordSource::None;
    let mut args = args.iter();
    while let Some(argument) = args.next() {
        if argument == "--" {
            match (args.next(), args.next()) {
                (Some(path), None) if input.is_none() => input = Some(PathBuf::from(path)),
                _ => return usage_error(&format!("{command} takes one archive")),
            }
            break;
        }
        if !argument.as_encoded_bytes().starts_with(b"-") {
            if input.is_some() {
                return usage_error(&format!("{command} takes one archive"));
            }
            input = Some(PathBuf::from(argument));
            continue;
        }
        let flag = argument.to_str();
        if let Some(source) = flag
            .filter(|_| command == "repair")
            .and_then(PasswordSource::from_flag)
        {
            if let Err(error) = password.choose(source) {
                return usage_error(&error);
            }
            continue;
        }
        match flag {
            Some("--json") => json = true,
            Some("--output") if command != "check-volumes" && output.is_none() => {
                match args
                    .next()
                    .filter(|value| !value.as_encoded_bytes().starts_with(b"-"))
                {
                    Some(path) => output = Some(PathBuf::from(path)),
                    None => return usage_error("--output requires a value"),
                }
            }
            _ => {
                return usage_error(&format!(
                    "unknown or repeated {command} option {:?}",
                    argument.to_string_lossy()
                ));
            }
        }
    }
    let Some(input) = input else {
        return usage_error(&format!("{command} needs an archive"));
    };
    // Ctrl+C stops the work at its next check, which removes the stage and
    // publishes nothing.
    let cancel = super::interrupt::cancellation();
    match command {
        "check-volumes" => {
            let progress = super::work_progress::WorkLine::counting("Checking the volumes", "MiB");
            match check_rar_volume_set(&input, &cancel, progress.sink()) {
                Ok(check) => check_output(&check, json, stdout),
                Err(error) => archive_error(error, json),
            }
        }
        "rebuild-volumes" => {
            // The set's own folder by default, where a missing volume belongs.
            let folder = output.unwrap_or_else(|| match input.parent() {
                Some(parent) if !parent.as_os_str().is_empty() => parent.to_path_buf(),
                _ => PathBuf::from("."),
            });
            let progress =
                super::work_progress::WorkLine::counting("Rebuilding the volumes", "MiB");
            match rebuild_rar_volume_set(&input, &folder, &cancel, progress.sink()) {
                Ok(report) if json => json_output(&serde_json::json!({
                    "kind": command,
                    "data": { "report": report },
                })),
                Ok(report) => rebuild_text(&report),
                Err(error @ ArchiveError::DestinationExists(_)) if !json => {
                    let mut failed = archive_error(error, json);
                    failed.text.push_str(
                        "A damaged volume is never replaced: rebuild it into another folder with --output DIR.\n",
                    );
                    failed
                }
                Err(error) => archive_error(error, json),
            }
        }
        _ => {
            let Some(destination) = output else {
                return usage_error("repair needs --output FILE, a new file");
            };
            repair(&input, &destination, password, &cancel, json)
        }
    }
}

/// Repair with the password the flags give. With `--ask-password` the
/// terminal is asked when the headers are encrypted, and again after a
/// wrong password, at most [`password::TERMINAL_ATTEMPTS`] times.
fn repair(
    input: &std::path::Path,
    destination: &std::path::Path,
    source: PasswordSource,
    cancel: &arcforge_core::archive::CancellationToken,
    json: bool,
) -> Output {
    let terminal = source == PasswordSource::Terminal;
    let mut given: Option<ArchivePassword> = match source {
        PasswordSource::Stdin => match password::read_stdin() {
            Ok(password) => Some(password),
            Err(error) => return usage_error(&error),
        },
        PasswordSource::Terminal if !password::terminal_available() => {
            return usage_error(
                "--ask-password needs a terminal; in a script use --password-stdin",
            );
        }
        _ => None,
    };
    let name = input
        .file_name()
        .map_or_else(|| input.to_string_lossy(), |name| name.to_string_lossy());
    let prompt = format!("Password for “{}”: ", escape_display(&name));
    let mut attempts = 0;
    loop {
        let progress = super::work_progress::WorkLine::counting("Repairing the archive", "MiB");
        let result = repair_rar(input, destination, given.as_ref(), cancel, progress.sink());
        drop(progress);
        match result {
            Ok(report) if json => {
                return json_output(&serde_json::json!({
                    "kind": "repair",
                    "data": { "report": report },
                }));
            }
            Ok(report) => return repair_text(&report),
            Err(error)
                if terminal
                    && attempts < password::TERMINAL_ATTEMPTS
                    && match &error {
                        ArchiveError::PasswordRequired { .. } => given.is_none(),
                        ArchiveError::WrongPassword { .. } => true,
                        _ => false,
                    } =>
            {
                if matches!(error, ArchiveError::WrongPassword { .. })
                    && let Err(error) = password::say("The password is wrong.")
                {
                    return usage_error(&error);
                }
                attempts += 1;
                match password::ask(&prompt) {
                    Ok(password::Typed::Password(typed)) => given = Some(typed),
                    Ok(password::Typed::Nothing) => return archive_error(error, json),
                    Err(error) => return usage_error(&error),
                }
            }
            Err(error) => return archive_error(error, json),
        }
    }
}

fn check_output(check: &VolumeSetCheck, json: bool, stdout: &mut dyn Write) -> Output {
    let code = if check.to_rebuild().next().is_some() {
        DAMAGED
    } else {
        0
    };
    if json {
        let value = serde_json::json!({
            "kind": "check-volumes",
            "data": { "check": check },
        });
        let serialized = json_output(&value);
        if serialized.code != 0 {
            return serialized;
        }
        return emit(stdout, &serialized.text, code, String::new());
    }
    let mut text = format!("{}\n", check.summary());
    for volume in &check.volumes {
        let _ = writeln!(
            text,
            "  {:<8} {}",
            volume.condition.label(),
            escape_display(&volume.path.to_string_lossy())
        );
    }
    if !check.recovery_volumes.is_empty() {
        let _ = writeln!(text, "Recovery volumes:");
        for volume in &check.recovery_volumes {
            let state = if volume.usable { "Usable" } else { "Unusable" };
            let _ = write!(
                text,
                "  {state:<8} {}",
                escape_display(&volume.path.to_string_lossy())
            );
            if let Some(problem) = &volume.problem {
                let _ = write!(text, ": {}", escape_display(problem));
            }
            text.push('\n');
        }
    }
    if code != 0 && check.can_rebuild {
        let damaged = check
            .volumes
            .iter()
            .any(|volume| volume.condition == VolumeCondition::Damaged);
        let _ = writeln!(
            text,
            "Rebuild with rebuild-volumes{}.",
            if damaged {
                " --output DIR, a folder outside the set, as a damaged volume is never replaced"
            } else {
                ""
            }
        );
    }
    emit(stdout, &text, code, String::new())
}

fn rebuild_text(report: &RebuildReport) -> Output {
    let mut text = String::new();
    if report.written.is_empty() {
        let _ = writeln!(text, "{} Nothing to rebuild.", report.check.summary());
    } else {
        let _ = writeln!(
            text,
            "Rebuilt {} ({} bytes), each checked against the recovery volumes:",
            if report.written.len() == 1 {
                "1 volume".to_owned()
            } else {
                format!("{} volumes", report.written.len())
            },
            report.bytes
        );
        for volume in &report.written {
            let _ = writeln!(text, "  {}", escape_display(&volume.to_string_lossy()));
        }
    }
    for warning in &report.post_commit_warnings {
        let _ = writeln!(text, "Warning: {}", escape_display(warning));
    }
    Output { code: 0, text }
}

fn repair_text(report: &RepairReport) -> Output {
    let mut text = format!(
        "Repaired {} into {} ({} bytes).\n{}\n",
        escape_display(&report.source.to_string_lossy()),
        escape_display(&report.destination.to_string_lossy()),
        report.bytes,
        report.summary()
    );
    for warning in &report.post_commit_warnings {
        let _ = writeln!(text, "Warning: {}", escape_display(warning));
    }
    Output { code: 0, text }
}
