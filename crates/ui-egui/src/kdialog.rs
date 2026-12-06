//! The alert on KDE Plasma. The GTK helper draws libadwaita's GNOME style
//! whatever the desktop, so under Plasma a question that kdialog can ask
//! exactly is asked with kdialog: Qt's message box in the Plasma style, with
//! the buttons in the order and with the default KDE applications use, and
//! transient for the ArcForge window.
//!
//! kdialog can ask a question with two actions and Cancel, or one action
//! and Cancel, where Return chooses the first action. It has no box where
//! Return chooses Cancel (its Continue/Cancel box makes Continue the
//! default) and none with details next to extra buttons. It attaches on
//! X11 and, since KDE Gear 24.02, to an exported Wayland parent. Other
//! alerts go to the GTK helper.
//!
//! kdialog exits 1 for "No" and also when it does not know an option, so a
//! version without one of the options used here would turn a refused
//! request into the second action, Don't Save. kdialog is therefore used
//! only after its `--help` lists every option ArcForge passes.
//!
//! The archive password prompt (#49) uses `--password`, KPasswordDialog,
//! and `--newpassword` for a new password, KNewPasswordDialog, which
//! compares the two fields itself. kdialog prints the text and a line break
//! to standard output, a pipe read into a zeroing buffer.

use std::borrow::Cow;
use std::process::{Command, Output, Stdio};
use std::sync::OnceLock;

use super::alert_process::{self, SecretOutput, Withdraw};
use super::lifecycle::{AlertKind, Dismiss, NativeAlert, NativeAlertAnswer};
use super::password_prompt::{PasswordAnswer, PasswordRequest};

/// The options ArcForge passes; kdialog must list each of them.
const OPTIONS: [&str; 8] = [
    "--title",
    "--attach",
    "--yesnocancel",
    "--warningyesnocancel",
    "--warningyesno",
    "--yes-label",
    "--no-label",
    "--cancel-label",
];

/// The options a password prompt passes.
const PASSWORD_OPTIONS: [&str; 4] = ["--title", "--attach", "--password", "--newpassword"];

/// Whether `desktops`, the value of `XDG_CURRENT_DESKTOP`, names Plasma.
fn is_plasma(desktops: &str) -> bool {
    desktops
        .split(':')
        .any(|desktop| desktop.eq_ignore_ascii_case("KDE"))
}

/// Whether the session is KDE Plasma.
pub(crate) fn on_plasma() -> bool {
    std::env::var("XDG_CURRENT_DESKTOP").is_ok_and(|desktops| is_plasma(&desktops))
}

/// Whether `help`, kdialog's `--help` output, lists every option used.
fn lists_options(help: &str, options: &[&str]) -> bool {
    // Only the option that starts a line counts, after an optional short
    // form ("-v, --version"); a name inside a description does not.
    let listed: Vec<&str> = help
        .lines()
        .filter_map(|line| {
            let mut words = line.split_whitespace();
            let first = words.next()?;
            if first.starts_with("--") {
                Some(first)
            } else if first.starts_with('-') && first.ends_with(',') {
                words.next()
            } else {
                None
            }
        })
        .collect();
    options.iter().all(|option| listed.contains(option))
}

#[derive(Clone, Copy, Default)]
struct Support {
    x11: bool,
    wayland: bool,
}

/// Where kdialog can ask an alert and where it can ask for a password.
#[derive(Clone, Copy, Default)]
struct Supports {
    alert: Support,
    password: Support,
}

fn inspect(option: &str) -> Option<String> {
    let output = Command::new("kdialog")
        .arg(option)
        // Help and version do not need a display.
        .env("QT_QPA_PLATFORM", "offscreen")
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .output()
        .ok()?;
    output
        .status
        .success()
        .then(|| String::from_utf8_lossy(&output.stdout).into_owned())
}

fn accepts_foreign_parent(version: &str) -> bool {
    // The --attach spelling stayed the same when KDE Gear 24.02 switched
    // to the KWindowSystem overload that imports a Wayland parent token.
    let Some(version) = version.trim().strip_prefix("kdialog ") else {
        return false;
    };
    let Some((major, rest)) = version.split_once('.') else {
        return false;
    };
    let minor = rest.split('.').next().unwrap_or_default();
    matches!((major.parse::<u32>(), minor.parse::<u32>()), (Ok(major), Ok(minor)) if (major, minor) >= (24, 2))
}

