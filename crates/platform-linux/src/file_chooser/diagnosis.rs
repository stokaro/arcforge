//! Why no file chooser could be shown, in words that name the part that
//! failed and what to install. The portal and the GTK helper fail in a few
//! known ways: no session bus, no portal, a portal without a FileChooser
//! backend, a missing helper or a missing GTK 4 or libadwaita library. Any
//! other failure keeps its own text.

use std::{io, process::ExitStatus};

use zbus::DBusError;

/// The file chooser backends a portal can use, for the setup advice.
const BACKENDS: &str = "xdg-desktop-portal-gnome or xdg-desktop-portal-gtk, \
    or xdg-desktop-portal-kde on Plasma";

/// Why the desktop portal could not show a chooser.
#[derive(Debug, PartialEq, Eq)]
pub(super) enum PortalFailure {
    /// There is no session bus to reach the portal on.
    NoSessionBus,
    /// Nothing provides `org.freedesktop.portal.Desktop`.
    NotInstalled,
    /// The portal runs, but no backend implements its FileChooser.
    NoFileChooser,
    /// The portal did not answer in time.
    NoAnswer,
    Other(String),
}

impl PortalFailure {
    pub(super) fn of(error: &ashpd::Error) -> Self {
        let zbus = match error {
            ashpd::Error::PortalNotFound(_) => return Self::NoFileChooser,
            ashpd::Error::Zbus(error) => error,
            ashpd::Error::Portal(ashpd::PortalError::ZBus(error)) => error,
            other => return Self::Other(other.to_string()),
        };
        match zbus {
            zbus::Error::Address(_) | zbus::Error::Connection(..) | zbus::Error::InputOutput(_) => {
                return Self::NoSessionBus;
            }
            zbus::Error::InterfaceNotFound => return Self::NoFileChooser,
            _ => {}
        }
        let name = match zbus {
            zbus::Error::MethodError(name, ..) => name.as_str().to_owned(),
            zbus::Error::FDO(error) => error.name().as_str().to_owned(),
            _ => String::new(),
        };
        match name.strip_prefix("org.freedesktop.DBus.Error.") {
            Some("ServiceUnknown" | "NameHasNoOwner") => Self::NotInstalled,
            Some("UnknownInterface" | "UnknownMethod" | "UnknownObject") => Self::NoFileChooser,
            Some("NoReply" | "Timeout" | "TimedOut") => Self::NoAnswer,
            _ => Self::Other(error.to_string()),
        }
    }

    fn problem(&self) -> String {
        match self {
            Self::NoSessionBus => {
                "No D-Bus session bus is running, so the desktop file chooser portal cannot be reached."
                    .into()
            }
            Self::NotInstalled => "No desktop portal (xdg-desktop-portal) is installed.".into(),
            Self::NoFileChooser => "The desktop portal has no file chooser backend.".into(),
            Self::NoAnswer => "The desktop portal did not answer.".into(),
            Self::Other(detail) => format!("The desktop portal failed: {}", sentence(detail)),
        }
    }

    fn fix(&self) -> Option<String> {
        match self {
            Self::NoSessionBus => Some("start ArcForge from a desktop session".into()),
            Self::NotInstalled => Some(format!(
                "install xdg-desktop-portal with a file chooser backend: {BACKENDS}"
            )),
            Self::NoFileChooser => Some(format!("install a file chooser backend: {BACKENDS}")),
            Self::NoAnswer => Some("restart the xdg-desktop-portal service or log in again".into()),
            Self::Other(_) => None,
        }
    }
}

/// Why the bundled GTK helper could not show a chooser.
#[derive(Debug, PartialEq, Eq)]
pub(super) enum HelperFailure {
    /// The helper is not installed beside ArcForge.
    Missing,
    /// The helper is there but cannot be run.
    NotExecutable,
    /// The dynamic loader could not find this library.
    MissingLibrary(String),
    /// GTK could not start, which without a display is the usual cause.
    NoDisplay,
    /// The helper could not be started for another reason.
    Start(String),
    /// The helper ended with this status and last line of diagnostics.
    Stopped(String, String),
    /// The helper answered with something ArcForge cannot read.
    Answer(String),
}

impl HelperFailure {
    pub(super) fn of_start(error: &io::Error) -> Self {
        match error.kind() {
            io::ErrorKind::NotFound => Self::Missing,
            io::ErrorKind::PermissionDenied => Self::NotExecutable,
            _ => Self::Start(error.to_string()),
        }
    }

