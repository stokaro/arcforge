//! The archive password prompt on Linux desktops (#49), asked the way the
//! document alerts are: by the KDE helper under Plasma, then KDialog's own
//! password box there, then the GTK helper's libadwaita dialog with a
//! password entry, and zenity's form when neither helper can run.
//!
//! The helpers take the same options as for an alert, with `--field=LABEL`
//! making the alert a password prompt, `--confirm=LABEL` adding a second
//! field for a new password and `--retry=yes` marking the field after a
//! wrong password. On Accept a helper prints `accept`, a line break, then
//! the password and the confirmation, each followed by a NUL byte, so a
//! pasted line break stays part of the password. On Cancel it prints
//! `cancel` and a line break. The text goes only to standard output, a pipe
//! to this process, and is read into a zeroing buffer; it never appears in
//! arguments, in the environment, on standard error or in a log line.

use std::path::Path;
use std::process::Command;

use arcforge_core::settings::Appearance;

use super::{
    HELPER, Parent, Toolkit, UNAVAILABLE, backend, helper, installed_helper, kde_helpers,
    kde_platform,
};
use crate::alert_process::{self, Withdraw};
use crate::lifecycle::{AlertParent, password_on_thread};
use crate::password_prompt::{PasswordAnswer, PasswordPresenter, PasswordRequest};
use crate::{kdialog, zenity};

const ACCEPT: &str = "accept";
const CANCEL: &str = "cancel";

/// `label` with its first letter as the mnemonic, in GTK's notation.
fn mnemonic(label: &str) -> String {
    format!("_{}", label.replace('_', "__"))
}

/// The helper's arguments for one prompt. None of them carries a password.
fn arguments(request: &PasswordRequest, parent: Option<&str>) -> Vec<String> {
    let mut arguments = vec![
        format!("--heading={}", request.heading),
        format!("--body={}", request.detail),
        format!("--response={CANCEL}:default:{}", mnemonic(request.cancel)),
        format!("--response={ACCEPT}:suggested:{}", mnemonic(request.accept)),
        format!("--default={ACCEPT}"),
        format!("--close={CANCEL}"),
        format!("--field={}", request.field),
    ];
    if let Some(confirm) = request.confirm {
        arguments.push(format!("--confirm={confirm}"));
    }
    if request.retry {
        arguments.push("--retry=yes".to_owned());
    }
    if let Some(parent) = parent {
        arguments.push(format!("--parent={parent}"));
    }
    match request.appearance {
        Appearance::System => {}
        Appearance::Light => arguments.push("--color-scheme=light".to_owned()),
        Appearance::Dark => arguments.push("--color-scheme=dark".to_owned()),
    }
    if request.close_requested.is_some() {
        arguments.push("--dismiss-on-stdin=eof".to_owned());
    }
    arguments
}

fn command(
    helper: &Path,
    request: &PasswordRequest,
    parent: Option<&str>,
    toolkit: Toolkit,
) -> Result<Command, String> {
    let mut command = Command::new(helper);
    command.args(arguments(request, parent));
    match toolkit {
        Toolkit::Gtk => {
            if let Some(backend) = backend(parent) {
                command.env("GDK_BACKEND", backend);
            }
        }
        Toolkit::Kde => {
            command
                .env("QT_QPA_PLATFORM", kde_platform(parent)?)
                .env_remove("QT_WAYLAND_RECONNECT");
        }
    }
    Ok(command)
}

/// The text a helper printed after Accept: the password, and the
/// confirmation when one was asked for. None when the output does not
/// follow the protocol.
fn typed(stdout: &[u8], confirm: bool) -> Option<PasswordAnswer> {
    let line_break = stdout.iter().position(|&byte| byte == b'\n')?;
    let (id, rest) = (&stdout[..line_break], &stdout[line_break + 1..]);
    if id == CANCEL.as_bytes() {
        return rest.is_empty().then_some(PasswordAnswer::Cancel);
    }
    if id != ACCEPT.as_bytes() {
        return None;
    }
    let mut fields = rest.strip_suffix(b"\0")?.split(|&byte| byte == 0);
    let password = alert_process::secret_text(fields.next()?)?;
    let confirmation = if confirm {
        Some(alert_process::secret_text(fields.next()?)?)
    } else {
        None
    };
    fields.next().is_none().then_some(PasswordAnswer::Typed {
        password,
        confirmation,
    })
}

