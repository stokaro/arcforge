//! Readable regular/semibold faces, with system fonts loaded before the event loop.
//!
//! Apple and Microsoft fonts are read from the current machine only. The bundled
//! Open Sans fallback is unmodified and licensed separately; see
//! `docs/reference/typography.md` and `licenses/fonts/OpenSans-NOTICE.txt`.

use std::fs::File;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::{Arc, OnceLock};

use egui::{FontData, FontDefinitions, FontFamily, FontId};
use skrifa::attribute::{Stretch, Style};
use skrifa::{FontRef, MetadataProvider, Tag};

const SEMIBOLD_FAMILY: &str = "ArcForge Semibold";
const REGULAR_FONT: &str = "Open Sans Regular";
const SEMIBOLD_FONT: &str = "Open Sans Semibold";
const SYSTEM_REGULAR: &str = "ArcForge System Regular";
const SYSTEM_SEMIBOLD: &str = "ArcForge System Semibold";
const SYSTEM_MONOSPACE: &str = "ArcForge System Monospace";
const MAX_FONT_BYTES: u64 = 32 * 1024 * 1024;
const MAX_FACES: usize = 64;
const MAX_NAMED_INSTANCES: usize = 256;
const REGULAR_BYTES: &[u8] = include_bytes!("../assets/fonts/OpenSans-Regular.ttf");
const SEMIBOLD_BYTES: &[u8] = include_bytes!("../assets/fonts/OpenSans-Semibold.ttf");

static PREPARED: OnceLock<PreparedFonts> = OnceLock::new();

/// The actual primary faces used by this process, for native-capture provenance.
#[derive(Clone, Debug)]
pub struct FontSelection {
    pub regular: FaceSelection,
    pub semibold: FaceSelection,
    /// The system monospace face for previews; `None` keeps egui's Hack.
    pub monospace: Option<FaceSelection>,
}

#[derive(Clone, Debug)]
pub struct FaceSelection {
    /// Absolute system path, or repository-relative path of an embedded asset.
    pub source_path: PathBuf,
    pub embedded: bool,
    /// The font's own full-name record; variable instances may share this name.
    pub font_name: Option<String>,
    pub face_index: u32,
    /// Selected OpenType weight class, including a variable/named instance.
    pub weight: f32,
    pub variation_coordinates: Vec<(String, f32)>,
}

struct PreparedFonts {
    definitions: FontDefinitions,
    selection: FontSelection,
}

/// The platform's monospace face, read like the proportional pair.
struct SystemFace {
    font: FontData,
    path: PathBuf,
}

/// Read the bounded platform candidates once, before starting the UI event loop.
/// Missing or unusable system fonts leave the licensed embedded pair in place.
pub fn prepare() {
    prepare_with_text_size(100);
}

/// Load the user's text preference once at desktop startup. Monitor DPI
/// and the application's zoom remain independent inputs to egui.
pub fn prepare_with_text_size(percent: u32) {
    PREPARED.get_or_init(|| {
        let pair = system_pair();
        let monospace = system_monospace();
        let selection = describe_selection(pair.as_ref(), monospace.as_ref());
        let mut definitions = definitions(pair, monospace);
        scale_text(&mut definitions, percent);
        PreparedFonts {
            selection,
            definitions,
        }
    });
}

fn scale_text(fonts: &mut FontDefinitions, percent: u32) {
    // Windows offers 100–225 percent. Ignore a corrupt value. FontTweak
    // changes advances and line metrics as well as glyphs, including those
    // of fallback and monospace faces used outside the standard text styles.
    if (101..=225).contains(&percent) {
        for face in fonts.font_data.values_mut() {
            Arc::make_mut(face).tweak.scale *= percent as f32 / 100.0;
        }
    }
}

