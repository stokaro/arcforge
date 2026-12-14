//! The GNOME alert (#172). The ArcForge window loads no toolkit, so the
//! alert is shown by `arcforge-alert-gtk`, a helper process installed next
//! to the application: a libadwaita message dialog that is modal and
//! transient for the ArcForge window, with the buttons in the GNOME order
//! and styles.
//!
//! The responses go Cancel (or OK) first and the actions after it in
//! reverse, so the action that keeps the user's work comes last, as in
//! libadwaita's own save example: Cancel, Discard, Save. The default action
//! is the suggested one; the action that drops the user's work is the
//! destructive one. Return chooses the default action, or Cancel when the
//! choice loses data, or OK after a report; Escape always chooses Cancel or
//! OK.
//!
//! Under Plasma, prefer the companion KDE alert helper when installed.
//! KDialog remains available for questions it can express exactly.
//!
//! When the helper is not installed or cannot start (no GTK 4 or libadwaita
//! on the system), the alert falls back to zenity, which asks the same
//! question without the styles and without belonging to the window.
//!
//! The archive password prompt (#49) goes the same way; see [`password`].

use std::any::Any;
use std::ffi::{OsStr, OsString};
use std::future::Future;
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};

use arcforge_core::settings::Appearance;

use super::lifecycle::{
    AlertAction, AlertKind, AlertParent, Dismiss, NativeAlert, NativeAlertAnswer,
    NativeAlertPresenter, answer_on_dialog_thread, answer_on_thread,
};
use super::{OpenPathAnswer, OpenPathRequest, OpenPathResult, kdialog, zenity};

#[cfg(target_os = "linux")]
pub mod extraction_progress;
mod password;

pub use password::password_presenter;

/// The helper's file name, next to the ArcForge executable.
pub const HELPER: &str = "arcforge-alert-gtk";
const KDE_HELPER: &str = "arcforge-alert-kde";
const SYSTEM_KDE_HELPER: &str = "/usr/libexec/arcforge/arcforge-alert-kde";
/// A helper at another path, for a development build and for tests.
pub const HELPER_VARIABLE: &str = "ARCFORGE_ALERT_GTK";

/// The helper's exit code when it could not show the dialog at all.
const UNAVAILABLE: i32 = 3;
const DISMISS: &str = "dismiss";
const MAX_PATH_BYTES: usize = 65_536;

/// The ArcForge window, as the helper names it.
pub struct Parent {
    /// `x11:HEX` or `wayland:HANDLE`.
    pub identifier: String,
    /// What keeps the identifier valid; dropped after the dialog closes.
    pub keep: Option<Box<dyn Any + Send>>,
}

/// The helper's arguments for one alert, and the action each response ID
/// stands for (None for Cancel or OK).
#[derive(Debug, Eq, PartialEq)]
struct Invocation {
    arguments: Vec<String>,
    responses: Vec<(String, Option<usize>)>,
}

fn invocation(alert: &NativeAlert, parent: Option<&str>) -> Invocation {
    let default = alert.default_action();
    let mut arguments = vec![
        format!("--heading={}", alert.question),
        format!("--body={}", alert.detail),
    ];
    if let Some(details) = alert.details.as_deref().filter(|text| !text.is_empty()) {
        arguments.push(format!("--details={details}"));
    }
    arguments.push(format!(
        "--response={DISMISS}:default:_{}",
        alert.dismiss.label().replace('_', "__")
    ));
    let mut responses = vec![(DISMISS.to_owned(), None)];
    for (index, action) in alert.actions.iter().enumerate().rev() {
        let appearance = if alert.destructive == Some(index) {
            "destructive"
        } else if default == Some(index) {
            "suggested"
        } else {
            "default"
        };
        let id = format!("action-{index}");
        arguments.push(format!(
            "--response={id}:{appearance}:{}",
            zenity::with_mnemonic(&action.label, action.access_key)
        ));
        responses.push((id, Some(index)));
    }
    arguments.push(format!(
        "--default={}",
        default.map_or_else(|| DISMISS.to_owned(), |index| format!("action-{index}"))
    ));
    arguments.push(format!("--close={DISMISS}"));
    if let Some(parent) = parent {
        arguments.push(format!("--parent={parent}"));
    }
    match alert.appearance {
        Appearance::System => {}
        Appearance::Light => arguments.push("--color-scheme=light".to_owned()),
        Appearance::Dark => arguments.push("--color-scheme=dark".to_owned()),
    }
    Invocation {
        arguments,
        responses,
    }
}

