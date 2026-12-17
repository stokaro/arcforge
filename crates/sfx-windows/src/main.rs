//! The self-extracting program. See the library for what it does.

use std::io::{self, BufRead, IsTerminal, Write};
use std::path::PathBuf;
use std::process::ExitCode;

use arcforge_sfx::command::{self, Request};

fn main() -> ExitCode {
    let program = std::env::current_exe().unwrap_or_else(|_| PathBuf::from("arcforge-sfx.exe"));
    let stem = program
        .file_stem()
        .map(|stem| stem.to_string_lossy().into_owned())
        .unwrap_or_else(|| "arcforge-sfx".into());
    let mut out = io::stdout().lock();
    let (code, wait) = match command::parse(std::env::args_os().skip(1)) {
        Err(message) => {
            eprintln!("{stem}: {message}");
            eprint!("{}", command::usage(&stem));
            (2, false)
        }
        Ok(Request::Help) => {
            let _ = write!(out, "{}", command::usage(&stem));
            (0, false)
        }
        Ok(Request::Licenses) => {
            let _ = write!(out, "{}", arcforge_sfx::LICENSES);
            (0, false)
        }
        Ok(Request::Run { action, yes }) => {
            let code = match arcforge_sfx::run(&program, &stem, &action, &mut out) {
                Ok(_) => 0,
                Err(failure) => {
                    eprintln!("{stem}: {}", failure.message());
                    failure.exit_code()
                }
            };
            (code, !yes)
        }
    };
    let _ = out.flush();
    drop(out);
    // A window Explorer opened for the program closes when it ends; keep
    // the result on screen until the user has read it.
    if wait && io::stdin().is_terminal() {
        print!("Press Enter to close.");
        let _ = io::stdout().flush();
        let _ = io::stdin().lock().read_line(&mut String::new());
    }
    ExitCode::from(code)
}
