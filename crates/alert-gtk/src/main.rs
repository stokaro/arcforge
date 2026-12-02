//! ArcForge's alert on Linux desktops (#172).
//!
//! The ArcForge window is drawn by egui and loads no toolkit, so it cannot
//! show a GNOME dialog itself. This helper is a process of its own that
//! shows one libadwaita message dialog: the question as the heading, the
//! consequence as the body, the responses in the order given with the
//! suggested or destructive style, a default response for Enter and a close
//! response for Escape. The dialog is modal and transient for the ArcForge
//! window, by its X11 window ID or by the handle it exported with
//! xdg-foreign on Wayland, so the window manager keeps it on that window.
//!
//! It prints the chosen response's ID and exits with 0. Exit code 2 is a
//! malformed request and 3 means the dialog could not be shown at all (no
//! display, or GTK failed to start); the caller then asks another way.
//!
//! The file-type icon command uses GIO and the current GTK icon theme without
//! presenting a window. It writes one bounded premultiplied RGBA bitmap to stdout.

mod request;

#[cfg(target_os = "linux")]
mod dialog;
#[cfg(target_os = "linux")]
mod file_chooser;
#[cfg(target_os = "linux")]
mod file_icons;

use std::process::ExitCode;

/// The dialog could not be shown; nothing was asked.
const UNAVAILABLE: u8 = 3;

fn main() -> ExitCode {
    #[cfg(target_os = "linux")]
    {
        let mut args = std::env::args_os().skip(1);
        if args
            .next()
            .is_some_and(|argument| argument == "--file-chooser")
        {
            return file_chooser::run(args);
        }
    }

    let mut arguments = std::env::args().skip(1).peekable();
    if arguments
        .next_if(|argument| argument == "--file-type-icon")
        .is_some()
    {
        #[cfg(target_os = "linux")]
        return file_icons::run(arguments);
        #[cfg(not(target_os = "linux"))]
        return ExitCode::from(UNAVAILABLE);
    }
    let request = match request::parse(arguments) {
        Ok(request) => request,
        Err(error) => {
            eprintln!("arcforge-alert-gtk: {error}\n{}", request::USAGE);
            return ExitCode::from(2);
        }
    };
    show(&request)
}

#[cfg(target_os = "linux")]
fn show(request: &request::Request) -> ExitCode {
    match dialog::ask(request) {
        Ok(response) => {
            println!("{response}");
            ExitCode::SUCCESS
        }
        Err(error) => {
            eprintln!("arcforge-alert-gtk: {error}");
            ExitCode::from(UNAVAILABLE)
        }
    }
}

#[cfg(not(target_os = "linux"))]
fn show(_: &request::Request) -> ExitCode {
    eprintln!("arcforge-alert-gtk: this dialog exists only on Linux");
    ExitCode::from(UNAVAILABLE)
}
