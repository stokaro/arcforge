//! Native Linux file dialogs. A failed portal call can use the installed GTK
//! helper. A portal reply without a selection ends the request.
//!
//! A save request can offer several file types: one filter each, in the
//! portal's chooser or the helper's, and the reply says which one was
//! chosen. ashpd does not read the chosen filter from the portal's reply,
//! so that request talks to the FileChooser portal over D-Bus itself. Once
//! the portal has answered, its answer ends the request, even one that
//! cannot be read.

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

mod diagnosis;

use diagnosis::{HelperFailure, PortalFailure};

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

    /// The type of the chosen file: the filter the portal reported, else
    /// the type the file's name as typed names
    /// ([`arcforge_save_name::SaveTypes::type_of`]), else the type selected
    /// when the chooser opened. A portal that does not say which filter was
    /// left chosen, or reports one ArcForge did not offer, never turns a
    /// typed Notes.7z into Notes.zip (#549).
    fn chosen_type(&self, current: Option<&PortalFilter>, path: Option<&Path>) -> usize {
        self.index_of(current)
            .or_else(|| {
                let name = path?.file_name()?.to_string_lossy();
                let extensions: Vec<&str> = self
                    .formats
                    .iter()
                    .map(|(_, extension)| extension.as_str())
                    .collect();
                arcforge_save_name::SaveTypes {
                    extensions: &extensions,
                    input: self.input.as_deref(),
                }
                .type_of(&name)
            })
            .unwrap_or(self.selected)
    }

    /// The index of the filter the portal reported, by its name and glob,
    /// then by either; None when it reported none or one not offered.
    fn index_of(&self, current: Option<&PortalFilter>) -> Option<usize> {
        let (name, patterns) = current?;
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

/// Keep the parent export alive through both presentation routes. Without
/// the GTK helper, a failed portal request is reported with what to install.
pub fn choose_files(
    request: ChooserRequest,
    parent: Option<WindowExport>,
    helper: Option<PathBuf>,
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
                let helper = helper.as_deref().ok_or(HelperFailure::Missing)?;
                let identifier = parent.as_ref().map(WindowExport::identifier);
                pick_with_gtk(&request, identifier.as_deref(), helper)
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

/// The portal's answer, or after a portal failure the GTK helper's. When
/// both fail, the error names each failure and what to install.
fn finish(
    portal: Result<Selection, ashpd::Error>,
    fallback: impl FnOnce() -> Result<Option<Chosen>, HelperFailure>,
) -> Selection {
    match portal {
        Ok(selection) => selection,
        Err(ashpd::Error::Portal(PortalError::Cancelled(_) | PortalError::WindowDestroyed(_))) => {
            Ok(None)
        }
        Err(portal_error) => fallback().map_err(|helper_error| {
            diagnosis::unavailable(&PortalFailure::of(&portal_error), &helper_error)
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

/// The desktop portal's well-known name.
const PORTAL: &str = "org.freedesktop.portal.Desktop";

/// The bus calls that find the desktop portal's unique name.
trait PortalBus {
    /// Start the portal's service if it is not running yet.
    async fn start(&self) -> zbus::Result<()>;
    /// The unique name that owns the portal's well-known name.
    async fn owner(&self) -> zbus::Result<String>;
}

impl PortalBus for zbus::fdo::DBusProxy<'_> {
    async fn start(&self) -> zbus::Result<()> {
        self.start_service_by_name(PORTAL.try_into()?, 0).await?;
        Ok(())
    }

    async fn owner(&self) -> zbus::Result<String> {
        Ok(self.get_name_owner(PORTAL.try_into()?).await?.to_string())
    }
}

/// The portal's unique name, which its Response signal comes from. The
/// portal starts on demand, and GetNameOwner does not start it, so it is
/// started first; otherwise the first save after login used the GTK
/// helper, a GTK dialog even on KDE (#549). A desktop without a portal
/// fails here, and the helper asks instead.
async fn portal_owner(bus: &impl PortalBus) -> zbus::Result<String> {
    bus.start().await?;
    bus.owner().await
}

/// The text of an error in the portal's answer.
fn unreadable(error: impl std::fmt::Display) -> String {
    format!("The desktop portal's answer could not be read: {error}")
}

/// The selection in the portal's Response signal to a typed save. Any
/// answer ends the request: one that cannot be read is reported and never
/// starts a second file dialog (#549).
fn response_selection(message: &zbus::Message, formats: &ChooserFormats) -> Selection {
    match message
        .body()
        .deserialize::<(u32, HashMap<String, zbus::OwnedVariant>)>()
    {
        Ok((code, results)) => typed_selection(code, results, formats),
        Err(error) => Err(unreadable(error)),
    }
}

/// The selection in a typed save's Response: with code 0 the chosen URIs
/// and filter; 1 is a dismissal, and GTK also reports 2 for Escape.
fn typed_selection(
    code: u32,
    mut results: HashMap<String, zbus::OwnedVariant>,
    formats: &ChooserFormats,
) -> Selection {
    if code != 0 {
        return Ok(None);
    }
    let uris = match results.remove("uris") {
        Some(uris) => Vec::<String>::try_from(uris).map_err(unreadable)?,
        None => Vec::new(),
    };
    let current = match results.remove("current_filter") {
        Some(filter) => Some(PortalFilter::try_from(filter).map_err(unreadable)?),
        None => None,
    };
    let paths = uris
        .iter()
        .map(|uri| local_path(uri.as_str()))
        .collect::<Result<Vec<_>, _>>()?;
    let format = formats.chosen_type(current.as_ref(), paths.first().map(PathBuf::as_path));
    Ok(chosen(paths, Some(format)))
}

/// Ask the FileChooser portal's SaveFile with one filter per type, and read
/// the filter the user left chosen from its response. Subscribe before the
/// call so that an immediate response cannot be lost.
async fn save_typed_on_portal(
    request: &ChooserRequest,
    name: &str,
    formats: &ChooserFormats,
    parent: &str,
) -> zbus::Result<Selection> {
    use std::{hash::BuildHasher, num::NonZeroUsize};

    use futures_lite::StreamExt;
    use zbus::{MatchRule, MessageStream, OwnedObjectPath, Proxy, Variant};

    const PATH: &str = "/org/freedesktop/portal/desktop";
    const REQUEST: &str = "org.freedesktop.portal.Request";
    const REQUEST_ROOT: &str = "/org/freedesktop/portal/desktop/request";

    let connection = zbus::Connection::session().await?;
    let owner = portal_owner(&zbus::fdo::DBusProxy::new(&connection).await?).await?;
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
        .sender(owner.as_str())
        .destination(sender.clone())
        .path_namespace(REQUEST_ROOT)
        .interface(REQUEST)
        .member("Response")
        .build()?;
    let mut replies =
        MessageStream::for_match_rule(rule, &connection, NonZeroUsize::new(16)).await?;

    let filters: Vec<PortalFilter> = formats
        .formats
        .iter()
        .map(|(label, extension)| (label.clone(), vec![(0, ChooserFormats::pattern(extension))]))
        .collect();
    let nonce = std::hash::RandomState::new().hash_one(sender);
    let mut options: HashMap<&str, Variant<'_>> = HashMap::new();
    options.insert("handle_token", Variant::from(format!("arcforge_{nonce:x}")));
    options.insert("modal", Variant::from(true));
    options.insert("current_name", Variant::from(name));
    if let Some(directory) = &request.directory {
        // A byte string with its terminating NUL, as the portal expects.
        let mut folder = directory.as_os_str().as_bytes().to_vec();
        folder.push(0);
        options.insert("current_folder", Variant::from(folder));
    }
    options.insert(
        "current_filter",
        Variant::from(filters[formats.selected].clone()),
    );
    options.insert("filters", Variant::from(filters));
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
        // A terminal response never starts a second file dialog.
        return Ok(response_selection(&message, formats));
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

fn pick_with_gtk(
    request: &ChooserRequest,
    parent: Option<&str>,
    helper: &Path,
) -> Result<Option<Chosen>, HelperFailure> {
    let (kind, name) = match &request.mode {
        ChooserMode::Files { multiple: false } => ("file", ""),
        ChooserMode::Files { multiple: true } => ("files", ""),
        ChooserMode::Folders { multiple: false } => ("folder", ""),
        ChooserMode::Folders { multiple: true } => ("folders", ""),
        ChooserMode::Save { name } => ("save", name.as_str()),
    };
    let mut command = Command::new(helper);
    command
        .args(["--file-chooser", "--dismiss-on-stdin=eof", kind])
        .args([parent.unwrap_or(""), &request.title])
        .arg(
            request
                .directory
                .as_deref()
                .unwrap_or_else(|| Path::new("")),
        )
        .arg(name)
        .args(helper_filters(request))
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    if let Some(backend) = parent.and_then(|id| id.split_once(':').map(|(backend, _)| backend)) {
        command.env("GDK_BACKEND", backend);
    }
    let mut child = command
        .spawn()
        .map_err(|error| HelperFailure::of_start(&error))?;
    // Kept open until the answer: the chooser closes when ArcForge ends.
    let input = child.stdin.take();
    let output = child
        .wait_with_output()
        .map_err(|error| HelperFailure::of_start(&error))?;
    drop(input);
    if !output.status.success() {
        return Err(HelperFailure::of_exit(output.status, &output.stderr));
    }
    gtk_selection(
        &output.stdout,
        request.typed().map(|(_, formats)| formats.formats.len()),
    )
    .map_err(HelperFailure::Answer)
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
    use std::time::{Duration, Instant};

    #[test]
    #[ignore = "requires the disposable Wayland session in check_linux_desktop_services.py"]
    fn desktop_session_opens_and_dismisses_the_portal_chooser() {
        assert_eq!(
            std::env::var("ARCFORGE_DISPOSABLE_SESSION").as_deref(),
            Ok("1")
        );
        let request = ChooserRequest {
            title: "ArcForge desktop test".into(),
            directory: None,
            mode: ChooserMode::Files { multiple: false },
            filter: None,
            formats: None,
        };
        // Bypass the GTK fallback. A missing portal must fail this test.
        let result = async_io::block_on(pick_on_portal(&request, None))
            .expect("portal reply")
            .expect("chooser response");
        assert!(result.is_none(), "Escape should return no selection");
    }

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

    /// A failed portal without a usable GTK helper used to read like a
    /// dismissal or a raw D-Bus error; it now names both failures and the
    /// package that fixes each (#41).
    #[test]
    fn a_failed_portal_and_helper_say_what_to_install() {
        let no_bus = || Err(ashpd::Error::Zbus(zbus::Error::Address("unset".into())));
        let report = finish(no_bus(), || Err(HelperFailure::Missing)).unwrap_err();
        assert!(
            report.starts_with("No D-Bus session bus is running"),
            "{report}"
        );
        assert!(
            report.contains("arcforge-alert-gtk, is missing"),
            "{report}"
        );
        assert!(
            report.ends_with("reinstall ArcForge, or start ArcForge from a desktop session."),
            "{report}"
        );

        let request = ChooserRequest {
            title: "Open Archive".into(),
            directory: None,
            mode: ChooserMode::Files { multiple: false },
            filter: None,
            formats: None,
        };
        let missing = Path::new("/nonexistent/arcforge-alert-gtk");
        assert_eq!(
            pick_with_gtk(&request, None, missing),
            Err(HelperFailure::Missing)
        );
        let directory =
            std::env::temp_dir().join(format!("arcforge-chooser-diagnosis-{}", std::process::id()));
        std::fs::create_dir(&directory).unwrap();
        let helper = directory.join("arcforge-alert-gtk");
        std::fs::write(&helper, "#!/bin/sh\nexit 0\n").unwrap();
        let refused = pick_with_gtk(&request, None, &helper);
        std::fs::remove_dir_all(&directory).unwrap();
        assert_eq!(refused, Err(HelperFailure::NotExecutable));
    }

    #[test]
    fn the_helper_loses_its_input_only_with_arcforge() {
        let directory =
            std::env::temp_dir().join(format!("arcforge-chooser-owner-{}", std::process::id()));
        std::fs::create_dir(&directory).unwrap();
        let helper = directory.join("arcforge-alert-gtk");
        // Answers with a path that says whether standard input had ended.
        let script = directory.join("script");
        std::fs::write(
            &script,
            "#!/bin/sh
            [ \"$1 $2\" = '--file-chooser --dismiss-on-stdin=eof' ] || exit 2
            exec 3<&0
            (cat <&3; : >\"${0%/*}/ended\") >/dev/null 2>&1 &
            sleep 0.4
            if [ -e \"${0%/*}/ended\" ]; then printf '/closed\\0'; else printf '/open\\0'; fi
            ",
        )
        .unwrap();
        // Written by another process: a test that starts a program while this
        // one holds the file open for writing would make it busy.
        let installed = Command::new("install")
            .args(["-m", "700"])
            .args([&script, &helper])
            .status();
        assert!(installed.unwrap().success());
        let request = ChooserRequest {
            title: "Open Archive".into(),
            directory: None,
            mode: ChooserMode::Files { multiple: false },
            filter: None,
            formats: None,
        };
        let answer = pick_with_gtk(&request, None, &helper);
        // The input ends with the answer, and the script notes that in the
        // folder, which cannot be removed at the same moment.
        let noted = Instant::now() + Duration::from_secs(20);
        while !directory.join("ended").exists() && Instant::now() < noted {
            std::thread::sleep(Duration::from_millis(10));
        }
        std::fs::remove_dir_all(&directory).unwrap();
        assert_eq!(answer, Ok(chosen(vec!["/open".into()], None)));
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
            Some(2)
        );
        // A portal that renames the filter still reports its pattern, and
        // one that drops the pattern still reports its name.
        assert_eq!(formats.index_of(Some(&filter("Gzip", "*.gz"))), Some(3));
        assert_eq!(
            formats.index_of(Some(&("7z archive (.7z)".to_owned(), Vec::new()))),
            Some(1)
        );
        // No filter, or an unknown one, names no type.
        assert_eq!(archive_types(1).index_of(None), None);
        assert_eq!(
            archive_types(1).index_of(Some(&filter("All files", "*"))),
            None
        );
        // A MIME type is not a glob.
        assert_eq!(
            archive_types(0).index_of(Some(&("Other".to_owned(), vec![(1, "*.7z".to_owned())]))),
            None
        );
    }

    /// A portal that does not report the chosen filter, or reports one
    /// ArcForge did not offer, had the selected type replace a typed
    /// suffix: Notes.7z became Notes.zip (#549).
    #[test]
    fn without_a_known_filter_the_typed_suffix_names_the_type() {
        let filter = |name: &str, glob: &str| (name.to_owned(), vec![(0, glob.to_owned())]);
        let typed = |name: &str| PathBuf::from(format!("/tmp/{name}"));
        let formats = archive_types(0);
        assert_eq!(formats.chosen_type(None, Some(&typed("Notes.7z"))), 1);
        assert_eq!(
            formats.chosen_type(Some(&filter("All files", "*")), Some(&typed("Notes.7z"))),
            1
        );
        assert_eq!(formats.chosen_type(None, Some(&typed("Notes.TAR.GZ"))), 2);
        // A name without an offered suffix keeps the selected type.
        assert_eq!(archive_types(1).chosen_type(None, Some(&typed("Notes"))), 1);
        assert_eq!(archive_types(1).chosen_type(None, None), 1);
        // The one input's name with a stream's suffix is that stream.
        let mut notes_tar = archive_types(0);
        notes_tar.input = Some("Notes.tar".into());
        assert_eq!(notes_tar.chosen_type(None, Some(&typed("Notes.tar.gz"))), 3);
        assert_eq!(notes_tar.chosen_type(None, Some(&typed("Other.tar.gz"))), 2);
        // A reported filter is the panel's type; New Archive's check of the
        // answer then reads the typed suffix, as on every platform.
        assert_eq!(
            formats.chosen_type(
                Some(&filter("ZIP archive (.zip)", "*.zip")),
                Some(&typed("Notes.7z"))
            ),
            0
        );
    }

    fn owned(value: zbus::Variant<'_>) -> zbus::OwnedVariant {
        zbus::OwnedVariant::try_from(value).unwrap()
    }

    fn answer(entries: Vec<(&str, zbus::OwnedVariant)>) -> HashMap<String, zbus::OwnedVariant> {
        entries
            .into_iter()
            .map(|(key, value)| (key.to_owned(), value))
            .collect()
    }

    /// After the portal answered with code 0, an answer that could not be
    /// read became a bus error, and the GTK helper opened a second file
    /// dialog (#549). It is now this request's failure.
    #[test]
    fn a_portal_answer_that_cannot_be_read_never_opens_a_second_dialog() {
        use zbus::Variant;

        let formats = archive_types(0);
        let uris = |uris: &[&str]| {
            owned(Variant::from(
                uris.iter().map(|uri| (*uri).to_owned()).collect::<Vec<_>>(),
            ))
        };
        // A readable answer without a filter names the typed type.
        assert_eq!(
            typed_selection(
                0,
                answer(vec![("uris", uris(&["file:///tmp/Notes.7z"]))]),
                &formats
            ),
            Ok(chosen(vec![PathBuf::from("/tmp/Notes.7z")], Some(1)))
        );
        assert_eq!(typed_selection(1, HashMap::new(), &formats), Ok(None));
        assert_eq!(typed_selection(2, HashMap::new(), &formats), Ok(None));
        for broken in [
            answer(vec![("uris", owned(Variant::from(7u32)))]),
            answer(vec![
                ("uris", uris(&["file:///tmp/Notes.7z"])),
                ("current_filter", owned(Variant::from("ZIP archive"))),
            ]),
            answer(vec![("uris", uris(&["https://example.com/Notes.7z"]))]),
        ] {
            let selection = typed_selection(0, broken, &formats);
            assert!(selection.is_err(), "{selection:?}");
            assert_eq!(
                finish(Ok(selection.clone()), || panic!("a second file dialog")),
                selection
            );
        }
        // A signal whose body is not a Response's.
        let message = zbus::Message::signal(
            "/org/freedesktop/portal/desktop/request/1_7/arcforge_1",
            "org.freedesktop.portal.Request",
            "Response",
        )
        .build(&("not a response",))
        .unwrap();
        let selection = response_selection(&message, &formats);
        assert!(selection.is_err(), "{selection:?}");
        let message = zbus::Message::signal(
            "/org/freedesktop/portal/desktop/request/1_7/arcforge_1",
            "org.freedesktop.portal.Request",
            "Response",
        )
        .build(&(1u32, HashMap::<String, zbus::OwnedVariant>::new()))
        .unwrap();
        assert_eq!(response_selection(&message, &formats), Ok(None));
    }

    /// A bus whose portal runs only once it was started, as a portal that
    /// D-Bus starts on demand does before the first request after login.
    #[derive(Default)]
    struct OnDemandPortal {
        started: std::cell::Cell<bool>,
    }

    impl PortalBus for OnDemandPortal {
        async fn start(&self) -> zbus::Result<()> {
            self.started.set(true);
            Ok(())
        }

        async fn owner(&self) -> zbus::Result<String> {
            if self.started.get() {
                Ok(":1.42".into())
            } else {
                Err(zbus::Error::Failure("the portal is not running".into()))
            }
        }
    }

    /// GetNameOwner alone failed for a portal that was not running yet, and
    /// the save fell back to the GTK helper (#549).
    #[test]
    fn the_portal_is_started_before_its_owner_is_asked() {
        let bus = OnDemandPortal::default();
        assert_eq!(
            async_io::block_on(portal_owner(&bus)).ok().as_deref(),
            Some(":1.42")
        );
    }

    #[test]
    fn an_invalid_type_list_is_refused_before_any_dialog() {
        let mut request = save_request(Some(archive_types(4)));
        let refused = async_io::block_on(choose_files(
            request.clone(),
            None,
            Some(PathBuf::from("/nonexistent/helper")),
        ));
        assert_eq!(
            refused.err().as_deref(),
            Some("The save chooser has no valid file type.")
        );
        request.formats = Some(archive_types(0));
        request.mode = ChooserMode::Folders { multiple: false };
        let refused = async_io::block_on(choose_files(request, None, None));
        assert_eq!(
            refused.err().as_deref(),
            Some("The save chooser has no valid file type.")
        );
    }
}
