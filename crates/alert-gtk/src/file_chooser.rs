//! GTK file chooser when the desktop portal could not present one.

use std::{
    cell::RefCell,
    ffi::{OsStr, OsString},
    io::{Write, stdout},
    os::unix::ffi::OsStrExt,
    path::PathBuf,
    process::ExitCode,
    rc::Rc,
};

use gtk::{FileChooserAction, ResponseType, gio, glib, prelude::*};

pub(crate) fn run(args: impl Iterator<Item = OsString>) -> ExitCode {
    match choose(args.collect()).and_then(write_paths) {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("arcforge-alert-gtk: {error}");
            ExitCode::from(super::UNAVAILABLE)
        }
    }
}

fn choose(args: Vec<OsString>) -> Result<Vec<PathBuf>, String> {
    let [mode, parent, title, directory, name, filter @ ..] = args.as_slice() else {
        return Err("Incomplete file chooser request".into());
    };
    let (action, multiple, accept) = match mode.to_str() {
        Some("file") => (FileChooserAction::Open, false, "_Open"),
        Some("files") => (FileChooserAction::Open, true, "_Open"),
        Some("folder") => (FileChooserAction::SelectFolder, false, "_Select"),
        Some("folders") => (FileChooserAction::SelectFolder, true, "_Select"),
        Some("save") => (FileChooserAction::Save, false, "_Save"),
        _ => return Err("Unknown file chooser action".into()),
    };
    let parent = (!parent.is_empty())
        .then(|| crate::request::parent(text(parent)?))
        .transpose()?;
    let title = text(title)?;
    let name = text(name)?;
    let filter = match filter {
        [] => None,
        [label, pattern] => Some((text(label)?, text(pattern)?)),
        _ => return Err("Invalid file chooser filter".into()),
    };

    glib::set_prgname(Some("org.stokaro.arcforge"));
    glib::set_application_name("ArcForge");
    gtk::init().map_err(|error| format!("GTK could not start: {error}"))?;
    let dialog = gtk::FileChooserDialog::new(
        Some(title),
        gtk::Window::NONE,
        action,
        &[
            ("_Cancel", ResponseType::Cancel),
            (accept, ResponseType::Accept),
        ],
    );
    dialog.set_modal(true);
    dialog.set_select_multiple(multiple);
    if !directory.is_empty() {
        // A recently used folder may have gone away. GTK can open on its default folder.
        let _ = dialog.set_current_folder(Some(&gio::File::for_path(directory)));
    }
    if action == FileChooserAction::Save {
        dialog.set_current_name(name);
    }
    if let Some((label, pattern)) = filter {
        let filter = gtk::FileFilter::new();
        filter.set_name(Some(label));
        filter.add_pattern(pattern);
        dialog.add_filter(&filter);
    }
    if let Some(parent) = &parent {
        gtk::prelude::WidgetExt::realize(&dialog);
        crate::dialog::attach(&dialog, parent)?;
    }

    let main_loop = glib::MainLoop::new(None, false);
    let response = Rc::new(RefCell::new(None));
    dialog.connect_response({
        let main_loop = main_loop.clone();
        let response = response.clone();
        move |dialog, answer| {
            let paths = if answer == ResponseType::Accept {
                dialog
                    .files()
                    .iter::<gio::File>()
                    .map(|file| {
                        file.ok()
                            .and_then(|file| file.path())
                            .ok_or_else(|| "The GTK chooser selected a non-local file.".to_owned())
                    })
                    .collect()
            } else {
                Ok(Vec::new())
            };
            *response.borrow_mut() = Some(paths);
            main_loop.quit();
        }
    });
    dialog.present();
    main_loop.run();
    response
        .take()
        .unwrap_or_else(|| Err("The file chooser closed without a response.".into()))
}

fn text(value: &OsStr) -> Result<&str, String> {
    value
        .to_str()
        .ok_or_else(|| "Invalid text in the file chooser request.".into())
}

fn write_paths(paths: Vec<PathBuf>) -> Result<(), String> {
    let mut output = stdout().lock();
    for path in paths {
        output
            .write_all(path.as_os_str().as_bytes())
            .map_err(|error| error.to_string())?;
        output.write_all(&[0]).map_err(|error| error.to_string())?;
    }
    output.flush().map_err(|error| error.to_string())
}
