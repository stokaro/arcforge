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
//!
//! The archive password prompt (#49) is a `--forms` dialog: unlike
//! `--password` it shows the question above the field. Its text is Pango
//! markup with backslash escapes, so both are escaped. With a confirmation
//! field the two values come back separated by U+001F, which a password
//! typed into a GTK entry does not contain; the output is read into a
//! zeroing buffer.

use std::ffi::OsStr;
use std::process::{Command, Output, Stdio};
use std::sync::OnceLock;

use arcforge_core::settings::Appearance;

use super::alert_process::{self, SecretOutput, Withdraw};
use super::lifecycle::{
    AlertKind, NativeAlert, NativeAlertAnswer, NativeAlertPresenter, answer_on_thread,
};
use super::password_prompt::{PasswordAnswer, PasswordRequest};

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
            .map(|(index, action)| (with_mnemonic(&action.label, action.access_key), Some(index))),
    );
    let mut text = if modern {
        alert.detail.to_owned()
    } else {
        format!("{}\n\n{}", alert.question, alert.detail)
    };
    // zenity has no Details control: the technical text follows the
    // explanation, where the window's error bar no longer repeats it (#504).
    if let Some(details) = alert.details.as_deref().filter(|text| !text.is_empty()) {
        text.push_str("\n\nDetails: ");
        text.push_str(details);
    }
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
        AlertKind::Information => arguments.push(format!("{option}=dialog-information")),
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

/// zenity with `arguments`, shown in `appearance`, attached by `attach`,
/// and in the C.UTF-8 locale when `utf8` is set.
fn command(
    arguments: &[String],
    appearance: Appearance,
    modern: bool,
    attach: &[String],
    utf8: bool,
) -> Command {
    let theme_set = std::env::var_os("GTK_THEME").is_some();
    let text_locale = text_locale_key(
        std::env::var_os("LC_ALL").as_deref(),
        std::env::var_os("LC_CTYPE").as_deref(),
        std::env::var_os("LANG").as_deref(),
    );
    let mut command = Command::new("zenity");
    command
        .args(arguments)
        .args(attach)
        .envs(appearance_environment(appearance, modern, theme_set))
        .stdin(Stdio::null());
    if utf8 {
        command.env("LC_ALL", "C.UTF-8");
    } else if let Some(key) = text_locale {
        command.env(key, "C.UTF-8");
    }
    if !attach.is_empty() {
        // The window ID is an X11 one.
        command.env("GDK_BACKEND", "x11");
    }
    command
}

/// Run zenity attached to `parent` where it can be. zenity exits with 255,
/// before it shows anything, for an option it refuses, so a refused run is
/// tried again: without the attach options, for a build without --attach,
/// and then in the C.UTF-8 locale, with and without them. The user's own
/// locale is kept while zenity accepts the options in it.
///
/// A locale the C library does not have, such as an `en_US.UTF-8` that was
/// never generated, leaves GTK in the C locale, where zenity 3 and 4 refuse
/// every option with text beyond ASCII (#238): a label with an ellipsis, a
/// quoted file name, any translated text.
fn run<T>(
    parent: Option<&str>,
    modern: bool,
    mut run: impl FnMut(&[String], bool) -> std::io::Result<T>,
    status: impl Fn(&T) -> Option<i32>,
) -> std::io::Result<T> {
    let attach = attach(parent, modern);
    let refused = |output: &std::io::Result<T>| {
        output
            .as_ref()
            .is_ok_and(|output| status(output) == Some(255))
    };
    let attempts: &[(bool, bool)] = if attach.is_empty() {
        &[(false, false), (false, true)]
    } else {
        &[(true, false), (false, false), (true, true), (false, true)]
    };
    let mut output = run(&attach, false);
    for &(attached, utf8) in &attempts[1..] {
        if !refused(&output) {
            break;
        }
        output = run(if attached { &attach } else { &[] }, utf8);
    }
    output
}

/// Ask with zenity and wait for the answer. Blocking; call it off the
/// event loop. `parent` names the ArcForge window, as for the GTK helper.
pub(crate) fn ask(alert: &NativeAlert, parent: Option<&str>) -> NativeAlertAnswer {
    let modern = heading_from_title();
    let invocation = invocation(alert, modern);
    let output = run(
        parent,
        modern,
        |attach, utf8| {
            command(
                &invocation.arguments,
                alert.appearance,
                modern,
                attach,
                utf8,
            )
            .output()
        },
        |output| output.status.code(),
    );
    match output {
        Ok(output) => answer(&output, &invocation.labels),
        Err(error) => NativeAlertAnswer::Unavailable(format!("could not run zenity: {error}")),
    }
}

