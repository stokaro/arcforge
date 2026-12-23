//! The libadwaita message dialog and its tie to the ArcForge window.

use std::cell::RefCell;
use std::rc::Rc;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use adw::prelude::*;
use gtk::glib;
use x11rb::connection::Connection as _;
use x11rb::protocol::xproto::{AtomEnum, ConnectionExt as _, PropMode};
use x11rb::wrapper::ConnectionExt as _;

use crate::request::{Aids, Appearance, ColorScheme, Parent, Password, Request};

pub const MAX_PATH_CHARS: u32 = 16_384;

/// The response chosen and, in a password prompt, the text typed.
pub struct Answer {
    pub response: String,
    /// The password and its confirmation, for any response but the close
    /// one. GTK keeps an entry's own text in memory it clears; these copies
    /// end with the process, right after they are printed.
    pub secrets: Vec<glib::GString>,
    /// Whether the remember check button was active, when there is one.
    pub remember: Option<bool>,
}

/// Passphrases ArcForge wrote to standard input for the Suggest button,
/// each followed by a NUL byte and the list by one more. They are zeroed
/// when dropped.
#[derive(Default)]
pub struct Suggestions {
    texts: Vec<String>,
    next: usize,
}

impl Suggestions {
    /// The most suggestions read, and the most bytes.
    const COUNT: usize = 32;
    const LIMIT: usize = 16 * 1024;

    /// Read the list from standard input through a duplicate descriptor,
    /// without Rust's buffer, so no other copy is left in this process.
    pub fn read() -> Result<Self, String> {
        use std::io::Read as _;
        use std::os::fd::AsFd as _;

        let mut input = std::io::stdin()
            .as_fd()
            .try_clone_to_owned()
            .map(std::fs::File::from)
            .map_err(|error| format!("could not read the suggestions: {error}"))?;
        let mut buffer = zeroize::Zeroizing::new(vec![0_u8; Self::LIMIT]);
        let mut filled = 0;
        let ended = loop {
            if buffer[..filled].windows(2).any(|pair| pair == b"\0\0")
                || filled == 1 && buffer[0] == 0
            {
                break true;
            }
            if filled == buffer.len() {
                break false;
            }
            match input.read(&mut buffer[filled..]) {
                Ok(0) => break false,
                Ok(count) => filled += count,
                Err(error) if error.kind() == std::io::ErrorKind::Interrupted => {}
                Err(_) => break false,
            }
        };
        let mut suggestions = Self::default();
        if ended {
            for text in buffer[..filled].split(|&byte| byte == 0) {
                if text.is_empty() || suggestions.texts.len() == Self::COUNT {
                    break;
                }
                if let Ok(text) = std::str::from_utf8(text) {
                    suggestions.texts.push(text.to_owned());
                }
            }
        }
        drop(buffer);
        if ended {
            Ok(suggestions)
        } else {
            Err("the suggestions were not given in full".into())
        }
    }

    fn next(&mut self) -> Option<&str> {
        let text = self.texts.get(self.next)?;
        self.next += 1;
        Some(text)
    }

    fn remaining(&self) -> bool {
        self.next < self.texts.len()
    }
}

impl Drop for Suggestions {
    fn drop(&mut self) {
        use zeroize::Zeroize as _;
        for text in &mut self.texts {
            text.zeroize();
        }
    }
}

/// Show the dialog and return the chosen response. An error means the
/// dialog was never shown.
pub fn ask(request: &Request) -> Result<Answer, String> {
    show(request, None).map(|(answer, _)| answer)
}

pub fn ask_path(request: &Request, draft: &str) -> Result<(bool, Option<String>), String> {
    let (answer, edited) = show(request, Some(draft))?;
    Ok((answer.response == "action-0", edited))
}