/// Check the exact options once, off the UI thread.
fn support() -> Supports {
    static SUPPORT: OnceLock<Supports> = OnceLock::new();
    *SUPPORT.get_or_init(|| {
        let Some(help) = inspect("--help") else {
            return Supports::default();
        };
        let alert = lists_options(&help, &OPTIONS);
        let password = lists_options(&help, &PASSWORD_OPTIONS);
        let foreign_parent = (alert || password)
            && inspect("--version").is_some_and(|version| accepts_foreign_parent(&version));
        Supports {
            alert: Support {
                x11: alert,
                wayland: alert && foreign_parent && lists_options(&help, &["--print-winid"]),
            },
            // A password box that loses its compositor answers as Cancel
            // would, so no window ID is needed to tell the two apart.
            password: Support {
                x11: password,
                wayland: password && foreign_parent,
            },
        }
    })
}

/// Read whether kdialog is usable off the event loop, before the first
/// alert needs it.
pub(crate) fn warm_up() {
    if on_plasma() {
        let _ = std::thread::Builder::new()
            .name("arcforge-kdialog-options".into())
            .spawn(support);
    }
}

/// Mark `key` as the mnemonic with `&` and keep any literal `&`.
fn with_mnemonic(label: &str, key: char) -> String {
    let escaped = label.replace('&', "&&");
    match escaped.find(key) {
        Some(index) => format!("{}&{}", &escaped[..index], &escaped[index..]),
        None => escaped,
    }
}

/// Text for Qt's rich-text label: the question, then the consequence.
fn text(alert: &NativeAlert) -> String {
    rich_text(&alert.question, &alert.detail)
}

fn rich_text(question: &str, detail: &str) -> String {
    let escape = |text: &str| {
        text.replace('&', "&amp;")
            .replace('<', "&lt;")
            .replace('>', "&gt;")
            .replace('\n', "<br>")
    };
    if detail.is_empty() {
        format!("<qt>{}</qt>", escape(question))
    } else {
        format!("<qt>{}<br><br>{}</qt>", escape(question), escape(detail))
    }
}

/// kdialog's arguments for `alert` attached to a parent window, and the
/// answer for exit codes 0, 1 and 2; None when kdialog cannot ask it exactly.
#[derive(Debug, Eq, PartialEq)]
struct Invocation {
    arguments: Vec<String>,
    answers: [NativeAlertAnswer; 3],
}

fn invocation(alert: &NativeAlert, parent: &str) -> Option<Invocation> {
    if alert.dismiss != Dismiss::Cancel
        || alert
            .details
            .as_deref()
            .is_some_and(|text| !text.is_empty())
        || alert.default_action() != Some(0)
    {
        return None;
    }
    // KDE applications warn before a choice that loses work.
    let warning =
        alert.destructive.is_some() || matches!(alert.kind, AlertKind::Warning | AlertKind::Error);
    let label = |index: usize| {
        let action = &alert.actions[index];
        with_mnemonic(&action.label, action.access_key)
    };
    let cancel = with_mnemonic(alert.dismiss.label(), 'C');
    let (mode, labels, answers) = match alert.actions.len() {
        2 => (
            if warning {
                "--warningyesnocancel"
            } else {
                "--yesnocancel"
            },
            vec![
                ("--yes-label", label(0)),
                ("--no-label", label(1)),
                ("--cancel-label", cancel),
            ],
            [
                NativeAlertAnswer::Action(0),
                NativeAlertAnswer::Action(1),
                NativeAlertAnswer::Cancel,
            ],
        ),
        // No is Cancel here, and Escape gives 2: both keep things as
        // they are, and so does a refused request.
        1 if alert.destructive.is_none() => (
            "--warningyesno",
            vec![("--yes-label", label(0)), ("--no-label", cancel)],
            [
                NativeAlertAnswer::Action(0),
                NativeAlertAnswer::Cancel,
                NativeAlertAnswer::Cancel,
            ],
        ),
        _ => return None,
    };
    let mut arguments = vec![
        "--title".to_owned(),
        "ArcForge".to_owned(),
        "--attach".to_owned(),
        parent.to_owned(),
        mode.to_owned(),
        text(alert),
    ];
    for (option, value) in labels {
        arguments.push(option.to_owned());
        arguments.push(value);
    }
    Some(Invocation { arguments, answers })
}

/// The X11 window ID in an `x11:HEX` identifier.
pub(crate) fn x11_window(parent: &str) -> Option<u32> {
    let hex = parent.strip_prefix("x11:")?;
    u32::from_str_radix(hex.strip_prefix("0x").unwrap_or(hex), 16)
        .ok()
        .filter(|&window| window != 0)
}

