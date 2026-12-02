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

use std::borrow::Cow;
use std::process::{Command, Output, Stdio};
use std::sync::OnceLock;

use super::lifecycle::{AlertKind, Dismiss, NativeAlert, NativeAlertAnswer};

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
fn support() -> Support {
    static SUPPORT: OnceLock<Support> = OnceLock::new();
    *SUPPORT.get_or_init(|| {
        let Some(help) = inspect("--help") else {
            return Support::default();
        };
        let x11 = lists_options(&help, &OPTIONS);
        let wayland = x11
            && lists_options(&help, &["--print-winid"])
            && inspect("--version").is_some_and(|version| accepts_foreign_parent(&version));
        Support { x11, wayland }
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
    let escape = |text: &str| {
        text.replace('&', "&amp;")
            .replace('<', "&lt;")
            .replace('>', "&gt;")
            .replace('\n', "<br>")
    };
    if alert.detail.is_empty() {
        format!("<qt>{}</qt>", escape(&alert.question))
    } else {
        format!(
            "<qt>{}<br><br>{}</qt>",
            escape(&alert.question),
            escape(&alert.detail)
        )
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
    let warning = alert.destructive.is_some() || alert.kind != AlertKind::Question;
    let label = |index: usize| {
        let action = &alert.actions[index];
        with_mnemonic(action.label, action.access_key)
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
    let (platform, parent) = target(parent?, support())?;
    let mut invocation = invocation(alert, &parent)?;
    let wayland = platform == "wayland";
    if wayland {
        invocation.arguments.push("--print-winid".to_owned());
    }
    let mut command = Command::new("kdialog");
    // Match the parent, including an XWayland window in a Plasma session.
    command
        .args(&invocation.arguments)
        .env("QT_QPA_PLATFORM", platform)
        .stdin(Stdio::null());
    if wayland {
        // Qt 6.5 can report compositor loss with the same exit code as No.
        // Later Qt versions can do so when reconnect is enabled.
        command
            .env_remove("QT_WAYLAND_RECONNECT")
            .env("QT_LOGGING_RULES", "*.warning=true")
            .env("QT_MESSAGE_PATTERN", "%{message}")
            .env("QT_FORCE_STDERR_LOGGING", "1");
    }
    Some(
        command
            .output()
            .map_err(|error| format!("could not run kdialog: {error}"))
            .and_then(|output| answer(&output, &invocation.answers, wayland)),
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
                label: "Select Damaged Entries",
                access_key: 'S',
            }],
            close_requested: None,
            loses_data: false,
            destructive: None,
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
                label: "Scan for Entries",
                access_key: 'S',
            }],
            close_requested: None,
            loses_data: false,
            destructive: None,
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
}