pub(crate) fn initialize(color_scheme: &ColorScheme) -> Result<(), String> {
    // The window class on X11 and the application ID on Wayland: the
    // ArcForge window's own, so a dialog the window manager could not
    // attach still groups with ArcForge and shows its icon.
    glib::set_prgname(Some("org.stokaro.arcforge"));
    glib::set_application_name("ArcForge");
    adw::init().map_err(|error| format!("GTK could not start: {error}"))?;
    match color_scheme {
        ColorScheme::System => {}
        ColorScheme::Light => {
            adw::StyleManager::default().set_color_scheme(adw::ColorScheme::ForceLight);
        }
        ColorScheme::Dark => {
            adw::StyleManager::default().set_color_scheme(adw::ColorScheme::ForceDark);
        }
    }
    Ok(())
}

fn show(request: &Request, draft: Option<&str>) -> Result<(Answer, Option<String>), String> {
    initialize(&request.color_scheme)?;
    let dialog = adw::MessageDialog::new(
        gtk::Window::NONE,
        Some(&request.heading),
        Some(&request.body),
    );
    for response in &request.responses {
        dialog.add_response(&response.id, &response.label);
        dialog.set_response_appearance(
            &response.id,
            match response.appearance {
                Appearance::Default => adw::ResponseAppearance::Default,
                Appearance::Suggested => adw::ResponseAppearance::Suggested,
                Appearance::Destructive => adw::ResponseAppearance::Destructive,
            },
        );
    }
    let entry = draft.map(|draft| {
        let field = path_entry(&dialog, draft);
        let initial = field.text();
        (field, initial)
    });
    let (fields, remember) = if let Some(password) = &request.password {
        // Read before the dialog shows, while ArcForge has just written
        // them; the descriptor then stays open for a dismissal.
        let suggestions = match &password.aids {
            Some(_) => Suggestions::read()?,
            None => Suggestions::default(),
        };
        let fields = password_fields(&dialog, request, password);
        let extra = gtk::Box::new(gtk::Orientation::Vertical, 12);
        let labels = std::iter::once(&password.field).chain(password.confirm.as_ref());
        for (field, label) in fields.iter().zip(labels) {
            extra.append(&labeled(label, field));
        }
        if let Some(aids) = &password.aids {
            extra.append(&new_password_aids(&fields, aids, suggestions));
        }
        let remember = password.remember.as_ref().map(|(label, active)| {
            let check = gtk::CheckButton::with_mnemonic(label);
            check.set_active(*active);
            extra.append(&check);
            check
        });
        if let Some(details) = &request.details {
            extra.append(&details_expander(details));
        }
        dialog.set_extra_child(Some(&extra));
        (fields, remember)
    } else {
        if entry.is_none()
            && let Some(details) = &request.details
        {
            dialog.set_extra_child(Some(&details_expander(details)));
        }
        (Vec::new(), None)
    };
    dialog.set_default_response(request.default.as_deref());
    dialog.set_close_response(&request.close);
    dialog.set_modal(true);
    // The dialog draws no title bar; window lists and screen readers still
    // name the window.
    dialog.set_title(Some(if entry.is_some() {
        "Open Archive by Path"
    } else {
        "ArcForge"
    }));

    let main_loop = glib::MainLoop::new(None, false);
    let chosen = Rc::new(RefCell::new(None));
    dialog.connect_response(None, {
        let main_loop = main_loop.clone();
        let chosen = chosen.clone();
        let fields = fields.clone();
        let remember = remember.clone();
        let close = request.close.clone();
        move |_, response| {
            // The first response stands; a dismissal arriving after it does
            // not replace it.
            if chosen.borrow().is_none() {
                let secrets = if response == close {
                    Vec::new()
                } else {
                    fields.iter().map(EditableExt::text).collect()
                };
                *chosen.borrow_mut() = Some(Answer {
                    response: response.to_owned(),
                    secrets,
                    remember: remember.as_ref().map(CheckButtonExt::is_active),
                });
            }
            main_loop.quit();
        }
    });
    if let Some(parent) = &request.parent {
        // The surface exists once the window is realized, before it is
        // shown, so the window manager sees the parent when it maps.
        gtk::prelude::WidgetExt::realize(&dialog);
        if let Err(error) = attach(&dialog, parent) {
            if entry.is_some() {
                return Err(error);
            }
            // An alert without a parent still asks its question.
            eprintln!("arcforge-alert-gtk: not attached to the window: {error}");
        }
    } else if entry.is_some() {
        return Err("the path input requires a window owner".into());
    }
    let dismissal = request
        .dismiss_on_stdin_eof
        .then(|| {
            let dialog = dialog.clone();
            let close = request.close.clone();
            when_owner_ends(move || dialog.response(&close))
        })
        .transpose()?;
    if let Some((field, _)) = &entry {
        gtk::prelude::GtkWindowExt::set_focus(&dialog, Some(field));
    }
    if let Some(first) = fields.first() {
        GtkWindowExt::set_focus(&dialog, Some(first));
    }
    dialog.present();
    if let Some(first) = fields.first() {
        first.grab_focus();
    }
    main_loop.run();
    if let Some(dismissal) = dismissal {
        dismissal.remove();
    }
    // The loop ends only with a response; closing the window gives the
    // close response.
    let answer = chosen.take().unwrap_or_else(|| Answer {
        response: request.close.clone(),
        secrets: Vec::new(),
        remember: None,
    });
    let edited = entry.and_then(|(entry, initial)| {
        let text = entry.text();
        (text != initial).then(|| text.to_string())
    });
    Ok((answer, edited))
}

