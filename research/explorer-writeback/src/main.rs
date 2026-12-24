//! A writable Cloud Files folder that reports what programs do in it.
//!
//!     probe ROOT SOURCE
//!
//! Every file of SOURCE appears in ROOT as a placeholder and gets its bytes
//! from SOURCE when a program reads it. Commands come on stdin, one for each
//! line, and each answer is one line of JSON on stdout. scenarios.py drives it.

#[cfg(windows)]
mod folder;

#[cfg(windows)]
fn main() {
    let mut args = std::env::args_os().skip(1);
    let (Some(root), Some(source)) = (args.next(), args.next()) else {
        eprintln!("probe ROOT SOURCE");
        std::process::exit(2);
    };
    folder::run(root.into(), source.into());
}

#[cfg(not(windows))]
fn main() {
    eprintln!("The probe needs Windows.");
    std::process::exit(2);
}
