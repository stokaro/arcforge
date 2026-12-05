//! Native Linux file dialogs. A failed portal call can use the installed GTK
//! helper. A portal reply without a selection ends the request.
//!
//! A save request can offer several file types: one filter each, in the
//! portal's chooser or the helper's, and the reply says which one was
//! chosen. ashpd does not read the chosen filter from the portal's reply,
//! so that request talks to the FileChooser portal over D-Bus itself.

use std::{
    collections::HashMap,
    ffi::OsString,
    future::Future,
    os::unix::ffi::{OsStrExt, OsStringExt},
    path::{Path, PathBuf},
    pin::Pin,
    process::{Command, Stdio},
};

use ashpd::{
    PortalError, WindowIdentifier, WindowIdentifierType,
    desktop::file_chooser::{FileFilter, SelectedFiles},
};
use futures_channel::oneshot;
use percent_encoding::percent_decode_str;

use crate::WindowExport;

#[derive(Clone, Debug)]
pub enum ChooserMode {
    Files { multiple: bool },
    Folders { multiple: bool },
    Save { name: String },
}

#[derive(Clone, Debug)]
pub struct ChooserRequest {
    pub title: String,
    pub directory: Option<PathBuf>,
    pub mode: ChooserMode,
    pub filter: Option<(String, String)>,
    /// The file types a save chooser offers in place of `filter`, as its
    /// filters; [`Chosen::format`] reports the one the user chose.
    pub formats: Option<ChooserFormats>,
}

/// The file types of a save chooser and the one selected when it opens.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ChooserFormats {
    /// Each type's name in the chooser, such as "ZIP archive (.zip)", and
    /// its suffix without the dot: "zip", or "tar.gz" for a compressed TAR.
    pub formats: Vec<(String, String)>,
    pub selected: usize,
    /// The name of the one file the new file is made of, when it is one,
    /// which keeps its own suffix before a single-file type's: a gzip file
    /// of Notes.tar is Notes.tar.gz. The GTK helper renames by it.
    pub input: Option<String>,
}

impl ChooserFormats {
    fn pattern(extension: &str) -> String {
        format!("*.{extension}")
    }

    /// The index of the filter the portal reported, by its name and glob,
    /// then by either; the selected type when it reported none.
    fn index_of(&self, current: Option<&PortalFilter>) -> usize {
        let Some((name, patterns)) = current else {
            return self.selected;
        };
        let has_pattern = |extension: &str| {
            let pattern = Self::pattern(extension);
            patterns
                .iter()
                .any(|(kind, glob)| *kind == 0 && *glob == pattern)
        };
        let position =
            |found: &dyn Fn(&(String, String)) -> bool| self.formats.iter().position(found);
        position(&|(label, extension)| label == name && has_pattern(extension))
            .or_else(|| position(&|(label, _)| label == name))
            .or_else(|| position(&|(_, extension)| has_pattern(extension)))
            .unwrap_or(self.selected)
    }
}

/// What a chooser returned.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct Chosen {
    pub paths: Vec<PathBuf>,
    /// The index in [`ChooserRequest::formats`] of the chosen type, for a
    /// save request that offered types.
    pub format: Option<usize>,
}

type Selection = Result<Option<Chosen>, String>;
type ChooserFuture = Pin<Box<dyn Future<Output = Selection> + Send>>;

impl ChooserRequest {
    /// The name and types of a save request that offers types.
    fn typed(&self) -> Option<(&str, &ChooserFormats)> {
        match (&self.mode, &self.formats) {
            (ChooserMode::Save { name }, Some(formats)) => Some((name, formats)),
            _ => None,
        }
    }
}