fn target(parent: &str, support: Support) -> Option<(&'static str, Cow<'_, str>)> {
    if support.x11
        && let Some(window) = x11_window(parent)
    {
        return Some(("xcb", Cow::Owned(window.to_string())));
    }
    let token = parent.strip_prefix("wayland:")?;
    (support.wayland && !token.is_empty()).then_some(("wayland", Cow::Borrowed(token)))
}

fn shown_on_wayland(output: &Output) -> bool {
    String::from_utf8_lossy(&output.stdout).lines().any(|line| {
        line.strip_prefix("winId: ")
            .and_then(|id| id.parse::<u64>().ok())
            .is_some_and(|id| id != 0)
    })
}

/// What Qt and kdialog print when they exit 1 without an answer: a broken
/// desktop connection (such as the dialog's client killed with xkill) or a refused
/// command line. A real "No" prints none of them, though Qt may print other
/// warnings then.
const FAILURES: [&str; 7] = [
    "connection broke",
    "The Wayland connection experienced a fatal error",
    "could not connect",
    "Failed to create wl_display",
    "Unknown option",
    "Missing value",
    "Could not load the Qt platform plugin",
];

fn answer(
    output: &Output,
    answers: &[NativeAlertAnswer; 3],
    wayland: bool,
) -> Result<NativeAlertAnswer, String> {
    let stderr = String::from_utf8_lossy(&output.stderr);
    if wayland && !shown_on_wayland(output) {
        return Err(format!(
            "kdialog did not report showing a Wayland window: {}",
            stderr.trim()
        ));
    }
    match output.status.code() {
        Some(1) if FAILURES.iter().any(|failure| stderr.contains(failure)) => {
            Err(format!("kdialog failed: {}", stderr.trim()))
        }
        Some(code @ 0..=2) => Ok(answers[code as usize].clone()),
        code => Err(format!(
            "kdialog exited with {code:?}: {}",
            String::from_utf8_lossy(&output.stderr).trim()
        )),
    }
}

/// Ask with kdialog when the session is Plasma and kdialog can attach to
/// the parent and ask this alert exactly. None
/// means it was not asked; an error means kdialog did not answer. Blocking;
/// call it off the event loop.
pub(crate) fn ask(
    alert: &NativeAlert,
    parent: Option<&str>,
) -> Option<Result<NativeAlertAnswer, String>> {
    if !on_plasma() {
        return None;
    }
    let (platform, parent) = target(parent?, support().alert)?;
    let mut invocation = invocation(alert, &parent)?;
    let wayland = platform == "wayland";
    if wayland {
        invocation.arguments.push("--print-winid".to_owned());
    }
    let mut command = Command::new("kdialog");
    command.args(&invocation.arguments).stdin(Stdio::null());
    platform_environment(&mut command, platform);
    Some(
        command
            .output()
            .map_err(|error| format!("could not run kdialog: {error}"))
            .and_then(|output| answer(&output, &invocation.answers, wayland)),
    )
}

/// Match the parent, including an XWayland window in a Plasma session.
fn platform_environment(command: &mut Command, platform: &str) {
    command.env("QT_QPA_PLATFORM", platform);
    if platform == "wayland" {
        // Qt 6.5 can report compositor loss with the same exit code as No.
        // Later Qt versions can do so when reconnect is enabled.
        command
            .env_remove("QT_WAYLAND_RECONNECT")
            .env("QT_LOGGING_RULES", "*.warning=true")
            .env("QT_MESSAGE_PATTERN", "%{message}")
            .env("QT_FORCE_STDERR_LOGGING", "1");
    }
}

/// kdialog's arguments for a password prompt attached to `parent`.
fn password_arguments(request: &PasswordRequest, parent: &str) -> Vec<String> {
    let mode = if request.confirm.is_some() {
        "--newpassword"
    } else {
        "--password"
    };
    vec![
        "--title".to_owned(),
        "ArcForge".to_owned(),
        "--attach".to_owned(),
        parent.to_owned(),
        mode.to_owned(),
        rich_text(&request.heading, &request.detail),
    ]
}