/// Apply the prepared fonts without doing filesystem I/O inside a UI frame.
/// A library-only caller that has not called [`prepare`] gets the embedded pair.
pub fn install(context: &egui::Context) {
    context.set_fonts(
        PREPARED
            .get()
            .map(|prepared| prepared.definitions.clone())
            .unwrap_or_else(|| definitions(None, None)),
    );
}

/// Describe the same prepared pair that [`install`] uses; this does no I/O.
pub fn selection() -> FontSelection {
    PREPARED
        .get()
        .map(|prepared| prepared.selection.clone())
        .unwrap_or_else(|| describe_selection(None, None))
}

/// Text sizes and list metrics of the platform's own interface, in points.
///
/// egui font sizes are em sizes, as AppKit, Win32 and GTK sizes are, so the
/// platform values apply unchanged. See `docs/reference/typography.md`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Metrics {
    /// Lists, labels and controls.
    pub body: f32,
    /// Secondary text: hints, captions, the status bar.
    pub small: f32,
    /// Semibold group headings in the inspector and sheets.
    pub section: f32,
    /// The semibold item name in the inspector and sheet titles.
    pub heading: f32,
    /// The rare large line, such as the opening placeholder.
    pub title: f32,
    /// Text and hex previews in the platform's monospace face.
    pub mono: f32,
    /// Column headers of the contents list.
    pub header: f32,
    /// Contents list rows and their icons.
    pub list_row: f32,
    pub list_icon: f32,
    /// Sidebar rows and their icons.
    pub sidebar_row: f32,
    pub sidebar_icon: f32,
    /// Outline indentation per level.
    pub indent: f32,
}

/// macOS 26: the system font is 13 pt and the small system font 11 pt;
/// headline is 13 pt semibold and title 3 is 15 pt. Table headers are 11 pt.
/// NSTableView rows are
/// 20 pt with 16 pt icons in Finder's list, NSOutlineView indents 13 pt per
/// level. BetterZip's active Favorites source list uses compact 24 pt rows.
#[cfg(target_os = "macos")]
pub const METRICS: Metrics = Metrics {
    body: 13.0,
    small: 11.0,
    section: 13.0,
    heading: 15.0,
    title: 17.0,
    mono: 12.0,
    header: 11.0,
    list_row: 20.0,
    list_icon: 16.0,
    sidebar_row: 24.0,
    sidebar_icon: 16.0,
    indent: 13.0,
};

/// Windows Body is 14 DIPs (10.5 pt). The archive list uses a 31 DIP
/// row at normal width and grows with the font. Other compact lists use
/// the base row height below.
#[cfg(target_os = "windows")]
pub const METRICS: Metrics = Metrics {
    body: 14.0,
    small: 13.0,
    section: 14.0,
    heading: 16.0,
    title: 20.0,
    mono: 13.0,
    header: 13.0,
    list_row: 24.0,
    list_icon: 16.0,
    sidebar_row: 33.0,
    sidebar_icon: 16.0,
    indent: 20.0,
};

/// GNOME: the interface font is 11 pt, 14.67 px at 96 DPI; captions are 9 pt
/// (12 px) and libadwaita's title 4 is 18 px. GNOME Files rows are taller
/// than these.
#[cfg(not(any(target_os = "macos", target_os = "windows")))]
pub const METRICS: Metrics = Metrics {
    body: 11.0 * 96.0 / 72.0,
    small: 12.0,
    section: 11.0 * 96.0 / 72.0,
    heading: 18.0,
    title: 20.0,
    mono: 10.0 * 96.0 / 72.0,
    header: 11.0 * 96.0 / 72.0,
    list_row: 28.0,
    list_icon: 16.0,
    sidebar_row: 32.0,
    sidebar_icon: 16.0,
    indent: 16.0,
};

// macOS utility panels use the small system font and a system-sized title.
pub(crate) const INSPECTOR_BODY: f32 = if cfg!(target_os = "macos") {
    METRICS.small
} else {
    METRICS.body
};
pub(crate) const INSPECTOR_HEADING: f32 = if cfg!(target_os = "macos") {
    METRICS.section
} else {
    METRICS.heading
};
pub(crate) const INSPECTOR_SECTION: f32 = if cfg!(target_os = "macos") {
    METRICS.small
} else {
    METRICS.section
};