/// The helper's answer, or why it gave none: then the prompt was not shown
/// and is asked another way. A reason never quotes standard output.
fn answer(
    code: Option<i32>,
    stdout: &[u8],
    stderr: &str,
    confirm: bool,
) -> Result<PasswordAnswer, String> {
    match code {
        Some(0) => typed(stdout, confirm)
            .ok_or_else(|| "the password helper printed an answer in an unknown form".to_owned()),
        Some(UNAVAILABLE) => Err(format!(
            "the password helper could not start: {}",
            stderr.trim()
        )),
        code => Err(format!(
            "the password helper exited with {code:?}: {}",
            stderr.trim()
        )),
    }
}

fn ask(
    helper: &Path,
    request: &PasswordRequest,
    parent: Option<&str>,
    toolkit: Toolkit,
) -> Result<PasswordAnswer, String> {
    let mut command = command(helper, request, parent, toolkit)?;
    let output = alert_process::secret_output(
        &mut command,
        request.close_requested.as_deref(),
        Withdraw::CloseInput,
    )
    .map_err(|error| format!("could not run the password helper: {error}"))?;
    match output {
        Some(output) => answer(
            output.status.code(),
            &output.stdout,
            &output.stderr,
            request.confirm.is_some(),
        ),
        None => Ok(PasswordAnswer::Cancel),
    }
}

/// Ask for a password with an owned dialog on a worker. `parent` names the
/// ArcForge window on the event loop before the worker starts.
pub fn password_presenter(
    parent: impl Fn(AlertParent) -> Option<Parent> + 'static,
) -> PasswordPresenter {
    zenity::warm_up();
    kdialog::warm_up();
    Box::new(move |request, window| {
        let gtk = if request.close_requested.is_some() {
            installed_helper(HELPER)
        } else {
            helper()
        };
        // Named on the event loop; kept until the prompt is answered, so a
        // Wayland handle stays valid for whichever dialog asks.
        let parent = parent(window);
        password_on_thread(move || {
            let identifier = parent.as_ref().map(|parent| parent.identifier.as_str());
            if kdialog::on_plasma() {
                for kde in kde_helpers() {
                    match ask(&kde, &request, identifier, Toolkit::Kde) {
                        Ok(answer) => return answer,
                        Err(reason) => {
                            eprintln!(
                                "arcforge: {reason}; falling back from the KDE password prompt"
                            );
                        }
                    }
                }
                match kdialog::password(&request, identifier) {
                    Some(Ok(answer)) => return answer,
                    Some(Err(reason)) => {
                        eprintln!("arcforge: {reason}; asking with the GTK password prompt");
                    }
                    None => {}
                }
            }
            if let Some(helper) = gtk.as_deref() {
                match ask(helper, &request, identifier, Toolkit::Gtk) {
                    Ok(answer) => return answer,
                    Err(reason) => eprintln!("arcforge: {reason}; asking with zenity"),
                }
            }
            zenity::password(&request, identifier)
        })
    })
}

#[cfg(test)]
mod tests {
    use std::ffi::OsStr;
    use std::sync::Arc;

    use super::*;

    const SENTINEL: &str = "sentinel-pw-7f3a";

    fn request(confirm: bool) -> PasswordRequest {
        PasswordRequest {
            heading: "Enter the password for “locked.rar”.".into(),
            detail: "The archive's contents are encrypted.".into(),
            retry: false,
            field: "Password",
            confirm: confirm.then_some("Confirm Password"),
            accept: "Unlock",
            cancel: "Cancel",
            appearance: Appearance::System,
            close_requested: None,
        }
    }

    fn typed_text(answer: &PasswordAnswer) -> Option<(&str, Option<&str>)> {
        match answer {
            PasswordAnswer::Typed {
                password,
                confirmation,
            } => Some((
                password.as_str(),
                confirmation.as_deref().map(String::as_str),
            )),
            _ => None,
        }
    }

    #[test]
    fn the_prompt_follows_the_alert_protocol_with_a_password_field() {
        let mut request = request(false);
        request.appearance = Appearance::Dark;
        assert_eq!(
            arguments(&request, Some("wayland:9f2c")),
            [
                "--heading=Enter the password for “locked.rar”.",
                "--body=The archive's contents are encrypted.",
                "--response=cancel:default:_Cancel",
                "--response=accept:suggested:_Unlock",
                "--default=accept",
                "--close=cancel",
                "--field=Password",
                "--parent=wayland:9f2c",
                "--color-scheme=dark",
            ]
        );
    }

