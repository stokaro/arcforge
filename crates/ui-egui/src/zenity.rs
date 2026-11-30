//! The Linux document alert (#172). rfd also asks with zenity, but cannot
//! choose the heading or the button order; this module runs zenity itself so
//! the alert follows the libadwaita message dialog as closely as zenity
//! allows. The icon beside the body follows the alert's kind: zenity's own
//! question, warning or error icon. zenity cannot mark a suggested button
//! or attach the alert to the ArcForge window.
//!
//! The icon is chosen with `--icon` in zenity 4 and `--icon-name` in
//! zenity 3 or an unknown version: zenity 4 still accepts the older
//! spelling but warns that it will be removed, and an option zenity does
//! not know makes it exit without showing anything. The names are the ones
//! zenity's own warning and error dialogs use.
//!
//! zenity 4 draws an `AdwMessageDialog`: its title becomes the heading and
//! window title, the text the body, and each `--extra-button` a response,
//! left to right in the order given. `--switch` removes Yes and No. A clicked
//! extra button prints its label; Escape and the close button print nothing.
//! libadwaita's own save example orders the responses Cancel, Discard, Save,
//! with the action that keeps the user's work last, so the actions come in
//! reverse after Cancel. zenity 3 shows the title only in the window frame,
//! so there the question goes into the body under the caption "ArcForge".

use std::ffi::OsStr;
use std::process::{Command, Output, Stdio};
use std::sync::OnceLock;

use arcforge_core::settings::Appearance;

use super::lifecycle::{
    AlertKind, NativeAlert, NativeAlertAnswer, NativeAlertPresenter, answer_on_thread,
};

/// The arguments for one alert and the labels zenity prints back, with the
/// index in `NativeAlert::actions` each label stands for (None for Cancel).
#[derive(Debug, Eq, PartialEq)]
struct Invocation {
    arguments: Vec<String>,
    labels: Vec<(String, Option<usize>)>,
}

/// Mark `key` as the mnemonic with `_` and keep any literal `_`.
pub(crate) fn with_mnemonic(label: &str, key: char) -> String {
    let escaped = label.replace('_', "__");
    match escaped.find(key) {
        Some(index) => format!("{}_{}", &escaped[..index], &escaped[index..]),
        None => escaped,
    }
}

/// The major version from `zenity --version`, such as 4 for "4.0.1".
fn parse_major(version: &str) -> Option<u32> {
    version.trim().split('.').next()?.parse().ok()
}

/// zenity 4 or later, read once. An unknown version gets the layout that
/// reads correctly in both: the question in the body.
fn heading_from_title() -> bool {
    static MODERN: OnceLock<bool> = OnceLock::new();
    *MODERN.get_or_init(|| {
        Command::new("zenity")
            .arg("--version")
            .stdin(Stdio::null())
            .stderr(Stdio::null())
            .output()
            .ok()
            .filter(|output| output.status.success())
            .and_then(|output| parse_major(&String::from_utf8_lossy(&output.stdout)))
            .is_some_and(|major| major >= 4)
    })
}

/// The window title zenity gives the alert: the question in zenity 4, where
/// it is also the heading, and "ArcForge" in older versions.
pub fn caption(alert: &NativeAlert) -> String {
    title(alert, heading_from_title())
}

fn title(alert: &NativeAlert, modern: bool) -> String {
    if modern {
        alert.question.clone()
    } else {
        "ArcForge".into()
    }
}

fn invocation(alert: &NativeAlert, modern: bool) -> Invocation {
    // Cancel or OK, with its mnemonic.
    let dismiss = format!("_{}", alert.dismiss.label());
    let mut labels = vec![(dismiss, None)];
    labels.extend(
        alert
            .actions
            .iter()
            .enumerate()
            .rev()
            .map(|(index, action)| (with_mnemonic(action.label, action.access_key), Some(index))),
    );
    let text = if modern {
        alert.detail.to_owned()
    } else {
        format!("{}\n\n{}", alert.question, alert.detail)
    };
    let mut arguments = vec![
        "--question".to_owned(),
        "--switch".to_owned(),
        // The archive name is shown as typed, never as Pango markup.
        "--no-markup".to_owned(),
        format!("--title={}", title(alert, modern)),
        format!("--text={text}"),
    ];
    // A question keeps the question icon the dialog comes with.
    let option = if modern { "--icon" } else { "--icon-name" };
    match alert.kind {
        AlertKind::Question => {}
        AlertKind::Warning => arguments.push(format!("{option}=dialog-warning")),
        AlertKind::Error => arguments.push(format!("{option}=dialog-error")),
    }
    arguments.extend(
        labels
            .iter()
            .map(|(label, _)| format!("--extra-button={label}")),
    );
    Invocation { arguments, labels }
}

