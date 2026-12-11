//! Which of the four variants of the desktop app this is, chosen when it is
//! compiled.
//!
//! `cargo xtask package --variant app-store` compiles the workspace with
//! `--cfg arcforge_variant="app-store"`; a build without that cfg is the full
//! one. docs/decisions/build-variants.md has the variants and why they are a
//! compiler cfg and not a Cargo feature.

#[cfg(all(arcforge_variant = "app-store", not(target_os = "macos")))]
compile_error!("the App Store variant exists only for macOS");
// What these two leave out is not implemented, so each would be the full app
// under another name.
#[cfg(arcforge_variant = "free")]
compile_error!("the free variant is https://github.com/stokaro/arcforge/issues/784");
#[cfg(arcforge_variant = "unpacker-free")]
compile_error!("the unpacker-free variant is https://github.com/stokaro/arcforge/issues/643");

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum BuildVariant {
    /// Everything: local builds, Windows, Linux and the paid direct download
    /// for macOS.
    Full,
    /// The macOS build on GitHub.
    Free,
    /// The sandboxed Mac App Store application, paid.
    AppStore,
    /// ArcForge Unpacker Free, also in the Mac App Store.
    UnpackerFree,
}

impl BuildVariant {
    pub const CURRENT: Self = if cfg!(arcforge_variant = "app-store") {
        Self::AppStore
    } else if cfg!(arcforge_variant = "free") {
        Self::Free
    } else if cfg!(arcforge_variant = "unpacker-free") {
        Self::UnpackerFree
    } else {
        Self::Full
    };

    /// Whether macOS runs it in the App Sandbox: it has the files and
    /// folders the user names, and not the ones around them.
    pub const fn is_sandboxed(self) -> bool {
        matches!(self, Self::AppStore | Self::UnpackerFree)
    }

    /// Whether a preset may run programs after an archive operation. The App
    /// Sandbox refuses programs the user installed.
    pub const fn runs_programs(self) -> bool {
        !self.is_sandboxed()
    }

    /// The edition as a report names it, `None` for the full one. What an
    /// edition leaves out must not be taken for a bug.
    pub const fn edition(self) -> Option<&'static str> {
        match self {
            Self::Full => None,
            Self::Free => Some("Free"),
            Self::AppStore => Some("Mac App Store"),
            Self::UnpackerFree => Some("Unpacker Free"),
        }
    }
}

/// Packaging reads this text back from every macOS executable and refuses
/// one that was compiled as another variant (`xtask/src/variant.rs`).
#[used]
static MARKER: &str = match BuildVariant::CURRENT {
    BuildVariant::Full => "arcforge-build-variant=full;",
    BuildVariant::Free => "arcforge-build-variant=free;",
    BuildVariant::AppStore => "arcforge-build-variant=app-store;",
    BuildVariant::UnpackerFree => "arcforge-build-variant=unpacker-free;",
};

#[cfg(test)]
mod tests {
    use super::*;

    /// `cargo xtask test --variant app-store` runs this in that variant.
    #[test]
    fn the_marker_names_the_variant_that_was_compiled() {
        let name = if cfg!(arcforge_variant = "app-store") {
            "app-store"
        } else {
            "full"
        };
        assert_eq!(MARKER, format!("arcforge-build-variant={name};"));
        assert_eq!(BuildVariant::CURRENT.edition().is_none(), name == "full");
    }
}