/// How glyph coverage becomes opacity in `dark` or light text, per platform.
/// macOS keeps raw coverage for dark text on a light surface; applying a gamma
/// below one made the partially covered edge pixels too opaque next to
/// CoreText. Light text on a dark surface still needs egui's coverage lift.
/// At the Windows Body size, boosting partial coverage made gray stems
/// heavier than the native ClearType list, especially on dark surfaces.
pub fn color_transfer(dark: bool) -> egui::epaint::FontColorTransferFunction {
    use egui::epaint::FontColorTransferFunction as Transfer;
    match (cfg!(target_os = "macos"), cfg!(windows), dark) {
        (true, _, false) => Transfer::Off,
        (true, _, true) => Transfer::DARK_MODE_DEFAULT,
        (_, true, false) => Transfer::Gamma(1.2),
        (false, _, _) => Transfer::Off,
    }
}

pub(super) fn uses_retina_text(context: &egui::Context) -> bool {
    cfg!(target_os = "macos")
        && context.input(|input| {
            input
                .viewport()
                .native_pixels_per_point
                .is_some_and(|scale| scale >= 2.0)
        })
}

pub(super) fn apply_transfer(style: &mut egui::Style, _retina: bool) {
    style.visuals.text_options.color_transfer_function = color_transfer(style.visuals.dark_mode);
    if cfg!(target_os = "macos") {
        // CoreText does not grid-fit the 13-point San Francisco outlines on a
        // Mac display. Keep fractional glyph origins so spacing and curves do
        // not acquire the harder, wider appearance of hinted whole-pixel text.
        // This is the combination used for the BetterZip comparison.
        style.visuals.text_options.font_hinting = false;
        style.visuals.text_options.subpixel_binning = true;
    }
}

pub fn regular(size: f32) -> FontId {
    FontId::proportional(size)
}

pub fn semibold(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name(SEMIBOLD_FAMILY.into()))
}

struct FontPair {
    regular: FontData,
    semibold: FontData,
    regular_path: PathBuf,
    semibold_path: PathBuf,
    regular_weight: f32,
    semibold_weight: f32,
}

fn describe_selection(system: Option<&FontPair>, monospace: Option<&SystemFace>) -> FontSelection {
    let describe = |font: &FontData, path: PathBuf, embedded, weight| FaceSelection {
        source_path: path,
        embedded,
        font_name: FontRef::from_index(font.bytes(), font.index)
            .ok()
            .and_then(|face| {
                face.localized_strings(skrifa::string::StringId::FULL_NAME)
                    .english_or_first()
                    .map(|name| name.chars().collect())
            }),
        face_index: font.index,
        weight,
        variation_coordinates: font
            .tweak
            .coords
            .as_ref()
            .iter()
            .map(|(tag, value)| (tag.to_string(), *value))
            .collect(),
    };
    let monospace = monospace.map(|face| describe(&face.font, face.path.clone(), false, 400.0));
    if let Some(pair) = system {
        FontSelection {
            regular: describe(
                &pair.regular,
                pair.regular_path.clone(),
                false,
                pair.regular_weight,
            ),
            semibold: describe(
                &pair.semibold,
                pair.semibold_path.clone(),
                false,
                pair.semibold_weight,
            ),
            monospace,
        }
    } else {
        FontSelection {
            monospace,
            regular: describe(
                &FontData::from_static(REGULAR_BYTES),
                "crates/ui-egui/assets/fonts/OpenSans-Regular.ttf".into(),
                true,
                400.0,
            ),
            semibold: describe(
                &FontData::from_static(SEMIBOLD_BYTES),
                "crates/ui-egui/assets/fonts/OpenSans-Semibold.ttf".into(),
                true,
                600.0,
            ),
        }
    }
}