/// Call `close` on the GTK thread once ArcForge closes the other end of
/// standard input, on purpose or because it ended.
pub fn when_owner_ends(close: impl Fn() + 'static) -> Result<glib::SourceId, String> {
    let ended = Arc::new(AtomicBool::new(false));
    let signal = ended.clone();
    std::thread::Builder::new()
        .name("arcforge-parent-pipe".into())
        .spawn(move || {
            let _ = std::io::copy(&mut std::io::stdin().lock(), &mut std::io::sink());
            signal.store(true, Ordering::Release);
        })
        .map_err(|error| format!("could not monitor the parent pipe: {error}"))?;
    Ok(glib::timeout_add_local(
        Duration::from_millis(50),
        move || {
            if ended.load(Ordering::Acquire) {
                close();
            }
            glib::ControlFlow::Continue
        },
    ))
}

fn path_entry(dialog: &adw::MessageDialog, draft: &str) -> gtk::Entry {
    let entry = gtk::Entry::builder()
        .activates_default(true)
        .max_length(MAX_PATH_CHARS as i32)
        .width_chars(40)
        .build();
    entry.set_text(draft);
    let label = gtk::Label::builder()
        .label("Archive _path")
        .use_underline(true)
        .xalign(0.0)
        .mnemonic_widget(&entry)
        .build();
    let content = gtk::Box::new(gtk::Orientation::Vertical, 6);
    content.append(&label);
    content.append(&entry);
    dialog.set_extra_child(Some(&content));
    dialog.set_response_enabled("action-0", !entry.text().is_empty());
    entry.connect_changed({
        let dialog = dialog.downgrade();
        move |entry| {
            if let Some(dialog) = dialog.upgrade() {
                dialog.set_response_enabled("action-0", !entry.text().is_empty());
            }
        }
    });
    entry.select_region(0, -1);
    entry
}

/// The password entry, and the confirmation entry for a new password. Each
/// has a peek icon, as GNOME's own password fields do, and Enter in it
/// chooses the default response. The responses that return the text are
/// enabled only while every field holds some and, for a new password with
/// the match line, while the two agree.
fn password_fields(
    dialog: &adw::MessageDialog,
    request: &Request,
    password: &Password,
) -> Vec<gtk::PasswordEntry> {
    let mut fields = vec![password_entry()];
    if password.retry {
        fields[0].add_css_class("error");
    }
    if password.confirm.is_some() {
        fields.push(password_entry());
    }
    let must_match = password.aids.is_some();
    let returning: Vec<String> = request
        .responses
        .iter()
        .filter(|response| response.id != request.close)
        .map(|response| response.id.clone())
        .collect();
    let gate = Rc::new({
        let dialog = dialog.downgrade();
        let fields = fields.clone();
        move || {
            let Some(dialog) = dialog.upgrade() else {
                return;
            };
            let filled = fields.iter().all(|field| !is_empty(field));
            let agree = !must_match || same(&fields);
            for id in &returning {
                dialog.set_response_enabled(id, filled && agree);
            }
        }
    });
    gate();
    for field in &fields {
        let gate = gate.clone();
        field.connect_changed(move |_| gate());
    }
    fields
}

