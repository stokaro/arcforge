//! Small pictures for Icons and the Mac selection summary.
//!
//! A thread of its own reads and decodes them, so neither the window nor the
//! archive's other work waits. It only reads what is on screen, one image at a
//! time: the list of wanted images is replaced on every frame, and scrolling
//! or leaving the view cancels the image being read. An image that needs a
//! password, is too large or lies behind much other data keeps its file-type
//! icon.

use std::collections::{HashMap, VecDeque};
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError, mpsc};
use std::time::Duration;

use arcforge_core::archive::{
    ArchiveEntry, ArchiveLimits, ArchiveSnapshot, CancellationToken, EntryAccess, EntryId,
    preview_entry_payload,
};

use super::jobs::PreparedDocument;

/// Pictures kept besides those on screen, at most 36 KiB each at 2x.
const MAX_KEPT: usize = 256;
/// The largest image file read for a picture. It also bounds what a solid 7z
/// block or a compressed TAR decodes before the image.
const MAX_IMAGE_BYTES: u64 = 16 * 1024 * 1024;

/// What one picture may cost. A ZIP checks its directory again for each entry
/// it reads, so an archive with a very large one shows file-type icons.
fn limits() -> ArchiveLimits {
    ArchiveLimits {
        max_entries: 20_000,
        max_central_directory_bytes: 4 * 1024 * 1024,
        max_metadata_bytes: 4 * 1024 * 1024,
        max_read_bytes: 32 * 1024 * 1024,
        max_preview_bytes: MAX_IMAGE_BYTES,
        max_preview_compressed_bytes: MAX_IMAGE_BYTES + 1024 * 1024,
        operation_timeout: Duration::from_secs(5),
        ..ArchiveLimits::default()
    }
}

/// Whether an entry's recorded sizes are within [`limits`].
fn small_enough(entry: &ArchiveEntry) -> bool {
    entry
        .recorded_size()
        .is_some_and(|size| size > 0 && size <= MAX_IMAGE_BYTES)
        && entry
            .recorded_packed_size()
            .is_none_or(|packed| packed <= MAX_IMAGE_BYTES + 1024 * 1024)
}

struct Wanted {
    entry: EntryId,
    name: String,
}

#[derive(Default)]
struct Queue {
    source: Option<Arc<ArchiveSnapshot>>,
    pixels: u32,
    wanted: VecDeque<Wanted>,
    running: Option<(EntryId, CancellationToken)>,
    closed: bool,
}

impl Queue {
    fn stop(&mut self) {
        self.wanted.clear();
        if let Some((_, cancel)) = &self.running {
            cancel.cancel();
        }
    }
}

#[derive(Default)]
struct Shared {
    queue: Mutex<Queue>,
    ready: Condvar,
}

impl Shared {
    fn lock(&self) -> MutexGuard<'_, Queue> {
        self.queue.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

struct Reply {
    source: Arc<ArchiveSnapshot>,
    pixels: u32,
    entry: EntryId,
    /// None for a file that has no picture.
    image: Option<egui::ColorImage>,
}

pub(super) struct Thumbnails {
    shared: Arc<Shared>,
    replies: mpsc::Receiver<Reply>,
    /// The archive the pictures belong to. Staged edits keep it; a save and
    /// another archive do not.
    source: Option<Arc<ArchiveSnapshot>>,
    pixels: u32,
    pictures: HashMap<EntryId, Option<egui::TextureHandle>>,
    /// Oldest first.
    recent: VecDeque<EntryId>,
    visible: usize,
    missing: VecDeque<Wanted>,
    shown: bool,
}

impl Thumbnails {
    pub fn start(context: &egui::Context) -> Option<Self> {
        let shared = Arc::<Shared>::default();
        let (send, replies) = mpsc::channel();
        let queue = shared.clone();
        let context = context.clone();
        std::thread::Builder::new()
            .name("arcforge-thumbnails".into())
            .spawn(move || run(&queue, &send, &context))
            .ok()?;
        Some(Self {
            shared,
            replies,
            source: None,
            pixels: 0,
            pictures: HashMap::new(),
            recent: VecDeque::new(),
            visible: 0,
            missing: VecDeque::new(),
            shown: false,
        })
    }

    /// Take the finished pictures. Stop reading when the last frame did not
    /// show the Icons view, and let go of an archive that is not open any
    /// more. Call once per frame, before the view.
    pub fn poll(&mut self, document: Option<&PreparedDocument>, context: &egui::Context) {
        if let Some(source) = &self.source
            && !document.is_some_and(|document| Arc::ptr_eq(source, &document.source))
        {
            self.clear();
        }
        while let Ok(reply) = self.replies.try_recv() {
            if reply.pixels != self.pixels
                || !self
                    .source
                    .as_ref()
                    .is_some_and(|source| Arc::ptr_eq(source, &reply.source))
            {
                continue;
            }
            let picture = reply.image.map(|image| {
                context.load_texture("archive thumbnail", image, egui::TextureOptions::LINEAR)
            });
            self.pictures.insert(reply.entry, picture);
            self.recent.push_back(reply.entry);
        }
        if !std::mem::take(&mut self.shown) {
            self.shared.lock().stop();
        }
    }

