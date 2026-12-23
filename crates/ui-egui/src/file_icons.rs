//! File-type artwork from the desktop shell, loaded outside the workspace frame.

use std::collections::{HashMap, HashSet, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::mpsc;

const MAX_ICONS: usize = 64;
const MAX_PENDING: usize = 16;
/// Lookups of a folder's icon with subfolders before the plain folder icon
/// stays. macOS gives this icon through Quick Look, whose first answer can
/// come after the resolver stopped waiting (#985).
const SUBFOLDER_LOOKUPS: u8 = 4;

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

/// Premultiplied RGBA pixels for a system icon.
pub enum FileIconArtwork {
    Color(Vec<u8>),
    /// A white alpha mask drawn with the current row's foreground.
    ForegroundMask(Vec<u8>),
}

struct CachedIcon {
    texture: egui::TextureHandle,
    foreground_mask: bool,
    // Keep only small virtual type icons for AppKit's 16 pt path items.
    #[cfg(target_os = "macos")]
    path_rgba: Option<std::sync::Arc<[u8]>>,
}

impl CachedIcon {
    fn paint_info(&self) -> IconPaint {
        IconPaint {
            id: self.texture.id(),
            foreground_mask: self.foreground_mask,
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
struct IconPaint {
    id: egui::TextureId,
    foreground_mask: bool,
}

type Reply = (Key, Option<FileIconArtwork>);

pub(super) struct FileIcons {
    requests: mpsc::SyncSender<Key>,
    native_fallbacks: bool,
    disk_generation: u64,
    generic: HashMap<Key, Option<CachedIcon>>,
    replies: mpsc::Receiver<Reply>,
    pending: HashSet<Key>,
    /// Failed lookups of an icon that is asked for again, by size.
    failed: HashMap<u16, u8>,
    textures: HashMap<Key, Option<CachedIcon>>,
    recent: VecDeque<Key>,
    visible: HashSet<Key>,
}

impl FileIcons {
    pub(super) fn start(
        context: &egui::Context,
        native_fallbacks: bool,
        resolve: impl Fn(FileIconSource<'_>, u16) -> Option<FileIconArtwork> + Send + 'static,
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
            failed: HashMap::new(),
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
        foreground: egui::Color32,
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
        let tint = if texture.foreground_mask {
            foreground
        } else {
            egui::Color32::WHITE
        };
        ui.painter().image(
            texture.id,
            rect,
            egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0)),
            tint,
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

    #[cfg(target_os = "macos")]
    pub(super) fn path_artwork(&mut self, name: Option<&str>) -> Option<std::sync::Arc<[u8]>> {
        let key = Key::for_row(name, 32, self.native_fallbacks)?;
        self.request_texture(key.clone());
        self.generic
            .get(&key)
            .or_else(|| self.textures.get(&key))?
            .as_ref()?
            .path_rgba
            .clone()
    }

    fn request_texture(&mut self, key: Key) -> Option<IconPaint> {
        if self.native_fallbacks && key.source.generic() {
            if let Some(texture) = self.generic.get(&key) {
                return texture
                    .as_ref()
                    .map(CachedIcon::paint_info)
                    .or_else(|| self.cached_native_size(&key));
            }
        } else {
            // Admit only the first bounded set of visible non-generic keys.
            // Revisiting excess items must not produce an endless retry loop.
            if self.visible.len() == MAX_ICONS && !self.visible.contains(&key) {
                return None;
            }
            self.visible.insert(key.clone());
            if let Some(texture) = self.textures.get(&key) {
                let texture = texture
                    .as_ref()
                    .map(CachedIcon::paint_info)
                    .or_else(|| self.cached_native_size(&key));
                self.recent.retain(|recent| recent != &key);
                self.recent.push_back(key);
                return texture;
            }
        }
        let cached = self.cached_native_size(&key);
        if self.pending.len() < MAX_PENDING
            && !self.pending.contains(&key)
            && self.requests.try_send(key.clone()).is_ok()
        {
            self.pending.insert(key);
        }
        cached
    }

    fn cached_native_size(&mut self, key: &Key) -> Option<IconPaint> {
        if !self.native_fallbacks {
            return None;
        }
        let generic = key.source.generic();
        let cache = if generic {
            &self.generic
        } else {
            &self.textures
        };
        // Keep the system artwork visible while another resolution loads.
        // Source includes the item generation for real filesystem paths.
        let (nearby, texture) = cache
            .iter()
            .filter(|(candidate, _)| candidate.source == key.source)
            .filter_map(|(candidate, texture)| Some((candidate, texture.as_ref()?.paint_info())))
            .min_by_key(|(candidate, _)| {
                (
                    candidate.pixels.abs_diff(key.pixels),
                    candidate.pixels < key.pixels,
                )
            })?;
        if !generic {
            self.recent.retain(|recent| recent != nearby);
            self.recent.push_back(nearby.clone());
        }
        Some(texture)
    }

    pub(super) fn poll(&mut self, context: &egui::Context) {
        self.visible.clear();
        while let Ok((key, artwork)) = self.replies.try_recv() {
            self.pending.remove(&key);
            if matches!(key.source, Source::DiskPath { generation, .. } if generation != self.disk_generation)
            {
                continue;
            }
            let size = usize::from(key.pixels);
            let texture = artwork.and_then(|artwork| {
                let (pixels, foreground_mask) = match artwork {
                    FileIconArtwork::Color(pixels) => (pixels, false),
                    FileIconArtwork::ForegroundMask(pixels) => (pixels, true),
                };
                if pixels.len() != size * size * 4
                    || !pixels.as_chunks::<4>().0.iter().any(|pixel| pixel[3] != 0)
                {
                    return None;
                }
                let texture = context.load_texture(
                    format!("workspace-file-icon/{}", key.pixels),
                    egui::ColorImage::from_rgba_premultiplied([size, size], &pixels),
                    egui::TextureOptions::LINEAR,
                );
                Some(CachedIcon {
                    texture,
                    foreground_mask,
                    #[cfg(target_os = "macos")]
                    path_rgba: (size == 32
                        && !foreground_mask
                        && matches!(
                            key.source,
                            Source::Folder | Source::Extension(_) | Source::GenericFile
                        ))
                    .then(|| pixels.into()),
                })
            });
            if texture.is_none() && key.source == Source::FolderWithSubfolders {
                let failed = self.failed.entry(key.pixels).or_default();
                *failed += 1;
                if *failed < SUBFOLDER_LOOKUPS {
                    // The next painted row asks again.
                    continue;
                }
            }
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
            failed: HashMap::new(),
            textures: HashMap::new(),
            recent: VecDeque::new(),
            visible: HashSet::new(),
        };
        (icons, queued, complete)
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn path_artwork_shares_the_async_type_cache_and_never_looks_up_a_disk_path() {
        let context = egui::Context::default();
        let (mut icons, queued, complete) = mock_icons(true);
        assert!(
            icons
                .path_artwork(Some("/not/on/disk/Studio.ZIP"))
                .is_none()
        );
        let key = queued.try_recv().unwrap();
        assert_eq!(key.source, Source::Extension("zip".into()));
        assert_eq!(key.pixels, 32);
        assert!(icons.path_artwork(Some("Second.zip")).is_none());
        assert!(queued.try_recv().is_err());
        let rgba = vec![255; 32 * 32 * 4];
        complete
            .send((key, Some(FileIconArtwork::Color(rgba.clone()))))
            .unwrap();
        icons.poll(&context);
        let first = icons.path_artwork(Some("Studio.zip")).unwrap();
        let second = icons.path_artwork(Some("Second.zip")).unwrap();
        assert!(std::sync::Arc::ptr_eq(&first, &second));
        assert_eq!(&*first, rgba);
        assert!(queued.try_recv().is_err());
        assert!(icons.path_artwork(None).is_none());
        let folder = queued.try_recv().unwrap();
        assert_eq!(folder.source, Source::Folder);
        complete
            .send((folder, Some(FileIconArtwork::Color(vec![1; 16]))))
            .unwrap();
        icons.poll(&context);
        assert!(icons.path_artwork(None).is_none());
    }

    fn painted_icon(
        icons: &mut FileIcons,
        context: &egui::Context,
        name: &str,
        pixels: f32,
    ) -> Option<egui::TextureId> {
        painted_artwork(icons, context, name, pixels, egui::Color32::WHITE).map(|(id, _)| id)
    }

    fn painted_artwork(
        icons: &mut FileIcons,
        context: &egui::Context,
        name: &str,
        pixels: f32,
        foreground: egui::Color32,
    ) -> Option<(egui::TextureId, egui::Color32)> {
        let mut output = context.run_ui(egui::RawInput::default(), |ui| {
            let rect = egui::Rect::from_min_size(egui::pos2(32.0, 32.0), egui::Vec2::splat(pixels));
            icons.paint(ui, rect, Some(name), None, false, foreground);
        });
        output.textures_delta.clear();
        output
            .shapes
            .iter()
            .find_map(|clipped| match &clipped.shape {
                egui::Shape::Mesh(mesh) => {
                    let color = mesh.vertices.first()?.color;
                    assert!(mesh.vertices.iter().all(|vertex| vertex.color == color));
                    Some((mesh.texture_id, color))
                }
                _ => None,
            })
    }

    #[test]
    fn symbolic_artwork_follows_the_row_foreground_without_reloading() {
        let (mut icons, queued, complete) = mock_icons(false);
        let context = egui::Context::default();
        for (name, artwork) in [
            (
                "Folder.type1",
                FileIconArtwork::ForegroundMask(vec![255; 16 * 16 * 4]),
            ),
            ("Guide.type2", FileIconArtwork::Color(vec![90; 16 * 16 * 4])),
        ] {
            assert!(painted_icon(&mut icons, &context, name, 16.0).is_none());
            complete
                .send((queued.recv().unwrap(), Some(artwork)))
                .unwrap();
        }
        icons.poll(&context);
        let selected_text = egui::Color32::from_rgb(240, 244, 250);
        let (symbolic_id, color) = painted_artwork(
            &mut icons,
            &context,
            "Folder.type1",
            16.0,
            egui::Color32::BLACK,
        )
        .unwrap();
        assert_eq!(color, egui::Color32::BLACK);
        assert_eq!(
            painted_artwork(&mut icons, &context, "Folder.type1", 16.0, selected_text),
            Some((symbolic_id, selected_text))
        );
        assert_eq!(
            painted_artwork(&mut icons, &context, "Guide.type2", 16.0, selected_text)
                .unwrap()
                .1,
            egui::Color32::WHITE
        );
        assert!(
            queued.try_recv().is_err(),
            "changing foreground keeps both textures"
        );
    }

    #[test]
    fn zoom_keeps_the_native_file_type_icon_until_the_requested_size_loads() {
        let (mut icons, queued, complete) = mock_icons(true);
        let context = egui::Context::default();
        assert_eq!(painted_icon(&mut icons, &context, "Guide.txt", 16.0), None);
        for key in queued.try_iter() {
            assert_eq!(key.pixels, 16);
            complete
                .send((key, Some(FileIconArtwork::Color(vec![255; 16 * 16 * 4]))))
                .unwrap();
        }
        icons.poll(&context);
        let text_icon = painted_icon(&mut icons, &context, "Guide.txt", 16.0).unwrap();

        assert_eq!(
            painted_icon(&mut icons, &context, "Guide.txt", 38.0),
            Some(text_icon),
            "keep the cached system file icon while the larger icon is pending"
        );
        let generic_icon = painted_icon(&mut icons, &context, "Untyped", 16.0).unwrap();
        assert_ne!(generic_icon, text_icon);
        assert_eq!(
            painted_icon(&mut icons, &context, "Notes.md", 38.0),
            Some(generic_icon),
            "a different type uses the cached generic system icon"
        );

        let requests: Vec<_> = queued.try_iter().collect();
        assert_eq!(requests.len(), 3);
        let enlarged_text = requests
            .into_iter()
            .find(|key| key.source == Source::Extension("txt".into()))
            .unwrap();
        assert_eq!(enlarged_text.pixels, 38);
        complete
            .send((
                enlarged_text,
                Some(FileIconArtwork::Color(vec![255; 38 * 38 * 4])),
            ))
            .unwrap();
        icons.poll(&context);
        let new_icon = painted_icon(&mut icons, &context, "Guide.txt", 38.0).unwrap();
        assert_ne!(new_icon, text_icon, "prefer the newly resolved size");
    }

    #[test]
    fn a_late_subfolder_icon_is_asked_for_again_before_the_plain_one_stays() {
        let context = egui::Context::default();
        let (mut icons, queued, complete) = mock_icons(true);
        let paint = |icons: &mut FileIcons| {
            let mut output = context.run_ui(egui::RawInput::default(), |ui| {
                let rect =
                    egui::Rect::from_min_size(egui::pos2(32.0, 32.0), egui::Vec2::splat(16.0));
                icons.paint(ui, rect, None, None, true, egui::Color32::WHITE);
            });
            output.textures_delta.clear();
        };
        let subfolders = |queued: &mpsc::Receiver<Key>| {
            queued
                .try_iter()
                .filter(|key| key.source == Source::FolderWithSubfolders)
                .collect::<Vec<_>>()
        };
        let artwork = || Some(FileIconArtwork::Color(vec![255; 16 * 16 * 4]));
        paint(&mut icons);
        let key = subfolders(&queued).pop().unwrap();
        assert_eq!(key.pixels, 16);
        // Quick Look was too slow once. The icon is not settled yet.
        complete.send((key.clone(), None)).unwrap();
        icons.poll(&context);
        assert!(!icons.generic.contains_key(&key));
        paint(&mut icons);
        assert_eq!(subfolders(&queued), std::slice::from_ref(&key));
        complete.send((key.clone(), artwork())).unwrap();
        icons.poll(&context);
        assert!(icons.generic[&key].is_some());
        paint(&mut icons);
        assert!(subfolders(&queued).is_empty());

        // A system without such an icon settles for the plain folder.
        let (mut icons, queued, complete) = mock_icons(true);
        for _ in 0..SUBFOLDER_LOOKUPS {
            paint(&mut icons);
            assert_eq!(subfolders(&queued), std::slice::from_ref(&key));
            complete.send((key.clone(), None)).unwrap();
            icons.poll(&context);
        }
        assert!(icons.generic[&key].is_none());
        paint(&mut icons);
        assert!(subfolders(&queued).is_empty());
    }

    #[test]
    fn completed_disk_lookups_from_before_a_refresh_are_discarded() {
        let (mut icons, queued, complete) = mock_icons(true);
        let context = egui::Context::default();
        let path = Path::new("/fixture/Folder");
        let fallback = FileIcons::fallback(None, 16);
        icons.request_texture(fallback.clone());
        let current = icons.disk_key(path, 16);
        icons.request_texture(current.clone());
        let generic = queued.recv().unwrap();
        assert_eq!(queued.recv().unwrap(), current);
        complete
            .send((
                generic.clone(),
                Some(FileIconArtwork::Color(vec![255; 16 * 16 * 4])),
            ))
            .unwrap();
        complete
            .send((
                current.clone(),
                Some(FileIconArtwork::Color(vec![255; 16 * 16 * 4])),
            ))
            .unwrap();
        icons.poll(&context);
        let current_icon = icons.request_texture(current.clone()).unwrap();
        assert_eq!(
            icons.request_texture(icons.disk_key(path, 32)),
            Some(current_icon)
        );
        let outdated = queued.recv().unwrap();
        assert_eq!(outdated, icons.disk_key(path, 32));

        icons.invalidate_disk_icons();
        complete
            .send((
                outdated.clone(),
                Some(FileIconArtwork::Color(vec![255; 32 * 32 * 4])),
            ))
            .unwrap();
        icons.poll(&context);
        assert!(icons.request_texture(fallback).is_some());
        assert!(!icons.textures.contains_key(&current));
        assert!(!icons.textures.contains_key(&outdated));
        let refreshed = icons.disk_key(path, 32);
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