/// The helper's answer, or why it gave none: then the alert was not shown
/// and has to be asked another way.
fn answer(
    output: &Output,
    responses: &[(String, Option<usize>)],
) -> Result<NativeAlertAnswer, String> {
    let printed = String::from_utf8_lossy(&output.stdout);
    let printed = printed.trim_end_matches(['\r', '\n']);
    let stderr = String::from_utf8_lossy(&output.stderr);
    match output.status.code() {
        Some(0) => responses
            .iter()
            .find(|(id, _)| id == printed)
            .map(|(_, action)| action.map_or(NativeAlertAnswer::Cancel, NativeAlertAnswer::Action))
            .ok_or_else(|| format!("the alert helper answered {printed:?}")),
        Some(UNAVAILABLE) => Err(format!(
            "the alert helper could not start: {}",
            stderr.trim()
        )),
        code => Err(format!(
            "the alert helper exited with {code:?}: {}",
            stderr.trim()
        )),
    }
}

/// The helper to run: the one named in the environment, or the one
/// installed next to this executable.
pub fn helper() -> Option<PathBuf> {
    let named = std::env::var_os(HELPER_VARIABLE)
        .map(PathBuf::from)
        .filter(|path| path.is_file());
    named.or_else(|| installed_helper(HELPER))
}

fn installed_helper(name: &str) -> Option<PathBuf> {
    let installed = std::env::current_exe().ok()?.with_file_name(name);
    installed.is_file().then_some(installed)
}

fn kde_helpers() -> impl Iterator<Item = PathBuf> {
    let adjacent = installed_helper(KDE_HELPER);
    let system = PathBuf::from(SYSTEM_KDE_HELPER);
    let system = (adjacent.as_ref() != Some(&system) && system.is_file()).then_some(system);
    adjacent.into_iter().chain(system)
}

/// The GDK backend that can attach to `parent`: an X11 window ID means
/// nothing to GTK on Wayland, which it would pick under XWayland.
fn backend(parent: Option<&str>) -> Option<&'static str> {
    let parent = parent?;
    if parent.starts_with("x11:") {
        Some("x11")
    } else if parent.starts_with("wayland:") {
        Some("wayland")
    } else {
        None
    }
}

#[derive(Clone, Copy)]
enum Toolkit {
    Gtk,
    Kde,
}

#[derive(Clone, Copy)]
enum Dialog {
    Alert,
    OpenPath,
}

/// The Qt platform plugin that can attach the KDE helper to `parent`.
fn kde_platform(parent: Option<&str>) -> Result<&'static str, String> {
    match backend(parent) {
        Some("x11") => Ok("xcb"),
        Some("wayland") => Ok("wayland"),
        _ => Err("the KDE alert requires an X11 or Wayland parent".into()),
    }
}

fn command(
    helper: &Path,
    alert: &NativeAlert,
    parent: Option<&str>,
    toolkit: Toolkit,
    dialog: Dialog,
) -> Result<(Command, Invocation), String> {
    let invocation = invocation(alert, parent);
    let mut command = Command::new(helper);
    if matches!(dialog, Dialog::OpenPath) {
        command.arg("--open-path");
    }
    command.args(&invocation.arguments).stdin(Stdio::null());
    match toolkit {
        Toolkit::Gtk => {
            if let Some(backend) = backend(parent) {
                command.env("GDK_BACKEND", backend);
            }
        }
        Toolkit::Kde => {
            let platform = kde_platform(parent)?;
            let icon = match alert.kind {
                AlertKind::Question => "--icon=question",
                AlertKind::Information => "--icon=information",
                AlertKind::Warning => "--icon=warning",
                AlertKind::Error => "--icon=error",
            };
            let dismiss = match alert.dismiss {
                Dismiss::Ok | Dismiss::Done => "--dismiss-role=accept",
                Dismiss::Cancel => "--dismiss-role=reject",
            };
            command
                .env("QT_QPA_PLATFORM", platform)
                .env_remove("QT_WAYLAND_RECONNECT")
                .args([icon, dismiss]);
        }
    }
    if alert.close_requested.is_some() {
        command.arg("--dismiss-on-stdin=eof");
    }
    Ok((command, invocation))
}