/// Whether the password and its confirmation agree. GTK's entries hold the
/// text already; these copies are freed at once.
fn same(fields: &[gtk::PasswordEntry]) -> bool {
    match fields {
        [password, confirmation] => password.text() == confirmation.text(),
        _ => true,
    }
}

/// The line saying whether the fields match, and the Suggest button that
/// fills both with the next suggestion and shows it, as a suggestion is
/// meant to be read and written down. The button is insensitive once the
/// suggestions are used up.
fn new_password_aids(
    fields: &[gtk::PasswordEntry],
    aids: &Aids,
    suggestions: Suggestions,
) -> gtk::Box {
    let line = gtk::Label::builder().xalign(0.0).wrap(true).build();
    let update = Rc::new({
        let line = line.clone();
        let fields = fields.to_vec();
        let (matching, differing) = (aids.matching.clone(), aids.differing.clone());
        move || {
            let empty = fields.iter().all(is_empty);
            let agree = same(&fields);
            line.set_text(if empty {
                ""
            } else if agree {
                &matching
            } else {
                &differing
            });
            if agree || empty {
                line.remove_css_class("error");
                line.add_css_class("dim-label");
            } else {
                line.remove_css_class("dim-label");
                line.add_css_class("error");
            }
        }
    });
    update();
    for field in fields {
        let update = update.clone();
        field.connect_changed(move |_| update());
    }
    let button = gtk::Button::with_mnemonic(&aids.suggest);
    button.set_halign(gtk::Align::End);
    button.set_sensitive(suggestions.remaining());
    let suggestions = RefCell::new(suggestions);
    button.connect_clicked({
        let fields = fields.to_vec();
        move |button| {
            let mut suggestions = suggestions.borrow_mut();
            if let Some(text) = suggestions.next() {
                for field in &fields {
                    field.set_text(text);
                    if let Some(text) = field.delegate().and_downcast::<gtk::Text>() {
                        text.set_visibility(true);
                    }
                }
            }
            button.set_sensitive(suggestions.remaining());
        }
    });
    let column = gtk::Box::new(gtk::Orientation::Vertical, 6);
    column.append(&line);
    column.append(&button);
    column
}

fn password_entry() -> gtk::PasswordEntry {
    let entry = gtk::PasswordEntry::builder()
        .show_peek_icon(true)
        .activates_default(true)
        .hexpand(true)
        .build();
    if let Some(text) = entry.delegate().and_downcast::<gtk::Text>() {
        text.set_input_hints(
            text.input_hints() | gtk::InputHints::PRIVATE | gtk::InputHints::NO_SPELLCHECK,
        );
        // GNOME suppresses input methods for the password purpose. Permit
        // composition only while the user can see what the field holds.
        text.connect_visibility_notify(|text| {
            let purpose = if text.is_visible() {
                gtk::InputPurpose::FreeForm
            } else {
                gtk::InputPurpose::Password
            };
            text.set_input_purpose(purpose);
        });
    }
    entry
}

/// A field with its label above it. GNOME's guidelines ask for a visible
/// label rather than placeholder text, and making the label the field's
/// mnemonic widget is also how GTK 4 names the field for screen readers:
/// it sets the labelled-by relation. The accessible property setter needs
/// GTK 4.10, and ArcForge supports GTK 4.2.
fn labeled(label: &str, field: &gtk::PasswordEntry) -> gtk::Box {
    let text = gtk::Label::builder().label(label).xalign(0.0).build();
    text.set_mnemonic_widget(Some(field));
    let column = gtk::Box::new(gtk::Orientation::Vertical, 6);
    column.append(&text);
    column.append(field);
    column
}

/// Whether `field` is empty, read from its text's length so that no copy
/// of the password is made for each key typed.
fn is_empty(field: &gtk::PasswordEntry) -> bool {
    field
        .delegate()
        .and_downcast::<gtk::Text>()
        .map_or_else(|| field.text().is_empty(), |text| text.text_length() == 0)
}