/// Keep the parent export alive through both presentation routes.
pub fn choose_files(
    request: ChooserRequest,
    parent: Option<WindowExport>,
    helper: PathBuf,
) -> ChooserFuture {
    if let Some(formats) = &request.formats
        && (formats.selected >= formats.formats.len()
            || !matches!(request.mode, ChooserMode::Save { .. }))
    {
        return Box::pin(std::future::ready(Err(
            "The save chooser has no valid file type.".into(),
        )));
    }
    let (send, receive) = oneshot::channel();
    let spawned = std::thread::Builder::new()
        .name("arcforge-file-chooser".into())
        .spawn(move || {
            let portal = async_io::block_on(pick_on_portal(&request, parent.as_ref()));
            let selection = finish(portal, || {
                let identifier = parent.as_ref().map(WindowExport::identifier);
                pick_with_gtk(&request, identifier.as_deref(), &helper)
            });
            let _ = send.send(selection);
        });
    match spawned {
        Ok(_) => Box::pin(async move {
            receive
                .await
                .unwrap_or_else(|_| Err("The file chooser thread stopped.".into()))
        }),
        Err(error) => Box::pin(std::future::ready(Err(error.to_string()))),
    }
}

fn finish(
    portal: Result<Selection, ashpd::Error>,
    fallback: impl FnOnce() -> Selection,
) -> Selection {
    match portal {
        Ok(selection) => selection,
        Err(ashpd::Error::Portal(PortalError::Cancelled(_) | PortalError::WindowDestroyed(_))) => {
            Ok(None)
        }
        Err(portal_error) => fallback().map_err(|helper_error| {
            format!("Desktop portal: {portal_error}. GTK chooser: {helper_error}")
        }),
    }
}

async fn pick_on_portal(
    request: &ChooserRequest,
    parent: Option<&WindowExport>,
) -> Result<Selection, ashpd::Error> {
    if let Some((name, formats)) = request.typed() {
        let identifier = parent.map(WindowExport::identifier).unwrap_or_default();
        return save_typed_on_portal(request, name, formats, &identifier)
            .await
            .map_err(portal_error);
    }
    // The exported handle belongs to the caller. The builder only needs
    // its serialized identifier while the caller keeps the export alive.
    let identifier = parent
        .map(WindowExport::identifier)
        .as_deref()
        .map(str::parse::<WindowIdentifierType>)
        .transpose()?
        .map(WindowIdentifier::from);
    let filters = request
        .filter
        .as_ref()
        .map(|(label, extension)| FileFilter::new(label).glob(&format!("*.{extension}")));
    let pending = match &request.mode {
        ChooserMode::Files { multiple } | ChooserMode::Folders { multiple } => {
            SelectedFiles::open_file()
                .identifier(identifier)
                .title(request.title.as_str())
                .modal(true)
                .multiple(*multiple)
                .directory(matches!(request.mode, ChooserMode::Folders { .. }).then_some(true))
                .current_folder::<&Path>(request.directory.as_deref())?
                .filters(filters)
                .send()
                .await?
        }
        ChooserMode::Save { name } => {
            SelectedFiles::save_file()
                .identifier(identifier)
                .title(request.title.as_str())
                .modal(true)
                .current_name(name.as_str())
                .current_folder::<&Path>(request.directory.as_deref())?
                .filters(filters)
                .send()
                .await?
        }
    };
    Ok(match pending.response() {
        Ok(selected) => selected
            .uris()
            .iter()
            .map(|uri| local_path(uri.as_str()))
            .collect::<Result<Vec<_>, _>>()
            .map(|paths| chosen(paths, None)),
        // GTK can report response code 2 for Escape, while KDE reports 1.
        // A terminal response never starts a second file dialog.
        Err(ashpd::Error::Response(_)) => Ok(None),
        Err(error) => Err(error.to_string()),
    })
}

