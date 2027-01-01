use std::path::Path;
use std::sync::Arc;

use super::jobs::{Completed, PreparedDocument, check_cancel};
use super::open_choice::Found;
use super::open_with::ChooserOutcome;

use arcforge_core::archive::temporary::{
    CopyOptions, CopyOrigin, Reserved, Session, TemporaryCopy,
};
use arcforge_core::archive::{
    ArchiveError, ArchiveSnapshot, CancellationToken, DownloadMarkOutcome, EntryId,
};

/// Where a temporary copy goes.
#[derive(Clone, Debug, Eq, PartialEq)]
pub(super) enum OpenTarget {
    DefaultApp,
    /// Use the preferred application for the file type, or the system default.
    PreferredEditor,
    /// As a double-click: the preferred application or the system default,
    /// unless the file is an archive, which is asked about (#1057).
    DoubleClick,
    Application(super::open_with::Application),
    /// The platform's application chooser: Open With > Other….
    Chooser,
}

/// How the worker hands the copy over.
pub(super) enum Handoff {
    DefaultApp,
    /// The default app, unless a look at the contents finds an archive.
    Look(super::open_choice::Look),
    PreferredEditor(Arc<dyn super::open_with::Applications>, String),
    Application(
        std::sync::Arc<dyn super::open_with::Applications>,
        super::open_with::Application,
    ),
    Chooser(super::open_with::Chooser),
}

/// The file that the worker opens in another app.
pub(super) struct OpeningFile {
    /// Stop was chosen.
    pub stopped: bool,
    /// The same job, to run once the user allows the memory that the copy
    /// needs. None when the copy already exists.
    pub again: Option<super::password_prompt::Resume>,
}

pub(super) enum OpenedIn {
    Default,
    Named(String),
    Chosen,
    Unconfirmed(String),
}

impl Handoff {
    /// Application errors can quote the entire temporary path, including
    /// a protected filename. Never forward that text to the Mac workspace.
    pub fn open_copy(
        &self,
        copy: &TemporaryCopy,
        cancel: &CancellationToken,
    ) -> Result<OpenedIn, ArchiveError> {
        let result = self.run(copy.path(), cancel);
        #[cfg(target_os = "macos")]
        if copy.sensitivity() == arcforge_core::archive::temporary::Sensitivity::Sensitive {
            return match result {
                Err(ArchiveError::Io(_)) => Err(ArchiveError::Io(
                    "The app could not open the decrypted working copy.".into(),
                )),
                Ok(OpenedIn::Unconfirmed(_)) => Ok(OpenedIn::Unconfirmed(
                    "The app did not confirm opening the decrypted working copy.".into(),
                )),
                other => other,
            };
        }
        result
    }

    /// Give the copy at `path` to its application.
    fn run(&self, path: &Path, cancel: &CancellationToken) -> Result<OpenedIn, ArchiveError> {
        match self {
            Self::DefaultApp | Self::Look(_) => handoff(path).map(|()| OpenedIn::Default),
            Self::PreferredEditor(applications, id) => {
                check_cancel(cancel)?;
                let filename = path.file_name().unwrap_or_default().to_string_lossy();
                let application = applications
                    .list(&filename, None)
                    .map_err(|error| ArchiveError::Io(format!("Could not find the preferred editor. {error}")))?
                    .into_iter()
                    .find(|app| &app.id == id)
                    .ok_or_else(|| ArchiveError::Io("The preferred editor is unavailable for this file. Use Open in Default App or choose another editor.".into()))?;
                check_cancel(cancel)?;
                open_in(applications.as_ref(), path, &application)
            }
            Self::Application(applications, application) => {
                open_in(applications.as_ref(), path, application)
            }
            Self::Chooser(chooser) => match chooser(path, cancel) {
                Ok(ChooserOutcome::Opened) => Ok(OpenedIn::Chosen),
                Ok(ChooserOutcome::Canceled) => Err(ArchiveError::Cancelled),
                Ok(ChooserOutcome::Unconfirmed(reason)) => Ok(OpenedIn::Unconfirmed(reason)),
                Err(error) => Err(ArchiveError::Io(format!("application chooser: {error}"))),
            },
        }
    }
}