fn ask(
    helper: &Path,
    alert: &NativeAlert,
    parent: Option<&str>,
    toolkit: Toolkit,
) -> Result<NativeAlertAnswer, String> {
    let (mut command, invocation) = command(helper, alert, parent, toolkit, Dialog::Alert)?;
    let output = match alert.close_requested.as_deref() {
        Some(close_requested) => super::alert_process::output(&mut command, close_requested),
        None => command.output().map(Some),
    }
    .map_err(|error| format!("could not run the alert helper: {error}"))?;
    match output {
        Some(output) => answer(&output, &invocation.responses),
        None => Ok(NativeAlertAnswer::Cancel),
    }
}

/// Show an owned dialog on a worker. `parent` names the ArcForge window
/// on the event loop before the worker starts.
pub fn presenter(parent: impl Fn(AlertParent) -> Option<Parent> + 'static) -> NativeAlertPresenter {
    zenity::warm_up();
    kdialog::warm_up();
    Box::new(move |alert, window| {
        // Named on the event loop; kept until the alert is answered, so a
        // Wayland handle stays valid for whichever dialog asks.
        let parent = parent(window);
        answer_on_thread(move || {
            let identifier = parent.as_ref().map(|parent| parent.identifier.as_str());
            ask_alert(&alert, identifier)
        })
    })
}

/// Report a desktop launch failure before this process has an ArcForge window.
#[cfg(target_os = "linux")]
pub fn report_launch_failure(question: &str, detail: &str) -> NativeAlertAnswer {
    ask_alert(
        &NativeAlert {
            question: question.into(),
            detail: detail.into(),
            details: None,
            actions: Vec::new(),
            loses_data: false,
            destructive: None,
            document_close: false,
            kind: AlertKind::Error,
            dismiss: Dismiss::Ok,
            appearance: Appearance::System,
            close_requested: None,
        },
        None,
    )
}

fn ask_alert(alert: &NativeAlert, identifier: Option<&str>) -> NativeAlertAnswer {
    let gtk = if alert.close_requested.is_some() {
        installed_helper(HELPER)
    } else {
        helper()
    };
    if kdialog::on_plasma() {
        for kde in kde_helpers() {
            match ask(&kde, alert, identifier, Toolkit::Kde) {
                Ok(answer) => return answer,
                Err(reason) => {
                    eprintln!("arcforge: {reason}; falling back from the KDE alert")
                }
            }
        }
    }
    if alert.close_requested.is_some() {
        return gtk
            .as_deref()
            .ok_or_else(|| {
                "an installed ArcForge alert helper is required for this review".to_owned()
            })
            .and_then(|helper| ask(helper, alert, identifier, Toolkit::Gtk))
            .unwrap_or_else(NativeAlertAnswer::Unavailable);
    }
    match kdialog::ask(alert, identifier) {
        Some(Ok(answer)) => return answer,
        Some(Err(reason)) => eprintln!("arcforge: {reason}; asking with the GTK alert"),
        None => {}
    }
    match gtk
        .as_deref()
        .map(|helper| ask(helper, alert, identifier, Toolkit::Gtk))
    {
        Some(Ok(answer)) => answer,
        Some(Err(reason)) => {
            eprintln!("arcforge: {reason}; asking with zenity");
            zenity::ask(alert, identifier)
        }
        None => zenity::ask(alert, identifier),
    }
}

/// Keep the exported parent alive while its native editor is on screen.
pub fn ask_open_path(
    request: OpenPathRequest,
    parent: Parent,
) -> impl Future<Output = OpenPathResult> + Send {
    answer_on_dialog_thread(move || show_open_path(request, parent), Err)
}