fn definitions(system: Option<FontPair>, monospace: Option<SystemFace>) -> FontDefinitions {
    let mut fonts = FontDefinitions::default();
    fonts.font_data.insert(
        REGULAR_FONT.into(),
        Arc::new(FontData::from_static(REGULAR_BYTES)),
    );
    fonts.font_data.insert(
        SEMIBOLD_FONT.into(),
        Arc::new(FontData::from_static(SEMIBOLD_BYTES)),
    );

    let mut regular = vec![REGULAR_FONT.to_owned()];
    let mut semibold = vec![SEMIBOLD_FONT.to_owned(), REGULAR_FONT.to_owned()];
    if let Some(pair) = system {
        fonts
            .font_data
            .insert(SYSTEM_REGULAR.into(), Arc::new(pair.regular));
        fonts
            .font_data
            .insert(SYSTEM_SEMIBOLD.into(), Arc::new(pair.semibold));
        regular.insert(0, SYSTEM_REGULAR.into());
        semibold.insert(0, SYSTEM_SEMIBOLD.into());
    }
    // Keep egui's symbol/glyph fallbacks and its genuine regular monospace face.
    // Ubuntu Light is no longer the primary face of either proportional family.
    if let Some(fallbacks) = fonts.families.get(&FontFamily::Proportional) {
        regular.extend(fallbacks.iter().cloned());
        semibold.extend(fallbacks.iter().cloned());
    }
    fonts.families.insert(FontFamily::Proportional, regular);
    fonts
        .families
        .insert(FontFamily::Name(SEMIBOLD_FAMILY.into()), semibold);
    // Previews use the platform's monospace face, with egui's Hack after it
    // for glyphs the system face lacks.
    if let Some(face) = monospace {
        fonts
            .font_data
            .insert(SYSTEM_MONOSPACE.into(), Arc::new(face.font));
        fonts
            .families
            .entry(FontFamily::Monospace)
            .or_default()
            .insert(0, SYSTEM_MONOSPACE.into());
    }
    fonts
}

/// The first readable regular face of the platform's monospace font.
fn system_monospace() -> Option<SystemFace> {
    monospace_candidates().into_iter().find_map(|path| {
        let font = select_face(read_font(&path)?, 400.0)?;
        Some(SystemFace { font, path })
    })
}

#[cfg(target_os = "macos")]
fn monospace_candidates() -> Vec<PathBuf> {
    [
        "/System/Library/Fonts/SFNSMono.ttf",
        "/System/Library/Fonts/Menlo.ttc",
    ]
    .map(PathBuf::from)
    .to_vec()
}

#[cfg(target_os = "windows")]
fn monospace_candidates() -> Vec<PathBuf> {
    let windows = std::env::var_os("WINDIR")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(r"C:\Windows"));
    vec![windows.join("Fonts").join("consola.ttf")]
}

#[cfg(not(any(target_os = "macos", target_os = "windows")))]
fn monospace_candidates() -> Vec<PathBuf> {
    [
        "/usr/share/fonts/truetype/noto/NotoSansMono-Regular.ttf",
        "/usr/share/fonts/truetype/dejavu/DejaVuSansMono.ttf",
        "/usr/share/fonts/truetype/ubuntu/UbuntuMono-R.ttf",
    ]
    .map(PathBuf::from)
    .to_vec()
}