/// A portal method error that ends the request as a dismissal; any other
/// failure lets the GTK helper ask instead.
fn portal_error(error: zbus::Error) -> ashpd::Error {
    match &error {
        zbus::Error::MethodError(name, message, _) => {
            let message = message.clone().unwrap_or_default();
            match name.as_str() {
                "org.freedesktop.portal.Error.Cancelled" => {
                    ashpd::Error::Portal(PortalError::Cancelled(message))
                }
                "org.freedesktop.portal.Error.WindowDestroyed" => {
                    ashpd::Error::Portal(PortalError::WindowDestroyed(message))
                }
                _ => ashpd::Error::Zbus(error),
            }
        }
        _ => ashpd::Error::Zbus(error),
    }
}

/// A filter as the FileChooser portal sends it: a name and its patterns,
/// each with kind 0 for a glob.
type PortalFilter = (String, Vec<(u32, String)>);

/// Ask the FileChooser portal's SaveFile with one filter per type, and read
/// the filter the user left chosen from its response. Subscribe before the
/// call so that an immediate response cannot be lost.
async fn save_typed_on_portal(
    request: &ChooserRequest,
    name: &str,
    formats: &ChooserFormats,
    parent: &str,
) -> zbus::Result<Selection> {
    use std::hash::BuildHasher;

    use futures_lite::StreamExt;
    use zbus::zvariant::{OwnedObjectPath, OwnedValue, Value};
    use zbus::{MatchRule, MessageStream, Proxy};

    const DESTINATION: &str = "org.freedesktop.portal.Desktop";
    const PATH: &str = "/org/freedesktop/portal/desktop";
    const REQUEST: &str = "org.freedesktop.portal.Request";
    const REQUEST_ROOT: &str = "/org/freedesktop/portal/desktop/request";

    let connection = zbus::Connection::session().await?;
    let owner = zbus::fdo::DBusProxy::new(&connection)
        .await?
        .get_name_owner(DESTINATION.try_into()?)
        .await?;
    let portal = Proxy::new(
        &connection,
        owner.as_str(),
        PATH,
        "org.freedesktop.portal.FileChooser",
    )
    .await?;
    let sender = connection.unique_name().ok_or(zbus::Error::MissingField)?;
    let rule = MatchRule::builder()
        .msg_type(zbus::message::Type::Signal)
        .sender(owner.as_str())?
        .destination(sender.clone())?
        .path_namespace(REQUEST_ROOT)?
        .interface(REQUEST)?
        .member("Response")?
        .build();
    let mut replies = MessageStream::for_match_rule(rule, &connection, Some(16)).await?;

    let filters: Vec<PortalFilter> = formats
        .formats
        .iter()
        .map(|(label, extension)| (label.clone(), vec![(0, ChooserFormats::pattern(extension))]))
        .collect();
    let nonce = std::hash::RandomState::new().hash_one(sender);
    let mut options: HashMap<&str, Value<'_>> = HashMap::new();
    options.insert("handle_token", Value::from(format!("arcforge_{nonce:x}")));
    options.insert("modal", Value::from(true));
    options.insert("current_name", Value::from(name));
    if let Some(directory) = &request.directory {
        // A byte string with its terminating NUL, as the portal expects.
        let mut folder = directory.as_os_str().as_bytes().to_vec();
        folder.push(0);
        options.insert("current_folder", Value::from(folder));
    }
    options.insert(
        "current_filter",
        Value::from(filters[formats.selected].clone()),
    );
    options.insert("filters", Value::from(filters));
    let handle: OwnedObjectPath = portal
        .call("SaveFile", &(parent, request.title.as_str(), options))
        .await?;

    while let Some(message) = replies.next().await {
        let message = message?;
        let header = message.header();
        if header
            .path()
            .is_none_or(|path| path.as_str() != handle.as_str())
        {
            continue;
        }
        let (code, mut results): (u32, HashMap<String, OwnedValue>) =
            message.body().deserialize()?;
        // 1 is a dismissal; GTK also reports 2 for Escape. A terminal
        // response never starts a second file dialog.
        if code != 0 {
            return Ok(Ok(None));
        }
        let uris = match results.remove("uris") {
            Some(uris) => Vec::<String>::try_from(uris)?,
            None => Vec::new(),
        };
        let current = match results.remove("current_filter") {
            Some(filter) => Some(PortalFilter::try_from(filter)?),
            None => None,
        };
        let format = formats.index_of(current.as_ref());
        return Ok(uris
            .iter()
            .map(|uri| local_path(uri.as_str()))
            .collect::<Result<Vec<_>, _>>()
            .map(|paths| chosen(paths, Some(format))));
    }
    Err(zbus::Error::InvalidReply)
}