    /// Forget the archive: its pictures, and the image being read.
    fn clear(&mut self) {
        self.source = None;
        self.pictures.clear();
        self.recent.clear();
        let mut queue = self.shared.lock();
        queue.stop();
        queue.source = None;
    }

    pub fn begin(&mut self, document: &PreparedDocument, side: f32, pixels_per_point: f32) {
        let pixels = (side * pixels_per_point).round().clamp(16.0, 512.0) as u32;
        let same = self
            .source
            .as_ref()
            .is_some_and(|source| Arc::ptr_eq(source, &document.source));
        if !same || pixels != self.pixels {
            self.clear();
            self.source = Some(document.source.clone());
            self.pixels = pixels;
        }
        self.shown = true;
        self.visible = 0;
        self.missing.clear();
    }

    #[cfg(target_os = "macos")]
    pub fn contains(&self, document: &PreparedDocument, entry: EntryId) -> bool {
        self.source
            .as_ref()
            .is_some_and(|source| Arc::ptr_eq(source, &document.source))
            && self.pictures.contains_key(&entry)
    }

    /// Paint the picture of `entry` in `rect`, or ask for it and return false.
    pub fn paint(
        &mut self,
        ui: &egui::Ui,
        rect: egui::Rect,
        document: &PreparedDocument,
        entry: &ArchiveEntry,
    ) -> bool {
        let id = entry.id;
        if entry.is_directory || !super::preview_image::has_image_name(&entry.name.display) {
            return false;
        }
        self.visible += 1;
        let Some(picture) = self.pictures.get(&id) else {
            // After the password is entered the picture can be read.
            if super::password_prompt::locked(document, id) {
                return false;
            }
            if small_enough(entry)
                && document.source.preview_within(id, &limits())
                && document
                    .source
                    .check_entry(EntryAccess::Preview, id)
                    .is_ok()
            {
                self.missing.push_back(Wanted {
                    entry: id,
                    name: entry.name.display.clone(),
                });
            } else {
                self.pictures.insert(id, None);
                self.recent.push_back(id);
            }
            return false;
        };
        // Recently seen pictures are the last to go.
        if self.recent.back() != Some(&id)
            && let Some(index) = self.recent.iter().rposition(|recent| *recent == id)
        {
            self.recent.remove(index);
            self.recent.push_back(id);
        }
        let Some(picture) = picture else {
            return false;
        };
        let scale = ui.ctx().pixels_per_point();
        let size = picture.resolution_vec2() / scale;
        let place = egui::Rect::from_center_size(rect.center(), size.min(rect.size()));
        ui.painter().image(
            picture.id(),
            place,
            egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0)),
            egui::Color32::WHITE,
        );
        // A picture in the color of the window needs an edge.
        ui.painter().rect_stroke(
            place,
            0,
            egui::Stroke::new(
                1.0 / scale,
                ui.visuals().weak_text_color().gamma_multiply(0.5),
            ),
            egui::StrokeKind::Outside,
        );
        true
    }

    /// The size of each picture, or None for an image without one.
    #[cfg(test)]
    pub fn pictures(&self) -> std::collections::BTreeMap<EntryId, Option<[usize; 2]>> {
        self.pictures
            .iter()
            .map(|(id, picture)| (*id, picture.as_ref().map(egui::TextureHandle::resolution)))
            .collect()
    }

    /// Give the thread the images this frame missed, in the order on screen.
    pub fn finish(&mut self) {
        self.finish_with_limit(MAX_KEPT);
    }

    pub fn finish_with_limit(&mut self, keep: usize) {
        while self.recent.len() > keep + self.visible {
            if let Some(oldest) = self.recent.pop_front() {
                self.pictures.remove(&oldest);
            }
        }
        let mut queue = self.shared.lock();
        if let Some((entry, cancel)) = &queue.running {
            let before = self.missing.len();
            self.missing.retain(|wanted| wanted.entry != *entry);
            if before == self.missing.len() {
                cancel.cancel();
            }
        }
        queue.source.clone_from(&self.source);
        queue.pixels = self.pixels;
        queue.wanted = std::mem::take(&mut self.missing);
        if !queue.wanted.is_empty() {
            self.shared.ready.notify_one();
        }
    }
}