    #[test]
    fn a_new_password_is_confirmed_and_a_retry_marks_the_field() {
        let mut request = request(true);
        request.retry = true;
        request.close_requested = Some(Arc::default());
        let arguments = arguments(&request, None);
        assert_eq!(
            &arguments[6..],
            [
                "--field=Password",
                "--confirm=Confirm Password",
                "--retry=yes",
                "--dismiss-on-stdin=eof",
            ]
        );
    }

    #[test]
    fn the_kde_helper_attaches_to_the_parent_through_its_window_system() {
        let request = request(false);
        let helper = Path::new("arcforge-alert-kde");
        assert!(command(helper, &request, None, Toolkit::Kde).is_err());
        for (parent, platform) in [("x11:1a00007", "xcb"), ("wayland:9f2c", "wayland")] {
            let command = command(helper, &request, Some(parent), Toolkit::Kde).unwrap();
            let args: Vec<_> = command.get_args().collect();
            assert!(args.contains(&OsStr::new("--field=Password")));
            // An alert's icon and dismiss role do not apply to a prompt.
            assert!(
                !args
                    .iter()
                    .any(|arg| arg.to_string_lossy().starts_with("--icon"))
            );
            assert!(command.get_envs().any(|(key, value)| {
                key == "QT_QPA_PLATFORM" && value == Some(OsStr::new(platform))
            }));
        }
        let gtk = command(
            Path::new(HELPER),
            &request,
            Some("x11:1a00007"),
            Toolkit::Gtk,
        )
        .unwrap();
        assert!(
            gtk.get_envs()
                .any(|(key, value)| key == "GDK_BACKEND" && value == Some(OsStr::new("x11")))
        );
    }

    #[test]
    fn the_printed_text_becomes_the_password_byte_for_byte() {
        let given = answer(Some(0), b"accept\n pass word \n\0", "", false).unwrap();
        assert_eq!(typed_text(&given), Some((" pass word \n", None)));

        let given = answer(Some(0), b"accept\nnew\0new\0", "", true).unwrap();
        assert_eq!(typed_text(&given), Some(("new", Some("new"))));

        let given = answer(Some(0), b"accept\n\0", "", false).unwrap();
        assert_eq!(typed_text(&given), Some(("", None)));

        assert!(matches!(
            answer(Some(0), b"cancel\n", "", true),
            Ok(PasswordAnswer::Cancel)
        ));
    }

    #[test]
    fn output_outside_the_protocol_is_asked_another_way_without_quoting_it() {
        let secret = SENTINEL.as_bytes();
        let accept = |fields: &[&[u8]]| {
            let mut stdout = b"accept\n".to_vec();
            for field in fields {
                stdout.extend_from_slice(field);
            }
            stdout
        };
        for (code, stdout, confirm) in [
            // The confirmation is missing, or one too many fields came.
            (Some(0), accept(&[secret, b"\0"]), true),
            (Some(0), accept(&[secret, b"\0", secret, b"\0"]), false),
            // A field was cut short.
            (Some(0), accept(&[secret]), false),
            (Some(0), accept(&[b"\xff\0"]), false),
            (
                Some(0),
                [b"unlock\n".as_slice(), secret, b"\0"].concat(),
                false,
            ),
            (Some(0), [b"cancel\n".as_slice(), secret].concat(), false),
            (Some(0), secret.to_vec(), false),
            (Some(0), Vec::new(), false),
            (Some(3), Vec::new(), false),
            (Some(2), accept(&[secret, b"\0"]), false),
            (None, accept(&[secret, b"\0"]), false),
        ] {
            let reason = answer(code, &stdout, "GTK could not start", confirm).unwrap_err();
            assert!(!reason.contains(SENTINEL), "{reason}");
        }
    }

    #[test]
    fn the_answer_never_shows_the_password_in_debug_text() {
        let given = answer(
            Some(0),
            format!("accept\n{SENTINEL}\0{SENTINEL}\0").as_bytes(),
            "",
            true,
        )
        .unwrap();
        assert_eq!(typed_text(&given), Some((SENTINEL, Some(SENTINEL))));
        assert!(!format!("{given:?}").contains(SENTINEL));
    }
}