fn show_open_path(request: OpenPathRequest, parent: Parent) -> OpenPathResult {
    let display = request.draft.to_string_lossy();
    if display.len() > MAX_PATH_BYTES || display.as_bytes().contains(&0) {
        return Ok(None);
    }
    let mut input = display.as_bytes().to_vec();
    input.push(0);

    let alert = NativeAlert {
        question: "Open Archive by Path".into(),
        detail: String::new(),
        details: None,
        actions: vec![AlertAction {
            label: "Open".into(),
            access_key: 'O',
        }],
        loses_data: false,
        destructive: None,
        document_close: false,
        kind: AlertKind::Question,
        dismiss: Dismiss::Cancel,
        appearance: request.appearance,
        close_requested: Some(request.close_requested.clone()),
    };
    let kde = kdialog::on_plasma()
        .then(|| kde_helpers().map(|path| (path, Toolkit::Kde)))
        .into_iter()
        .flatten();
    let gtk = helper().map(|path| (path, Toolkit::Gtk));
    for (helper, toolkit) in kde.chain(gtk) {
        let (mut command, _) = command(
            &helper,
            &alert,
            Some(&parent.identifier),
            toolkit,
            Dialog::OpenPath,
        )?;
        let output =
            super::alert_process::output_with_input(&mut command, &request.close_requested, &input);
        match output {
            Ok(Some(output)) => {
                if let Some(answer) = open_path_answer(&output, &request.draft)? {
                    return Ok(Some(answer));
                }
            }
            Ok(None) => return Ok(None),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
            Err(error) => return Err(format!("could not run the path dialog helper: {error}")),
        }
    }
    Ok(None)
}

