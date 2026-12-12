//! What `commands` reports: every command of this program as it is on this
//! system, so that discovery matches what runs (#57). The archive
//! operations and introspection come from arcforge-core, which the desktop
//! shares; the commands below exist in this program alone.

use arcforge_core::{Availability, COMMANDS, CommandDescriptor};

use super::{Output, tagged_json};

const fn implemented(name: &'static str, description: &'static str) -> CommandDescriptor {
    CommandDescriptor {
        name,
        description,
        availability: Availability::Implemented,
    }
}

/// The commands of this program that no shared operation stands for.
const PROGRAM_COMMANDS: &[CommandDescriptor] = &[
    implemented(
        "check-volumes",
        "Check a RAR volume set against its recovery volumes",
    ),
    implemented(
        "rebuild-volumes",
        "Rebuild a RAR volume set's missing and damaged volumes from its recovery volumes",
    ),
    implemented(
        "repair",
        "Repair a RAR archive from its recovery record into a new file and check the copy",
    ),
    implemented(
        "split",
        "Split a file into numbered parts, checking every part's length and the SHA-256",
    ),
    implemented(
        "join",
        "Join numbered parts into a new file, checking their lengths and the result's SHA-256",
    ),
    implemented(
        "preset",
        "List, show, import, export, rename, duplicate and remove presets, and choose the default",
    ),
    implemented(
        "editor-saved",
        "Signal a completed save of an ArcForge editor copy",
    ),
];

/// Midnight Commander runs on Linux and macOS.
const MIDNIGHT_COMMANDER: CommandDescriptor =
    implemented("mc", "Manage ArcForge's Midnight Commander F2 action");

const QUICK_LOOK: CommandDescriptor = implemented(
    "quicklook",
    "Report where ArcForge's Quick Look extension stands",
);

/// Every command this program runs here, in the order `commands` lists
/// them. A planned one is listed as planned and fails with exit code 3.
pub(crate) fn commands() -> Vec<CommandDescriptor> {
    let mut all = COMMANDS.to_vec();
    all.extend_from_slice(PROGRAM_COMMANDS);
    if cfg!(any(target_os = "linux", target_os = "macos")) {
        all.push(MIDNIGHT_COMMANDER);
    }
    if cfg!(target_os = "macos") {
        all.push(QUICK_LOOK);
    }
    all
}

/// The output of `commands`, as JSON or as one line per command.
pub(crate) fn output(json: bool) -> Output {
    let commands = commands();
    if json {
        return tagged_json("commands", &commands);
    }
    let width = commands
        .iter()
        .map(|command| command.name.len())
        .max()
        .unwrap_or_default();
    let mut text = String::new();
    for command in &commands {
        let status = match command.availability {
            Availability::Implemented => "implemented",
            Availability::Planned => "planned",
        };
        text.push_str(&format!(
            "{:<width$} {:<12} {}\n",
            command.name, status, command.description
        ));
    }
    Output { code: 0, text }
}
