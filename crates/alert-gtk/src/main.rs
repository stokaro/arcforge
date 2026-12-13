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
//! With `--field=LABEL` the dialog is an archive password prompt (#49): a
//! password entry under the body, and a second one with `--confirm=LABEL`
//! for a new password; `--retry=yes` marks the entry after a wrong
//! password. For any response but the close one the helper prints the
//! response ID and a line break, then the password and the confirmation,
//! each followed by a NUL byte, since a pasted password may hold a line
//! break. For the close response it prints only the ID and a line break.
//! `--remember=LABEL` adds a check button under the fields, active with
//! `--remember-checked=yes`; after the text the helper then prints `yes` or
//! `no` and a NUL byte. For a new password `--suggest=LABEL`, `--match=TEXT`
//! and `--mismatch=TEXT` add a line saying whether the fields agree and a
//! Suggest button, which fills both fields with the next passphrase ArcForge
//! wrote to standard input: each followed by a NUL byte, and the list by one
//! more. Passphrases never travel in arguments or the environment.
//! The text is written straight to standard output, a pipe to ArcForge,
//! and never to standard error; no password is ever passed in.
//!
//! The file-type icon command uses GIO and the current GTK icon theme without
//! presenting a window. It writes a symbolic flag followed by one bounded
//! premultiplied RGBA bitmap to stdout.

mod request;

#[cfg(target_os = "linux")]
mod extraction_progress;
#[cfg(any(target_os = "linux", test))]
mod progress_input;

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
        .next_if(|argument| argument == "--extraction-progress")
        .is_some()
    {
        #[cfg(target_os = "linux")]
        return match extraction_progress::run(arguments) {
            Ok(()) => ExitCode::SUCCESS,
            Err(error) => {
                eprintln!("arcforge-alert-gtk: {error}");
                ExitCode::from(UNAVAILABLE)
            }
        };
        #[cfg(not(target_os = "linux"))]
        return ExitCode::from(UNAVAILABLE);
    }
    let path_entry = arguments
        .next_if(|argument| argument == "--open-path")
        .is_some();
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
    if path_entry {
        return show_path(&request);
    }
    show(&request)
}

#[cfg(target_os = "linux")]
fn show(request: &request::Request) -> ExitCode {
    match dialog::ask(request) {
        Ok(answer) if request.password.is_some() => print_password(&answer),
        Ok(answer) => {
            println!("{}", answer.response);
            ExitCode::SUCCESS
        }
        Err(error) => {
            eprintln!("arcforge-alert-gtk: {error}");
            ExitCode::from(UNAVAILABLE)
        }
    }
}

/// Print a password prompt's answer through a duplicate of the output
/// descriptor, without Rust's line buffer, so no other copy of the text is
/// made in this process.
#[cfg(target_os = "linux")]
fn print_password(answer: &dialog::Answer) -> ExitCode {
    use std::io::Write as _;
    use std::os::fd::AsFd as _;

    let printed = std::io::stdout()
        .as_fd()
        .try_clone_to_owned()
        .map(std::fs::File::from)
        .and_then(|mut output| {
            output.write_all(answer.response.as_bytes())?;
            output.write_all(b"\n")?;
            for secret in &answer.secrets {
                output.write_all(secret.as_bytes())?;
                output.write_all(b"\0")?;
            }
            // With the text, whether the remember check button was active.
            if !answer.secrets.is_empty()
                && let Some(remember) = answer.remember
            {
                output.write_all(if remember { b"yes\0" } else { b"no\0" })?;
            }
            Ok(())
        });
    match printed {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("arcforge-alert-gtk: could not print the answer: {error}");
            ExitCode::FAILURE
        }
    }
}

#[cfg(not(target_os = "linux"))]
fn show(_: &request::Request) -> ExitCode {
    eprintln!("arcforge-alert-gtk: this dialog exists only on Linux");
    ExitCode::from(UNAVAILABLE)
}

#[cfg(target_os = "linux")]
fn show_path(request: &request::Request) -> ExitCode {
    use std::io::{BufRead, Read};

    if !request.dismiss_on_stdin_eof
        || request.password.is_some()
        || request.default.as_deref() != Some("action-0")
        || request.close == "action-0"
    {
        return ExitCode::from(2);
    }

    // The owner sends the UTF-8 draft and a NUL. The same pipe remains open
    // for the lifetime of the dialog, so losing the owner closes the prompt.
    let mut draft = Vec::new();
    if std::io::stdin()
        .lock()
        .take(u64::from(dialog::MAX_PATH_CHARS) * 4 + 1)
        .read_until(0, &mut draft)
        .is_err()
        || draft.pop() != Some(0)
    {
        return ExitCode::from(2);
    }
    let Ok(draft) = String::from_utf8(draft) else {
        return ExitCode::from(2);
    };
    if draft.chars().count() > dialog::MAX_PATH_CHARS as usize {
        return ExitCode::from(2);
    }
    match dialog::ask_path(request, &draft) {
        Ok((accepted, edited)) => {
            let action = if accepted { "open" } else { "cancel" };
            match edited {
                None => println!("{action}"),
                Some(path) => print!("{action}-edited\n{path}"),
            }
            ExitCode::SUCCESS
        }
        Err(error) => {
            eprintln!("arcforge-alert-gtk: {error}");
            ExitCode::from(UNAVAILABLE)
        }
    }
}

#[cfg(not(target_os = "linux"))]
fn show_path(_: &request::Request) -> ExitCode {
    ExitCode::from(UNAVAILABLE)
}
