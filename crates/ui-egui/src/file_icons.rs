//! File-type artwork from the desktop shell, loaded outside the workspace frame.

use std::collections::{HashMap, HashSet, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::mpsc;

const MAX_ICONS: usize = 64;
const MAX_PENDING: usize = 16;

/// A system icon for a virtual archive entry or a real filesystem row.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum FileIconSource<'a> {
    Folder,
    FolderWithSubfolders,
    GenericFile,
    Extension(&'a str),
    DiskPath(&'a Path),
}

#[derive(Clone, Debug, Eq, Hash, PartialEq)]
enum Source {
    Folder,
    FolderWithSubfolders,
    GenericFile,
    Extension(String),
    DiskPath { path: PathBuf, generation: u64 },
}

impl Source {
    fn borrowed(&self) -> FileIconSource<'_> {
        match self {
            Self::Folder => FileIconSource::Folder,
            Self::FolderWithSubfolders => FileIconSource::FolderWithSubfolders,
            Self::GenericFile => FileIconSource::GenericFile,
            Self::Extension(extension) => FileIconSource::Extension(extension),
            Self::DiskPath { path, .. } => FileIconSource::DiskPath(path),
        }
    }

    fn generic(&self) -> bool {
        matches!(
            self,
            Self::Folder | Self::FolderWithSubfolders | Self::GenericFile
        )
    }
}

#[derive(Clone, Debug, Eq, Hash, PartialEq)]
struct Key {
    source: Source,
    pixels: u16,
}

impl Key {
    fn for_row(name: Option<&str>, pixels: u16, native_fallbacks: bool) -> Option<Self> {
        let source = match name {
            None => Source::Folder,
            Some(name) => match extension(name) {
                Some(extension) => Source::Extension(extension),
                None if native_fallbacks => Source::GenericFile,
                None => return None,
            },
        };
        Some(Self { source, pixels })
    }
}

/// A virtual filename contributes only its validated suffix. It can never
/// become a filesystem lookup even when it resembles an absolute path.
fn extension(name: &str) -> Option<String> {
    let basename = name.rsplit('/').next()?;
    let (stem, extension) = basename.rsplit_once('.')?;
    if stem.is_empty() || extension.is_empty() || extension.len() > 32 {
        return None;
    }
    let extension = extension.to_lowercase();
    (extension.len() <= 32
        && extension
            .chars()
            .all(|c| c.is_alphanumeric() || matches!(c, '_' | '-' | '+')))
    .then_some(extension)
}

type Reply = (Key, Option<Vec<u8>>);

pub(super) struct FileIcons {
    requests: mpsc::SyncSender<Key>,
    native_fallbacks: bool,
    disk_generation: u64,
    generic: HashMap<Key, Option<egui::TextureHandle>>,
    replies: mpsc::Receiver<Reply>,
    pending: HashSet<Key>,
    textures: HashMap<Key, Option<egui::TextureHandle>>,
    recent: VecDeque<Key>,
    visible: HashSet<Key>,
}

impl FileIcons {
    pub(super) fn start(
        context: &egui::Context,
        native_fallbacks: bool,
        resolve: impl Fn(FileIconSource<'_>, u16) -> Option<Vec<u8>> + Send + 'static,
    ) -> Option<Self> {
        let (requests, queue) = mpsc::sync_channel::<Key>(MAX_PENDING);
        let (complete, replies) = mpsc::channel();
        let context = context.clone();
        std::thread::Builder::new()
            .name("arcforge-file-icons".into())
            .spawn(move || {
                while let Ok(key) = queue.recv() {
                    let pixels = resolve(key.source.borrowed(), key.pixels);
                    if complete.send((key, pixels)).is_err() {
                        break;
                    }
                    context.request_repaint();
                }
            })
            .ok()?;
        Some(Self {
            requests,
            native_fallbacks,
            disk_generation: 0,
            generic: HashMap::new(),
            replies,
            pending: HashSet::new(),
            textures: HashMap::new(),
            recent: VecDeque::new(),
            visible: HashSet::new(),
        })
    }

    pub(super) fn paint(
        &mut self,
        ui: &egui::Ui,
        rect: egui::Rect,
        name: Option<&str>,
        path: Option<&Path>,
        has_subfolders: bool,
    ) -> bool {
        let large = self.native_fallbacks && path.is_none() && name.is_some();
        let pixels = backing_size(rect.width(), ui.ctx().pixels_per_point(), large);
        let key = path
            .filter(|path| self.native_fallbacks && path.is_absolute())
            .map(|path| self.disk_key(path, pixels))
            .or_else(|| self.archive_key(name, pixels, has_subfolders));
        let Some(key) = key else {
            return false;
        };
        let fallback = (self.native_fallbacks
            && !matches!(key.source, Source::Folder | Source::GenericFile))
        .then(|| self.request_texture(Self::fallback(name, pixels)))
        .flatten();
        let texture = self.request_texture(key).or(fallback);
        let Some(texture) = texture else {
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

    fn archive_key(&self, name: Option<&str>, pixels: u16, has_subfolders: bool) -> Option<Key> {
        if self.native_fallbacks && has_subfolders && name.is_none() {
            Some(Key {
                source: Source::FolderWithSubfolders,
                pixels,
            })
        } else {
            Key::for_row(name, pixels, self.native_fallbacks)
        }
    }

    fn fallback(name: Option<&str>, pixels: u16) -> Key {
        Key {
            source: if name.is_some() {
                Source::GenericFile
            } else {
                Source::Folder
            },
            pixels,
        }
    }

    fn disk_key(&self, path: &Path, pixels: u16) -> Key {
        Key {
            source: Source::DiskPath {
                path: path.to_owned(),
                generation: self.disk_generation,
            },
            pixels,
        }
    }

    pub(super) fn invalidate_disk_icons(&mut self) {
        if self.native_fallbacks {
            self.disk_generation = self.disk_generation.wrapping_add(1);
            self.textures
                .retain(|key, _| !matches!(key.source, Source::DiskPath { .. }));
            self.recent
                .retain(|key| !matches!(key.source, Source::DiskPath { .. }));
        }
    }

    #[cfg(feature = "native-capture")]
    pub(super) fn completed(
        &self,
        width: f32,
        scale: f32,
        name: Option<&str>,
        has_subfolders: bool,
    ) -> Option<bool> {
        let large = self.native_fallbacks && name.is_some();
        let key = self.archive_key(name, backing_size(width, scale, large), has_subfolders)?;
        self.textures
            .get(&key)
            .or_else(|| self.generic.get(&key))
            .map(Option::is_some)
    }

    fn request_texture(&mut self, key: Key) -> Option<egui::TextureId> {
        if self.native_fallbacks && key.source.generic() {
            if let Some(texture) = self.generic.get(&key) {
                return texture.as_ref().map(egui::TextureHandle::id);
            }
        } else {
            // Admit only the first bounded set of visible non-generic keys.
            // Revisiting excess items must not produce an endless retry loop.
            if self.visible.len() == MAX_ICONS && !self.visible.contains(&key) {
                return None;
            }
            self.visible.insert(key.clone());
            if let Some(texture) = self.textures.get(&key) {
                self.recent.retain(|recent| recent != &key);
                self.recent.push_back(key);
                return texture.as_ref().map(egui::TextureHandle::id);
            }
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
            if matches!(key.source, Source::DiskPath { generation, .. } if generation != self.disk_generation)
            {
                continue;
            }
            let size = usize::from(key.pixels);
            let texture = rgba
                .filter(|pixels| {
                    pixels.len() == size * size * 4
                        && pixels.as_chunks::<4>().0.iter().any(|pixel| pixel[3] != 0)
                })
                .map(|pixels| {
                    context.load_texture(
                        format!("workspace-file-icon/{}", key.pixels),
                        egui::ColorImage::from_rgba_premultiplied([size, size], &pixels),
                        egui::TextureOptions::LINEAR,
                    )
                });
            if self.native_fallbacks && key.source.generic() {
                self.generic.insert(key, texture);
                continue;
            }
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

fn backing_size(width: f32, scale: f32, large: bool) -> u16 {
    let pixels = (width * scale).round().max(8.0);
    if large && pixels > 128.0 {
        // Bucket enlarged icons so live resize does not cache one full
        // backing texture for every intermediate Inspector width.
        if pixels <= 256.0 { 256 } else { 512 }
    } else {
        pixels.min(if large { 128.0 } else { 64.0 }) as u16
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn mock_icons(native_fallbacks: bool) -> (FileIcons, mpsc::Receiver<Key>, mpsc::Sender<Reply>) {
        let (requests, queued) = mpsc::sync_channel(MAX_PENDING);
        let (complete, replies) = mpsc::channel();
        let icons = FileIcons {
            requests,
            native_fallbacks,
            disk_generation: 0,
            generic: HashMap::new(),
            replies,
            pending: HashSet::new(),
            textures: HashMap::new(),
            recent: VecDeque::new(),
            visible: HashSet::new(),
        };
        (icons, queued, complete)
    }

    #[test]
    fn completed_disk_lookups_from_before_a_refresh_are_discarded() {
        let (mut icons, queued, complete) = mock_icons(true);
        let context = egui::Context::default();
        let path = Path::new("/fixture/Folder");
        let fallback = FileIcons::fallback(None, 16);
        icons.request_texture(fallback.clone());
        icons.request_texture(icons.disk_key(path, 16));
        let generic = queued.recv().unwrap();
        let outdated = queued.recv().unwrap();
        complete
            .send((generic.clone(), Some(vec![255; 16 * 16 * 4])))
            .unwrap();
        icons.poll(&context);

        icons.invalidate_disk_icons();
        complete
            .send((outdated.clone(), Some(vec![255; 16 * 16 * 4])))
            .unwrap();
        icons.poll(&context);
        assert!(icons.request_texture(fallback).is_some());
        assert!(!icons.textures.contains_key(&outdated));
        let refreshed = icons.disk_key(path, 16);
        assert_ne!(outdated, refreshed);
        assert!(icons.request_texture(refreshed.clone()).is_none());
        assert_eq!(queued.recv().unwrap(), refreshed);
    }

    #[test]
    fn a_stationary_view_with_more_file_types_than_cache_slots_stops_loading() {
        let (mut icons, queued, complete) = mock_icons(false);
        let context = egui::Context::default();
        let mut lookups = 0;
        for _ in 0..10 {
            icons.poll(&context);
            for index in 0..MAX_ICONS + 10 {
                let name = format!("file.type{index}");
                icons.request_texture(Key::for_row(Some(&name), 16, false).unwrap());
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
        let text = Key::for_row(Some("folder/report.TXT"), 16, false);
        assert_eq!(text, Key::for_row(Some("Agenda.txt"), 16, false));
        assert_ne!(text, Key::for_row(Some("Agenda.txt"), 32, false));
        assert_ne!(text, Key::for_row(None, 16, false));
        for unsafe_or_unknown in [
            ".profile",
            "README",
            "bad.txt:alternate",
            "bad.txt\\dir",
            "bad.a\0b",
        ] {
            assert_eq!(Key::for_row(Some(unsafe_or_unknown), 16, false), None);
            assert_eq!(
                Key::for_row(Some(unsafe_or_unknown), 16, true),
                Some(Key {
                    source: Source::GenericFile,
                    pixels: 16,
                }),
            );
        }
        assert_eq!(text, Key::for_row(Some("/tmp/report.TXT"), 16, true));
    }
}
