//! Explicitly prepared, read-only Midnight Commander extfs views.

mod descriptor;
mod launch;
mod session;

use std::ffi::OsString;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::{Arc, atomic::AtomicBool};

use arcforge_core::ArchiveOperation;
use arcforge_core::archive::{
    ArchiveError, ArchiveLimits, CancellationToken, McArchiveTree, McTemporaryOutput, StreamLimits,
    escape_display, export_entry_to_mc_temporary, load_filename_profile, open_archive, reinterpret,
};

use super::super::{Output, archive_error_with_warnings, archive_options, usage_error};
use descriptor::{Descriptor, SourceStamp};
pub(super) use launch::QualifiedLaunch;
pub(crate) use launch::open_view;

pub(crate) fn prepare(args: &[OsString]) -> Output {
    let [directory, archive, choices @ ..] = args else {
        return usage_error("expected mc prepare-view PRIVATE-DIRECTORY ZIP [filename options]");
    };
    let supported = [
        "--filename-encoding",
        "--filename-encoding-mode",
        "--filename-profile",
        "--metadata-revision",
        "--entry-encoding",
        "--recover-entry",
        "--entry-name",
    ];
    let (pairs, remainder) = choices.as_chunks::<2>();
    if pairs.iter().any(|pair| {
        !pair[0]
            .to_str()
            .is_some_and(|flag| supported.contains(&flag))
    }) || !remainder.is_empty()
    {
        return usage_error("prepare-view accepts only filename decision options");
    }
    let mut archive_args = vec![archive.clone()];
    archive_args.extend_from_slice(choices);
    let options = match archive_options(ArchiveOperation::Inventory, &archive_args) {
        Ok(options) => options,
        Err(error) => return usage_error(&error),
    };
    with_cancel(|cancel, _| {
        let path = std::fs::canonicalize(&options.path)?;
        let stamp = SourceStamp::read(&path)?;
        // The user entered the archive in Midnight Commander and waits for
        // its listing, so it has no limit.
        let limits = ArchiveLimits::user_started();
        let mut policy = options.policy;
        let mut snapshot = open_archive(&path, &policy, &limits, cancel)?;
        if options
            .metadata_revision
            .as_ref()
            .is_some_and(|expected| *expected != snapshot.metadata_revision)
        {
            return Err(ArchiveError::SourceChanged);
        }
        if let Some(profile) = &options.filename_profile {
            policy = load_filename_profile(profile, &snapshot, cancel)
                .map_err(|error| ArchiveError::Unsupported(error.to_string()))?;
            snapshot = reinterpret(&snapshot, &policy, cancel)?;
        }
        let tree = McArchiveTree::inspect(&snapshot, &limits, cancel)?;
        stamp.verify(&path)?;
        if cancel.is_cancelled() {
            return Err(ArchiveError::Cancelled);
        }
        let descriptor = Descriptor::new(path, stamp, policy, tree.revision().into());
        let saved = descriptor.save(Path::new(directory))?;
        Ok(format!("{}\n", saved.display()))
    })
}

pub(crate) fn prune(args: &[OsString]) -> Output {
    let (directory, all) = match args {
        [directory] => (directory, false),
        [directory, flag] if flag == "--all" => (directory, true),
        _ => return usage_error("expected mc prune-views PRIVATE-DIRECTORY [--all]"),
    };
    match descriptor::prune(Path::new(directory), all) {
        Ok(pruned) => Output {
            code: 0,
            text: format!(
                "Removed {} and kept {} prepared views.\n",
                pruned.removed, pruned.kept
            ),
        },
        Err(error) => Output {
            code: 1,
            text: format!("arcforge-cli: {}\n", escape_display(&error.to_string())),
        },
    }
}

enum Callback<'a> {
    List,
    Copyout { member: &'a str, output: &'a Path },
}

pub(crate) fn callback(args: &[OsString], stdout: &mut dyn Write) -> Output {
    let [verb, arguments @ ..] = args else {
        return usage_error("expected an extfs callback");
    };
    let (path, operation) = match (verb.to_str(), arguments) {
        (Some("list"), [path]) => (path, Callback::List),
        (Some("copyout"), [path, member, output]) => {
            let Some(member) = member.to_str() else {
                return usage_error("extfs member names must be valid UTF-8");
            };
            (
                path,
                Callback::Copyout {
                    member,
                    output: Path::new(output),
                },
            )
        }
        (Some("list" | "copyout"), _) => return usage_error("invalid extfs callback arguments"),
        _ => {
            return usage_error(
                "the ArcForge extfs adapter is read-only and supports only list and copyout",
            );
        }
    };
    with_cancel(|cancel, warnings| {
        let (descriptor, source) = Descriptor::load(Path::new(path))?;
        descriptor.stamp.verify(&source)?;
        // Midnight Commander asks for the listing or a file the user chose.
        let limits = ArchiveLimits::user_started();
        let snapshot = open_archive(&source, &descriptor.policy, &limits, cancel)?;
        let tree = McArchiveTree::inspect(&snapshot, &limits, cancel)?;
        descriptor.stamp.verify(&source)?;
        if tree.revision() != descriptor.revision {
            return Err(ArchiveError::SourceChanged);
        }
        match operation {
            Callback::List => tree.write_list(stdout, cancel)?,
            Callback::Copyout { member, output } => {
                let id = tree.file_entry(member)?;
                let root = std::env::var_os("MC_TMPDIR")
                    .map(PathBuf::from)
                    .ok_or_else(|| {
                        ArchiveError::InvalidDestination(
                            "Midnight Commander did not supply MC_TMPDIR".into(),
                        )
                    })?;
                let destination = McTemporaryOutput::open(&root, output)?;
                export_entry_to_mc_temporary(
                    &snapshot,
                    id,
                    tree.revision(),
                    destination,
                    // Copying a file out is started by the user, who can
                    // interrupt it; it stops only to keep disk space free.
                    &StreamLimits::user_started(),
                    cancel,
                    warnings,
                )?;
            }
        }
        Ok(String::new())
    })
}

fn with_cancel(
    operation: impl FnOnce(&CancellationToken, &mut Vec<String>) -> Result<String, ArchiveError>,
) -> Output {
    let flag = Arc::new(AtomicBool::new(false));
    let signal = match signal_hook::flag::register(signal_hook::consts::SIGINT, Arc::clone(&flag)) {
        Ok(signal) => signal,
        Err(error) => return archive_error_with_warnings(error.into(), false, &[]),
    };
    let cancel = CancellationToken::from_shared_flag(flag);
    let mut warnings = Vec::new();
    let result = operation(&cancel, &mut warnings);
    signal_hook::low_level::unregister(signal);
    match result {
        Ok(text) => {
            for warning in warnings {
                eprintln!("arcforge-cli: {}", escape_display(&warning));
            }
            Output { code: 0, text }
        }
        Err(error) => {
            let mut output = archive_error_with_warnings(error.clone(), false, &warnings);
            // Midnight Commander runs this callback with fixed arguments, so
            // the way to give the memory is the command line's extract.
            if let Some(hint) = super::memory_hint(&error) {
                output.text = format!(
                    "arcforge-cli: {}\n{hint}\n",
                    arcforge_core::archive::escape_display(&error.to_string())
                );
            }
            output
        }
    }
}
