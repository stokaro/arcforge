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
//! When the helper is not installed or cannot start (no GTK 4 or libadwaita
//! on the system), the alert falls back to zenity, which asks the same
//! question without the styles and without belonging to the window.

use std::any::Any;
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};

use arcforge_core::settings::Appearance;

use super::lifecycle::{
    AlertParent, NativeAlert, NativeAlertAnswer, NativeAlertPresenter, answer_on_thread,
};
use super::zenity;

/// The helper's file name, next to the ArcForge executable.
pub const HELPER: &str = "arcforge-alert-gtk";
/// A helper at another path, for a development build and for tests.
pub const HELPER_VARIABLE: &str = "ARCFORGE_ALERT_GTK";

/// The helper's exit code when it could not show the dialog at all.
const UNAVAILABLE: i32 = 3;
const DISMISS: &str = "dismiss";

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
        format!(
            "--response={DISMISS}:default:_{}",
            alert.dismiss.label().replace('_', "__")
        ),
    ];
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
            zenity::with_mnemonic(action.label, action.access_key)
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
    if let Some(path) = std::env::var_os(HELPER_VARIABLE) {
        return Some(PathBuf::from(path)).filter(|path| path.is_file());
    }
    let installed = std::env::current_exe().ok()?.with_file_name(HELPER);
    installed.is_file().then_some(installed)
}

fn ask(
    helper: &Path,
    alert: &NativeAlert,
    parent: Option<&str>,
) -> Result<NativeAlertAnswer, String> {
    let invocation = invocation(alert, parent);
    let output = Command::new(helper)
        .args(&invocation.arguments)
        .stdin(Stdio::null())
        .output()
        .map_err(|error| format!("could not run the alert helper: {error}"))?;
    answer(&output, &invocation.responses)
}

/// Show document alerts with the GTK helper, on a thread of their own, and
/// with zenity when the helper cannot. `parent` names the ArcForge window
/// for the helper; it runs on the event loop, before the thread starts.
pub fn presenter(parent: impl Fn(AlertParent) -> Option<Parent> + 'static) -> NativeAlertPresenter {
    zenity::warm_up();
    Box::new(move |alert, window| {
        let helper = helper();
        let parent = helper.as_ref().and_then(|_| parent(window));
        answer_on_thread(move || {
            let asked = helper.as_deref().map(|helper| {
                ask(
                    helper,
                    &alert,
                    parent.as_ref().map(|parent| parent.identifier.as_str()),
                )
            });
            // The window's identifier is no longer needed once the helper
            // has exited.
            drop(parent);
            match asked {
                Some(Ok(answer)) => answer,
                Some(Err(reason)) => {
                    eprintln!("arcforge: {reason}; asking with zenity");
                    zenity::ask(&alert)
                }
                None => zenity::ask(&alert),
            }
        })
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::lifecycle::{AlertAction, AlertKind, Dismiss, Prompt};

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
            details: None,
            actions: vec![AlertAction {
                label: "Select Damaged Entries",
                access_key: 'S',
            }],
            loses_data: false,
            destructive: None,
            kind: AlertKind::Error,
            dismiss: Dismiss::Ok,
            appearance: Appearance::System,
        };
        let invocation = invocation(&alert, Some("x11:1a00007"));
        assert_eq!(
            &invocation.arguments[2..],
            [
                "--response=dismiss:default:_OK",
                "--response=action-0:default:_Select Damaged Entries",
                "--default=dismiss",
                "--close=dismiss",
                "--parent=x11:1a00007",
            ]
        );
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
