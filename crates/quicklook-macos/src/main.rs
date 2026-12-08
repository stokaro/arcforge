//! The Quick Look extension executable. Quick Look starts it; it is not
//! meant to be run by hand.

#[cfg(target_os = "macos")]
fn main() {
    arcforge_quicklook_macos::run()
}

#[cfg(not(target_os = "macos"))]
fn main() {
    eprintln!("arcforge-quicklook is a macOS Quick Look extension; macOS starts it.");
    std::process::exit(1);
}