/// The environment that shows zenity in the appearance the user chose in
/// ArcForge; with System it follows the desktop by itself. libadwaita
/// (zenity 4) reads `ADW_DEBUG_COLOR_SCHEME` in place of the desktop's
/// preference. GTK 3 (zenity 3) takes the dark variant from `GTK_THEME`,
/// which is left alone when the user set a theme there.
fn appearance_environment(
    appearance: Appearance,
    modern: bool,
    theme_set: bool,
) -> Vec<(&'static str, &'static str)> {
    match (appearance, modern) {
        (Appearance::System, _) => vec![],
        (Appearance::Dark, true) => vec![("ADW_DEBUG_COLOR_SCHEME", "prefer-dark")],
        (Appearance::Light, true) => vec![("ADW_DEBUG_COLOR_SCHEME", "prefer-light")],
        _ if theme_set => vec![],
        (Appearance::Dark, false) => vec![("GTK_THEME", "Adwaita:dark")],
        (Appearance::Light, false) => vec![("GTK_THEME", "Adwaita")],
    }
}

/// Map zenity's result to an answer. A label it printed chooses that button;
/// no label is Escape or the close button. Anything unexpected keeps the
/// document.
fn answer(output: &Output, labels: &[(String, Option<usize>)]) -> NativeAlertAnswer {
    let printed = String::from_utf8_lossy(&output.stdout);
    let printed = printed.trim_end_matches(['\r', '\n']);
    if let Some((_, action)) = labels.iter().find(|(label, _)| label == printed) {
        return action.map_or(NativeAlertAnswer::Cancel, NativeAlertAnswer::Action);
    }
    // zenity exits with 1 for a button or Escape, and also when GTK cannot
    // open the display ("Failed to open display" in GTK 4, "cannot open
    // display" in GTK 3). That alert was never shown, so it must not count as
    // Cancel. Option errors exit with 255.
    let stderr = String::from_utf8_lossy(&output.stderr);
    let unseen = printed.is_empty() && stderr.to_ascii_lowercase().contains("open display");
    match output.status.code() {
        Some(0 | 1) if !unseen => NativeAlertAnswer::Cancel,
        code => NativeAlertAnswer::Unavailable(format!(
            "zenity exited with {code:?}: {}",
            stderr.trim()
        )),
    }
}

/// Read zenity's version off the event loop, so neither the first alert
/// nor the capture harness's expected title waits for it.
pub(crate) fn warm_up() {
    let _ = std::thread::Builder::new()
        .name("arcforge-zenity-version".into())
        .spawn(heading_from_title);
}

/// The options that make zenity 3 modal to the ArcForge window, an X11
/// window ID in `parent`. zenity 4 has no transient parent: its GTK 4
/// rewrite dropped `--attach`, so nothing is passed to it.
fn attach(parent: Option<&str>, modern: bool) -> Vec<String> {
    match parent.and_then(super::kdialog::x11_window) {
        Some(window) if !modern => vec!["--modal".to_owned(), format!("--attach={window}")],
        _ => Vec::new(),
    }
}

/// Zenity converts text options through its locale. An unconfigured child
/// inherits the ASCII-only C locale, which rejects Unicode labels before
/// showing a window. Keep configured locales and other categories intact.
fn text_locale_key(
    all: Option<&OsStr>,
    ctype: Option<&OsStr>,
    lang: Option<&OsStr>,
) -> Option<&'static str> {
    let all = all.filter(|locale| !locale.is_empty());
    let effective = all
        .or(ctype.filter(|locale| !locale.is_empty()))
        .or(lang.filter(|locale| !locale.is_empty()))
        .unwrap_or(OsStr::new("C"));
    matches!(effective.as_encoded_bytes(), b"C" | b"POSIX").then_some(if all.is_some() {
        "LC_ALL"
    } else {
        "LC_CTYPE"
    })
}