fn open_in(
    applications: &dyn super::open_with::Applications,
    path: &Path,
    application: &super::open_with::Application,
) -> Result<OpenedIn, ArchiveError> {
    applications
        .open(
            path,
            &path.file_name().unwrap_or_default().to_string_lossy(),
            application,
        )
        .map(|()| OpenedIn::Named(application.name.clone()))
        .map_err(|error| ArchiveError::Io(format!("{}: {error}", application.name)))
}

/// A file to open in another app, or in the window.
pub(super) struct FileOpen<'a> {
    pub document: &'a PreparedDocument,
    pub entry: EntryId,
    pub handoff: &'a Arc<Handoff>,
    pub confirm_decrypted: bool,
    pub session: &'a Arc<Session>,
    pub origin: CopyOrigin,
}

impl FileOpen<'_> {
    /// Copy the file and give the copy to its app. A double-click looks at
    /// the contents first (#1057): in the archive when they can be read
    /// there, and otherwise in the copy.
    pub fn run(&self, cancel: &CancellationToken) -> Result<Completed, ArchiveError> {
        let record = self
            .document
            .entry(self.entry)
            .ok_or(ArchiveError::EntryNotFound(self.entry))?;
        let looked_at = |copy, found| Completed::LookedAt {
            entry: self.entry,
            copy,
            found,
        };
        let mut look = match self.handoff.as_ref() {
            Handoff::Look(look) => Some(look),
            _ => None,
        };
        if let Some(ahead) = look {
            let name = &record.name.display;
            match ahead.before_a_copy(&self.document.snapshot, self.entry, name, cancel)? {
                Some(Found::Program) => look = None,
                Some(found) => return Ok(looked_at(None, found)),
                None => {}
            }
            check_cancel(cancel)?;
        }
        let options = CopyOptions {
            origin: self.origin,
            decoder_memory: Some(self.document.decoder_memory()),
            ..CopyOptions::default()
        };
        let snapshot = &self.document.snapshot;
        let reserved = self.session.reserve();
        let prepared = Prepared::new(
            self.session,
            reserved,
            snapshot,
            self.entry,
            options,
            cancel,
        )?;
        check_cancel(cancel)?;
        if let Some(look) = look {
            match look.at(prepared.copy.path(), &record.name.display, cancel)? {
                Found::Program => {}
                // No app may have this copy, so there is nothing to choose.
                Found::Choice(_) if !prepared.marked => {
                    return Ok(looked_at(Some(prepared.copy), Found::Window));
                }
                found => return Ok(looked_at(Some(prepared.copy), found)),
            }
            check_cancel(cancel)?;
        }
        #[cfg(target_os = "macos")]
        if !self.confirm_decrypted
            && matches!(self.handoff.as_ref(), Handoff::Look(_))
            && super::macos_external_copy::protected(self.document, self.entry)
        {
            // Only a private probe has been made. On approval, recheck the
            // source and prepare the copy for the default app from scratch.
            return Ok(looked_at(None, Found::Program));
        }
        let mut copy = prepared.for_another_app()?;
        // Classification, verification and the download mark must all
        // succeed before asking. An internal archive open never gets here.
        if self.confirm_decrypted
            && copy.sensitivity() == arcforge_core::archive::temporary::Sensitivity::Sensitive
        {
            return Ok(looked_at(Some(copy), Found::Confirm(self.handoff.clone())));
        }
        let application = self.handoff.open_copy(&copy, cancel)?;
        copy.mark_handed_off();
        Ok(Completed::OpenedFile(copy, application))
    }
}

