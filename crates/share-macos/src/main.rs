//! The Share extension executable. The Share menu starts it; it is not
//! meant to be run by hand.

/// The build variant, as `arcforge_core::build_variant` records it in every
/// other executable: packaging reads it back and refuses an extension
/// compiled as another variant (`xtask/src/variant.rs`). The extension does
/// not link the core, so it records its own.
#[used]
static MARKER: &str = if cfg!(arcforge_variant = "app-store") {
    "arcforge-build-variant=app-store;"
} else if cfg!(arcforge_variant = "free") {
    "arcforge-build-variant=free;"
} else if cfg!(arcforge_variant = "unpacker-free") {
    "arcforge-build-variant=unpacker-free;"
} else {
    "arcforge-build-variant=full;"
};

#[cfg(target_os = "macos")]
fn main() {
    arcforge_share_macos::run()
}

#[cfg(not(target_os = "macos"))]
fn main() {
    eprintln!("arcforge-share is a macOS Share extension; macOS starts it.");
    std::process::exit(1);
}
