//! Private preview files for macOS Quick Look.

use std::io::{self, BufWriter, Write as _};
use std::os::unix::fs::OpenOptionsExt as _;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver};

use arcforge_core::archive::temporary::{PrivateFolder, Sensitivity, Session, process_session};
use arcforge_core::archive::{ArchiveEntry, ArchiveProperties, EntryKind, VerifiedPdfFile};
use image::ImageEncoder as _;

const PREVIEW_NAME: &str = "Preview.png";
static ENCODER_BUSY: AtomicBool = AtomicBool::new(false);

#[derive(Default)]
pub(super) enum Phase {
    #[default]
    Deciding,
    Encoding(Receiver<Option<QuickLookFile>>),
    Ready {
        file: Arc<QuickLookFile>,
        focus: bool,
        pdf: bool,
    },
    ArcForge,
}

/// Keeps the worker's file alive while the system is showing it.
/// Closing the last lease wakes the worker to remove the private folder.
pub struct QuickLookFile {
    path: PathBuf,
    title: String,
    _lease: mpsc::Sender<()>,
}

/// A request for the native shell to show or focus an item.
pub struct QuickLookPresentation<'a> {
    pub file: &'a Arc<QuickLookFile>,
    pub anchor: Option<egui::Rect>,
    pub focus: bool,
    pub from_preview_window: bool,
}

impl QuickLookFile {
    pub(super) fn verified_pdf(file: VerifiedPdfFile, title: String) -> io::Result<Self> {
        let path = file.path().to_owned();
        let (lease, released) = mpsc::channel();
        // Last lease release can happen in AppKit. Remove the file off-thread.
        std::thread::Builder::new()
            .name("arcforge-quick-look-pdf".into())
            .spawn(move || {
                let _ = released.recv();
                drop(file);
            })?;
        Ok(Self {
            path,
            title,
            _lease: lease,
        })
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    pub fn title(&self) -> &str {
        &self.title
    }
}

pub(super) fn eligible(
    properties: &ArchiveProperties,
    entry: &ArchiveEntry,
    source: &Path,
) -> bool {
    matches!(properties.format.as_str(), "zip" | "zip64")
        && !arcforge_core::archive::temporary::in_recovery_root(source)
        && properties.header_encrypted == Some(false)
        && entry.kind == EntryKind::File
        && !entry.encrypted
}

pub(super) fn start(
    context: &egui::Context,
    image: Arc<egui::ColorImage>,
    title: String,
) -> Option<Receiver<Option<QuickLookFile>>> {
    if ENCODER_BUSY.swap(true, Ordering::Acquire) {
        return None;
    }
    struct EncoderSlot;
    impl Drop for EncoderSlot {
        fn drop(&mut self) {
            ENCODER_BUSY.store(false, Ordering::Release);
        }
    }

    let slot = EncoderSlot;
    let (send, receive) = mpsc::sync_channel(1);
    let context = context.clone();
    std::thread::Builder::new()
        .name("arcforge-quick-look-image".into())
        .spawn(move || {
            let _slot = slot;
            let folder = process_session()
                .ok()
                .and_then(|session| encode(&session, &image).ok());
            drop(image);

            if let Some(folder) = folder {
                let (lease, released) = mpsc::channel();
                let file = QuickLookFile {
                    path: folder.path().join(PREVIEW_NAME),
                    title,
                    _lease: lease,
                };
                if send.send(Some(file)).is_ok() {
                    context.request_repaint_of(egui::ViewportId::ROOT);
                    let _ = released.recv();
                }
            } else {
                let _ = send.send(None);
                context.request_repaint_of(egui::ViewportId::ROOT);
            }
        })
        .ok()?;
    Some(receive)
}

fn encode(session: &Arc<Session>, image: &egui::ColorImage) -> io::Result<PrivateFolder> {
    let [width, height] = image.size.map(|side| side as u32);
    let folder = session.private_folder("quick-look", Sensitivity::Ordinary)?;
    let path = folder.path().join(PREVIEW_NAME);
    let file = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o400)
        .open(&path)?;
    let mut output = BufWriter::new(file);
    let pixels: Vec<_> = image
        .pixels
        .iter()
        .flat_map(egui::Color32::to_srgba_unmultiplied)
        .collect();
    image::codecs::png::PngEncoder::new(&mut output)
        .write_image(&pixels, width, height, image::ExtendedColorType::Rgba8)
        .map_err(io::Error::other)?;
    output.flush()?;
    Ok(folder)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::PermissionsExt as _;

    #[test]
    fn quick_look_projects_pixels_to_a_private_png_with_a_fixed_name() {
        let temp = tempfile::tempdir().unwrap();
        let session = Session::start(&temp.path().join("session")).unwrap();
        let raster = egui::ColorImage::filled([3, 2], egui::Color32::from_rgb(6, 90, 190));
        let preview = encode(&session, &raster).unwrap();
        let path = preview.path().join(PREVIEW_NAME);

        assert!(path.starts_with(session.path()));
        assert_eq!(path.file_name().unwrap(), PREVIEW_NAME);
        assert_eq!(path.metadata().unwrap().permissions().mode() & 0o777, 0o400);
        let pixels = image::open(&path).unwrap().into_rgba8();
        assert_eq!(pixels.dimensions(), (3, 2));
        assert_eq!(pixels.get_pixel(2, 1).0, [6, 90, 190, 255]);
        drop(preview);
        assert!(!path.exists());
    }
}