    pub(super) fn of_exit(status: ExitStatus, stderr: &[u8]) -> Self {
        let stderr = String::from_utf8_lossy(stderr);
        // glibc's loader: "<program>: error while loading shared libraries:
        // libgtk-4.so.1: cannot open shared object file: ..."
        if let Some(rest) = stderr
            .split("error while loading shared libraries: ")
            .nth(1)
        {
            let library = rest.split(':').next().unwrap_or_default().trim();
            return Self::MissingLibrary(library.to_owned());
        }
        // The helper reports a failed gtk::init as "GTK could not start";
        // GTK itself may also warn that it cannot open the display.
        if stderr.lines().any(|line| {
            let line = line.to_ascii_lowercase();
            line.contains("gtk could not start")
                || line.contains("cannot open display")
                || line.contains("failed to open display")
        }) {
            return Self::NoDisplay;
        }
        let detail = stderr.lines().rev().find(|line| !line.trim().is_empty());
        Self::Stopped(
            status.to_string(),
            detail.unwrap_or_default().trim().to_owned(),
        )
    }

    fn problem(&self) -> String {
        match self {
            Self::Missing => "The bundled GTK file chooser, arcforge-alert-gtk, is missing.".into(),
            Self::NotExecutable => {
                "The bundled GTK file chooser, arcforge-alert-gtk, cannot be run.".into()
            }
            Self::MissingLibrary(library) => {
                format!("The GTK file chooser cannot start because {library} is not installed.")
            }
            Self::NoDisplay => {
                "The GTK file chooser could not start GTK, which needs a graphical desktop session."
                    .into()
            }
            Self::Start(detail) => {
                format!("The GTK file chooser could not start: {}", sentence(detail))
            }
            Self::Stopped(status, detail) if detail.is_empty() => {
                format!("The GTK file chooser stopped with {status}.")
            }
            Self::Stopped(status, detail) => {
                format!(
                    "The GTK file chooser stopped with {status}: {}",
                    sentence(detail)
                )
            }
            Self::Answer(detail) => sentence(detail),
        }
    }

    fn fix(&self) -> Option<String> {
        match self {
            Self::Missing | Self::NotExecutable => Some("reinstall ArcForge".into()),
            Self::MissingLibrary(_) => Some(
                "install GTK 4 and libadwaita (libgtk-4-1 and libadwaita-1-0 on Debian and Ubuntu, \
                 gtk4 and libadwaita on Fedora and Arch)"
                    .into(),
            ),
            Self::NoDisplay | Self::Start(_) | Self::Stopped(..) | Self::Answer(_) => None,
        }
    }
}

/// One report for a request that neither route could serve: what failed on
/// each route, then what would make either one work.
pub(super) fn unavailable(portal: &PortalFailure, helper: &HelperFailure) -> String {
    let mut report = format!("{} {}", portal.problem(), helper.problem());
    let fixes: Vec<String> = [helper.fix(), portal.fix()].into_iter().flatten().collect();
    if !fixes.is_empty() {
        report.push_str(" To fix this, ");
        report.push_str(&fixes.join(", or "));
        report.push('.');
    }
    report
}

