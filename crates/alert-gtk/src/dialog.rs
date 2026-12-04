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

use crate::request::{Appearance, ColorScheme, Parent, Request};

pub const MAX_PATH_CHARS: u32 = 16_384;

/// Show an alert and return the chosen response's ID.
pub fn ask(request: &Request) -> Result<String, String> {
    show(request, None).map(|answer| answer.0)
}

pub fn ask_path(request: &Request, draft: &str) -> Result<(bool, Option<String>), String> {
    let (response, edited) = show(request, Some(draft))?;
    Ok((response == "action-0", edited))
}

/// An error means the dialog was never shown.
fn show(request: &Request, draft: Option<&str>) -> Result<(String, Option<String>), String> {
    // The window class on X11 and the application ID on Wayland: the
    // ArcForge window's own, so a dialog the window manager could not
    // attach still groups with ArcForge and shows its icon.
    glib::set_prgname(Some("org.stokaro.arcforge"));
    glib::set_application_name("ArcForge");
    adw::init().map_err(|error| format!("GTK could not start: {error}"))?;
    match request.color_scheme {
        ColorScheme::System => {}
        ColorScheme::Light => {
            adw::StyleManager::default().set_color_scheme(adw::ColorScheme::ForceLight);
        }
        ColorScheme::Dark => {
            adw::StyleManager::default().set_color_scheme(adw::ColorScheme::ForceDark);
        }
    }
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
    let entry = if let Some(draft) = draft {
        let field = path_entry(&dialog, draft);
        let initial = field.text();
        Some((field, initial))
    } else {
        if let Some(details) = &request.details {
            dialog.set_extra_child(Some(&details_expander(details)));
        }
        None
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
        move |_, response| {
            *chosen.borrow_mut() = Some(response.to_owned());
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
    let dismissal = if request.dismiss_on_stdin_eof {
        let closed = Arc::new(AtomicBool::new(false));
        let signal = closed.clone();
        std::thread::Builder::new()
            .name("arcforge-parent-pipe".into())
            .spawn(move || {
                let _ = std::io::copy(&mut std::io::stdin().lock(), &mut std::io::sink());
                signal.store(true, Ordering::Release);
            })
            .map_err(|error| format!("could not monitor the parent pipe: {error}"))?;
        let dialog = dialog.clone();
        let close = request.close.clone();
        Some(glib::timeout_add_local(
            Duration::from_millis(50),
            move || {
                if closed.load(Ordering::Acquire) {
                    dialog.response(&close);
                }
                glib::ControlFlow::Continue
            },
        ))
    } else {
        None
    };
    if let Some((field, _)) = &entry {
        gtk::prelude::GtkWindowExt::set_focus(&dialog, Some(field));
    }
    dialog.present();
    main_loop.run();
    if let Some(dismissal) = dismissal {
        dismissal.remove();
    }
    // The loop ends only with a response; closing the window gives the
    // close response.
    let response = chosen.take().unwrap_or_else(|| request.close.clone());
    let edited = entry.and_then(|(entry, initial)| {
        let text = entry.text();
        (text != initial).then(|| text.to_string())
    });
    Ok((response, edited))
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
