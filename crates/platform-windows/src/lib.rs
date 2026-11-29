//! Native Windows presentation, independent of the archive model and renderer.
//!
//! Requests and answers cross the boundary as owned Rust values. See the
//! crate README for the audited Win32 boundary.

#[cfg(windows)]
#[allow(unsafe_code)]
mod windows;

/// A task dialog that asks one question, as Windows apps ask before closing
/// a document with unsaved changes.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Alert {
    /// The window caption, such as "ArcForge".
    pub caption: String,
    /// The question, shown as the main instruction in the larger font.
    pub instruction: String,
    /// The consequence, shown under the question.
    pub content: String,
    /// The buttons from left to right, before Cancel. An `&` before a letter
    /// makes it the access key.
    pub buttons: Vec<String>,
    /// The label of the Cancel button every alert ends with. Escape and the
    /// close box choose it too. ArcForge passes its own label, so the
    /// dialog is in one language rather than taking the system's word for
    /// Cancel next to English buttons.
    pub cancel: String,
    /// The index in `buttons` that Enter activates; None makes Cancel the
    /// default, for a choice that loses data.
    pub default_button: Option<usize>,
    /// A warning icon, kept for choices that lose data.
    pub warning: bool,
}

/// What the user chose in an [`Alert`].
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum Answer {
    /// The index of the chosen button in `Alert::buttons`.
    Button(usize),
    /// Cancel, Escape, or the close box.
    Cancel,
    /// The dialog could not be shown; the reason is for the log.
    Unavailable(String),
}

/// The owner window, as the `HWND` value of a raw window handle.
pub type OwnerWindow = isize;

/// Show `alert` modal to `owner` and wait for the answer. Blocks the calling
/// thread, so run it off the event loop, as rfd does.
pub fn show_alert(alert: &Alert, owner: Option<OwnerWindow>) -> Answer {
    if alert.buttons.is_empty()
        || alert.cancel.is_empty()
        || alert
            .default_button
            .is_some_and(|index| index >= alert.buttons.len())
    {
        return Answer::Unavailable("the alert has no buttons or no valid default".into());
    }
    #[cfg(windows)]
    {
        windows::show_alert(alert, owner)
    }
    #[cfg(not(windows))]
    {
        let _ = owner;
        Answer::Unavailable("task dialogs exist only on Windows".into())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_alert_without_a_valid_default_button_is_refused_before_win32() {
        let mut alert = Alert {
            caption: "report.zip - ArcForge".into(),
            instruction: "Do you want to save the changes?".into(),
            content: "Your changes will be lost if you don't save them.".into(),
            buttons: vec!["&Save".into(), "Do&n't Save".into()],
            cancel: "Cancel".into(),
            default_button: Some(2),
            warning: false,
        };
        assert!(matches!(show_alert(&alert, None), Answer::Unavailable(_)));
        alert.default_button = Some(0);
        alert.cancel.clear();
        assert!(matches!(show_alert(&alert, None), Answer::Unavailable(_)));
        alert.cancel = "Cancel".into();
        alert.buttons.clear();
        alert.default_button = None;
        assert!(matches!(show_alert(&alert, None), Answer::Unavailable(_)));
    }
}