/// A detail as a sentence that ends in a period.
fn sentence(detail: &str) -> String {
    let detail = detail.trim();
    if detail.ends_with(['.', '!', '?']) {
        detail.to_owned()
    } else {
        format!("{detail}.")
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::process::ExitStatusExt;

    fn method_error(name: &str) -> ashpd::Error {
        let message = zbus::message::Message::method_call("/", "Ping")
            .unwrap()
            .build(&())
            .unwrap();
        ashpd::Error::Zbus(zbus::Error::MethodError(
            name.try_into().unwrap(),
            Some("details".into()),
            message,
        ))
    }

    #[test]
    fn portal_failures_name_the_missing_part() {
        let no_bus = ashpd::Error::Zbus(zbus::Error::Address("no session bus".into()));
        assert_eq!(PortalFailure::of(&no_bus), PortalFailure::NoSessionBus);
        let refused = ashpd::Error::Zbus(zbus::Error::InputOutput(
            io::Error::from(io::ErrorKind::NotFound).into(),
        ));
        assert_eq!(PortalFailure::of(&refused), PortalFailure::NoSessionBus);
        for name in [
            "org.freedesktop.DBus.Error.ServiceUnknown",
            "org.freedesktop.DBus.Error.NameHasNoOwner",
        ] {
            assert_eq!(
                PortalFailure::of(&method_error(name)),
                PortalFailure::NotInstalled
            );
        }
        let unknown = zbus::fdo::Error::ServiceUnknown("no portal".into());
        assert_eq!(
            PortalFailure::of(&ashpd::Error::Zbus(zbus::Error::FDO(Box::new(unknown)))),
            PortalFailure::NotInstalled
        );
        let missing =
            ashpd::Error::PortalNotFound("org.freedesktop.portal.FileChooser".try_into().unwrap());
        assert_eq!(PortalFailure::of(&missing), PortalFailure::NoFileChooser);
        assert_eq!(
            PortalFailure::of(&method_error("org.freedesktop.DBus.Error.UnknownMethod")),
            PortalFailure::NoFileChooser
        );
        assert_eq!(
            PortalFailure::of(&method_error("org.freedesktop.DBus.Error.NoReply")),
            PortalFailure::NoAnswer
        );
        assert!(matches!(
            PortalFailure::of(&method_error("org.freedesktop.portal.Error.NotAllowed")),
            PortalFailure::Other(detail) if detail.contains("NotAllowed")
        ));
        assert!(matches!(
            PortalFailure::of(&ashpd::Error::NoResponse),
            PortalFailure::Other(_)
        ));
    }

    #[test]
    fn helper_failures_name_the_missing_part() {
        assert_eq!(
            HelperFailure::of_start(&io::Error::from(io::ErrorKind::NotFound)),
            HelperFailure::Missing
        );
        assert_eq!(
            HelperFailure::of_start(&io::Error::from(io::ErrorKind::PermissionDenied)),
            HelperFailure::NotExecutable
        );
        let loader = b"/opt/arcforge/arcforge-alert-gtk: error while loading shared libraries: \
            libadwaita-1.so.0: cannot open shared object file: No such file or directory\n";
        // The loader's own exit status.
        let failed = ExitStatus::from_raw(127 << 8);
        assert_eq!(
            HelperFailure::of_exit(failed, loader),
            HelperFailure::MissingLibrary("libadwaita-1.so.0".into())
        );
        assert_eq!(
            HelperFailure::of_exit(
                failed,
                b"\n(arcforge-alert-gtk:42): Gtk-WARNING **: cannot open display: :9\n"
            ),
            HelperFailure::NoDisplay
        );
        // The bundled helper's own report when gtk::init fails.
        assert_eq!(
            HelperFailure::of_exit(
                ExitStatus::from_raw(3 << 8),
                b"arcforge-alert-gtk: GTK could not start: Failed to initialize GTK\n"
            ),
            HelperFailure::NoDisplay
        );
        assert_eq!(
            HelperFailure::of_exit(failed, b"first\nlast line\n\n"),
            HelperFailure::Stopped(failed.to_string(), "last line".into())
        );
    }

    #[test]
    fn the_report_says_what_failed_and_what_to_install() {
        assert_eq!(
            unavailable(&PortalFailure::NoSessionBus, &HelperFailure::Missing),
            "No D-Bus session bus is running, so the desktop file chooser portal cannot be \
             reached. The bundled GTK file chooser, arcforge-alert-gtk, is missing. To fix \
             this, reinstall ArcForge, or start ArcForge from a desktop session."
        );
        assert_eq!(
            unavailable(
                &PortalFailure::NoFileChooser,
                &HelperFailure::MissingLibrary("libgtk-4.so.1".into())
            ),
            "The desktop portal has no file chooser backend. The GTK file chooser cannot start \
             because libgtk-4.so.1 is not installed. To fix this, install GTK 4 and libadwaita \
             (libgtk-4-1 and libadwaita-1-0 on Debian and Ubuntu, gtk4 and libadwaita on Fedora \
             and Arch), or install a file chooser backend: xdg-desktop-portal-gnome or \
             xdg-desktop-portal-gtk, or xdg-desktop-portal-kde on Plasma."
        );
        // Without a known fix the report keeps both details and adds no advice.
        assert_eq!(
            unavailable(
                &PortalFailure::Other("Portal request failed".into()),
                &HelperFailure::Answer("The GTK chooser returned an incomplete path.".into())
            ),
            "The desktop portal failed: Portal request failed. The GTK chooser returned an \
             incomplete path."
        );
    }
}
