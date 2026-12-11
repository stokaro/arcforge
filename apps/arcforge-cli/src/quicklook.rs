//! `quicklook status`: where ArcForge's Quick Look extension stands on this
//! Mac (#684). It asks `pluginkit` and reads Info.plist files; it changes
//! nothing.

use std::ffi::{OsStr, OsString};
use std::fmt::Write as _;
use std::path::{Path, PathBuf};
use std::process::Command;

use arcforge_core::quicklook::{
    Bundle, EXECUTABLE, EXTENSION_POINT, Election, Status, containing_app, parse_registrations,
    status,
};

use super::{Output, escape_display, json_output, usage_error};

/// The extension's place in the app that also holds this program.
const BUNDLED: &str = "Contents/PlugIns/ArcForgeQuickLook.appex";

pub(super) fn run(args: &[OsString]) -> Output {
    let json = match args {
        [command] if command == "status" => false,
        [command, json] if command == "status" && json == "--json" => true,
        _ => return usage_error("quicklook takes status, with --json if needed"),
    };
    if !cfg!(target_os = "macos") {
        return usage_error("quicklook status is about macOS Quick Look and works only there");
    }
    match read_status() {
        Ok(status) if json => {
            json_output(&serde_json::json!({"kind":"quicklook-status", "data":status}))
        }
        Ok(status) => Output {
            code: 0,
            text: text(&status),
        },
        Err(message) => Output {
            code: 1,
            text: if json {
                let error = serde_json::json!({"kind":"pluginkit", "message":message});
                let data = serde_json::json!({"exit_code":1, "error":error});
                format!("{}\n", serde_json::json!({"kind":"error", "data":data}))
            } else {
                format!("arcforge-cli: {}\n", escape_display(&message))
            },
        },
    }
}

fn read_status() -> Result<Status, String> {
    // Every copy of every version: a stale one can be what Quick Look uses.
    let listing = stdout(Command::new("/usr/bin/pluginkit").args([
        "-m",
        "-A",
        "-D",
        "-v",
        "-p",
        EXTENSION_POINT,
    ]))?;
    let registrations = parse_registrations(&listing)
        .map_err(|line| format!("pluginkit answered in a form this version cannot read: {line}"))?;
    let bundled = std::env::current_exe()
        .and_then(|program| program.canonicalize())
        .ok()
        .and_then(|program| Some(containing_app(&program)?.join(BUNDLED)))
        .filter(|extension| extension.is_dir());
    Ok(status(&registrations, bundled.as_deref(), bundle))
}

fn bundle(extension: &Path) -> Bundle {
    Bundle {
        exists: extension.is_dir(),
        executable: extension
            .join(EXECUTABLE)
            .metadata()
            .is_ok_and(|file| file.is_file() && file.len() > 0),
        content_types: content_types(&extension.join("Contents/Info.plist")),
    }
}

/// The content types an extension previews; none if its Info.plist cannot
/// be read, as after its app was deleted.
fn content_types(plist: &Path) -> Vec<String> {
    const KEY: &str = "NSExtension.NSExtensionAttributes.QLSupportedContentTypes";
    let arguments = ["-extract", KEY, "json", "-o", "-", "--"].map(OsStr::new);
    stdout(Command::new("/usr/bin/plutil").args(arguments).arg(plist))
        .ok()
        .and_then(|json| serde_json::from_str(&json).ok())
        .unwrap_or_default()
}

/// What `command` prints. Its failure is the error, with what it said.
fn stdout(command: &mut Command) -> Result<String, String> {
    let program = PathBuf::from(command.get_program());
    let output = command
        .output()
        .map_err(|error| format!("could not run {}: {error}", program.display()))?;
    if !output.status.success() {
        return Err(format!(
            "{} failed ({}): {}",
            program.display(),
            output.status,
            String::from_utf8_lossy(&output.stderr).trim()
        ));
    }
    String::from_utf8(output.stdout)
        .map_err(|_| format!("{} printed text that is not UTF-8", program.display()))
}

fn state(election: Election) -> &'static str {
    match election {
        Election::Default => "on (macOS's default)",
        Election::On => "on",
        Election::Off => "off",
        Election::Debugger => "on, for debugging",
        Election::Superseded => "not used: another copy replaces it",
        Election::Unknown => "unknown",
    }
}

