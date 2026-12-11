//! Which variant of the desktop app this is, chosen when it is compiled.
//!
//! `cargo xtask package --variant app-store` compiles the workspace with
//! `--cfg arcforge_variant="app-store"`; a build without that cfg is the full
//! one. The four variants, and why they are a compiler cfg and not a Cargo
//! feature, are in docs/decisions/build-variants.md.

#[cfg(all(arcforge_variant = "app-store", not(target_os = "macos")))]
compile_error!("the App Store variant exists only for macOS");
// Without this, code for a planned variant would be the full app under
// another name.
#[cfg(any(arcforge_variant = "free", arcforge_variant = "unpacker-free"))]
compile_error!("this variant is planned, see docs/decisions/build-variants.md");

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum BuildVariant {
    /// Everything: local builds, Windows, Linux and the paid direct download
    /// for macOS.
    Full,
    /// The sandboxed Mac App Store application.
    AppStore,
}

impl BuildVariant {
    pub const CURRENT: Self = if cfg!(arcforge_variant = "app-store") {
        Self::AppStore
    } else {
        Self::Full
    };
}

/// Packaging reads this text back from every macOS executable and refuses
/// one that was compiled as another variant (`xtask/src/variant.rs`).
#[used]
static MARKER: &str = if cfg!(arcforge_variant = "app-store") {
    "arcforge-build-variant=app-store;"
} else {
    "arcforge-build-variant=full;"
};

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_marker_names_the_compiled_variant() {
        let name = match BuildVariant::CURRENT {
            BuildVariant::Full => "full",
            BuildVariant::AppStore => "app-store",
        };
        assert_eq!(MARKER, format!("arcforge-build-variant={name};"));
    }
}