/// The technical text under a collapsed Details expander, as the Windows
/// task dialog keeps it under See details. The text can be selected and
/// copied. A GTK 4 window grows only to its minimum size when the expander
/// opens, so a short text is the label itself, and a long one scrolls in a
/// box of a fixed height instead of growing the dialog off the screen.
fn details_expander(details: &str) -> gtk::Expander {
    let text = gtk::Label::builder()
        .label(details)
        .selectable(true)
        .wrap(true)
        .wrap_mode(gtk::pango::WrapMode::WordChar)
        // Without a width the dialog sizes itself for the narrowest wrap.
        .width_chars(36)
        .xalign(0.0)
        .yalign(0.0)
        .build();
    let expander = gtk::Expander::builder()
        .label("_Details")
        .use_underline(true)
        .build();
    if crate::request::wrapped_lines(details, DETAILS_WIDTH) <= DETAILS_LINES {
        expander.set_child(Some(&text));
    } else {
        let scrolled = gtk::ScrolledWindow::builder()
            .child(&text)
            .hscrollbar_policy(gtk::PolicyType::Never)
            .min_content_height(DETAILS_HEIGHT)
            .max_content_height(DETAILS_HEIGHT)
            .build();
        expander.set_child(Some(&scrolled));
    }
    expander
}

/// Characters on a line of the details, about the dialog's width.
const DETAILS_WIDTH: usize = 56;
/// The most lines shown without scrolling.
const DETAILS_LINES: usize = 8;
/// The scrolling box's height in pixels, about eight lines.
const DETAILS_HEIGHT: i32 = 160;

/// Make the dialog transient for the ArcForge window.
pub(crate) fn attach(dialog: &impl IsA<gtk::Native>, parent: &Parent) -> Result<(), String> {
    let surface = dialog.surface().ok_or("the dialog has no surface")?;
    match parent {
        Parent::X11(window) => {
            let surface = surface
                .downcast::<gdk4_x11::X11Surface>()
                .map_err(|_| "the parent is an X11 window, but GTK is not on X11")?;
            let dialog_window = u32::try_from(surface.xid())
                .map_err(|_| "the dialog's window ID is out of range")?;
            // GDK has no call to name a window of another process as the
            // parent, so the properties are set on a connection of our own.
            // Without a parent it knows, GDK also leaves the window type
            // "normal"; window managers center a dialog on its parent and
            // keep it above it only when the type says it is one.
            let x11 = |error: &dyn std::fmt::Display| format!("X11: {error}");
            let (connection, _) = x11rb::connect(None).map_err(|error| x11(&error))?;
            let atom = |name: &[u8]| -> Result<u32, String> {
                Ok(connection
                    .intern_atom(false, name)
                    .map_err(|error| x11(&error))?
                    .reply()
                    .map_err(|error| x11(&error))?
                    .atom)
            };
            let window_type = atom(b"_NET_WM_WINDOW_TYPE")?;
            let dialog_type = atom(b"_NET_WM_WINDOW_TYPE_DIALOG")?;
            for (property, kind, value) in [
                (
                    u32::from(AtomEnum::WM_TRANSIENT_FOR),
                    AtomEnum::WINDOW,
                    *window,
                ),
                (window_type, AtomEnum::ATOM, dialog_type),
            ] {
                connection
                    .change_property32(PropMode::REPLACE, dialog_window, property, kind, &[value])
                    .map_err(|error| x11(&error))?
                    .check()
                    .map_err(|error| x11(&error))?;
            }
            connection.flush().map_err(|error| x11(&error))
        }
        Parent::Wayland(handle) => {
            let toplevel = surface
                .downcast::<gdk4_wayland::WaylandToplevel>()
                .map_err(|_| "the parent is a Wayland surface, but GTK is not on Wayland")?;
            if toplevel.set_transient_for_exported(handle) {
                Ok(())
            } else {
                Err("the compositor does not import window handles".into())
            }
        }
    }
}
