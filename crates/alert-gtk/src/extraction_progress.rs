//! An owned Linux extraction window. Only the ArcForge process can act on
//! the displayed job. It withdraws the window by closing the progress pipe.

use std::cell::Cell;
use std::io::{self, Write};
use std::rc::Rc;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use adw::prelude::*;
use gtk::{gdk, glib, pango};

use crate::progress_input::ProgressSample;
use crate::request::{self, ColorScheme, Parent};

enum Update {
    Sample(ProgressSample),
    Withdraw,
}

struct Controls {
    heading: gtk::Label,
    destination: gtk::Label,
    phase: gtk::Label,
    progress: gtk::ProgressBar,
    counts: gtk::Label,
    item: gtk::Label,
    notice: gtk::Label,
    cancel: gtk::Button,
    background: gtk::Button,
    indeterminate: Cell<bool>,
    answered: Cell<bool>,
}

impl Controls {
    fn new(container: &gtk::Box) -> Self {
        let row = || {
            gtk::Label::builder()
                .xalign(0.0)
                .wrap(true)
                .wrap_mode(pango::WrapMode::WordChar)
                .max_width_chars(54)
                .build()
        };
        let heading = row();
        heading.add_css_class("title-3");
        let destination = row();
        destination.set_ellipsize(pango::EllipsizeMode::Middle);
        destination.set_lines(2);
        let phase = row();
        let progress = gtk::ProgressBar::new();
        let counts = row();
        let item = row();
        item.set_ellipsize(pango::EllipsizeMode::Middle);
        item.set_lines(1);
        let notice = row();
        notice.add_css_class("dim-label");

        container.append(&heading);
        container.append(&destination);
        container.append(&phase);
        container.append(&progress);
        container.append(&counts);
        container.append(&item);
        container.append(&notice);

        let cancel = gtk::Button::with_mnemonic("Cancel _extraction");
        let background = gtk::Button::with_mnemonic("_Continue in Background");
        let actions = gtk::Box::new(gtk::Orientation::Horizontal, 8);
        actions.set_halign(gtk::Align::End);
        actions.set_margin_top(8);
        actions.append(&cancel);
        actions.append(&background);
        container.append(&actions);
        Self {
            heading,
            destination,
            phase,
            progress,
            counts,
            item,
            notice,
            cancel,
            background,
            indeterminate: Cell::new(true),
            answered: Cell::new(false),
        }
    }

    fn set(&self, sample: ProgressSample) {
        self.heading.set_text(&sample.heading);
        self.destination.set_text(&sample.destination);
        self.phase.set_text(&sample.phase);
        self.notice.set_text(&sample.notice);
        self.counts.set_text(sample.counts.as_deref().unwrap_or(""));
        self.counts.set_visible(sample.counts.is_some());
        self.item.set_text(sample.item.as_deref().unwrap_or(""));
        self.item.set_visible(sample.item.is_some());
        self.indeterminate.set(sample.fraction.is_none());
        if let Some(value) = sample.fraction {
            self.progress.set_fraction(f64::from(value) / 1000.0);
        }
        self.cancel
            .set_sensitive(sample.can_cancel && !self.answered.get());
        self.background.set_visible(sample.can_background);
        self.background
            .set_sensitive(sample.can_background && !self.answered.get());
    }

    fn connect(self: &Rc<Self>) {
        for (button, action) in [(&self.cancel, "cancel"), (&self.background, "background")] {
            let weak = Rc::downgrade(self);
            button.connect_clicked(move |button| {
                let Some(controls) = weak.upgrade() else {
                    return;
                };
                if button.is_sensitive() && !controls.answered.replace(true) {
                    controls.cancel.set_sensitive(false);
                    controls.background.set_sensitive(false);
                    reply(action);
                }
            });
        }
    }
}

fn reply(line: &str) {
    let mut output = io::stdout().lock();
    let _ = writeln!(output, "{line}").and_then(|()| output.flush());
}