/// A copy in the session's private folder.
struct Prepared {
    copy: TemporaryCopy,
    /// The copy has the download mark of its archive, or the archive has
    /// none.
    marked: bool,
}

impl Prepared {
    /// Write the regular file `entry` at the path that `reserved` names. A
    /// file type that can run as a program is refused before anything is
    /// written.
    fn new(
        session: &Arc<Session>,
        reserved: Reserved,
        snapshot: &ArchiveSnapshot,
        entry: EntryId,
        options: CopyOptions,
        cancel: &CancellationToken,
    ) -> Result<Self, ArchiveError> {
        let (copy, mark) =
            session.copy_entry_in(reserved, snapshot, entry, options, cancel, refuse_programs)?;
        #[cfg(test)]
        let mark = lost_in_a_test(copy.path()).unwrap_or(mark);
        Ok(Self {
            copy,
            marked: mark != DownloadMarkOutcome::NotStored,
        })
    }

    /// Another app must not receive a file from a downloaded archive
    /// without the mark that makes the system check it.
    fn for_another_app(self) -> Result<TemporaryCopy, ArchiveError> {
        if self.marked {
            return Ok(self.copy);
        }
        // A copy that cannot be removed now goes when the session ends.
        let _ = self.copy.remove();
        Err(ArchiveError::Unsupported(
            "the temporary copy cannot keep the downloaded-from-the-internet mark. Extract the file instead".into(),
        ))
    }
}

/// Where [`prepare_in`] puts the copy, found without writing anything.
#[cfg(any(target_os = "macos", windows, target_os = "linux"))]
pub(super) fn planned(
    session: &Session,
    reserved: &Reserved,
    snapshot: &ArchiveSnapshot,
    entry: EntryId,
    options: CopyOptions,
    cancel: &CancellationToken,
) -> Result<std::path::PathBuf, ArchiveError> {
    session.planned_copy(reserved, snapshot, entry, options, cancel, refuse_programs)
}

/// Write the regular file `entry` for another app, at the path that
/// `reserved` names. A file type that can run as a program is refused, and
/// so is a copy that cannot keep the download mark of a downloaded archive.
pub(super) fn prepare_in(
    session: &Arc<Session>,
    reserved: Reserved,
    snapshot: &ArchiveSnapshot,
    entry: EntryId,
    options: CopyOptions,
    cancel: &CancellationToken,
) -> Result<TemporaryCopy, ArchiveError> {
    Prepared::new(session, reserved, snapshot, entry, options, cancel)?.for_another_app()
}

/// A test cannot take the marks from the temporary volume, and Linux has
/// none, so the name of a file says that its copy lost the mark.
#[cfg(test)]
fn lost_in_a_test(path: &Path) -> Option<DownloadMarkOutcome> {
    let name = path.file_name()?.to_str()?;
    name.starts_with("unmarked-")
        .then_some(DownloadMarkOutcome::NotStored)
}

fn refuse_programs(path: &Path) -> Result<(), ArchiveError> {
    if opens_as_program(path) {
        Err(ArchiveError::Unsupported(
            "this file type can run as a program or shortcut. Use the preview or extract the file explicitly".into(),
        ))
    } else {
        Ok(())
    }
}

pub(super) fn opens_as_program(path: &Path) -> bool {
    let extension = path
        .file_name()
        .and_then(|name| name.to_str())
        .and_then(|name| name.rsplit_once('.').map(|(_, extension)| extension))
        .unwrap_or_default()
        .to_ascii_lowercase();
    // These formats can start a program, interpreter, installer or shell action
    // through a file association. Extraction still supports their regular bytes.
    matches!(
        extension.as_str(),
        "app"
            | "application"
            | "appref-ms"
            | "bat"
            | "chm"
            | "cmd"
            | "com"
            | "command"
            | "cpl"
            | "desktop"
            | "diagcab"
            | "exe"
            | "gadget"
            | "hlp"
            | "hta"
            | "inetloc"
            | "jar"
            | "jnlp"
            | "js"
            | "jse"
            | "lnk"
            | "msc"
            | "msi"
            | "msp"
            | "pif"
            | "ps1"
            | "py"
            | "pyw"
            | "pyz"
            | "pyzw"
            | "reg"
            | "scf"
            | "scr"
            | "settingcontent-ms"
            | "sh"
            | "terminal"
            | "tool"
            | "url"
            | "vbe"
            | "vbs"
            | "webloc"
            | "website"
            | "ws"
            | "wsc"
            | "wsf"
            | "wsh"
            | "xbap"
            | "xll"
    )
}

