//! The alert the ArcForge window asks for, as command-line options. Parsing
//! is separate from GTK so it is tested on every platform.

/// How a response's button is drawn.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Appearance {
    Default,
    /// The affirmative action, such as Save.
    Suggested,
    /// An action that loses data, such as Discard.
    Destructive,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Response {
    pub id: String,
    /// The button label; `_` marks its mnemonic.
    pub label: String,
    pub appearance: Appearance,
}

/// The window the alert belongs to.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum Parent {
    /// An X11 window ID.
    X11(u32),
    /// A handle the window exported with xdg-foreign.
    Wayland(String),
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum ColorScheme {
    /// Follow the desktop.
    #[default]
    System,
    Light,
    Dark,
}

/// The fields of a password prompt (#49). The labels only; the helper is
/// never given a password.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Password {
    /// The password field's label, shown above it and read by screen
    /// readers.
    pub field: String,
    /// A second field that must match, for a new password.
    pub confirm: Option<String>,
    /// Asked again after a wrong password: the field is marked.
    pub retry: bool,
    /// A check button under the fields that keeps the password in the
    /// keyring, and whether it starts active.
    pub remember: Option<(String, bool)>,
    /// For a new password: a Suggest button, which fills both fields with
    /// suggestions ArcForge writes to standard input, and a line saying
    /// whether the fields match.
    pub aids: Option<Aids>,
}

/// What a new-password prompt shows besides its two fields.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Aids {
    /// The Suggest button's label; `_` marks its mnemonic.
    pub suggest: String,
    /// The line while the fields agree, and while they differ.
    pub matching: String,
    pub differing: String,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Request {
    pub heading: String,
    pub body: String,
    /// Technical text under Details, collapsed at first.
    pub details: Option<String>,
    /// In the order the buttons are laid out, start to end.
    pub responses: Vec<Response>,
    /// The response Enter chooses.
    pub default: Option<String>,
    /// The response Escape and closing the window choose.
    pub close: String,
    pub parent: Option<Parent>,
    pub color_scheme: ColorScheme,
    pub dismiss_on_stdin_eof: bool,
    /// A password prompt: every response but the close one returns the
    /// text typed.
    pub password: Option<Password>,
}

pub const USAGE: &str = "usage: arcforge-alert-gtk --heading=TEXT --body=TEXT [--details=TEXT] \
--response=ID:default|suggested|destructive:LABEL... --close=ID [--default=ID] \
[--field=LABEL [--confirm=LABEL [--suggest=LABEL --match=TEXT --mismatch=TEXT]] [--retry=yes] \
[--remember=LABEL [--remember-checked=yes]]] \
[--parent=x11:HEX|wayland:HANDLE] [--color-scheme=light|dark] [--dismiss-on-stdin=eof]";

fn response(value: &str) -> Result<Response, String> {
    let mut parts = value.splitn(3, ':');
    let (Some(id), Some(appearance), Some(label)) = (parts.next(), parts.next(), parts.next())
    else {
        return Err(format!("--response={value}: expected ID:APPEARANCE:LABEL"));
    };
    if id.is_empty()
        || !id
            .bytes()
            .all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit() || byte == b'-')
    {
        return Err(format!(
            "--response={value}: an ID is lowercase letters, digits and hyphens"
        ));
    }
    if label.is_empty() {
        return Err(format!("--response={value}: the label is empty"));
    }
    let appearance = match appearance {
        "default" => Appearance::Default,
        "suggested" => Appearance::Suggested,
        "destructive" => Appearance::Destructive,
        other => return Err(format!("--response={value}: unknown appearance {other:?}")),
    };
    Ok(Response {
        id: id.to_owned(),
        label: label.to_owned(),
        appearance,
    })
}

pub(crate) fn parent(value: &str) -> Result<Parent, String> {
    if let Some(window) = value.strip_prefix("x11:") {
        let window = window.strip_prefix("0x").unwrap_or(window);
        return u32::from_str_radix(window, 16)
            .ok()
            .filter(|&window| window != 0)
            .map(Parent::X11)
            .ok_or_else(|| format!("--parent={value}: not an X11 window ID"));
    }
    match value.strip_prefix("wayland:") {
        Some(handle) if !handle.is_empty() => Ok(Parent::Wayland(handle.to_owned())),
        _ => Err(format!(
            "--parent={value}: expected x11:HEX or wayland:HANDLE"
        )),
    }
}

