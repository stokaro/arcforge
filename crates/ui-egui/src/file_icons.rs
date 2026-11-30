//! File-type artwork from the desktop shell, loaded outside the workspace frame.

use std::collections::{HashMap, HashSet, VecDeque};
use std::sync::mpsc;

const MAX_ICONS: usize = 64;
const MAX_PENDING: usize = 16;

#[derive(Clone, Debug, Eq, Hash, PartialEq)]
struct Key {
    extension: Option<String>,
    pixels: u16,
}

impl Key {
    fn for_row(name: Option<&str>, pixels: u16) -> Option<Self> {
        let extension = match name {
            None => None,
            Some(name) => {
                let basename = name.rsplit('/').next()?;
                let (stem, extension) = basename.rsplit_once('.')?;
                if stem.is_empty() || extension.is_empty() || extension.len() > 32 {
                    return None;
                }
                let extension = extension.to_lowercase();
                if extension.len() > 32
                    || !extension
                        .chars()
                        .all(|c| c.is_alphanumeric() || matches!(c, '_' | '-' | '+'))
                {
                    return None;
                }
                Some(extension)
            }
        };
        Some(Self { extension, pixels })
    }
}

type Reply = (Key, Option<Vec<u8>>);

pub(super) struct FileIcons {
    requests: mpsc::SyncSender<Key>,
    replies: mpsc::Receiver<Reply>,
    pending: HashSet<Key>,
    textures: HashMap<Key, Option<egui::TextureHandle>>,
    recent: VecDeque<Key>,
    visible: HashSet<Key>,
}

impl FileIcons {
    pub(super) fn start(
        context: &egui::Context,
        resolve: impl Fn(Option<&str>, u16) -> Option<Vec<u8>> + Send + 'static,
    ) -> Option<Self> {
        let (requests, queue) = mpsc::sync_channel::<Key>(MAX_PENDING);
        let (complete, replies) = mpsc::channel();
        let context = context.clone();
        std::thread::Builder::new()
            .name("arcforge-file-icons".into())
            .spawn(move || {
                while let Ok(key) = queue.recv() {
                    let pixels = resolve(key.extension.as_deref(), key.pixels);
                    if complete.send((key, pixels)).is_err() {
                        break;
                    }
                    context.request_repaint();
                }
            })
            .ok()?;
        Some(Self {
            requests,
            replies,
            pending: HashSet::new(),
            textures: HashMap::new(),
            recent: VecDeque::new(),
            visible: HashSet::new(),
        })
    }

    pub(super) fn paint(&mut self, ui: &egui::Ui, rect: egui::Rect, name: Option<&str>) -> bool {
        let pixels = backing_size(rect.width(), ui.ctx().pixels_per_point());
        let Some(key) = Key::for_row(name, pixels) else {
            return false;
        };
        let Some(texture) = self.request_texture(key) else {
            return false;
        };
        ui.painter().image(
            texture,
            rect,
            egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0)),
            egui::Color32::WHITE,
        );
        true
    }

    #[cfg(feature = "native-capture")]
    pub(super) fn completed(&self, width: f32, scale: f32, name: Option<&str>) -> Option<bool> {
        let key = Key::for_row(name, backing_size(width, scale))?;
        self.textures.get(&key).map(Option::is_some)
    }

    fn request_texture(&mut self, key: Key) -> Option<egui::TextureId> {
        // A tall viewport can show more types than the cache can hold. Give
        // the excess rows the fallback so a stationary list stops loading.
        if self.visible.len() == MAX_ICONS && !self.visible.contains(&key) {
            return None;
        }
        self.visible.insert(key.clone());
        if let Some(texture) = self.textures.get(&key) {
            self.recent.retain(|recent| recent != &key);
            self.recent.push_back(key);
            return texture.as_ref().map(egui::TextureHandle::id);
        }
        if self.pending.len() < MAX_PENDING
            && !self.pending.contains(&key)
            && self.requests.try_send(key.clone()).is_ok()
        {
            self.pending.insert(key);
        }
        None
    }

    pub(super) fn poll(&mut self, context: &egui::Context) {
        self.visible.clear();
        while let Ok((key, rgba)) = self.replies.try_recv() {
            self.pending.remove(&key);
            let size = usize::from(key.pixels);
            let texture = rgba
                .filter(|pixels| {
                    pixels.len() == size * size * 4
                        && pixels.as_chunks::<4>().0.iter().any(|pixel| pixel[3] != 0)
                })
                .map(|pixels| {
                    context.load_texture(
                        format!("file-type-icon/{:?}/{}", key.extension, key.pixels),
                        egui::ColorImage::from_rgba_premultiplied([size, size], &pixels),
                        egui::TextureOptions::LINEAR,
                    )
                });
            if self.textures.len() == MAX_ICONS
                && let Some(oldest) = self.recent.pop_front()
            {
                self.textures.remove(&oldest);
            }
            self.recent.push_back(key.clone());
            self.textures.insert(key, texture);
        }
    }
}

fn backing_size(width: f32, scale: f32) -> u16 {
    (width * scale).round().clamp(8.0, 64.0) as u16
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_stationary_view_with_more_file_types_than_cache_slots_stops_loading() {
        let (requests, queued) = mpsc::sync_channel(MAX_PENDING);
        let (complete, replies) = mpsc::channel();
        let mut icons = FileIcons {
            requests,
            replies,
            pending: HashSet::new(),
            textures: HashMap::new(),
            recent: VecDeque::new(),
            visible: HashSet::new(),
        };
        let context = egui::Context::default();
        let mut lookups = 0;
        for _ in 0..10 {
            icons.poll(&context);
            for index in 0..MAX_ICONS + 10 {
                let name = format!("file.type{index}");
                icons.request_texture(Key::for_row(Some(&name), 16).unwrap());
            }
            for key in queued.try_iter() {
                lookups += 1;
                complete.send((key, None)).unwrap();
            }
        }
        assert_eq!(lookups, MAX_ICONS);
        assert!(icons.pending.is_empty());
    }

    #[test]
    fn icon_keys_share_a_type_but_separate_backing_scales_and_folders() {
        let text = Key::for_row(Some("folder/report.TXT"), 16);
        assert_eq!(text, Key::for_row(Some("Agenda.txt"), 16));
        assert_ne!(text, Key::for_row(Some("Agenda.txt"), 32));
        assert_ne!(text, Key::for_row(None, 16));
        for unsafe_or_unknown in [
            ".profile",
            "README",
            "bad.txt:alternate",
            "bad.txt\\dir",
            "bad.a\0b",
        ] {
            assert_eq!(Key::for_row(Some(unsafe_or_unknown), 16), None);
        }
    }
}
