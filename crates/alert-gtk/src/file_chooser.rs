//! GTK file chooser when the desktop portal could not present one.
//!
//! The arguments are the mode, the parent's identifier, the title, the
//! folder and the suggested name, then the filters: none, one filter's name
//! and pattern, or `--formats`, the index of the selected one, the name of
//! the one input a single-file type compresses (empty when there is none)
//! and each file type's name and pattern. The helper prints each chosen path followed by a
//! NUL byte; with `--formats` a last `format=N` record, also followed by a
//! NUL byte, gives the index of the type the user left chosen. A dismissal
//! prints nothing.
//!
//! With `--dismiss-on-stdin=eof` before the mode, the chooser is dismissed
//! when standard input ends, which also happens when ArcForge ends.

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

/// Before the other arguments: ArcForge holds standard input open for as
/// long as it waits for the chooser.
const OWNED: &str = "--dismiss-on-stdin=eof";

pub(crate) fn run(args: impl Iterator<Item = OsString>) -> ExitCode {
    match choose(args.collect()).and_then(|(paths, format)| write_paths(&paths, format)) {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("arcforge-alert-gtk: {error}");
            ExitCode::from(super::UNAVAILABLE)
        }
    }
}

/// The chooser's filters: their names and patterns, the one selected when
/// it opens, and whether the caller wants to know the one chosen.
#[derive(Debug, Default, Eq, PartialEq)]
struct Filters<'a> {
    filters: Vec<(&'a str, &'a str)>,
    selected: usize,
    typed: bool,
    /// The one input's name, which keeps its suffix before a stream's.
    input: Option<&'a str>,
}

fn filters(arguments: &[OsString]) -> Result<Filters<'_>, String> {
    match arguments {
        [] => Ok(Filters::default()),
        [label, pattern] => Ok(Filters {
            filters: vec![(text(label)?, text(pattern)?)],
            ..Filters::default()
        }),
        [marker, selected, input, types @ ..] if marker == "--formats" => {
            if types.is_empty() || !types.len().is_multiple_of(2) {
                return Err("Invalid file chooser filter".into());
            }
            let filters = types
                .chunks(2)
                .map(|pair| Ok((text(&pair[0])?, text(&pair[1])?)))
                .collect::<Result<Vec<_>, String>>()?;
            let selected = text(selected)?
                .parse::<usize>()
                .ok()
                .filter(|selected| *selected < filters.len())
                .ok_or("Invalid selected file type")?;
            let input = text(input)?;
            Ok(Filters {
                filters,
                selected,
                typed: true,
                input: (!input.is_empty()).then_some(input),
            })
        }
        _ => Err("Invalid file chooser filter".into()),
    }
}

/// The suffix a filter's pattern gives a name: `*.tar.gz` gives `tar.gz`.
fn suffix(pattern: &str) -> Option<&str> {
    pattern
        .strip_prefix("*.")
        .filter(|suffix| !suffix.is_empty() && !suffix.contains(['*', '?', '[', '/']))
}

/// `name` with the suffix of the type the user chose after the one shown
/// before, as GNOME apps change it with the file type, by the rule every
/// platform's save panel follows
/// ([`arcforge_save_name::SaveTypes::name_for`]); `None` when it stays.
fn with_suffix(
    name: &str,
    offered: &[&str],
    input: Option<&str>,
    previous: &str,
    chosen: &str,
) -> Option<String> {
    let position = |wanted: &str| offered.iter().position(|suffix| *suffix == wanted);
    let renamed = arcforge_save_name::SaveTypes {
        extensions: offered,
        input,
    }
    .name_for(name, position(previous), position(chosen)?);
    (renamed != name).then_some(renamed)
}

type Answer = (Vec<PathBuf>, Option<usize>);

