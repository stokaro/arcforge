//! The archive password prompt on Linux desktops (#49), asked the way the
//! document alerts are: by the KDE helper under Plasma, then KDialog's own
//! password box there, then the GTK helper's libadwaita dialog with a
//! password entry, and zenity's form when neither helper can run.
//!
//! The helpers take the same options as for an alert, with `--field=LABEL`
//! making the alert a password prompt, `--confirm=LABEL` adding a second
//! field for a new password and `--retry=yes` marking the field after a
//! wrong password. `--remember=LABEL`, with `--remember-checked=yes` when it
//! starts checked, adds the choice to remember the password in the keyring:
//! the GTK helper's check button with that label, or KPasswordDialog's own
//! "Remember password" box under Plasma. On Accept a helper prints
//! `accept`, a line break, then the password and the confirmation, each
//! followed by a NUL byte, so a pasted line break stays part of the
//! password, and with `--remember` then `yes` or `no` and a NUL byte. On
//! Cancel it prints `cancel` and a line break. The text goes only to
//! standard output, a pipe to this process, and is read into a zeroing
//! buffer; it never appears in arguments, in the environment, on standard
//! error or in a log line.
//!
//! For a new password the GTK helper also takes `--suggest=LABEL`,
//! `--match=TEXT` and `--mismatch=TEXT`: a Suggest button and a line saying
//! whether the fields agree. The passphrases the button offers are written
//! to its standard input, each followed by a NUL byte and the list by one
//! more, never in arguments. KNewPasswordDialog has its own match line and
//! strength meter and no Suggest button, so the KDE helper gets none of
//! the three.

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

/// How many passphrases the GTK helper's Suggest button can offer.
const SUGGESTIONS: usize = 16;

/// The helper's arguments for one prompt. None of them carries a password.
fn arguments(request: &PasswordRequest, parent: Option<&str>, toolkit: Toolkit) -> Vec<String> {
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
    if let Some(remember) = request.remember {
        arguments.push(format!("--remember={}", mnemonic(remember.label)));
        if remember.checked {
            arguments.push("--remember-checked=yes".to_owned());
        }
    }
    if let (Some(aids), Some(_), Toolkit::Gtk) = (&request.aids, request.confirm, toolkit) {
        arguments.push(format!("--suggest={}", mnemonic(aids.suggest_label)));
        arguments.push(format!("--match={}", aids.matching));
        arguments.push(format!("--mismatch={}", aids.differing));
    }
    if let Some(parent) = parent {
        arguments.push(format!("--parent={parent}"));
    }
    match request.appearance {
        Appearance::System => {}
        Appearance::Light => arguments.push("--color-scheme=light".to_owned()),
        Appearance::Dark => arguments.push("--color-scheme=dark".to_owned()),
    }
    arguments.push("--dismiss-on-stdin=eof".to_owned());
    arguments
}