fn text(status: &Status) -> String {
    let path = |path: &Path| escape_display(&path.display().to_string());
    let mut text = String::from("ArcForge's Quick Look extension\n");
    if status.copies.is_empty() {
        text.push_str("  macOS has not registered it.\n");
    }
    for copy in &status.copies {
        let executable = if copy.executable_exists {
            "found"
        } else if copy.bundle_exists {
            "missing"
        } else {
            "missing: the extension is gone"
        };
        let _ = write!(
            text,
            "  {}\n    Version:    {}\n    State:      {}\n    Executable: {executable}\n",
            path(&copy.path),
            escape_display(&copy.version),
            state(copy.election),
        );
    }
    text.push_str("\nOther extensions that are on for the same types\n");
    match status.competitors.as_deref() {
        None => text.push_str("  Unknown: no copy of ArcForge's extension could be read.\n"),
        Some([]) => text.push_str("  None\n"),
        Some(competitors) => {
            for other in competitors {
                let _ = write!(
                    text,
                    "  {}\n    Identifier: {} ({})\n    Types:      {}\n",
                    path(&other.path),
                    escape_display(&other.identifier),
                    escape_display(&other.version),
                    escape_display(&other.shared_content_types.join(", ")),
                );
            }
        }
    }
    if !status.steps.is_empty() {
        text.push_str("\nNext steps\n");
        for step in &status.steps {
            // A step may hold a command quoted for the shell. Its
            // backslashes stay single, or it would name another path.
            let message = escape_display(&step.message).replace(r"\\", r"\");
            let _ = writeln!(text, "  - {message}");
        }
    }
    text
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_text_names_each_copy_the_other_extension_and_the_steps() {
        let line = |mark, identifier: &str, app: &str| {
            format!(
                "{mark}    {identifier}(1.0)\tUUID\tdate\t/Applications/{app}.app/Contents/PlugIns/{app}.appex\n"
            )
        };
        let listing = line('+', "com.stokaro.arcforge.quicklook", "ArcForge")
            + &line(' ', "com.example.zip", "Other");
        let registrations = parse_registrations(&listing).unwrap();
        let status = status(&registrations, None, |_| Bundle {
            exists: true,
            executable: true,
            content_types: vec!["public.zip-archive".into()],
        });
        assert_eq!(
            text(&status),
            "ArcForge's Quick Look extension
  /Applications/ArcForge.app/Contents/PlugIns/ArcForge.appex
    Version:    1.0
    State:      on
    Executable: found

Other extensions that are on for the same types
  /Applications/Other.app/Contents/PlugIns/Other.appex
    Identifier: com.example.zip (1.0)
    Types:      public.zip-archive

Next steps
  - If Space shows the preview of /Applications/Other.app and you want ArcForge's, turn that app's Quick Look extension off in System Settings.
"
        );
    }

    #[test]
    fn the_command_that_removes_a_copy_can_be_run_as_printed() {
        let listing = "+    com.stokaro.arcforge.quicklook(1.0)\tUUID\tdate\t/Users/me/Ann's\u{202e} Apps/ArcForge.app/Contents/PlugIns/ArcForge.appex\n";
        let registrations = parse_registrations(listing).unwrap();
        let text = text(&status(&registrations, None, |_| Bundle::default()));
        assert!(
            text.contains(
                r"pluginkit -r '/Users/me/Ann'\''s\u{202e} Apps/ArcForge.app/Contents/PlugIns/ArcForge.appex'"
            ),
            "{text}"
        );
    }

    #[test]
    fn only_the_documented_form_is_accepted() {
        for args in [
            &[][..],
            &["reset"],
            &["status", "--csv"],
            &["status", "--json", "--json"],
        ] {
            let args: Vec<OsString> = args.iter().map(Into::into).collect();
            assert_eq!(run(&args).code, 2, "{args:?}");
        }
    }

    /// Reads the registrations of the Mac the tests run on. A clean one has
    /// no ArcForge, so only the shape is checked.
    #[cfg(target_os = "macos")]
    #[test]
    fn this_mac_gives_an_answer() {
        let output = run(&["status".into(), "--json".into()]);
        let value: serde_json::Value = serde_json::from_str(&output.text).unwrap();
        assert_eq!(
            (output.code, &value["kind"]),
            (0, &"quicklook-status".into())
        );
        assert!(value["data"]["copies"].is_array());
    }
}