/// Ask with zenity and wait for the answer. Blocking; call it off the
/// event loop. `parent` names the ArcForge window, as for the GTK helper.
pub(crate) fn ask(alert: &NativeAlert, parent: Option<&str>) -> NativeAlertAnswer {
    let modern = heading_from_title();
    let invocation = invocation(alert, modern);
    let theme_set = std::env::var_os("GTK_THEME").is_some();
    let text_locale = text_locale_key(
        std::env::var_os("LC_ALL").as_deref(),
        std::env::var_os("LC_CTYPE").as_deref(),
        std::env::var_os("LANG").as_deref(),
    );
    let run = |attach: &[String]| {
        let mut command = Command::new("zenity");
        command
            .args(&invocation.arguments)
            .args(attach)
            .envs(appearance_environment(alert.appearance, modern, theme_set))
            .stdin(Stdio::null());
        if let Some(key) = text_locale {
            command.env(key, "C.UTF-8");
        }
        if !attach.is_empty() {
            // The window ID is an X11 one.
            command.env("GDK_BACKEND", "x11");
        }
        super::alert_process::output(&mut command, alert.close_requested.as_deref())
    };
    let attach = attach(parent, modern);
    let mut output = run(&attach);
    // 255 is an option zenity does not know: a build without --attach, or
    // a zenity 4 whose version could not be read. Ask without it.
    if !attach.is_empty()
        && output.as_ref().is_ok_and(|output| {
            output
                .as_ref()
                .is_some_and(|output| output.status.code() == Some(255))
        })
    {
        output = run(&[]);
    }
    match output {
        Ok(Some(output)) => answer(&output, &invocation.labels),
        Ok(None) => NativeAlertAnswer::Cancel,
        Err(error) => NativeAlertAnswer::Unavailable(format!("could not run zenity: {error}")),
    }
}

/// Show document alerts with zenity, on a thread of their own.
pub fn presenter() -> NativeAlertPresenter {
    warm_up();
    Box::new(|alert, _parent| answer_on_thread(move || ask(&alert, None)))
}

#[cfg(test)]
mod attach_tests {
    use super::attach;