/// About how many lines `text` takes when wrapped at `width` characters.
/// Only the Linux dialog uses it; it is here to be tested everywhere.
#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
pub fn wrapped_lines(text: &str, width: usize) -> usize {
    text.lines()
        .map(|line| line.chars().count().div_ceil(width.max(1)).max(1))
        .sum()
}

/// Read the options. Every option is `--name=value`, so no value can be
/// taken for an option.
pub fn parse(arguments: impl IntoIterator<Item = String>) -> Result<Request, String> {
    let mut heading = None;
    let mut body = None;
    let mut details = None;
    let mut responses: Vec<Response> = Vec::new();
    let mut default = None;
    let mut close = None;
    let mut window = None;
    let mut color_scheme = ColorScheme::System;
    let mut dismiss_on_stdin_eof = false;
    let mut field = None;
    let mut confirm = None;
    let mut retry = false;
    let mut remember = None;
    let mut remember_checked = false;
    let mut suggest = None;
    let mut matching = None;
    let mut differing = None;
    for argument in arguments {
        let Some((name, value)) = argument.split_once('=') else {
            return Err(format!("{argument}: expected --name=value"));
        };
        match name {
            "--heading" => heading = Some(value.to_owned()),
            "--body" => body = Some(value.to_owned()),
            "--details" => details = Some(value.to_owned()).filter(|text| !text.is_empty()),
            "--response" => {
                let response = response(value)?;
                if responses.iter().any(|known| known.id == response.id) {
                    return Err(format!("--response={value}: the ID is used twice"));
                }
                responses.push(response);
            }
            "--default" => default = Some(value.to_owned()),
            "--close" => close = Some(value.to_owned()),
            "--parent" => window = Some(parent(value)?),
            "--dismiss-on-stdin" if value == "eof" => dismiss_on_stdin_eof = true,
            "--field" if !value.is_empty() => field = Some(value.to_owned()),
            "--confirm" if !value.is_empty() => confirm = Some(value.to_owned()),
            "--retry" if value == "yes" => retry = true,
            "--remember" if !value.is_empty() => remember = Some(value.to_owned()),
            "--remember-checked" if value == "yes" => remember_checked = true,
            "--suggest" if !value.is_empty() => suggest = Some(value.to_owned()),
            "--match" if !value.is_empty() => matching = Some(value.to_owned()),
            "--mismatch" if !value.is_empty() => differing = Some(value.to_owned()),
            "--field" | "--confirm" | "--remember" | "--suggest" | "--match" | "--mismatch" => {
                return Err(format!("{name}=: the label is empty"));
            }
            "--retry" | "--remember-checked" => return Err(format!("{name}={value}: use yes")),
            "--color-scheme" => {
                color_scheme = match value {
                    "light" => ColorScheme::Light,
                    "dark" => ColorScheme::Dark,
                    other => return Err(format!("--color-scheme={other}: use light or dark")),
                };
            }
            other => return Err(format!("{other}: unknown option")),
        }
    }
    let heading = heading.ok_or("--heading is required")?;
    let body = body.ok_or("--body is required")?;
    let close = close.ok_or("--close is required")?;
    if responses.is_empty() {
        return Err("at least one --response is required".into());
    }
    for (option, id) in [("--close", Some(&close)), ("--default", default.as_ref())] {
        if let Some(id) = id
            && !responses.iter().any(|response| response.id == *id)
        {
            return Err(format!("{option}={id}: no response has this ID"));
        }
    }
    let password = match field {
        Some(field) => {
            // Enter in the field must choose a response that returns it.
            if default.as_ref().is_none_or(|default| *default == close) {
                return Err("--field needs a --default other than --close".into());
            }
            if remember_checked && remember.is_none() {
                return Err("--remember-checked needs --remember".into());
            }
            let aids = match (suggest, matching, differing) {
                (None, None, None) => None,
                (Some(suggest), Some(matching), Some(differing)) if confirm.is_some() => {
                    Some(Aids {
                        suggest,
                        matching,
                        differing,
                    })
                }
                _ => {
                    return Err(
                        "--suggest, --match and --mismatch go together with --confirm".into(),
                    );
                }
            };
            Some(Password {
                field,
                confirm,
                retry,
                remember: remember.map(|label| (label, remember_checked)),
                aids,
            })
        }
        None if confirm.is_some()
            || retry
            || remember.is_some()
            || remember_checked
            || suggest.is_some()
            || matching.is_some()
            || differing.is_some() =>
        {
            return Err("--confirm, --retry, --remember and --suggest need --field".into());
        }
        None => None,
    };
    Ok(Request {
        heading,
        body,
        details,
        responses,
        default,
        close,
        parent: window,
        color_scheme,
        dismiss_on_stdin_eof,
        password,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn arguments(list: &[&str]) -> Vec<String> {
        list.iter().map(|&argument| argument.to_owned()).collect()
    }

    #[test]
    fn the_save_question_keeps_its_order_styles_and_parent() {
        let request = parse(arguments(&[
            "--heading=Save changes to “a:b=c.zip”?",
            "--body=Your changes will be lost.",
            "--response=cancel:default:_Cancel",
            "--response=action-1:destructive:_Don't Save",
            "--response=action-0:suggested:_Save: now",
            "--default=action-0",
            "--close=cancel",
            "--parent=x11:1a00007",
            "--color-scheme=dark",
            "--dismiss-on-stdin=eof",
            "--details=Guide.txt: the CRC32 does not match\nand 2 more",
        ]))
        .unwrap();
        assert_eq!(request.heading, "Save changes to “a:b=c.zip”?");
        assert_eq!(
            request.details.as_deref(),
            Some("Guide.txt: the CRC32 does not match\nand 2 more")
        );
        let ids: Vec<_> = request
            .responses
            .iter()
            .map(|response| (response.id.as_str(), response.appearance))
            .collect();
        assert_eq!(
            ids,
            [
                ("cancel", Appearance::Default),
                ("action-1", Appearance::Destructive),
                ("action-0", Appearance::Suggested),
            ]
        );
        assert_eq!(request.responses[2].label, "_Save: now");
        assert_eq!(request.default.as_deref(), Some("action-0"));
        assert_eq!(request.close, "cancel");
        assert_eq!(request.parent, Some(Parent::X11(0x1a0_0007)));
        assert_eq!(request.color_scheme, ColorScheme::Dark);
        assert!(request.dismiss_on_stdin_eof);
    }

    #[test]
    fn a_wayland_handle_and_a_report_without_a_default_are_accepted() {
        let request = parse(arguments(&[
            "--heading=h",
            "--body=",
            "--response=ok:default:_OK",
            "--close=ok",
            "--parent=wayland:9f2c-handle",
        ]))
        .unwrap();
        assert_eq!(request.parent, Some(Parent::Wayland("9f2c-handle".into())));
        assert_eq!(request.default, None);
        assert_eq!(request.details, None);
        assert_eq!(request.color_scheme, ColorScheme::System);
        assert_eq!(request.password, None);
    }

    #[test]
    fn a_password_prompt_names_its_fields_and_the_response_that_returns_them() {
        let base = [
            "--heading=Enter the password for “locked.rar”.",
            "--body=",
            "--response=cancel:default:_Cancel",
            "--response=accept:suggested:_Unlock",
            "--default=accept",
            "--close=cancel",
        ];
        let mut list = base.to_vec();
        list.push("--field=Password");
        let request = parse(arguments(&list)).unwrap();
        assert_eq!(
            request.password,
            Some(Password {
                field: "Password".into(),
                confirm: None,
                retry: false,
                remember: None,
                aids: None,
            })
        );
        list.extend(["--confirm=Confirm Password", "--retry=yes"]);
        let request = parse(arguments(&list)).unwrap();
        assert_eq!(
            request.password,
            Some(Password {
                field: "Password".into(),
                confirm: Some("Confirm Password".into()),
                retry: true,
                remember: None,
                aids: None,
            })
        );
        list.extend([
            "--remember=_Remember password in the keyring",
            "--remember-checked=yes",
            "--suggest=_Suggest",
            "--match=The passwords match.",
            "--mismatch=The passwords do not match.",
        ]);
        let request = parse(arguments(&list)).unwrap().password.unwrap();
        assert_eq!(
            request.remember,
            Some(("_Remember password in the keyring".into(), true))
        );
        assert_eq!(
            request.aids,
            Some(Aids {
                suggest: "_Suggest".into(),
                matching: "The passwords match.".into(),
                differing: "The passwords do not match.".into(),
            })
        );
        for (extra, reason) in [
            (vec!["--confirm=Confirm"], "need --field"),
            (vec!["--retry=yes"], "need --field"),
            (vec!["--field="], "label is empty"),
            (vec!["--field=Password", "--confirm="], "label is empty"),
            (vec!["--field=Password", "--retry=1"], "use yes"),
            (vec!["--remember=Remember"], "need --field"),
            (
                vec!["--field=Password", "--remember-checked=yes"],
                "needs --remember",
            ),
            (vec!["--field=Password", "--remember="], "label is empty"),
            (
                vec![
                    "--field=Password",
                    "--suggest=_Suggest",
                    "--match=a",
                    "--mismatch=b",
                ],
                "with --confirm",
            ),
            (
                vec!["--field=Password", "--confirm=Again", "--suggest=_Suggest"],
                "go together",
            ),
            (
                vec!["--field=Password", "--default=cancel"],
                "other than --close",
            ),
        ] {
            let mut list = base.to_vec();
            list.extend(extra.iter());
            let error = parse(arguments(&list)).unwrap_err();
            assert!(error.contains(reason), "{list:?}: {error}");
        }
        let without_default: Vec<_> = base
            .iter()
            .copied()
            .filter(|argument| !argument.starts_with("--default"))
            .chain(["--field=Password"])
            .collect();
        assert!(
            parse(arguments(&without_default))
                .unwrap_err()
                .contains("other than --close")
        );
    }

    #[test]
    fn wrapped_lines_counts_each_line_and_its_wraps() {
        assert_eq!(wrapped_lines("", 10), 0);
        assert_eq!(wrapped_lines("short", 10), 1);
        assert_eq!(wrapped_lines("exactly10!", 10), 1);
        assert_eq!(wrapped_lines("eleven char", 10), 2);
        assert_eq!(wrapped_lines("a\n\nb", 10), 3);
        assert_eq!(wrapped_lines("“ü”", 3), 1);
    }

    #[test]
    fn malformed_requests_are_refused_with_the_reason() {
        let base = ["--heading=h", "--body=b", "--response=ok:default:_OK"];
        for (extra, reason) in [
            (vec![], "--close is required"),
            (vec!["--close=cancel"], "no response has this ID"),
            (
                vec!["--close=ok", "--default=save"],
                "no response has this ID",
            ),
            (
                vec!["--close=ok", "--response=ok:default:Again"],
                "used twice",
            ),
            (
                vec!["--close=ok", "--response=Bad ID:default:x"],
                "an ID is",
            ),
            (
                vec!["--close=ok", "--response=x:bold:x"],
                "unknown appearance",
            ),
            (
                vec!["--close=ok", "--response=x:default:"],
                "label is empty",
            ),
            (
                vec!["--close=ok", "--parent=x11:zz"],
                "not an X11 window ID",
            ),
            (vec!["--close=ok", "--parent=x11:0"], "not an X11 window ID"),
            (vec!["--close=ok", "--parent=wayland:"], "expected x11:HEX"),
            (
                vec!["--close=ok", "--color-scheme=blue"],
                "use light or dark",
            ),
            (vec!["--close=ok", "--verbose=1"], "unknown option"),
            (vec!["--close=ok", "positional"], "expected --name=value"),
        ] {
            let mut list = base.to_vec();
            list.extend(extra.iter());
            let error = parse(arguments(&list)).unwrap_err();
            assert!(error.contains(reason), "{list:?}: {error}");
        }
        assert!(
            parse(arguments(&["--heading=h", "--body=b", "--close=ok"]))
                .unwrap_err()
                .contains("at least one --response")
        );
    }
}
