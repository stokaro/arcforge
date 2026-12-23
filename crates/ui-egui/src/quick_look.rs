//! Private read-only files for macOS Quick Look.

use std::io::{self, BufWriter, Write as _};
use std::os::unix::fs::OpenOptionsExt as _;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver};

use arcforge_core::archive::temporary::{PrivateFolder, Sensitivity, Session, process_session};
use arcforge_core::archive::{
    ArchiveEntry, ArchiveProperties, CancellationToken, EntryKind, VerifiedPdfFile,
};
use image::ImageEncoder as _;

const IMAGE_NAME: &str = "Preview.png";
const PDF_NAME: &str = "Preview.pdf";
const RICH_TEXT_NAME: &str = "Preview.rtf";
static IMAGE_ENCODER_BUSY: AtomicBool = AtomicBool::new(false);
static PDF_WRITER_BUSY: AtomicBool = AtomicBool::new(false);
static RICH_TEXT_WRITER_BUSY: AtomicBool = AtomicBool::new(false);

#[derive(Default)]
pub(super) enum Phase {
    #[default]
    Deciding,
    Preparing(Preparation),
    Ready {
        file: Arc<QuickLookFile>,
        focus: bool,
        pdf: bool,
    },
    ArcForge,
}

pub(super) struct Preparation {
    pub(super) result: Receiver<Option<QuickLookFile>>,
    cancel: CancellationToken,
}

impl Drop for Preparation {
    fn drop(&mut self) {
        self.cancel.cancel();
    }
}

pub(super) enum Content {
    Image(Arc<egui::ColorImage>),
    Pdf {
        bytes: Arc<Vec<u8>>,
        allows_preview: fn(&Path, usize) -> bool,
    },
    RichText(Arc<Vec<u8>>),
}