fn local_path(uri: &str) -> Result<PathBuf, String> {
    let Some(local) = uri.strip_prefix("file://") else {
        return Err("The desktop chooser returned a non-local file URI.".into());
    };
    let Some(slash) = local.find('/') else {
        return Err("The desktop chooser returned an invalid file URI.".into());
    };
    let (host, encoded) = local.split_at(slash);
    if !host.is_empty() && !host.eq_ignore_ascii_case("localhost") {
        return Err("The desktop chooser returned a non-local file URI.".into());
    }
    let bytes = percent_decode_str(encoded).collect::<Vec<_>>();
    if bytes.contains(&0) {
        return Err("The desktop chooser returned an invalid file path.".into());
    }
    Ok(PathBuf::from(OsString::from_vec(bytes)))
}

fn pick_with_gtk(request: &ChooserRequest, parent: Option<&str>, helper: &Path) -> Selection {
    let (kind, name) = match &request.mode {
        ChooserMode::Files { multiple: false } => ("file", ""),
        ChooserMode::Files { multiple: true } => ("files", ""),
        ChooserMode::Folders { multiple: false } => ("folder", ""),
        ChooserMode::Folders { multiple: true } => ("folders", ""),
        ChooserMode::Save { name } => ("save", name.as_str()),
    };
    let mut command = Command::new(helper);
    command
        .args(["--file-chooser", kind, parent.unwrap_or(""), &request.title])
        .arg(
            request
                .directory
                .as_deref()
                .unwrap_or_else(|| Path::new("")),
        )
        .arg(name)
        .args(helper_filters(request))
        .stdin(Stdio::null());
    if let Some(backend) = parent.and_then(|id| id.split_once(':').map(|(backend, _)| backend)) {
        command.env("GDK_BACKEND", backend);
    }
    let output = command.output().map_err(|error| error.to_string())?;
    if !output.status.success() {
        let diagnostic = String::from_utf8_lossy(&output.stderr);
        let detail = diagnostic.lines().last().unwrap_or_default();
        return Err(format!("{} {detail}", output.status));
    }
    gtk_selection(
        &output.stdout,
        request.typed().map(|(_, formats)| formats.formats.len()),
    )
}

/// The helper's filter arguments: none, one filter's name and pattern, or
/// for a save request with types `--formats`, the selected index, the one
/// input's name (empty without one) and each type's name and pattern.
fn helper_filters(request: &ChooserRequest) -> Vec<String> {
    if let Some((_, formats)) = request.typed() {
        let mut arguments = vec![
            "--formats".to_owned(),
            formats.selected.to_string(),
            formats.input.clone().unwrap_or_default(),
        ];
        for (label, extension) in &formats.formats {
            arguments.push(label.clone());
            arguments.push(ChooserFormats::pattern(extension));
        }
        return arguments;
    }
    request
        .filter
        .iter()
        .flat_map(|(label, extension)| [label.clone(), ChooserFormats::pattern(extension)])
        .collect()
}