fn command(
    helper: &Path,
    request: &PasswordRequest,
    parent: Option<&str>,
    toolkit: Toolkit,
) -> Result<Command, String> {
    let mut command = Command::new(helper);
    command.args(arguments(request, parent, toolkit));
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

/// What the helper's answer holds after the ID.
#[derive(Clone, Copy)]
struct Fields {
    confirm: bool,
    remember: bool,
}

/// The passphrases for the GTK helper's Suggest button, as its standard
/// input: each followed by a NUL byte, and the list by one more. Only an
/// empty list when none could be made, which the helper shows as a
/// disabled button.
fn suggestions(request: &PasswordRequest) -> Option<zeroize::Zeroizing<Vec<u8>>> {
    let aids = request
        .aids
        .as_ref()
        .filter(|_| request.confirm.is_some())?;
    let mut fed = zeroize::Zeroizing::new(Vec::with_capacity(SUGGESTIONS * 64 + 1));
    for _ in 0..SUGGESTIONS {
        let Some(text) = aids.suggest.make() else {
            break;
        };
        fed.extend_from_slice(text.as_bytes());
        fed.push(0);
    }
    fed.push(0);
    if fed.len() == 2 {
        // `\0\0` would read as one empty suggestion; one NUL is none.
        fed.truncate(1);
    }
    Some(fed)
}

/// The text a helper printed after Accept: the password, the confirmation
/// when one was asked for, and the choice to remember when it was offered.
/// None when the output does not follow the protocol.
fn typed(stdout: &[u8], fields: Fields) -> Option<PasswordAnswer> {
    let Fields { confirm, remember } = fields;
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
    let remember = if remember {
        match fields.next()? {
            b"yes" => true,
            b"no" => false,
            _ => return None,
        }
    } else {
        false
    };
    fields.next().is_none().then_some(PasswordAnswer::Typed {
        password,
        confirmation,
        remember,
    })
}

/// The helper's answer, or why it gave none: then the prompt was not shown
/// and is asked another way. A reason never quotes standard output.
fn answer(
    code: Option<i32>,
    stdout: &[u8],
    stderr: &str,
    fields: Fields,
) -> Result<PasswordAnswer, String> {
    match code {
        Some(0) => typed(stdout, fields)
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
    let fed = match toolkit {
        Toolkit::Gtk => suggestions(request),
        Toolkit::Kde => None,
    };
    let output = alert_process::secret_output_fed(
        &mut command,
        fed.as_deref().map(Vec::as_slice),
        request.close_requested.as_deref(),
        Withdraw::CloseInput,
    )
    .map_err(|error| format!("could not run the password helper: {error}"))?;
    drop(fed);
    let fields = Fields {
        confirm: request.confirm.is_some(),
        remember: request.remember.is_some(),
    };
    match output {
        Some(output) => answer(output.status.code(), &output.stdout, &output.stderr, fields),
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
    use crate::Zeroizing;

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
            remember: None,
            aids: None,
        }
    }

    /// The aids in the GTK dialog's wording, on whatever system the test
    /// runs.
    fn aids() -> crate::NewPasswordAids {
        crate::NewPasswordAids {
            suggest_label: "Suggest",
            reveal_label: "Show password",
            matching: "The passwords match.",
            differing: "The passwords do not match.",
            suggest: crate::Suggest::passphrase(),
        }
    }

    fn fields(confirm: bool, remember: bool) -> Fields {
        Fields { confirm, remember }
    }

    fn typed_text(answer: &PasswordAnswer) -> Option<(&str, Option<&str>)> {
        match answer {
            PasswordAnswer::Typed {
                password,
                confirmation,
                ..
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
            arguments(&request, Some("wayland:9f2c"), Toolkit::Gtk),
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
                "--dismiss-on-stdin=eof",
            ]
        );
    }

    #[test]
    fn a_new_password_is_confirmed_and_a_retry_marks_the_field() {
        let mut request = request(true);
        request.retry = true;
        request.close_requested = Some(Arc::default());
        let arguments = arguments(&request, None, Toolkit::Gtk);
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
        let given = answer(
            Some(0),
            b"accept\n pass word \n\0",
            "",
            fields(false, false),
        )
        .unwrap();
        assert_eq!(typed_text(&given), Some((" pass word \n", None)));

        let given = answer(Some(0), b"accept\nnew\0new\0", "", fields(true, false)).unwrap();
        assert_eq!(typed_text(&given), Some(("new", Some("new"))));

        let given = answer(Some(0), b"accept\n\0", "", fields(false, false)).unwrap();
        assert_eq!(typed_text(&given), Some(("", None)));

        assert!(matches!(
            answer(Some(0), b"cancel\n", "", fields(true, false)),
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
            let reason =
                answer(code, &stdout, "GTK could not start", fields(confirm, false)).unwrap_err();
            assert!(!reason.contains(SENTINEL), "{reason}");
        }
    }

    #[test]
    fn the_answer_never_shows_the_password_in_debug_text() {
        let given = answer(
            Some(0),
            format!("accept\n{SENTINEL}\0{SENTINEL}\0").as_bytes(),
            "",
            fields(true, false),
        )
        .unwrap();
        assert_eq!(typed_text(&given), Some((SENTINEL, Some(SENTINEL))));
        assert!(!format!("{given:?}").contains(SENTINEL));
    }

    #[test]
    fn the_choice_to_remember_goes_to_both_helpers_and_suggestions_to_gtk_alone() {
        let mut request = request(true);
        request.remember = Some(crate::RememberChoice {
            label: "Remember password in the keyring",
            checked: true,
        });
        request.aids = Some(aids());
        let gtk = arguments(&request, None, Toolkit::Gtk);
        assert_eq!(
            &gtk[6..],
            [
                "--field=Password",
                "--confirm=Confirm Password",
                "--remember=_Remember password in the keyring",
                "--remember-checked=yes",
                "--suggest=_Suggest",
                "--match=The passwords match.",
                "--mismatch=The passwords do not match.",
                "--dismiss-on-stdin=eof",
            ]
        );
        let kde = arguments(&request, None, Toolkit::Kde);
        assert_eq!(
            &kde[6..],
            [
                "--field=Password",
                "--confirm=Confirm Password",
                "--remember=_Remember password in the keyring",
                "--remember-checked=yes",
                "--dismiss-on-stdin=eof",
            ]
        );
    }

    #[test]
    fn suggestions_go_to_standard_input_and_never_into_arguments() {
        let mut request = request(true);
        request.aids = Some(crate::NewPasswordAids {
            suggest: crate::Suggest::new(|| Some(Zeroizing::new(format!("{SENTINEL}-word")))),
            ..aids()
        });
        let fed = suggestions(&request).expect("a new password gets suggestions");
        let pieces: Vec<&[u8]> = fed.split(|&byte| byte == 0).collect();
        // SUGGESTIONS texts, then the empty piece the list's NUL ends.
        assert_eq!(pieces.len(), SUGGESTIONS + 2);
        assert!(fed.ends_with(b"\0\0"));
        let arguments = arguments(&request, None, Toolkit::Gtk).join(" ");
        assert!(!arguments.contains(SENTINEL), "{arguments}");
        // No suggestion could be made: one NUL, an empty list.
        request.aids = Some(crate::NewPasswordAids {
            suggest: crate::Suggest::new(|| None),
            ..aids()
        });
        assert_eq!(suggestions(&request).unwrap().as_slice(), b"\0");
        // An existing password asks for no suggestions.
        let mut existing = self::request(false);
        existing.aids = Some(aids());
        assert!(suggestions(&existing).is_none());
    }

    #[test]
    fn the_answer_says_whether_to_remember_only_when_it_was_offered() {
        let given = answer(Some(0), b"accept\nsecret\0yes\0", "", fields(false, true)).unwrap();
        assert!(given.remember());
        let given = answer(Some(0), b"accept\nnew\0new\0no\0", "", fields(true, true)).unwrap();
        assert!(!given.remember());
        assert_eq!(typed_text(&given), Some(("new", Some("new"))));
        for (stdout, fields) in [
            // Offered, but the state is missing or unknown.
            (b"accept\nsecret\0".as_slice(), fields(false, true)),
            (b"accept\nsecret\0maybe\0".as_slice(), fields(false, true)),
            // Not offered, but a state came.
            (b"accept\nsecret\0yes\0".as_slice(), fields(false, false)),
        ] {
            assert!(answer(Some(0), stdout, "", fields).is_err());
        }
        // Cancel has no fields either way.
        assert!(matches!(
            answer(Some(0), b"cancel\n", "", fields(false, true)),
            Ok(PasswordAnswer::Cancel)
        ));
    }
}