impl Drop for Thumbnails {
    fn drop(&mut self) {
        let mut queue = self.shared.lock();
        queue.stop();
        queue.closed = true;
        self.shared.ready.notify_one();
    }
}

fn run(shared: &Shared, replies: &mpsc::Sender<Reply>, context: &egui::Context) {
    loop {
        let (source, wanted, pixels, cancel) = {
            let mut queue = shared.lock();
            loop {
                if queue.closed {
                    return;
                }
                if let Some(source) = queue.source.clone()
                    && let Some(wanted) = queue.wanted.pop_front()
                {
                    let cancel = CancellationToken::new();
                    queue.running = Some((wanted.entry, cancel.clone()));
                    break (source, wanted, queue.pixels, cancel);
                }
                queue = shared
                    .ready
                    .wait(queue)
                    .unwrap_or_else(PoisonError::into_inner);
            }
        };
        // A picture that cannot be read by a defect has none, and the others go on.
        let image = catch_unwind(AssertUnwindSafe(|| read(&source, &wanted, pixels, &cancel)))
            .unwrap_or_default();
        shared.lock().running = None;
        // A canceled image that is back on screen is asked for again.
        if cancel.is_cancelled() {
            context.request_repaint();
            continue;
        }
        let reply = Reply {
            source,
            pixels,
            entry: wanted.entry,
            image,
        };
        if replies.send(reply).is_err() {
            return;
        }
        context.request_repaint();
    }
}

fn read(
    source: &ArchiveSnapshot,
    wanted: &Wanted,
    pixels: u32,
    cancel: &CancellationToken,
) -> Option<egui::ColorImage> {
    let payload = preview_entry_payload(source, wanted.entry, &limits(), cancel).ok()?;
    super::preview_image::thumbnail(&payload.bytes, &wanted.name, pixels, cancel)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn wanted(entry: EntryId) -> Wanted {
        Wanted {
            entry,
            name: format!("{entry}.png"),
        }
    }

    /// Without its thread, so that an image stays in progress.
    fn idle() -> Thumbnails {
        Thumbnails {
            shared: Arc::default(),
            replies: mpsc::channel().1,
            source: None,
            pixels: 48,
            pictures: HashMap::new(),
            recent: VecDeque::new(),
            visible: 0,
            missing: VecDeque::new(),
            shown: true,
        }
    }

    #[test]
    fn only_images_on_screen_are_read() {
        let mut thumbnails = idle();
        thumbnails.missing = [1, 2, 3].map(wanted).into();
        thumbnails.finish();
        let cancel = CancellationToken::new();
        {
            let mut queue = thumbnails.shared.lock();
            let first = queue.wanted.pop_front().unwrap();
            queue.running = Some((first.entry, cancel.clone()));
        }
        let waiting = |thumbnails: &Thumbnails| -> Vec<_> {
            let queue = thumbnails.shared.lock();
            queue.wanted.iter().map(|wanted| wanted.entry).collect()
        };

        // The same screen again: nothing is read twice.
        thumbnails.missing = [1, 2, 3].map(wanted).into();
        thumbnails.finish();
        assert_eq!(waiting(&thumbnails), [2, 3]);
        assert!(!cancel.is_cancelled());

        // Scrolled on: the first image is not finished for nobody.
        thumbnails.missing = [3, 4].map(wanted).into();
        thumbnails.finish();
        assert_eq!(waiting(&thumbnails), [3, 4]);
        assert!(cancel.is_cancelled());
    }

    #[test]
    fn leaving_the_view_stops_the_work() {
        let context = egui::Context::default();
        let mut thumbnails = idle();
        let cancel = CancellationToken::new();
        {
            let mut queue = thumbnails.shared.lock();
            queue.running = Some((1, cancel.clone()));
            queue.wanted = [2].map(wanted).into();
        }
        // The last frame showed the view, this one does not.
        thumbnails.poll(None, &context);
        assert!(!cancel.is_cancelled());
        thumbnails.poll(None, &context);
        assert!(cancel.is_cancelled());
        assert!(thumbnails.shared.lock().wanted.is_empty());
    }

    #[test]
    fn old_pictures_go_and_those_on_screen_stay() {
        let mut thumbnails = idle();
        for id in 0..(MAX_KEPT as EntryId + 40) {
            thumbnails.pictures.insert(id, None);
            thumbnails.recent.push_back(id);
        }
        thumbnails.visible = 10;
        thumbnails.finish();
        assert_eq!(thumbnails.pictures.len(), MAX_KEPT + 10);
        assert!(!thumbnails.pictures.contains_key(&0));
        assert!(
            thumbnails
                .pictures
                .contains_key(&(MAX_KEPT as EntryId + 39))
        );
    }
}