/// The helper's output: each path followed by a NUL byte and, when the
/// request offered `types` file types, a last `format=N` record, also
/// followed by a NUL byte, with the index of the chosen one. Nothing at all
/// means the chooser was dismissed.
fn gtk_selection(stdout: &[u8], types: Option<usize>) -> Selection {
    if stdout.is_empty() {
        return Ok(None);
    }
    let Some(records) = stdout.strip_suffix(&[0]) else {
        return Err("The GTK chooser returned an incomplete path.".into());
    };
    let mut records: Vec<&[u8]> = records.split(|byte| *byte == 0).collect();
    let format = match types {
        Some(count) => {
            let index = records
                .pop()
                .and_then(|record| record.strip_prefix(b"format="))
                .and_then(|index| std::str::from_utf8(index).ok())
                .and_then(|index| index.parse::<usize>().ok())
                .filter(|index| *index < count)
                .ok_or("The GTK chooser did not say which file type was chosen.")?;
            Some(index)
        }
        None => None,
    };
    records
        .into_iter()
        .map(|path| {
            if path.first() == Some(&b'/') {
                Ok(PathBuf::from(OsString::from_vec(path.to_vec())))
            } else {
                Err("The GTK chooser returned a path that is not absolute.".into())
            }
        })
        .collect::<Result<Vec<_>, _>>()
        .map(|paths| chosen(paths, format))
}