/// Separates the password from its confirmation in a form's output.
const SEPARATOR: u8 = 0x1f;

/// `text` for a label that reads Pango markup after backslash escapes.
fn forms_text(text: &str) -> String {
    text.replace('\\', "\\\\")
        .replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
}

fn password_arguments(request: &PasswordRequest) -> Vec<String> {
    let text = if request.detail.is_empty() {
        request.heading.clone()
    } else {
        format!("{}\n\n{}", request.heading, request.detail)
    };
    let mut arguments = vec![
        "--forms".to_owned(),
        "--title=ArcForge".to_owned(),
        format!("--text={}", forms_text(&text)),
        format!("--add-password={}", request.field),
    ];
    if let Some(confirm) = request.confirm {
        arguments.push(format!("--add-password={confirm}"));
        arguments.push(format!("--separator={}", char::from(SEPARATOR)));
    }
    arguments.push(format!("--ok-label={}", request.accept));
    arguments.push(format!("--cancel-label={}", request.cancel));
    arguments
}

/// The text zenity printed after OK, or Cancel. A failure is never taken
/// for Cancel, and its reason never quotes standard output.
fn password_answer(output: &SecretOutput, confirm: bool) -> PasswordAnswer {
    let printed = alert_process::without_line_break(&output.stdout);
    let unseen =
        output.stdout.is_empty() && output.stderr.to_ascii_lowercase().contains("open display");
    let unavailable = |reason: &str| PasswordAnswer::Unavailable(reason.to_owned());
    match output.status.code() {
        Some(0) => {
            let (password, confirmation) = if confirm {
                // A field holding the separator itself makes the two
                // halves differ, which asks again.
                let Some(split) = printed.iter().position(|&byte| byte == SEPARATOR) else {
                    return unavailable("zenity printed one field where two were asked for");
                };
                (&printed[..split], Some(&printed[split + 1..]))
            } else {
                (printed, None)
            };
            let Some(password) = alert_process::secret_text(password) else {
                return unavailable("zenity printed a password that is not UTF-8");
            };
            let confirmation = match confirmation.map(alert_process::secret_text) {
                None => None,
                Some(Some(confirmation)) => Some(confirmation),
                Some(None) => return unavailable("zenity printed a password that is not UTF-8"),
            };
            PasswordAnswer::Typed {
                password,
                confirmation,
                remember: false,
            }
        }
        Some(1) if !unseen => PasswordAnswer::Cancel,
        code => PasswordAnswer::Unavailable(format!(
            "zenity exited with {code:?}: {}",
            output.stderr.trim()
        )),
    }
}

/// Ask for a password with zenity and wait for the answer. Blocking; call
/// it off the event loop.
pub(crate) fn password(request: &PasswordRequest, parent: Option<&str>) -> PasswordAnswer {
    let modern = heading_from_title();
    let arguments = password_arguments(request);
    let output = run(
        parent,
        modern,
        |attach, utf8| {
            alert_process::secret_output(
                &mut command(&arguments, request.appearance, modern, attach, utf8),
                request.close_requested.as_deref(),
                Withdraw::Kill,
            )
        },
        |output| output.as_ref().and_then(|output| output.status.code()),
    );
    match output {
        Ok(Some(output)) => password_answer(&output, request.confirm.is_some()),
        Ok(None) => PasswordAnswer::Cancel,
        Err(error) => PasswordAnswer::Unavailable(format!("could not run zenity: {error}")),
    }
}

/// Show document alerts with zenity, on a thread of their own.
pub fn presenter() -> NativeAlertPresenter {
    warm_up();
    Box::new(|alert, _parent| answer_on_thread(move || ask(&alert, None)))
}

#[cfg(test)]
mod attach_tests {
    use super::{attach, run};

    /// The runs zenity gets when each run exits with the next of `codes`:
    /// (attached, in C.UTF-8).
    fn runs(parent: Option<&str>, codes: &[i32]) -> (Vec<(bool, bool)>, i32) {
        let mut tried = Vec::new();
        let mut codes = codes.iter().copied();
        let code = run(
            parent,
            false,
            |attach, utf8| {
                tried.push((!attach.is_empty(), utf8));
                Ok(codes.next().expect("no more runs"))
            },
            |code| Some(*code),
        )
        .unwrap();
        (tried, code)
    }