fn open_path_answer(output: &Output, original: &OsStr) -> OpenPathResult {
    match output.status.code() {
        Some(0) => {}
        // Older helpers reject the unrecognized mode with 2. Current
        // helpers report an invalid request or unavailable owner before show.
        Some(2) | Some(UNAVAILABLE) => return Ok(None),
        code => return Err(format!("the path dialog helper exited with {code:?}")),
    }
    let malformed = || "the path dialog helper returned an invalid answer".to_owned();
    let printed = std::str::from_utf8(&output.stdout).map_err(|_| malformed())?;
    let (action, edited) = printed.split_once('\n').ok_or_else(malformed)?;
    let (accepted, draft) = match action {
        "open" | "cancel" if edited.is_empty() => (action == "open", original.to_os_string()),
        "open-edited" | "cancel-edited"
            if edited.len() <= MAX_PATH_BYTES && !edited.as_bytes().contains(&0) =>
        {
            (action == "open-edited", OsString::from(edited))
        }
        _ => return Err(malformed()),
    };
    if accepted && draft.is_empty() {
        return Err(malformed());
    }
    Ok(Some(OpenPathAnswer { draft, accepted }))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::lifecycle::Prompt;

    fn output(code: i32, stdout: &str, stderr: &str) -> Output {
        #[cfg(unix)]
        let status = std::os::unix::process::ExitStatusExt::from_raw(code << 8);
        #[cfg(windows)]
        let status = std::os::windows::process::ExitStatusExt::from_raw(code as u32);
        Output {
            status,
            stdout: stdout.as_bytes().to_vec(),
            stderr: stderr.as_bytes().to_vec(),
        }
    }

    #[test]
    fn path_reply_keeps_unicode_whitespace_and_line_breaks() {
        let draft = " /tmp/Nový\nfile.7z ";
        let reply = output(0, &format!("open-edited\n{draft}"), "");
        let answer = open_path_answer(&reply, OsStr::new("previous.zip"))
            .unwrap()
            .unwrap();
        assert!(answer.accepted);
        assert_eq!(answer.draft, OsStr::new(draft));
    }

    #[cfg(unix)]
    #[test]
    fn an_unchanged_path_reply_preserves_non_utf8_draft_bytes() {
        use std::os::unix::ffi::OsStrExt;

        let original = OsStr::from_bytes(b"file-\xff.zip");
        let answer = open_path_answer(&output(0, "cancel\n", ""), original)
            .unwrap()
            .unwrap();
        assert!(!answer.accepted);
        assert_eq!(answer.draft, original);
    }

    #[test]
    fn only_a_pre_presentation_failure_allows_a_second_path_dialog() {
        for code in [2, UNAVAILABLE] {
            assert!(
                open_path_answer(&output(code, "", ""), OsStr::new(""))
                    .unwrap()
                    .is_none()
            );
        }
        for (code, response) in [(0, "open"), (0, "open\n"), (0, "cancel\nextra"), (1, "")] {
            assert!(open_path_answer(&output(code, response, ""), OsStr::new("")).is_err());
        }
    }

    #[test]
    fn the_save_question_follows_the_gnome_order_and_styles() {
        let mut alert = Prompt::SaveChanges.native_alert("report.zip");
        alert.appearance = Appearance::Dark;
        let invocation = invocation(&alert, Some("wayland:9f2c"));
        assert_eq!(
            invocation.arguments,
            [
                format!("--heading={}", alert.question),
                format!("--body={}", alert.detail),
                "--response=dismiss:default:_Cancel".to_owned(),
                "--response=action-1:destructive:Do_n't Save".to_owned(),
                "--response=action-0:suggested:_Save".to_owned(),
                "--default=action-0".to_owned(),
                "--close=dismiss".to_owned(),
                "--parent=wayland:9f2c".to_owned(),
                "--color-scheme=dark".to_owned(),
            ]
        );
        assert_eq!(
            invocation.responses,
            [
                ("dismiss".to_owned(), None),
                ("action-1".to_owned(), Some(1)),
                ("action-0".to_owned(), Some(0)),
            ]
        );
    }

    #[test]
    fn a_choice_that_loses_data_defaults_to_cancel() {
        for prompt in [
            Prompt::Discard {
                source_changed: false,
            },
            Prompt::Revert {
                source_changed: true,
            },
        ] {
            let alert = prompt.native_alert("report.zip");
            let invocation = invocation(&alert, None);
            let responses: Vec<_> = invocation
                .arguments
                .iter()
                .filter(|argument| argument.starts_with("--response="))
                .collect();
            assert_eq!(responses.len(), 2);
            assert!(responses[1].starts_with("--response=action-0:destructive:"));
            assert!(
                invocation
                    .arguments
                    .contains(&"--default=dismiss".to_owned())
            );
            assert!(!invocation.arguments.iter().any(|argument| {
                argument.starts_with("--parent=") || argument.starts_with("--color-scheme=")
            }));
        }
    }

    #[test]
    fn a_report_ends_with_ok_as_its_default() {
        let alert = NativeAlert {
            question: "“a.zip” has a damaged entry.".into(),
            detail: "2 other entries are intact.".into(),
            details: Some("Guide.txt: the CRC32 does not match".into()),
            actions: vec![AlertAction {
                label: "Select Damaged Entries".into(),
                access_key: 'S',
            }],
            close_requested: None,
            loses_data: false,
            destructive: None,
            document_close: false,
            kind: AlertKind::Error,
            dismiss: Dismiss::Ok,
            appearance: Appearance::System,
        };
        let invocation = invocation(&alert, Some("x11:1a00007"));
        assert_eq!(
            &invocation.arguments[2..],
            [
                "--details=Guide.txt: the CRC32 does not match",
                "--response=dismiss:default:_OK",
                "--response=action-0:default:_Select Damaged Entries",
                "--default=dismiss",
                "--close=dismiss",
                "--parent=x11:1a00007",
            ]
        );
    }

    #[test]
    fn the_kde_helper_receives_safe_defaults_and_the_native_parent() {
        let mut alert = Prompt::Discard {
            source_changed: false,
        }
        .native_alert("report.zip");
        alert.close_requested = Some(std::sync::Arc::default());
        let helper = Path::new(KDE_HELPER);
        assert!(command(helper, &alert, None, Toolkit::Kde, Dialog::Alert).is_err());
        for (parent, platform) in [("x11:1a00007", "xcb"), ("wayland:9f2c", "wayland")] {
            let (command, _) =
                command(helper, &alert, Some(parent), Toolkit::Kde, Dialog::Alert).unwrap();
            let args = command.get_args().collect::<Vec<_>>();
            assert!(args.contains(&std::ffi::OsStr::new("--default=dismiss")));
            assert!(args.contains(&std::ffi::OsStr::new("--close=dismiss")));
            assert!(args.contains(&std::ffi::OsStr::new("--dismiss-on-stdin=eof")));
            assert!(args.contains(&std::ffi::OsStr::new("--icon=warning")));
            assert!(args.contains(&std::ffi::OsStr::new("--dismiss-role=reject")));
            assert!(args.contains(&std::ffi::OsStr::new(&format!("--parent={parent}"))));
            assert!(command.get_envs().any(|(key, value)| {
                key == "QT_QPA_PLATFORM" && value == Some(std::ffi::OsStr::new(platform))
            }));
        }
    }

    #[test]
    fn the_kde_helper_receives_the_information_icon_for_a_report() {
        let alert = NativeAlert {
            question: "Extraction complete".into(),
            detail: "The source archive is unchanged.".into(),
            details: None,
            actions: Vec::new(),
            loses_data: false,
            destructive: None,
            document_close: false,
            kind: AlertKind::Information,
            dismiss: Dismiss::Done,
            appearance: Appearance::System,
            close_requested: None,
        };
        let (command, _) = command(
            Path::new(KDE_HELPER),
            &alert,
            Some("wayland:9f2c"),
            Toolkit::Kde,
            Dialog::Alert,
        )
        .unwrap();
        assert!(command.get_args().any(|arg| arg == "--icon=information"));
    }

    #[test]
    fn gtk_uses_the_display_system_of_the_window_it_attaches_to() {
        assert_eq!(backend(Some("x11:1a00007")), Some("x11"));
        assert_eq!(backend(Some("wayland:9f2c")), Some("wayland"));
        assert_eq!(backend(None), None);
    }

    #[cfg(unix)]
    #[test]
    fn a_terminated_helper_cannot_confirm_discarding_changes() {
        use std::fs;
        use std::os::unix::fs::PermissionsExt;
        use std::sync::{Arc, atomic::AtomicBool};

        let directory = tempfile::tempdir().unwrap();
        let helper = directory.path().join("alert");
        fs::write(
            &helper,
            "#!/bin/sh\nprintf 'action-1\\n'\nprintf 'terminated alert fixture\\n' >&2\nkill -TERM \"$$\"\n",
        )
        .unwrap();
        fs::set_permissions(&helper, fs::Permissions::from_mode(0o700)).unwrap();

        let mut alert = Prompt::SaveChanges.native_alert("report.zip");
        for close_requested in [None, Some(Arc::new(AtomicBool::new(false)))] {
            alert.close_requested = close_requested;
            let result = ask(&helper, &alert, None, Toolkit::Gtk);
            assert_eq!(
                result,
                Err("the alert helper exited with None: terminated alert fixture".into())
            );
        }
    }

    #[test]
    fn the_printed_response_chooses_its_action_and_failures_fall_back() {
        let alert = Prompt::SaveChanges.native_alert("report.zip");
        let responses = invocation(&alert, None).responses;
        assert_eq!(
            answer(&output(0, "action-0\n", ""), &responses),
            Ok(NativeAlertAnswer::Action(0))
        );
        assert_eq!(
            answer(
                &output(0, "action-1\n", "Adwaita-Message: note\n"),
                &responses
            ),
            Ok(NativeAlertAnswer::Action(1))
        );
        assert_eq!(
            answer(&output(0, "dismiss\n", ""), &responses),
            Ok(NativeAlertAnswer::Cancel)
        );
        // Nothing was asked: the caller asks with zenity, and never takes
        // a failure for Cancel or for an action.
        for failed in [
            output(3, "", "GTK could not start"),
            output(2, "", "usage"),
            output(0, "", ""),
            output(0, "action-7\n", ""),
            output(1, "action-0\n", ""),
        ] {
            assert!(answer(&failed, &responses).is_err(), "{failed:?}");
        }
    }
}