/// The chooser's paths and type, or nothing when it returned no path.
fn chosen(paths: Vec<PathBuf>, format: Option<usize>) -> Option<Chosen> {
    (!paths.is_empty()).then_some(Chosen { paths, format })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::ffi::OsStrExt;

    #[test]
    fn terminal_portal_dismissal_and_invalid_selection_never_call_the_fallback() {
        assert_eq!(
            finish(Ok(Ok(None)), || panic!("fallback on dismissal")),
            Ok(None)
        );
        for terminal in [
            PortalError::Cancelled("dismissed".into()),
            PortalError::WindowDestroyed("parent closed".into()),
        ] {
            assert_eq!(
                finish(Err(ashpd::Error::Portal(terminal)), || panic!(
                    "fallback after dialog closed"
                )),
                Ok(None)
            );
        }
        assert_eq!(
            finish(Ok(Err("non-local path".into())), || panic!(
                "fallback after selection"
            )),
            Err("non-local path".into())
        );
    }

    #[test]
    fn unavailable_portal_uses_the_gtk_result() {
        let picked = chosen(vec![PathBuf::from("/tmp/sample.zip")], Some(1));
        assert_eq!(
            finish(Err(ashpd::Error::NoResponse), || Ok(picked.clone())),
            Ok(picked)
        );
    }

    #[test]
    fn both_dialog_routes_keep_native_path_bytes() {
        let path = local_path("file://localhost/tmp/a%FF%0A.zip").unwrap();
        assert_eq!(path.as_os_str().as_bytes(), b"/tmp/a\xff\n.zip");
        assert_eq!(
            gtk_selection(b"/tmp/a\xff\n.zip\0", None),
            Ok(chosen(vec![path], None))
        );
        assert!(local_path("file://remote/tmp/a.zip").is_err());
        assert!(gtk_selection(b"/tmp/a.zip", None).is_err());
        assert_eq!(gtk_selection(b"", None), Ok(None));
    }

    fn archive_types(selected: usize) -> ChooserFormats {
        ChooserFormats {
            formats: [
                ("ZIP archive (.zip)", "zip"),
                ("7z archive (.7z)", "7z"),
                ("TAR archive in gzip (.tar.gz)", "tar.gz"),
                ("gzip file (.gz)", "gz"),
            ]
            .map(|(label, extension)| (label.to_owned(), extension.to_owned()))
            .to_vec(),
            selected,
            input: None,
        }
    }

    fn save_request(formats: Option<ChooserFormats>) -> ChooserRequest {
        ChooserRequest {
            title: "Create Archive".into(),
            directory: None,
            mode: ChooserMode::Save {
                name: "Untitled.zip".into(),
            },
            filter: None,
            formats,
        }
    }

    #[test]
    fn the_helper_reads_the_chosen_type_after_the_path() {
        assert_eq!(
            gtk_selection(b"/tmp/Notes.7z\0format=1\0", Some(4)),
            Ok(chosen(vec![PathBuf::from("/tmp/Notes.7z")], Some(1)))
        );
        // A dismissal prints nothing, typed or not.
        assert_eq!(gtk_selection(b"", Some(4)), Ok(None));
        // The index must be there, last, and name an offered type.
        for incomplete in [
            &b"/tmp/Notes.7z\0"[..],
            b"format=1\0/tmp/Notes.7z\0",
            b"/tmp/Notes.7z\0format=4\0",
            b"/tmp/Notes.7z\0format=x\0",
            b"/tmp/Notes.7z\0format=1",
        ] {
            assert!(
                gtk_selection(incomplete, Some(4)).is_err(),
                "{incomplete:?}"
            );
        }
        // Only the index without a path is no selection.
        assert_eq!(gtk_selection(b"format=0\0", Some(4)), Ok(None));
    }

    #[test]
    fn a_typed_save_passes_every_type_and_the_selected_one_to_the_helper() {
        let request = save_request(Some(archive_types(2)));
        assert_eq!(
            helper_filters(&request),
            [
                "--formats",
                "2",
                "",
                "ZIP archive (.zip)",
                "*.zip",
                "7z archive (.7z)",
                "*.7z",
                "TAR archive in gzip (.tar.gz)",
                "*.tar.gz",
                "gzip file (.gz)",
                "*.gz",
            ]
        );
        // The one input's name follows the selected index.
        let mut formats = archive_types(3);
        formats.input = Some("Notes.tar".into());
        assert_eq!(
            helper_filters(&save_request(Some(formats)))[..3],
            ["--formats", "3", "Notes.tar"]
        );
        let mut single = save_request(None);
        single.filter = Some(("CSV archive listing".into(), "csv".into()));
        assert_eq!(helper_filters(&single), ["CSV archive listing", "*.csv"]);
        assert!(helper_filters(&save_request(None)).is_empty());
        // Types only belong to a save request.
        let mut open = save_request(Some(archive_types(0)));
        open.mode = ChooserMode::Files { multiple: false };
        assert!(open.typed().is_none());
    }

    #[test]
    fn the_portal_filter_maps_back_to_its_type() {
        let formats = archive_types(0);
        let filter = |name: &str, glob: &str| (name.to_owned(), vec![(0, glob.to_owned())]);
        assert_eq!(
            formats.index_of(Some(&filter("TAR archive in gzip (.tar.gz)", "*.tar.gz"))),
            2
        );
        // A portal that renames the filter still reports its pattern, and
        // one that drops the pattern still reports its name.
        assert_eq!(formats.index_of(Some(&filter("Gzip", "*.gz"))), 3);
        assert_eq!(
            formats.index_of(Some(&("7z archive (.7z)".to_owned(), Vec::new()))),
            1
        );
        // No filter, or an unknown one, leaves the selected type.
        assert_eq!(archive_types(1).index_of(None), 1);
        assert_eq!(
            archive_types(1).index_of(Some(&filter("All files", "*"))),
            1
        );
        // A MIME type is not a glob.
        assert_eq!(
            archive_types(0).index_of(Some(&("Other".to_owned(), vec![(1, "*.7z".to_owned())]))),
            0
        );
    }

    #[test]
    fn an_invalid_type_list_is_refused_before_any_dialog() {
        let mut request = save_request(Some(archive_types(4)));
        let refused = async_io::block_on(choose_files(
            request.clone(),
            None,
            PathBuf::from("/nonexistent/helper"),
        ));
        assert!(refused.is_err());
        request.formats = Some(archive_types(0));
        request.mode = ChooserMode::Folders { multiple: false };
        let refused = async_io::block_on(choose_files(
            request,
            None,
            PathBuf::from("/nonexistent/helper"),
        ));
        assert!(refused.is_err());
    }
}
