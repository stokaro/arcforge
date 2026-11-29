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

/// A line of a popup menu.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum MenuItem {
    /// Context menus show no shortcut keys, as the Windows guidelines ask;
    /// the menu bar shows them.
    Item {
        /// The title without an access key; `show_menu` assigns one.
        title: String,
        enabled: bool,
        checked: bool,
    },
    Separator,
}

/// The menu text for each item: an `&` before the first letter of the title
/// that no earlier item uses, as Windows menus give every item an access
/// key. A literal `&` is doubled.
pub fn menu_texts(items: &[MenuItem]) -> Vec<Option<String>> {
    let mut used = Vec::new();
    items
        .iter()
        .map(|item| {
            let MenuItem::Item { title, .. } = item else {
                return None;
            };
            let key = title.char_indices().find(|(_, letter)| {
                letter.is_alphanumeric() && !used.contains(&letter.to_lowercase().to_string())
            });
            let mut text = String::new();
            for (index, letter) in title.char_indices() {
                if key.is_some_and(|(at, _)| at == index) {
                    text.push('&');
                    used.push(letter.to_lowercase().to_string());
                }
                if letter == '&' {
                    text.push('&');
                }
                text.push(letter);
            }
            Some(text)
        })
        .collect()
}

/// A popup menu to open with [`open_menu`].
pub struct MenuRequest {
    pub owner: OwnerWindow,
    pub items: Vec<MenuItem>,
    /// Where the menu opens, in client pixels of `owner`.
    pub point: (i32, i32),
    /// Polled about every 50 ms while the menu is open; the menu closes as
    /// dismissed once it returns true. The capture harness closes the menu
    /// this way after taking its picture.
    pub dismiss: Option<Box<dyn Fn() -> bool>>,
    /// Receives the index of the chosen item, or None when the menu was
    /// dismissed or could not open.
    pub done: Box<dyn FnOnce(Option<usize>)>,
}

/// Open a popup menu once the window message being handled now returns. The
/// menu runs its own modal loop; starting it from the thread's message loop
/// keeps that loop out of the caller's event handler, which goes on
/// receiving events while the menu is open. Call it on the thread that owns
/// `owner`. A request that has not opened yet is replaced and told None.
pub fn open_menu(request: MenuRequest) {
    #[cfg(windows)]
    windows::open_menu(request);
    #[cfg(not(windows))]
    (request.done)(None);
}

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

    fn item(title: &str) -> MenuItem {
        MenuItem::Item {
            title: title.into(),
            enabled: true,
            checked: false,
        }
    }

    #[test]
    fn menu_texts_give_each_item_its_own_access_key() {
        let texts = menu_texts(&[
            item("Copy"),
            item("Cut"),
            MenuItem::Separator,
            item("R&D notes"),
            item("Paste"),
        ]);
        assert_eq!(
            texts,
            [
                Some("&Copy".into()),
                Some("C&ut".into()),
                None,
                Some("&R&&D notes".into()),
                Some("&Paste".into()),
            ]
        );
    }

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