pub(super) fn handoff(path: &Path) -> Result<(), ArchiveError> {
    dispatch(path.as_os_str()).map_err(|error| ArchiveError::Io(format!("default app: {error}")))
}

/// Open a file or a web page in its default application.
pub(super) fn open_location(target: &std::ffi::OsStr) -> std::io::Result<()> {
    dispatch(target)
}

/// A test never starts a program of the machine it runs on: what the system
/// would open is kept instead.
#[cfg(test)]
fn dispatch(path: &std::ffi::OsStr) -> std::io::Result<()> {
    let path = Path::new(path);
    let bytes = std::fs::read(path).unwrap_or_default();
    let name = path.file_name().unwrap_or_default().to_owned();
    SYSTEM_OPENED.lock().unwrap().push((name, bytes));
    Ok(())
}

#[cfg(test)]
static SYSTEM_OPENED: std::sync::Mutex<Vec<(std::ffi::OsString, Vec<u8>)>> =
    std::sync::Mutex::new(Vec::new());

/// The bytes of each file called `name` that the system was asked to open.
/// Tests run in parallel, so each uses a name of its own.
#[cfg(test)]
pub(super) fn system_opened(name: &str) -> Vec<Vec<u8>> {
    let opened = SYSTEM_OPENED.lock().unwrap();
    opened
        .iter()
        .filter(|(opened, _)| opened == name)
        .map(|(_, bytes)| bytes.clone())
        .collect()
}

#[cfg(all(target_os = "windows", not(test)))]
fn dispatch(path: &std::ffi::OsStr) -> std::io::Result<()> {
    open::that_detached(path)
}

#[cfg(not(any(target_os = "windows", test)))]
fn dispatch(path: &std::ffi::OsStr) -> std::io::Result<()> {
    use std::io;
    use std::process::{Command, Stdio};

    let launcher = if cfg!(target_os = "macos") {
        "/usr/bin/open"
    } else {
        "gio"
    };
    let mut command = Command::new(launcher);
    if !cfg!(target_os = "macos") {
        command.arg("open");
    }
    let status = command
        .arg("--")
        .arg(path)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .map_err(|error| io::Error::new(error.kind(), format!("{launcher}: {error}")))?;
    if status.success() {
        Ok(())
    } else {
        Err(io::Error::other(format!(
            "{launcher} returned {status}. Check the file association"
        )))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The Windows help viewer runs the scripts of a help file, and the
    /// others start a program or a script as well (#1001).
    #[test]
    fn file_types_that_run_code_are_not_opened_from_an_archive() {
        for name in [
            "Setup.EXE",
            "build.sh",
            "Manual.chm",
            "Old manual.hlp",
            "Launch.jnlp",
            "Fix.msp",
            "Tool.pyz",
            "Panel.settingcontent-ms",
            "Install.tool",
            "Addin.xll",
        ] {
            assert!(opens_as_program(Path::new(name)), "{name}");
            assert!(refuse_programs(Path::new(name)).is_err(), "{name}");
        }
        for name in [
            "chm",
            "Notes.txt",
            "Manual.chm.pdf",
            "Page.html",
            "Data.zip",
        ] {
            assert!(!opens_as_program(Path::new(name)), "{name}");
        }
    }
}