fn options(arguments: impl Iterator<Item = String>) -> Result<(Parent, ColorScheme), String> {
    let mut parent = None;
    let mut color = ColorScheme::System;
    for argument in arguments {
        let (key, value) = argument
            .split_once('=')
            .ok_or("expected an extraction progress option")?;
        match (key, value) {
            ("--parent", _) if parent.is_none() => parent = Some(request::parent(value)?),
            ("--color-scheme", "light") => color = ColorScheme::Light,
            ("--color-scheme", "dark") => color = ColorScheme::Dark,
            _ => return Err(format!("invalid extraction progress option {argument}")),
        }
    }
    Ok((
        parent.ok_or("extraction progress requires a window owner")?,
        color,
    ))
}

pub(crate) fn run(arguments: impl Iterator<Item = String>) -> Result<(), String> {
    let (parent, color) = options(arguments)?;
    let Some(initial) =
        ProgressSample::read(&mut io::stdin().lock()).map_err(|error| error.to_string())?
    else {
        return Ok(());
    };
    crate::dialog::initialize(&color)?;

    let content = gtk::Box::new(gtk::Orientation::Vertical, 8);
    content.set_margin_top(14);
    content.set_margin_bottom(16);
    content.set_margin_start(20);
    content.set_margin_end(20);
    let controls = Rc::new(Controls::new(&content));
    controls.set(initial);
    controls.connect();

    let header = adw::HeaderBar::new();
    let body = gtk::Box::new(gtk::Orientation::Vertical, 0);
    body.append(&header);
    body.append(&content);
    let window = adw::Window::builder()
        .title("Extract Archive")
        .content(&body)
        .default_width(420)
        .resizable(false)
        .modal(true)
        .build();
    let cancel = controls.cancel.clone();
    window.connect_close_request(move |_| {
        cancel.emit_clicked();
        glib::Propagation::Stop
    });
    let keys = gtk::EventControllerKey::new();
    let cancel = controls.cancel.clone();
    keys.connect_key_pressed(move |_, key, _, _| {
        if key == gdk::Key::Escape {
            cancel.emit_clicked();
            glib::Propagation::Stop
        } else {
            glib::Propagation::Proceed
        }
    });
    window.add_controller(keys);
    gtk::prelude::WidgetExt::realize(&window);
    crate::dialog::attach(&window, &parent)?;
    window.connect_map(|_| reply("ready"));

    let updates = Arc::new(Mutex::new(None));
    let input_updates = updates.clone();
    std::thread::Builder::new()
        .name("arcforge-progress-input".into())
        .spawn(move || {
            let mut input = io::stdin().lock();
            loop {
                let update = match ProgressSample::read(&mut input) {
                    Ok(Some(sample)) => Update::Sample(sample),
                    Ok(None) => Update::Withdraw,
                    Err(error) => {
                        eprintln!("arcforge-alert-gtk: {error}");
                        Update::Withdraw
                    }
                };
                let finished = matches!(&update, Update::Withdraw);
                if let Ok(mut next) = input_updates.lock() {
                    *next = Some(update);
                }
                if finished {
                    break;
                }
            }
        })
        .map_err(|error| format!("could not monitor extraction progress: {error}"))?;

    let main_loop = glib::MainLoop::new(None, false);
    let loop_until_withdrawn = main_loop.clone();
    let timer = glib::timeout_add_local(Duration::from_millis(80), move || {
        match updates.lock().ok().and_then(|mut slot| slot.take()) {
            Some(Update::Sample(sample)) => controls.set(sample),
            Some(Update::Withdraw) => loop_until_withdrawn.quit(),
            None => {}
        }
        if controls.indeterminate.get() {
            controls.progress.pulse();
        }
        glib::ControlFlow::Continue
    });
    window.present();
    main_loop.run();
    timer.remove();
    window.destroy();
    Ok(())
}