fn choose(args: Vec<OsString>) -> Result<Answer, String> {
    let (args, owned) = match args.as_slice() {
        [first, rest @ ..] if first == OWNED => (rest, true),
        all => (all, false),
    };
    let [mode, parent, title, directory, name, filter @ ..] = args else {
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
    let filters = filters(filter)?;
    if filters.typed && action != FileChooserAction::Save {
        return Err("File types belong to a save chooser".into());
    }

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
    let shown: Vec<gtk::FileFilter> = filters
        .filters
        .iter()
        .map(|(label, pattern)| {
            let filter = gtk::FileFilter::new();
            filter.set_name(Some(label));
            filter.add_pattern(pattern);
            dialog.add_filter(&filter);
            filter
        })
        .collect();
    if let Some(selected) = shown.get(filters.selected) {
        dialog.set_filter(selected);
    }
    // The filter the dialog shows, as an index into the offered types.
    let shown_index = {
        let shown = shown.clone();
        move |dialog: &gtk::FileChooserDialog| {
            dialog
                .filter()
                .and_then(|filter| shown.iter().position(|offered| *offered == filter))
        }
    };
    if filters.typed {
        let suffixes: Vec<String> = filters
            .filters
            .iter()
            .filter_map(|(_, pattern)| suffix(pattern).map(str::to_owned))
            .collect();
        let patterns: Vec<String> = filters
            .filters
            .iter()
            .map(|(_, pattern)| (*pattern).to_owned())
            .collect();
        let shown_index = shown_index.clone();
        let input = filters.input.map(str::to_owned);
        // The type shown before the filter changed.
        let previous = std::cell::Cell::new(filters.selected);
        dialog.connect_filter_notify(move |dialog| {
            let Some(index) = shown_index(dialog) else {
                return;
            };
            let before = previous.replace(index);
            let (Some(chosen), Some(before)) = (
                suffix(&patterns[index]),
                patterns.get(before).and_then(|pattern| suffix(pattern)),
            ) else {
                return;
            };
            let Some(current) = dialog.current_name() else {
                return;
            };
            let offered: Vec<&str> = suffixes.iter().map(String::as_str).collect();
            if let Some(renamed) = with_suffix(&current, &offered, input.as_deref(), before, chosen)
                && renamed != current.as_str()
            {
                dialog.set_current_name(&renamed);
            }
        });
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
        let typed = filters.typed.then_some(filters.selected);
        move |dialog, answer| {
            let chosen = if answer == ResponseType::Accept {
                dialog
                    .files()
                    .iter::<gio::File>()
                    .map(|file| {
                        file.ok()
                            .and_then(|file| file.path())
                            .ok_or_else(|| "The GTK chooser selected a non-local file.".to_owned())
                    })
                    .collect::<Result<Vec<_>, _>>()
                    .map(|paths| {
                        let format = typed.map(|selected| shown_index(dialog).unwrap_or(selected));
                        (paths, format)
                    })
            } else {
                Ok((Vec::new(), None))
            };
            *response.borrow_mut() = Some(chosen);
            main_loop.quit();
        }
    });
    let owner = owned
        .then(|| {
            let dialog = dialog.clone();
            crate::dialog::when_owner_ends(move || dialog.response(ResponseType::Cancel))
        })
        .transpose()?;
    dialog.present();
    main_loop.run();
    if let Some(owner) = owner {
        owner.remove();
    }
    response
        .take()
        .unwrap_or_else(|| Err("The file chooser closed without a response.".into()))
}

fn text(value: &OsStr) -> Result<&str, String> {
    value
        .to_str()
        .ok_or_else(|| "Invalid text in the file chooser request.".into())
}

fn write_paths(paths: &[PathBuf], format: Option<usize>) -> Result<(), String> {
    let mut output = stdout().lock();
    output
        .write_all(&selection(paths, format))
        .map_err(|error| error.to_string())?;
    output.flush().map_err(|error| error.to_string())
}

/// Each path and a NUL byte, then for a typed request the chosen type's
/// `format=N` record and a NUL byte. A dismissal writes nothing.
fn selection(paths: &[PathBuf], format: Option<usize>) -> Vec<u8> {
    let mut bytes = Vec::new();
    if paths.is_empty() {
        return bytes;
    }
    for path in paths {
        bytes.extend_from_slice(path.as_os_str().as_bytes());
        bytes.push(0);
    }
    if let Some(format) = format {
        bytes.extend_from_slice(format!("format={format}").as_bytes());
        bytes.push(0);
    }
    bytes
}

#[cfg(test)]
mod tests {
    use super::*;

    fn arguments(values: &[&str]) -> Vec<OsString> {
        values.iter().map(OsString::from).collect()
    }