/// kdialog exits 0 after OK and 1 after Cancel, Escape or a failure that
/// Qt reports on standard error. After `--newpassword` the confirmation is
/// the password itself: the dialog accepts only matching fields.
fn password_answer(output: &SecretOutput, confirm: bool) -> Result<PasswordAnswer, String> {
    let stderr = output.stderr.trim();
    match output.status.code() {
        Some(0) => {
            let password =
                alert_process::secret_text(alert_process::without_line_break(&output.stdout))
                    .ok_or("kdialog printed a password that is not UTF-8")?;
            let confirmation = confirm.then(|| password.clone());
            Ok(PasswordAnswer::Typed {
                password,
                confirmation,
                remember: false,
            })
        }
        Some(1) if FAILURES.iter().any(|failure| stderr.contains(failure)) => {
            Err(format!("kdialog failed: {stderr}"))
        }
        Some(1) => Ok(PasswordAnswer::Cancel),
        code => Err(format!("kdialog exited with {code:?}: {stderr}")),
    }
}

/// Ask for a password with kdialog when the session is Plasma and kdialog
/// can attach to the parent. None means it was not asked; an error means
/// kdialog did not answer. Blocking; call it off the event loop.
pub(crate) fn password(
    request: &PasswordRequest,
    parent: Option<&str>,
) -> Option<Result<PasswordAnswer, String>> {
    if !on_plasma() {
        return None;
    }
    let (platform, parent) = target(parent?, support().password)?;
    let mut command = Command::new("kdialog");
    command.args(password_arguments(request, &parent));
    platform_environment(&mut command, platform);
    Some(
        alert_process::secret_output(
            &mut command,
            request.close_requested.as_deref(),
            Withdraw::Kill,
        )
        .map_err(|error| format!("could not run kdialog: {error}"))
        .and_then(|output| match output {
            Some(output) => password_answer(&output, request.confirm.is_some()),
            None => Ok(PasswordAnswer::Cancel),
        }),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::lifecycle::{AlertAction, Prompt};
    use arcforge_core::settings::Appearance;

    fn output(code: i32) -> Output {
        output_with(code, "")
    }

    fn output_with(code: i32, stderr: &str) -> Output {
        #[cfg(unix)]
        let status = std::os::unix::process::ExitStatusExt::from_raw(code << 8);
        #[cfg(windows)]
        let status = std::os::windows::process::ExitStatusExt::from_raw(code as u32);
        Output {
            status,
            stdout: Vec::new(),
            stderr: stderr.as_bytes().to_vec(),
        }
    }

    #[test]
    fn plasma_is_found_in_the_desktop_list() {
        assert!(is_plasma("KDE"));
        assert!(is_plasma("ubuntu:kde"));
        assert!(!is_plasma("GNOME"));
        assert!(!is_plasma("KDEish"));
        assert!(!is_plasma(""));
    }

    #[test]
    fn every_option_must_be_listed() {
        let help = "  --title <text>  Dialog title\n  --attach <winid>\n  --yesnocancel <text>\n  \
            --warningyesnocancel <text>\n  --warningyesno <text>\n  --yes-label <text>\n  \
            --no-label <text>\n  --cancel-label <text>\n";
        assert!(lists_options(help, &OPTIONS));
        assert!(!lists_options(
            &help.replace("--cancel-label", "--cancel"),
            &OPTIONS
        ));
        // A name in another option's description is not listed.
        let described = help.replace(
            "  --cancel-label <text>\n",
            "  --no-label <text>  not --cancel-label\n",
        );
        assert!(!lists_options(&described, &OPTIONS));
        assert!(lists_options(&format!("  -h, --help\n{help}"), &OPTIONS));
        // A prefix of another option does not count.
        assert!(!lists_options(
            &help.replace("--warningyesno ", "--warningyesnox "),
            &OPTIONS
        ));
    }

    #[test]
    fn wayland_requires_a_version_with_foreign_parent_support() {
        for version in ["kdialog 24.02.0", "kdialog 25.04.0\n", "kdialog 26.0.1"] {
            assert!(accepts_foreign_parent(version), "{version}");
        }
        for version in [
            "kdialog 22.12.3",
            "kdialog 23.08.5",
            "kdialog 24.01.90",
            "kdialog 24",
            "Qt 6.8.2",
        ] {
            assert!(!accepts_foreign_parent(version), "{version}");
        }
    }

    #[test]
    fn attaches_to_the_parent_using_its_actual_window_system() {
        let legacy = Support {
            x11: true,
            wayland: false,
        };
        assert_eq!(
            target("x11:0x2c", legacy),
            Some(("xcb", Cow::Owned("44".into())))
        );
        assert_eq!(target("wayland:abc-123", legacy), None);

        let modern = Support {
            wayland: true,
            ..legacy
        };
        let (platform, parent) = target("wayland:abc-123", modern).unwrap();
        assert_eq!(platform, "wayland");
        let alert = Prompt::SaveChanges.native_alert("a.zip");
        let arguments = invocation(&alert, &parent).unwrap().arguments;
        assert_eq!(arguments[2..4], ["--attach", "abc-123"]);
        assert_eq!(target("wayland:", modern), None);
        assert_eq!(target("wayland:abc-123", Support::default()), None);
    }

    #[test]
    fn wayland_requires_kdialog_to_report_a_shown_window() {
        let alert = Prompt::SaveChanges.native_alert("a.zip");
        let answers = invocation(&alert, "abc-123").unwrap().answers;
        let mut failure = output(1);
        assert!(answer(&failure, &answers, true).is_err());
        failure.stdout = b"winId: 0\n".to_vec();
        assert!(answer(&failure, &answers, true).is_err());
        failure.stdout = b"winId: invalid\n".to_vec();
        assert!(answer(&failure, &answers, true).is_err());
        failure.stdout = b"winId: 1\n".to_vec();
        assert_eq!(
            answer(&failure, &answers, true),
            Ok(NativeAlertAnswer::Action(1))
        );
        failure.stderr =
            b"The Wayland connection experienced a fatal error: Protocol error".to_vec();
        assert!(answer(&failure, &answers, true).is_err());
    }

    #[test]
    fn the_save_question_is_a_warning_with_save_first() {
        let mut alert = Prompt::SaveChanges.native_alert("a<b>&c.zip");
        alert.appearance = Appearance::Dark;
        let invocation = invocation(&alert, "27262983").unwrap();
        let arguments = &invocation.arguments;
        assert_eq!(
            arguments[..5],
            [
                "--title",
                "ArcForge",
                "--attach",
                "27262983",
                "--warningyesnocancel"
            ]
        );
        assert!(arguments[5].starts_with("<qt>"));
        assert!(arguments[5].contains("a&lt;b&gt;&amp;c.zip"));
        assert_eq!(
            arguments[6..],
            [
                "--yes-label",
                "&Save",
                "--no-label",
                "Do&n't Save",
                "--cancel-label",
                "&Cancel"
            ]
        );
        assert_eq!(
            invocation.answers,
            [
                NativeAlertAnswer::Action(0),
                NativeAlertAnswer::Action(1),
                NativeAlertAnswer::Cancel,
            ]
        );
    }

    #[test]
    fn alerts_kdialog_cannot_ask_exactly_go_elsewhere() {
        // Return must not choose Discard or Revert, and kdialog's
        // Continue/Cancel box makes Continue the default.
        for prompt in [
            Prompt::Discard {
                source_changed: false,
            },
            Prompt::Revert {
                source_changed: true,
            },
        ] {
            assert_eq!(invocation(&prompt.native_alert("a.zip"), "7"), None);
        }
        let report = NativeAlert {
            question: "“a.zip” has a damaged entry.".into(),
            detail: String::new(),
            details: None,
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
        assert_eq!(invocation(&report, "7"), None);
        let with_details = NativeAlert {
            dismiss: Dismiss::Cancel,
            details: Some("Guide.txt".into()),
            ..report.clone()
        };
        assert_eq!(invocation(&with_details, "7"), None);
    }

    #[test]
    fn one_action_with_cancel_never_takes_a_refusal_for_the_action() {
        let alert = NativeAlert {
            question: "“a.zip” is incomplete.".into(),
            detail: "Scan it for entries.".into(),
            details: None,
            actions: vec![AlertAction {
                label: "Scan for Entries".into(),
                access_key: 'S',
            }],
            close_requested: None,
            loses_data: false,
            destructive: None,
            document_close: false,
            kind: AlertKind::Error,
            dismiss: Dismiss::Cancel,
            appearance: Appearance::System,
        };
        let invocation = invocation(&alert, "7").unwrap();
        assert_eq!(invocation.arguments[4], "--warningyesno");
        assert_eq!(
            invocation.arguments[6..],
            ["--yes-label", "&Scan for Entries", "--no-label", "&Cancel"]
        );
        assert_eq!(
            answer(&output(0), &invocation.answers, false),
            Ok(NativeAlertAnswer::Action(0))
        );
        assert_eq!(
            answer(&output(1), &invocation.answers, false),
            Ok(NativeAlertAnswer::Cancel)
        );
        assert_eq!(
            answer(&output(2), &invocation.answers, false),
            Ok(NativeAlertAnswer::Cancel)
        );
    }

    #[test]
    fn other_exit_codes_and_parents_are_not_answers() {
        let alert = Prompt::SaveChanges.native_alert("a.zip");
        let answers = invocation(&alert, "7").unwrap().answers;
        for code in [3, 127, 139, 255] {
            assert!(answer(&output(code), &answers, false).is_err(), "{code}");
        }
        // Exit 1 is Don't Save only when nothing says kdialog failed; Qt's
        // ordinary warnings come with a real answer too.
        assert_eq!(
            answer(
                &output_with(1, "QStandardPaths: XDG_RUNTIME_DIR not set\n"),
                &answers,
                false
            ),
            Ok(NativeAlertAnswer::Action(1))
        );
        for failure in [
            "The X11 connection broke (error 1). Did the X11 server die?",
            "kdialog: Unknown option 'warningyesnocancel'.",
            "qt.qpa.xcb: could not connect to display :0",
            "qt.qpa.wayland: Failed to create wl_display (No such file or directory)",
        ] {
            assert!(
                answer(&output_with(1, failure), &answers, false).is_err(),
                "{failure}"
            );
        }
        assert_eq!(x11_window("x11:1a00007"), Some(0x1a0_0007));
        assert_eq!(x11_window("x11:0"), None);
        assert_eq!(x11_window("wayland:9f2c"), None);
    }

    #[test]
    fn mnemonics_keep_a_literal_ampersand() {
        assert_eq!(with_mnemonic("Save & Quit", 'Q'), "Save && &Quit");
        assert_eq!(with_mnemonic("Save", 'x'), "Save");
    }

    fn password_request(confirm: bool) -> PasswordRequest {
        PasswordRequest {
            heading: "Enter the password for “a<b>&c.rar”.".into(),
            detail: "The password is not correct.\nTry again.".into(),
            retry: true,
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

    fn secret(code: i32, stdout: &[u8], stderr: &str) -> SecretOutput {
        SecretOutput {
            status: output(code).status,
            stdout: zeroize::Zeroizing::new(stdout.to_vec()),
            stderr: stderr.to_owned(),
        }
    }

    fn typed(answer: &PasswordAnswer) -> Option<(&str, Option<&str>)> {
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
    fn the_password_box_names_the_archive_and_attaches_to_the_window() {
        assert_eq!(
            password_arguments(&password_request(false), "44"),
            [
                "--title",
                "ArcForge",
                "--attach",
                "44",
                "--password",
                "<qt>Enter the password for “a&lt;b&gt;&amp;c.rar”.<br><br>\
                 The password is not correct.<br>Try again.</qt>",
            ]
        );
        assert_eq!(
            password_arguments(&password_request(true), "44")[4],
            "--newpassword"
        );
        let help = "  --title <text>\n  --attach <winid>\n  --password <text>\n";
        assert!(!lists_options(help, &PASSWORD_OPTIONS));
        assert!(lists_options(
            &format!("{help}  --newpassword <text>\n"),
            &PASSWORD_OPTIONS
        ));
    }

    #[test]
    fn the_typed_password_keeps_everything_but_the_final_line_break() {
        let answer = password_answer(&secret(0, b" pass\nword \n", ""), false).unwrap();
        assert_eq!(typed(&answer), Some((" pass\nword ", None)));
        // KNewPasswordDialog compared the fields itself.
        let answer = password_answer(&secret(0, b"new\n", ""), true).unwrap();
        assert_eq!(typed(&answer), Some(("new", Some("new"))));
        assert!(matches!(
            password_answer(&secret(1, b"\n", "QStandardPaths: note"), false),
            Ok(PasswordAnswer::Cancel)
        ));
    }

    #[test]
    fn a_password_box_that_failed_is_asked_another_way_without_quoting_it() {
        let printed = b"sentinel-pw-7f3a\n";
        for (code, stderr) in [
            (1, "qt.qpa.xcb: could not connect to display :0"),
            (1, "The Wayland connection experienced a fatal error"),
            (2, ""),
            (255, ""),
        ] {
            let reason = password_answer(&secret(code, printed, stderr), false).unwrap_err();
            assert!(!reason.contains("sentinel"), "{reason}");
        }
        assert!(password_answer(&secret(0, b"\xff\n", ""), false).is_err());
    }
}