    /// A refused run is tried again without the window, and only then in
    /// C.UTF-8; one that zenity answered, or that failed otherwise, is not
    /// (#238).
    #[test]
    fn a_refused_run_is_tried_unattached_then_in_utf8() {
        let window = Some("x11:1a00007");
        assert_eq!(runs(window, &[0]), (vec![(true, false)], 0));
        assert_eq!(runs(window, &[1]), (vec![(true, false)], 1));
        // A build without --attach keeps the user's locale.
        assert_eq!(
            runs(window, &[255, 0]),
            (vec![(true, false), (false, false)], 0)
        );
        assert_eq!(
            runs(window, &[255, 255, 1]),
            (vec![(true, false), (false, false), (true, true)], 1)
        );
        assert_eq!(
            runs(window, &[255, 255, 255, 255]),
            (
                vec![(true, false), (false, false), (true, true), (false, true)],
                255
            )
        );
        assert_eq!(
            runs(None, &[255, 255]),
            (vec![(false, false), (false, true)], 255)
        );
    }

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
                label: "Select Damaged Entries".into(),
                access_key: 'S',
            }],
            close_requested: None,
            loses_data: false,
            destructive: None,
            document_close: false,
            kind: crate::AlertKind::Error,
            dismiss: crate::Dismiss::Ok,
            appearance: Appearance::System,
        };
        let invocation = invocation(&alert, true);
        assert!(invocation.arguments.ends_with(&[
            "--extra-button=_OK".to_owned(),
            "--extra-button=_Select Damaged Entries".to_owned(),
        ]));
        assert!(
            invocation
                .arguments
                .contains(&"--text=2 other entries are intact.".to_owned())
        );
        // Without a Details control, the technical text follows (#504).
        let detailed = crate::NativeAlert {
            details: Some("Guide.txt: the CRC32 does not match".into()),
            ..alert
        };
        for modern in [true, false] {
            let text = super::invocation(&detailed, modern)
                .arguments
                .into_iter()
                .find(|argument| argument.starts_with("--text="))
                .unwrap();
            assert!(
                text.ends_with(
                    "2 other entries are intact.\n\nDetails: Guide.txt: the CRC32 does not match"
                ),
                "{text}"
            );
        }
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

    fn password_request(confirm: bool) -> PasswordRequest {
        PasswordRequest {
            heading: "Enter the password for “a<b>&c\\n.rar”.".into(),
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

    fn secret(code: i32, stdout: &[u8], stderr: &str) -> SecretOutput {
        SecretOutput {
            status: output(code, "").status,
            stdout: zeroize::Zeroizing::new(stdout.to_vec()),
            stderr: stderr.to_owned(),
        }
    }

    fn typed(answer: &PasswordAnswer) -> Option<(String, Option<String>)> {
        match answer {
            PasswordAnswer::Typed {
                password,
                confirmation,
                ..
            } => Some((
                password.as_str().to_owned(),
                confirmation.as_deref().cloned(),
            )),
            _ => None,
        }
    }

    #[test]
    fn the_password_form_shows_the_question_as_written() {
        assert_eq!(
            password_arguments(&password_request(false)),
            [
                "--forms",
                "--title=ArcForge",
                "--text=Enter the password for “a&lt;b&gt;&amp;c\\\\n.rar”.\n\n\
                 The archive's contents are encrypted.",
                "--add-password=Password",
                "--ok-label=Unlock",
                "--cancel-label=Cancel",
            ]
        );
        let confirmed = password_arguments(&password_request(true));
        assert_eq!(
            &confirmed[3..6],
            [
                "--add-password=Password",
                "--add-password=Confirm Password",
                "--separator=\u{1f}",
            ]
        );
    }

    #[test]
    fn the_form_output_becomes_the_password_and_its_confirmation() {
        let answer = password_answer(&secret(0, b" pass word \n\n", ""), false);
        assert_eq!(typed(&answer), Some((" pass word \n".into(), None)));
        let answer = password_answer(&secret(0, b"new\x1fnew|\n", ""), true);
        assert_eq!(typed(&answer), Some(("new".into(), Some("new|".into()))));
        assert!(matches!(
            password_answer(&secret(1, b"", ""), true),
            PasswordAnswer::Cancel
        ));
    }

    #[test]
    fn a_form_that_failed_is_never_cancel_and_never_quoted() {
        for (code, stdout, stderr, confirm) in [
            (1, b"".as_slice(), "Failed to open display", false),
            (255, b"sentinel-pw-7f3a\n", "Unknown option", false),
            (0, b"sentinel-pw-7f3a\n", "", true),
            (0, b"\xff\n", "", false),
        ] {
            let answer = password_answer(&secret(code, stdout, stderr), confirm);
            let PasswordAnswer::Unavailable(reason) = answer else {
                panic!("{code} {stderr} answered {answer:?}");
            };
            assert!(!reason.contains("sentinel"), "{reason}");
        }
    }
}