fn system_pair() -> Option<FontPair> {
    // Use a pair from one family. A missing semibold face must not silently turn
    // headings into regular/light text or mix unrelated primary typefaces.
    for candidates in system_candidates() {
        let regular_weight = 400.0;
        let semibold_weight = if cfg!(target_os = "macos") {
            590.0
        } else {
            600.0
        };
        let mut regular = None;
        let mut semibold = None;
        for path in candidates {
            let Some(bytes) = read_font(&path) else {
                continue;
            };
            if regular.is_none() {
                regular = select_face(Arc::clone(&bytes), regular_weight)
                    .map(|font| (font, path.clone()));
            }
            if semibold.is_none() {
                semibold = select_face(bytes, semibold_weight).map(|font| (font, path));
            }
            if regular.is_some() && semibold.is_some() {
                break;
            }
        }
        if let (Some((regular, regular_path)), Some((semibold, semibold_path))) =
            (regular, semibold)
        {
            return Some(FontPair {
                regular,
                semibold,
                regular_path,
                semibold_path,
                regular_weight,
                semibold_weight,
            });
        }
    }
    None
}

fn read_font(path: &Path) -> Option<Arc<Vec<u8>>> {
    let file = File::open(path).ok()?;
    let metadata = file.metadata().ok()?;
    if !metadata.is_file() || metadata.len() == 0 || metadata.len() > MAX_FONT_BYTES {
        return None;
    }
    let mut bytes = Vec::new();
    file.take(MAX_FONT_BYTES + 1).read_to_end(&mut bytes).ok()?;
    if bytes.len() as u64 > MAX_FONT_BYTES {
        return None;
    }
    Some(Arc::new(bytes))
}

fn select_face(bytes: Arc<Vec<u8>>, weight: f32) -> Option<FontData> {
    for (index, font) in FontRef::fonts(bytes.as_slice()).take(MAX_FACES).enumerate() {
        let Ok(font) = font else { continue };
        let attributes = font.attributes();
        if attributes.style != Style::Normal || attributes.stretch != Stretch::NORMAL {
            continue;
        }
        if ['A', 'a', '0', ' ']
            .into_iter()
            .any(|character| font.charmap().map(character).is_none())
        {
            continue;
        }

        let mut data = FontData::from_blob(bytes.clone(), index as u32);
        let axes = font.axes();
        if let Some(axis) = axes.iter().find(|axis| axis.tag() == Tag::new(b"wght")) {
            let Some(value) = variable_weight(&font, &axis, weight) else {
                continue;
            };
            data.tweak.coords.push(b"wght", value);
        } else if (attributes.weight.value() - weight).abs() > 1.0 {
            continue;
        }
        // egui does not derive the optical-size axis from FontId's point size.
        // Choose the text-sized design for this compact desktop UI, rather than
        // a system variable font's potentially large display-size default.
        if let Some(axis) = axes.iter().find(|axis| axis.tag() == Tag::new(b"opsz")) {
            if axis.min_value() > axis.max_value() {
                continue;
            }
            // Core Text reports opsz=17 for regular and semibold system
            // fonts at the workspace's 11–17 point sizes on macOS.
            let optical_size: f32 = if cfg!(target_os = "macos") {
                17.0
            } else {
                14.0
            };
            data.tweak.coords.push(
                b"opsz",
                optical_size.clamp(axis.min_value(), axis.max_value()),
            );
        }
        return Some(data);
    }
    None
}

fn variable_weight(font: &FontRef<'_>, axis: &skrifa::Axis, weight: f32) -> Option<f32> {
    let range = axis.min_value()..=axis.max_value();
    if range.contains(&weight) {
        return Some(weight);
    }
    // Some older system fonts use a nonstandard weight coordinate range. Prefer
    // their named instances over guessing that 400/600 or TTC face zero applies.
    for instance in font.named_instances().iter().take(MAX_NAMED_INSTANCES) {
        let Some(name) = font
            .localized_strings(instance.subfamily_name_id())
            .english_or_first()
        else {
            continue;
        };
        let name: String = name.chars().collect();
        let matches = if weight == 400.0 {
            name.eq_ignore_ascii_case("regular")
        } else {
            name.eq_ignore_ascii_case("semibold") || name.eq_ignore_ascii_case("semi bold")
        };
        if matches
            && let Some(value) = instance.user_coords().nth(axis.index())
            && range.contains(&value)
        {
            return Some(value);
        }
    }
    None
}