/// Keeps the worker's file alive while the system is showing it.
/// Closing the last lease wakes the worker to remove the private folder.
pub struct QuickLookFile {
    path: PathBuf,
    title: String,
    browse_images: bool,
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
            browse_images: false,
            _lease: lease,
        })
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    pub fn title(&self) -> &str {
        &self.title
    }

    pub fn browse_images(&self) -> bool {
        self.browse_images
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

pub(super) fn recognizes_rich_text(name: &str, bytes: &[u8]) -> bool {
    Path::new(name)
        .extension()
        .is_some_and(|extension| extension.eq_ignore_ascii_case("rtf"))
        && bytes
            .strip_prefix(b"{\\rtf1")
            .and_then(|tail| tail.first())
            .is_some_and(|next| !next.is_ascii_digit())
        && bytes.trim_ascii_end().ends_with(b"}")
}

pub(super) enum StartError {
    Busy,
    Unavailable,
}

pub(super) fn start(
    context: &egui::Context,
    content: Content,
    title: String,
) -> Result<Preparation, StartError> {
    let browse_images = matches!(content, Content::Image(_));
    let (name, busy) = match &content {
        Content::Image(_) => (IMAGE_NAME, &IMAGE_ENCODER_BUSY),
        Content::Pdf { .. } => (PDF_NAME, &PDF_WRITER_BUSY),
        Content::RichText(_) => (RICH_TEXT_NAME, &RICH_TEXT_WRITER_BUSY),
    };
    if busy.swap(true, Ordering::Acquire) {
        return Err(StartError::Busy);
    }
    struct WorkerSlot(&'static AtomicBool);
    impl Drop for WorkerSlot {
        fn drop(&mut self) {
            self.0.store(false, Ordering::Release);
        }
    }

    let slot = WorkerSlot(busy);
    let cancel = CancellationToken::new();
    let writing = cancel.clone();
    let (send, receive) = mpsc::sync_channel(1);
    let context = context.clone();
    std::thread::Builder::new()
        .name("arcforge-quick-look".into())
        .spawn(move || {
            let folder = process_session()
                .ok()
                .and_then(|session| prepare_file(&session, content, name, &writing).ok());
            drop(slot);

            if let Some(folder) = folder.filter(|_| !writing.is_cancelled()) {
                let (lease, released) = mpsc::channel();
                let file = QuickLookFile {
                    path: folder.path().join(name),
                    title,
                    browse_images,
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
        .map_err(|_| StartError::Unavailable)?;
    Ok(Preparation {
        result: receive,
        cancel,
    })
}

fn prepare_file(
    session: &Arc<Session>,
    content: Content,
    name: &str,
    cancel: &CancellationToken,
) -> io::Result<PrivateFolder> {
    check_cancel(cancel)?;
    let folder = session.private_folder("quick-look", Sensitivity::Ordinary)?;
    let path = folder.path().join(name);
    let mut file = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o400)
        .open(&path)?;
    match content {
        Content::Image(image) => encode_image(file, &image)?,
        Content::Pdf {
            bytes,
            allows_preview,
        } => {
            write_original(&mut file, &bytes, cancel)?;
            drop(file);
            check_cancel(cancel)?;
            if !allows_preview(&path, hayro::hayro_syntax::page::MAX_PREVIEW_PAGE_COUNT) {
                return Err(io::Error::from(io::ErrorKind::InvalidData));
            }
        }
        Content::RichText(bytes) => write_original(&mut file, &bytes, cancel)?,
    }
    check_cancel(cancel)?;
    Ok(folder)
}

fn write_original(
    file: &mut std::fs::File,
    bytes: &[u8],
    cancel: &CancellationToken,
) -> io::Result<()> {
    for chunk in bytes.chunks(64 * 1024) {
        check_cancel(cancel)?;
        file.write_all(chunk)?;
    }
    Ok(())
}

fn check_cancel(cancel: &CancellationToken) -> io::Result<()> {
    if cancel.is_cancelled() {
        return Err(io::Error::from(io::ErrorKind::Interrupted));
    }
    Ok(())
}

fn encode_image(file: std::fs::File, image: &egui::ColorImage) -> io::Result<()> {
    let [width, height] = image.resolution().map(|side| side as u32);
    let mut output = BufWriter::new(file);
    let pixels: Vec<_> = image
        .pixels()
        .iter()
        .flat_map(egui::Color32::to_srgba_unmultiplied)
        .collect();
    image::codecs::png::PngEncoder::new(&mut output)
        .write_image(&pixels, width, height, image::ExtendedColorType::Rgba8)
        .map_err(io::Error::other)?;
    output.flush()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::PermissionsExt as _;

    #[test]
    fn rich_text_needs_an_rtf_control_word_and_an_end_group() {
        assert!(recognizes_rich_text("Note.RTF", b"{\\rtf1!Hello}\n"));
        assert!(!recognizes_rich_text(
            "Note.rtf",
            b"{\\rtf1\\ansi truncated"
        ));
        assert!(!recognizes_rich_text("Note.rtf", b"{\\rtf10 Hello}"));
        assert!(!recognizes_rich_text("Note.txt", b"{\\rtf1 Hello}"));
    }

    #[test]
    fn a_rejected_or_canceled_pdf_leaves_no_preview_file() {
        let temp = tempfile::tempdir().unwrap();
        let session = Session::start(&temp.path().join("session")).unwrap();
        let initial_items = std::fs::read_dir(session.path()).unwrap().count();
        let pdf = || Content::Pdf {
            bytes: Arc::new(b"%PDF-1.6".to_vec()),
            allows_preview: |path, _| {
                assert!(path.is_file(), "the worker checks the finished file");
                false
            },
        };

        let cancel = CancellationToken::new();
        let rejected = prepare_file(&session, pdf(), PDF_NAME, &cancel).unwrap_err();
        assert_eq!(rejected.kind(), io::ErrorKind::InvalidData);
        assert_eq!(
            std::fs::read_dir(session.path()).unwrap().count(),
            initial_items
        );

        cancel.cancel();
        let canceled = prepare_file(&session, pdf(), PDF_NAME, &cancel).unwrap_err();
        assert_eq!(canceled.kind(), io::ErrorKind::Interrupted);
        assert_eq!(
            std::fs::read_dir(session.path()).unwrap().count(),
            initial_items
        );
    }

    #[test]
    fn quick_look_projects_pixels_to_a_private_png_with_a_fixed_name() {
        let temp = tempfile::tempdir().unwrap();
        let session = Session::start(&temp.path().join("session")).unwrap();
        let raster = egui::ColorImage::filled([3, 2], egui::Color32::from_rgb(6, 90, 190));
        let preview = prepare_file(
            &session,
            Content::Image(Arc::new(raster)),
            IMAGE_NAME,
            &CancellationToken::new(),
        )
        .unwrap();
        let path = preview.path().join(IMAGE_NAME);

        assert!(path.starts_with(session.path()));
        assert_eq!(path.file_name().unwrap(), IMAGE_NAME);
        assert_eq!(path.metadata().unwrap().permissions().mode() & 0o777, 0o400);
        let pixels = image::open(&path).unwrap().into_rgba8();
        assert_eq!(pixels.dimensions(), (3, 2));
        assert_eq!(pixels.get_pixel(2, 1).0, [6, 90, 190, 255]);
        drop(preview);
        assert!(!path.exists());
    }
}