    #[test]
    fn only_zenity_3_attaches_and_only_to_an_x11_window() {
        assert_eq!(
            attach(Some("x11:1a00007"), false),
            ["--modal", "--attach=27262983"]
        );
        assert!(attach(Some("x11:1a00007"), true).is_empty());
        assert!(attach(Some("wayland:9f2c"), false).is_empty());
        assert!(attach(None, false).is_empty());
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::lifecycle::Prompt;

    fn output_with(code: i32, stdout: &str, stderr: &str) -> Output {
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

    fn output(code: i32, stdout: &str) -> Output {
        output_with(code, stdout, "")
    }

    #[test]
    fn zenity_uses_utf8_text_in_a_c_or_unconfigured_locale() {
        let key = |all: Option<&str>, ctype: Option<&str>, lang: Option<&str>| {
            text_locale_key(
                all.map(OsStr::new),
                ctype.map(OsStr::new),
                lang.map(OsStr::new),
            )
        };
        assert_eq!(key(None, None, None), Some("LC_CTYPE"));
        assert_eq!(key(Some(""), None, Some("POSIX")), Some("LC_CTYPE"));
        assert_eq!(key(None, Some("C"), Some("cs_CZ.UTF-8")), Some("LC_CTYPE"));
        assert_eq!(key(Some("C"), Some("en_US.UTF-8"), None), Some("LC_ALL"));
        assert_eq!(key(None, None, Some("fr_FR.UTF-8")), None);
        assert_eq!(key(Some("C.UTF-8"), Some("C"), Some("POSIX")), None);
    }

    #[test]
    fn a_chosen_appearance_reaches_zenity_and_system_leaves_it_alone() {
        assert!(appearance_environment(Appearance::System, true, false).is_empty());
        assert_eq!(
            appearance_environment(Appearance::Dark, true, false),
            [("ADW_DEBUG_COLOR_SCHEME", "prefer-dark")]
        );
        assert_eq!(
            appearance_environment(Appearance::Light, true, true),
            [("ADW_DEBUG_COLOR_SCHEME", "prefer-light")]
        );
        assert_eq!(
            appearance_environment(Appearance::Dark, false, false),
            [("GTK_THEME", "Adwaita:dark")]
        );
        assert!(appearance_environment(Appearance::Dark, false, true).is_empty());
    }

    #[test]
    fn the_save_alert_puts_save_last_and_asks_the_question_as_heading() {
        let alert = Prompt::SaveChanges.native_alert("a_b.zip");
        let modern = invocation(&alert, true);
        assert_eq!(
            modern.arguments,
            [
                "--question",
                "--switch",
                "--no-markup",
                "--title=Do you want to save the changes you made to “a_b.zip”?",
                "--text=Your changes will be lost if you don't save them.",
                "--extra-button=_Cancel",
                "--extra-button=Do_n't Save",
                "--extra-button=_Save",
            ]
        );
        let classic = invocation(&alert, false);
        assert!(classic.arguments.contains(&"--title=ArcForge".to_owned()));
        assert!(classic.arguments.contains(
            &"--text=Do you want to save the changes you made to “a_b.zip”?\n\nYour changes will be lost if you don't save them."
                .to_owned()
        ));
    }

    #[test]
    fn a_report_ends_with_ok() {
        let alert = crate::NativeAlert {
            question: "“a.zip” has a damaged entry.".into(),
            detail: "2 other entries are intact.".into(),
            details: None,
            actions: vec![crate::AlertAction {
                label: "Select Damaged Entries",
                access_key: 'S',
            }],
            close_requested: None,
            loses_data: false,
            destructive: None,
            kind: crate::AlertKind::Error,
            dismiss: crate::Dismiss::Ok,
            appearance: Appearance::System,
        };
        let invocation = invocation(&alert, true);
        assert!(invocation.arguments.ends_with(&[
            "--extra-button=_OK".to_owned(),
            "--extra-button=_Select Damaged Entries".to_owned(),
        ]));
        assert_eq!(
            answer(&output(1, "_OK\n"), &invocation.labels),
            NativeAlertAnswer::Cancel
        );
    }

    #[test]
    fn the_icon_follows_the_kind_in_zenity_3_and_4() {
        let icon = |alert: &NativeAlert, modern| {
            invocation(alert, modern)
                .arguments
                .into_iter()
                .find(|argument| argument.starts_with("--icon"))
        };
        let mut alert = Prompt::SaveChanges.native_alert("report.zip");
        for (modern, option) in [(true, "--icon"), (false, "--icon-name")] {
            alert.kind = AlertKind::Question;
            assert_eq!(icon(&alert, modern), None, "the dialog's own question icon");
            alert.kind = AlertKind::Warning;
            assert_eq!(
                icon(&alert, modern),
                Some(format!("{option}=dialog-warning"))
            );
            alert.kind = AlertKind::Error;
            assert_eq!(icon(&alert, modern), Some(format!("{option}=dialog-error")));
        }
    }

    #[test]
    fn printed_labels_choose_their_action_and_silence_cancels() {
        let alert = Prompt::SaveChanges.native_alert("report.zip");
        let labels = invocation(&alert, true).labels;
        assert_eq!(
            answer(&output(1, "_Save\n"), &labels),
            NativeAlertAnswer::Action(0)
        );
        assert_eq!(
            answer(&output(1, "Do_n't Save\n"), &labels),
            NativeAlertAnswer::Action(1)
        );
        assert_eq!(
            answer(&output(1, "_Cancel\n"), &labels),
            NativeAlertAnswer::Cancel
        );
        assert_eq!(answer(&output(1, ""), &labels), NativeAlertAnswer::Cancel);
        assert_eq!(
            answer(&output(1, "Something else\n"), &labels),
            NativeAlertAnswer::Cancel
        );
        assert!(matches!(
            answer(&output_with(255, "", "Unknown option"), &labels),
            NativeAlertAnswer::Unavailable(reason) if reason.contains("Unknown option")
        ));
    }

    #[test]
    fn an_alert_gtk_could_not_show_is_unavailable_not_cancel() {
        let alert = Prompt::SaveChanges.native_alert("report.zip");
        let labels = invocation(&alert, true).labels;
        // What zenity 4.0.1 (GTK 4) and zenity 3 (GTK 3) print without a
        // usable display; both exit with 1.
        for stderr in [
            "(zenity:42): Gtk-WARNING **: 10:00:00.000: Failed to open display",
            "(zenity:42): Gtk-WARNING **: cannot open display: :99",
        ] {
            assert!(
                matches!(
                    answer(&output_with(1, "", stderr), &labels),
                    NativeAlertAnswer::Unavailable(reason) if reason.contains("display")
                ),
                "{stderr}"
            );
        }
        // A printed label still counts, whatever GTK warned about.
        assert_eq!(
            answer(
                &output_with(1, "_Save\n", "Gtk-WARNING: cannot open display"),
                &labels
            ),
            NativeAlertAnswer::Action(0)
        );
    }

    #[test]
    fn a_discard_alert_has_cancel_then_discard() {
        let alert = Prompt::Discard {
            source_changed: true,
        }
        .native_alert("report.zip");
        let labels = invocation(&alert, true).labels;
        assert_eq!(
            labels,
            [
                ("_Cancel".to_owned(), None),
                ("_Discard Changes".to_owned(), Some(0))
            ]
        );
    }

    #[test]
    fn mnemonics_escape_underscores_and_versions_parse() {
        assert_eq!(with_mnemonic("Save", 'S'), "_Save");
        assert_eq!(with_mnemonic("a_b", 'b'), "a___b");
        assert_eq!(with_mnemonic("Revert", 'x'), "Revert");
        assert_eq!(parse_major("4.0.1\n"), Some(4));
        assert_eq!(parse_major("3.44.0"), Some(3));
        assert_eq!(parse_major(""), None);
    }
}