#[cfg(target_os = "macos")]
fn system_candidates() -> Vec<Vec<PathBuf>> {
    vec![
        [
            "/System/Library/Fonts/SFNS.ttf",
            "/System/Library/Fonts/SFNS.ttc",
            "/System/Library/Fonts/SFNSText.ttf",
            "/System/Library/Fonts/SFNSDisplay.ttf",
        ]
        .map(PathBuf::from)
        .to_vec(),
    ]
}

#[cfg(target_os = "windows")]
fn system_candidates() -> Vec<Vec<PathBuf>> {
    let windows = std::env::var_os("WINDIR")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(r"C:\Windows"));
    let fonts = windows.join("Fonts");
    vec![
        vec![fonts.join("SegUIVar.ttf")],
        vec![fonts.join("segoeui.ttf"), fonts.join("seguisb.ttf")],
    ]
}

#[cfg(not(any(target_os = "macos", target_os = "windows")))]
fn system_candidates() -> Vec<Vec<PathBuf>> {
    [
        &[
            "/usr/share/fonts/truetype/noto/NotoSans-Regular.ttf",
            "/usr/share/fonts/truetype/noto/NotoSans-SemiBold.ttf",
        ][..],
        &[
            "/usr/share/fonts/truetype/open-sans/OpenSans-Regular.ttf",
            "/usr/share/fonts/truetype/open-sans/OpenSans-Semibold.ttf",
        ],
        &["/usr/share/fonts/cantarell/Cantarell-VF.otf"],
    ]
    .into_iter()
    .map(|family| family.iter().map(PathBuf::from).collect())
    .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(windows)]
    #[test]
    fn windows_uses_both_weights_of_the_variable_system_font_when_available() {
        let path =
            PathBuf::from(std::env::var_os("WINDIR").unwrap_or_else(|| r"C:\Windows".into()))
                .join("Fonts")
                .join("SegUIVar.ttf");
        let Some(bytes) = read_font(&path) else {
            // The static pair remains available on older Windows systems.
            return;
        };
        if select_face(bytes.clone(), 400.).is_none() || select_face(bytes, 600.).is_none() {
            return;
        }
        let pair = system_pair().expect("a usable variable pair");
        assert_eq!(pair.regular_path, path);
        assert_eq!(pair.semibold_path, path);
        for (face, expected) in [(pair.regular, 400.), (pair.semibold, 600.)] {
            assert!(
                face.tweak
                    .coords
                    .as_ref()
                    .iter()
                    .any(|(axis, weight)| { axis == b"wght" && *weight == expected })
            );
        }
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn retina_macos_text_uses_coretext_like_rasterization_options() {
        use egui::epaint::FontColorTransferFunction as Transfer;

        let mut light = egui::Style::default();
        light.visuals = egui::Visuals::light();
        apply_transfer(&mut light, true);
        assert_eq!(
            light.visuals.text_options.color_transfer_function,
            Transfer::Off
        );
        assert!(!light.visuals.text_options.font_hinting);
        assert!(light.visuals.text_options.subpixel_binning);

        let mut dark = egui::Style::default();
        dark.visuals = egui::Visuals::dark();
        apply_transfer(&mut dark, true);
        assert_eq!(
            dark.visuals.text_options.color_transfer_function,
            Transfer::DARK_MODE_DEFAULT
        );
        assert!(!dark.visuals.text_options.font_hinting);
        assert!(dark.visuals.text_options.subpixel_binning);
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn macos_font_instances_use_appkit_weights() {
        let pair = system_pair().expect("the macOS system font pair");
        assert_eq!(pair.regular_weight, 400.0);
        assert_eq!(pair.semibold_weight, 590.0);
        for face in [&pair.regular, &pair.semibold] {
            assert!(
                face.tweak
                    .coords
                    .as_ref()
                    .iter()
                    .any(|(tag, value)| { tag == b"opsz" && *value == 17.0 })
            );
        }
        assert!(
            pair.regular
                .tweak
                .coords
                .as_ref()
                .iter()
                .any(|(tag, value)| tag == b"wght" && *value == 400.0)
        );
        assert!(
            pair.semibold
                .tweak
                .coords
                .as_ref()
                .iter()
                .any(|(tag, value)| tag == b"wght" && *value == 590.0)
        );
    }

    #[test]
    fn windows_text_size_scales_every_face_including_fallbacks() {
        let baseline = definitions(None, None);
        for (setting, expected) in [
            (0, 1.0),
            (100, 1.0),
            (150, 1.5),
            (225, 2.25),
            (u32::MAX, 1.0),
        ] {
            let mut scaled = baseline.clone();
            scale_text(&mut scaled, setting);
            for (name, face) in &scaled.font_data {
                assert_eq!(
                    face.tweak.scale,
                    baseline.font_data[name].tweak.scale * expected,
                    "font {name} at {setting}%"
                );
            }
        }
    }

    #[test]
    fn embedded_faces_have_distinct_genuine_weights_and_cyrillic_glyphs() {
        let fonts = definitions(None, None);
        for (family, expected_name, weight) in [
            (FontFamily::Proportional, REGULAR_FONT, 400.0),
            (
                FontFamily::Name(SEMIBOLD_FAMILY.into()),
                SEMIBOLD_FONT,
                600.0,
            ),
        ] {
            let name = &fonts.families[&family][0];
            assert_eq!(name, expected_name);
            let data = &fonts.font_data[name];
            let font = FontRef::from_index(data.bytes(), data.index).unwrap();
            assert_eq!(font.attributes().weight.value(), weight);
            for character in "Archive Привет 0123".chars() {
                assert!(font.charmap().map(character).is_some(), "{character}");
            }
        }
        assert_ne!(regular(14.0).family, semibold(14.0).family);
    }

    #[test]
    fn malformed_and_wrong_weight_fonts_are_not_installed_as_system_faces() {
        assert!(select_face(Arc::new(b"not a font".to_vec()), 400.0).is_none());
        assert!(select_face(Arc::new(REGULAR_BYTES.to_vec()), 600.0).is_none());
        assert!(select_face(Arc::new(SEMIBOLD_BYTES.to_vec()), 400.0).is_none());
    }

    #[test]
    fn collection_face_indices_select_semibold_after_regular() {
        // Construct a TTC from our two licensed, unmodified SFNTs in memory.
        // Table offsets in TTC are absolute from the collection's beginning.
        let mut collection = b"ttcf\0\x01\0\0\0\0\0\x02".to_vec();
        collection.resize(20, 0);
        for (index, source) in [REGULAR_BYTES, SEMIBOLD_BYTES].into_iter().enumerate() {
            while !collection.len().is_multiple_of(4) {
                collection.push(0);
            }
            let start = collection.len();
            collection[12 + index * 4..16 + index * 4]
                .copy_from_slice(&(start as u32).to_be_bytes());
            collection.extend_from_slice(source);
            let tables = u16::from_be_bytes(source[4..6].try_into().unwrap());
            for table in 0..usize::from(tables) {
                let offset = start + 12 + table * 16 + 8;
                let old = u32::from_be_bytes(collection[offset..offset + 4].try_into().unwrap());
                collection[offset..offset + 4].copy_from_slice(&(old + start as u32).to_be_bytes());
            }
        }
        let bytes = Arc::new(collection);
        let regular = select_face(Arc::clone(&bytes), 400.0).unwrap();
        let semibold = select_face(bytes, 600.0).unwrap();
        assert_eq!(regular.index, 0);
        assert_eq!(semibold.index, 1);
        assert!(Arc::ptr_eq(&regular.font, &semibold.font));
        let semibold_font = FontRef::from_index(semibold.bytes(), semibold.index).unwrap();
        assert_eq!(semibold_font.attributes().weight.value(), 600.0);
    }
}
