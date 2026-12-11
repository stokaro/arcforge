//! ArcForge's Quick Look preview extension: a read-only archive outline.
//!
//! The portable modules load the shared core preview model and decide what
//! the view shows; they build and test on every platform. The private
//! `macos` module is the AppKit view controller that Quick Look hosts. See
//! README.md for the extension contract and the audited unsafe boundary.

pub mod columns;
pub mod load;
pub mod outline;
pub mod text;

#[cfg(target_os = "macos")]
#[allow(unsafe_code)]
mod macos;

/// Register the principal class and hand the process to the extension host.
///
/// Quick Look starts the extension executable; `NSExtensionMain` sets up the
/// connection to the host and runs the main run loop. It does not return.
#[cfg(target_os = "macos")]
pub fn run() -> ! {
    macos::run()
}

/// Client-area frames of the real controller for evidence; see
/// `examples/render_scenes.rs`. The packaged extension is built without
/// the `render-scenes` feature and has none of it.
#[cfg(all(target_os = "macos", feature = "render-scenes"))]
#[doc(hidden)]
pub use macos::render::{RenderReport, RenderScene, render_scene};

#[cfg(test)]
mod corpus_tests;

#[cfg(test)]
mod test_fixture {
    use std::io::Write;

    use arcforge_core::archive::{ArchivePreviewModel, PreviewRequests};

    /// The original native-preview fixture from scripts/generate_preview_fixture.py.
    pub fn fixture_bytes() -> Vec<u8> {
        let hex: String = include_str!(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../tests/fixtures/native-preview.hex"
        ))
        .split_whitespace()
        .collect();
        hex.as_bytes()
            .chunks(2)
            .map(|pair| u8::from_str_radix(std::str::from_utf8(pair).unwrap(), 16).unwrap())
            .collect()
    }

    pub fn preview_fixture() -> ArchivePreviewModel {
        let mut file = tempfile::Builder::new().suffix(".zip").tempfile().unwrap();
        file.write_all(&fixture_bytes()).unwrap();
        file.flush().unwrap();
        let outcome = crate::load::load(file.path().to_owned(), &PreviewRequests::new().begin());
        assert_eq!(outcome.diagnostic, None);
        outcome.model
    }
}
