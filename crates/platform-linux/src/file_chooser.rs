//! Native Linux file dialogs. A failed portal call can use the installed GTK
//! helper. A portal reply without a selection ends the request.

use std::{
    ffi::OsString,
    future::Future,
    os::unix::ffi::OsStringExt,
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
}

type Selection = Result<Option<Vec<PathBuf>>, String>;
type ChooserFuture = Pin<Box<dyn Future<Output = Selection> + Send>>;

/// Keep the parent export alive through both presentation routes.
pub fn choose_files(
    request: ChooserRequest,
    parent: Option<WindowExport>,
    helper: PathBuf,
) -> ChooserFuture {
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
            .map(nonempty),
        // GTK can report response code 2 for Escape, while KDE reports 1.
        // A terminal response never starts a second file dialog.
        Err(ashpd::Error::Response(_)) => Ok(None),
        Err(error) => Err(error.to_string()),
    })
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
        .stdin(Stdio::null());
    if let Some((label, extension)) = &request.filter {
        command.arg(label).arg(format!("*.{extension}"));
    }
    if let Some(backend) = parent.and_then(|id| id.split_once(':').map(|(backend, _)| backend)) {
        command.env("GDK_BACKEND", backend);
    }
    let output = command.output().map_err(|error| error.to_string())?;
    if !output.status.success() {
        let diagnostic = String::from_utf8_lossy(&output.stderr);
        let detail = diagnostic.lines().last().unwrap_or_default();
        return Err(format!("{} {detail}", output.status));
    }
    gtk_selection(&output.stdout)
}

fn gtk_selection(stdout: &[u8]) -> Selection {
    if stdout.is_empty() {
        return Ok(None);
    }
    let Some(paths) = stdout.strip_suffix(&[0]) else {
        return Err("The GTK chooser returned an incomplete path.".into());
    };
    paths
        .split(|byte| *byte == 0)
        .map(|path| {
            if path.first() == Some(&b'/') {
                Ok(PathBuf::from(OsString::from_vec(path.to_vec())))
            } else {
                Err("The GTK chooser returned a path that is not absolute.".into())
            }
        })
        .collect::<Result<Vec<_>, _>>()
        .map(nonempty)
}

fn nonempty(paths: Vec<PathBuf>) -> Option<Vec<PathBuf>> {
    (!paths.is_empty()).then_some(paths)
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
        let picked = PathBuf::from("/tmp/sample.zip");
        assert_eq!(
            finish(Err(ashpd::Error::NoResponse), || Ok(Some(vec![
                picked.clone()
            ]))),
            Ok(Some(vec![picked]))
        );
    }

    #[test]
    fn both_dialog_routes_keep_native_path_bytes() {
        let path = local_path("file://localhost/tmp/a%FF%0A.zip").unwrap();
        assert_eq!(path.as_os_str().as_bytes(), b"/tmp/a\xff\n.zip");
        assert_eq!(gtk_selection(b"/tmp/a\xff\n.zip\0"), Ok(Some(vec![path])));
        assert!(local_path("file://remote/tmp/a.zip").is_err());
        assert!(gtk_selection(b"/tmp/a.zip").is_err());
        assert_eq!(gtk_selection(b""), Ok(None));
    }
}