    #[test]
    fn the_filter_arguments_keep_the_single_form_and_add_the_typed_one() {
        assert_eq!(filters(&[]), Ok(Filters::default()));
        let single = arguments(&["CSV archive listing", "*.csv"]);
        assert_eq!(
            filters(&single),
            Ok(Filters {
                filters: vec![("CSV archive listing", "*.csv")],
                selected: 0,
                typed: false,
                input: None,
            })
        );
        let typed = arguments(&[
            "--formats",
            "1",
            "",
            "ZIP archive (.zip)",
            "*.zip",
            "TAR archive in gzip (.tar.gz)",
            "*.tar.gz",
        ]);
        assert_eq!(
            filters(&typed),
            Ok(Filters {
                filters: vec![
                    ("ZIP archive (.zip)", "*.zip"),
                    ("TAR archive in gzip (.tar.gz)", "*.tar.gz"),
                ],
                selected: 1,
                typed: true,
                input: None,
            })
        );
        let one_file = arguments(&["--formats", "0", "Notes.tar", "gzip file (.gz)", "*.gz"]);
        assert_eq!(
            filters(&one_file).map(|filters| filters.input),
            Ok(Some("Notes.tar"))
        );
        for invalid in [
            &["only a name"][..],
            &["--formats", "1", "", "ZIP archive (.zip)", "*.zip"],
            &["--formats", "x", "", "ZIP archive (.zip)", "*.zip"],
            &["--formats", "0", "", "ZIP archive (.zip)"],
            &["--formats", "0", "", "ZIP archive (.zip)", "*.zip", "7z"],
            &["--formats", "0", "ZIP archive (.zip)", "*.zip"],
            &["a", "*.a", "b"],
        ] {
            assert!(filters(&arguments(invalid)).is_err(), "{invalid:?}");
        }
    }

    #[test]
    fn a_new_type_replaces_the_longest_known_suffix() {
        let offered = ["zip", "7z", "tar", "tar.gz", "gz"];
        let change = |name: &str, chosen: &str| with_suffix(name, &offered, None, "zip", chosen);
        assert_eq!(
            change("Untitled.tar.gz", "7z").as_deref(),
            Some("Untitled.7z")
        );
        assert_eq!(
            change("Untitled.zip", "tar.gz").as_deref(),
            Some("Untitled.tar.gz")
        );
        assert_eq!(change("Notes.TAR.GZ", "zip").as_deref(), Some("Notes.zip"));
        assert_eq!(
            change("Agenda.txt.gz", "zip").as_deref(),
            Some("Agenda.txt.zip")
        );
        assert_eq!(change("Résumé.ZIP", "7z").as_deref(), Some("Résumé.7z"));
        // The chosen suffix stays; a name with no known suffix gets it.
        assert_eq!(change("Notes.ZIP", "zip"), None);
        assert_eq!(change("Report", "zip").as_deref(), Some("Report.zip"));
        assert_eq!(
            change("Report.txt", "zip").as_deref(),
            Some("Report.txt.zip")
        );
        assert_eq!(change("ü", "7z").as_deref(), Some("ü.7z"));
        assert_eq!(change("Report.zip", "lz"), None);
        // A gzip file never keeps the compressed TAR's suffix, unless it is
        // the input's own name with the gzip suffix (#549).
        assert_eq!(
            change("notes.txt.tar.gz", "gz").as_deref(),
            Some("notes.txt.gz")
        );
        let notes_tar = |name: &str, previous: &str, chosen: &str| {
            with_suffix(name, &offered, Some("Notes.tar"), previous, chosen)
        };
        assert_eq!(notes_tar("Notes.tar.gz", "zip", "gz"), None);
        assert_eq!(
            notes_tar("Notes.tar.gz", "gz", "tar.gz").as_deref(),
            Some("Notes.tar.tar.gz")
        );
        assert_eq!(
            notes_tar("Notes.tar.tar.gz", "tar.gz", "gz").as_deref(),
            Some("Notes.tar.gz")
        );
        assert_eq!(suffix("*.tar.gz"), Some("tar.gz"));
        assert_eq!(suffix("*"), None);
        assert_eq!(suffix("*.*"), None);
    }

    #[test]
    fn the_chosen_type_follows_the_paths() {
        let paths = [PathBuf::from("/tmp/Notes.7z")];
        assert_eq!(selection(&paths, Some(1)), b"/tmp/Notes.7z\0format=1\0");
        assert_eq!(selection(&paths, None), b"/tmp/Notes.7z\0");
        assert!(selection(&[], Some(1)).is_empty());
    }
}
