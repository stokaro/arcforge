//! Finds fonts for the text of a PDF whose fonts are not in the file.
//!
//! The font with the same name is taken from the computer. If it is not installed, one of the
//! Foxit fonts in hayro stands in. These have about 230 Latin characters.
//!
//! Such text often has the glyph numbers of the missing font and nothing that says which
//! characters they are. Other fonts, and other versions of the same font, have other glyphs at
//! these numbers. A number is shown only if its character is known, or if the widths in the PDF
//! show that the installed font has the same glyph there. All others are left out: a missing
//! character is better than a wrong one.

use std::cmp::Reverse;
use std::collections::HashMap;
use std::hash::{BuildHasher as _, RandomState};
use std::sync::{Arc, LazyLock, Mutex, PoisonError};

use fontique::{Blob, Collection, CollectionOptions, FontInfo, FontStyle, FontWidth, SourceCache};
use hayro::hayro_syntax::limits::check;
use hayro_font::{
    FallbackFontQuery, FontQuery, FontResolverFn, NumberedGlyph, ResolvedFont, StandardFont,
};
use skrifa::instance::{LocationRef, Size};
use skrifa::string::StringId;
use skrifa::{FontRef, GlyphId, MetadataProvider as _};

/// The characters of the glyphs from number 3 in Arial, Times New Roman and Courier New.
///
/// The middle dot and the macron are there twice, for two characters that look the same.
const NUMBERED: &str = " !\"#$%&'()*+,-./0123456789:;<=>?@ABCDEFGHIJKLMNOPQRSTUVWXYZ[\\]^_\
    `abcdefghijklmnopqrstuvwxyz{|}~ÄÅÇÉÑÖÜáàâäãåçéèêëíìîïñóòôöõúùûü†\
    °¢£§•¶ß®©™´¨≠ÆØ∞±≤≥¥µ∂∑∏π∫ªºΩæø¿¡¬√ƒ≈∆«»…ÀÃÕŒœ–—“”‘’÷◊ÿŸ⁄€‹›ﬁﬂ‡·\
    ‚„‰ÂÊÁËÈÍÎÏÌÓÔÒÚÛÙıˆ˜¯˘˙˚¸˝˛ˇŁłŠšŽž¦ÐðÝýÞþ−×¹²³½¼¾₣ĞğİŞşĆćČčđ¯·";
const FIRST_NUMBERED: u32 = 3;
const LAST_NUMBERED: u32 = 257;

/// Fonts with these numbers.
struct Family {
    name: &'static str,
    /// The last number that is the same in all their styles.
    last: u32,
    /// The standard fonts in which the ASCII characters have the widths of this family.
    same_widths: &'static [StandardFont],
}

const fn family(name: &'static str, last: u32, same_widths: &'static [StandardFont]) -> Family {
    Family {
        name,
        last,
        same_widths,
    }
}

const FAMILIES: [Family; 11] = [
    family(
        "arial",
        LAST_NUMBERED,
        &[StandardFont::Helvetica, StandardFont::HelveticaBold],
    ),
    family("arialblack", 171, &[]),
    family("arialnarrow", 171, &[]),
    family("comicsansms", 171, &[]),
    family("couriernew", LAST_NUMBERED, &[StandardFont::Courier]),
    family("georgia", LAST_NUMBERED, &[]),
    family("impact", 171, &[]),
    family("tahoma", LAST_NUMBERED, &[]),
    family(
        "timesnewroman",
        LAST_NUMBERED,
        &[
            StandardFont::TimesRoman,
            StandardFont::TimesBold,
            StandardFont::TimesItalic,
            StandardFont::TimesBoldItalic,
        ],
    ),
    family("trebuchetms", 171, &[]),
    family("verdana", LAST_NUMBERED, &[]),
];
/// The words after the family in the name of a font that say nothing else about it.
const STYLES: [&str; 8] = [
    "bold", "italic", "oblique", "regular", "normal", "roman", "ps", "mt",
];
/// The start of the names of fonts that have symbols at the codes of letters.
const SYMBOL_FONTS: [&str; 6] = [
    "bookshelfsymbol",
    "marlett",
    "monotypesorts",
    "mtextra",
    "webdings",
    "wingdings",
];

/// Larger fonts are not used, because the renderer reads the whole file for each page.
const MAX_FONT_BYTES: usize = 64 << 20;
/// How far the widths in the PDF may be from those in the font, in hundredths of a unit. Some
/// programs round them, and others leave out the fraction.
const ROUNDED: u32 = 100;
/// How far apart the numbers are whose widths are compared together.
const NEAR: u32 = 32;

/// The fonts of a computer.
pub(super) struct Fonts {
    collection: Collection,
    /// All fonts by their PostScript names, listed when a PDF first needs that.
    names: Option<HashMap<String, FontInfo>>,
}

impl Fonts {
    pub(super) fn new(collection: Collection) -> Self {
        Self {
            collection,
            names: None,
        }
    }

    fn with_postscript_name(&mut self, name: &str) -> Option<&FontInfo> {
        if self.names.is_none() {
            self.names = Some(postscript_names(&mut self.collection));
        }
        self.names.as_ref()?.get(name)
    }
}

pub(super) type Installed = Arc<Mutex<Fonts>>;

/// The fonts of this computer. The first call lists them, which takes a moment.
pub(super) fn installed() -> Installed {
    static FONTS: LazyLock<Installed> = LazyLock::new(|| {
        Arc::new(Mutex::new(Fonts::new(Collection::new(CollectionOptions {
            shared: false,
            system_fonts: true,
        }))))
    });
    Arc::clone(&FONTS)
}

/// Finds the fonts for one document.
pub(super) fn resolver(installed: fn() -> Installed) -> FontResolverFn {
    let found = Mutex::new(HashMap::new());
    // A PDF can use one font under many names, and each file is mapped into memory only once.
    let files = Mutex::new(SourceCache::default());
    let state = RandomState::new();
    Arc::new(move |query| {
        let query = match query {
            FontQuery::Standard(standard) => return Some(standard.get_font_data()),
            FontQuery::Fallback(query) => query,
        };
        let key = state.hash_one(query);
        let known = |found: &Mutex<HashMap<u64, ResolvedFont>>| {
            let found = found.lock().unwrap_or_else(PoisonError::into_inner);
            found.get(&key).cloned()
        };
        if let Some(font) = known(&found) {
            return Some(font);
        }
        let font = {
            let mut files = files.lock().unwrap_or_else(PoisonError::into_inner);
            resolve(query, installed, &mut files)
        };
        let mut found = found.lock().unwrap_or_else(PoisonError::into_inner);
        found.insert(key, font.clone());
        Some(font)
    })
}

fn resolve(
    query: &FallbackFontQuery,
    installed: fn() -> Installed,
    files: &mut SourceCache,
) -> ResolvedFont {
    let standard = query.pick_standard_font();
    let name = query.post_script_name.as_deref().unwrap_or_default();
    let family = numbered_family(name);
    let known = NUMBERED
        .chars()
        .zip(FIRST_NUMBERED..=family.map_or(0, |family| family.last));
    let in_standard_fonts = family.is_some_and(|family| {
        family.same_widths.iter().any(|font| {
            widths_agree(&query.numbers, |character| {
                let width = font.character_width(character)?;
                Some((width * 100.0).round() as u32)
            })
        })
    });

    // The Foxit fonts are made for the names of the standard fonts. Those with symbols are right
    // for all fonts that hayro takes for Symbol or Zapf Dingbats.
    let has_own = name == standard.postscript_name()
        || matches!(standard, StandardFont::Symbol | StandardFont::ZapfDingBats);
    if !name.is_empty() && !has_own {
        let fonts = installed();
        let mut fonts = fonts.lock().unwrap_or_else(PoisonError::into_inner);
        let found = find(&mut fonts, files, name);
        drop(fonts);
        if let Some((data, index)) = found
            && let Ok(font) = FontRef::from_index(data.as_ref(), index)
        {
            let advances = advances(&font);
            let map = font.charmap();
            let is_known = in_standard_fonts
                || widths_agree(&query.numbers, |character| {
                    advances.get(map.map(character)?.to_u32() as usize).copied()
                });
            let characters = known
                .filter(|(character, _)| is_known && map.map(*character).is_some())
                .map(|(character, number)| (number, NumberedGlyph::Character(character)));
            let same = same_numbers(&advances, &ascii(&font), &query.numbers)
                .into_iter()
                .map(|number| (number, NumberedGlyph::Same));
            return ResolvedFont {
                numbers: Arc::new(characters.chain(same).collect()),
                data: Arc::new(data),
                index,
            };
        }
    }

    // The widths of the other families are known only from an installed font.
    let is_known = in_standard_fonts || family.is_some_and(|family| family.same_widths.is_empty());
    // The text of a symbol font has the codes of letters. The Foxit font with dingbats has no
    // letters, so nothing is shown for them.
    let squashed = squash(name);
    let is_symbols = SYMBOL_FONTS.iter().any(|font| squashed.starts_with(font));
    let stand_in = if is_symbols {
        StandardFont::ZapfDingBats
    } else {
        standard
    };
    ResolvedFont {
        numbers: Arc::new(
            known
                .filter(|_| is_known)
                .map(|(character, number)| (number, NumberedGlyph::Character(character)))
                .collect(),
        ),
        ..stand_in.get_font_data()
    }
}

/// The family of the font `name`, if the characters of its first glyphs are known.
fn numbered_family(name: &str) -> Option<&'static Family> {
    let name = squash(name);
    FAMILIES.iter().find(|family| {
        name.strip_prefix(family.name)
            .is_some_and(|rest| style(rest).is_some())
    })
}

/// Whether the ASCII characters at the glyph numbers of [`NUMBERED`] have the widths in the PDF.
///
/// Some programs give the glyphs of a subset new numbers, and then nearly all widths differ. One
/// in five may differ, because other programs write the widths after kerning. Only ASCII is
/// compared: a few other characters have other widths in another version of the same font.
fn widths_agree(pdf: &[(u32, u32)], width: impl Fn(char) -> Option<u32>) -> bool {
    let (mut compared, mut different) = (0, 0);
    for (character, number) in NUMBERED.chars().zip(FIRST_NUMBERED..) {
        if character.is_ascii()
            && let Ok(place) = pdf.binary_search_by_key(&number, |(number, _)| *number)
            && let Some(width) = width(character)
        {
            compared += 1;
            different += usize::from(width.abs_diff(pdf[place].1) > ROUNDED);
        }
    }
    different * 5 <= compared
}

/// The letters and digits of a font name, without the encoding that some programs add.
fn squash(name: &str) -> String {
    let name = ["-Identity-H", "-Identity-V"]
        .iter()
        .find_map(|encoding| name.strip_suffix(encoding))
        .unwrap_or(name);
    name.chars()
        .filter(|character| character.is_alphanumeric())
        .flat_map(char::to_lowercase)
        .collect()
}

/// Whether a font is bold and whether it is italic, if `name` has only the words for that.
fn style(mut name: &str) -> Option<(bool, bool)> {
    let (mut bold, mut italic) = (false, false);
    while !name.is_empty() {
        let (word, rest) = STYLES
            .iter()
            .find_map(|word| Some((*word, name.strip_prefix(word)?)))?;
        bold |= word == "bold";
        italic |= matches!(word, "italic" | "oblique");
        name = rest;
    }
    Some((bold, italic))
}

/// The installed font that a PDF calls `name`, and its index in the file.
fn find(fonts: &mut Fonts, files: &mut SourceCache, name: &str) -> Option<(Blob<u8>, u32)> {
    let name = squash(name);
    if name.is_empty() {
        return None;
    }
    let installed = &mut fonts.collection;
    let mut families: Vec<_> = installed
        .family_names()
        .filter_map(|family| {
            let rest = name.strip_prefix(&squash(family))?;
            (rest.len() < name.len()).then(|| (family.to_owned(), style(rest)))
        })
        .collect();
    families.sort_by_key(|(family, _)| Reverse(family.len()));
    let families: Vec<_> = families
        .into_iter()
        .filter_map(|(family, style)| Some((installed.family_by_name(&family)?, style)))
        .collect();
    let in_families = || {
        families
            .iter()
            .flat_map(|(family, style)| family.fonts().iter().map(move |font| (font, *style)))
    };

    in_families()
        .find_map(|(font, _)| {
            let data = font.load(Some(files))?;
            is_called(&data, font.index(), &name).then_some((data, font.index()))
        })
        .or_else(|| {
            let (font, _) = in_families().find(|(font, style)| {
                style.is_some_and(|(bold, italic)| {
                    font.weight().value() == if bold { 700.0 } else { 400.0 }
                        && (font.style() != FontStyle::Normal) == italic
                        && font.width() == FontWidth::NORMAL
                })
            })?;
            Some((font.load(Some(files))?, font.index()))
        })
        // The name of a font need not start with that of its family.
        .or_else(|| {
            let font = fonts.with_postscript_name(&name)?;
            Some((font.load(Some(files))?, font.index()))
        })
        .filter(|(data, index)| is_usable(data, *index))
}

fn is_called(data: &Blob<u8>, index: u32, name: &str) -> bool {
    FontRef::from_index(data.as_ref(), index).is_ok_and(|font| {
        [StringId::POSTSCRIPT_NAME, StringId::FULL_NAME]
            .into_iter()
            .flat_map(|id| font.localized_strings(id))
            .any(|own| squash(&own.to_string()) == name)
    })
}

/// All installed fonts by their PostScript names. This reads a part of each font file.
fn postscript_names(installed: &mut Collection) -> HashMap<String, FontInfo> {
    let mut families: Vec<_> = installed.family_names().map(str::to_owned).collect();
    families.sort_unstable();
    let mut files = SourceCache::default();
    let mut names = HashMap::new();
    for family in families {
        for font in installed
            .family_by_name(&family)
            .iter()
            .flat_map(|family| family.fonts())
        {
            check();
            let Some(data) = font.load(Some(&mut files)) else {
                continue;
            };
            let Ok(file) = FontRef::from_index(data.as_ref(), font.index()) else {
                continue;
            };
            for name in file.localized_strings(StringId::POSTSCRIPT_NAME) {
                names
                    .entry(squash(&name.to_string()))
                    .or_insert_with(|| font.clone());
            }
        }
    }
    names
}

/// Whether the renderer can draw the font and find its characters.
fn is_usable(data: &Blob<u8>, index: u32) -> bool {
    data.len() <= MAX_FONT_BYTES
        && FontRef::from_index(data.as_ref(), index).is_ok_and(|font| {
            let characters = font.charmap();
            characters.has_map() && font.outline_glyphs().format().is_some()
        })
}

/// The widths of all glyphs in hundredths of a unit, as [`FallbackFontQuery::numbers`] has them.
fn advances(font: &FontRef<'_>) -> Vec<u32> {
    // skrifa scales with fixed-point numbers, which overflow at a size of 100,000.
    let metrics = font.glyph_metrics(Size::unscaled(), LocationRef::default());
    let em = font
        .metrics(Size::unscaled(), LocationRef::default())
        .units_per_em;
    (0..metrics.glyph_count())
        .map(|glyph| {
            let width = metrics
                .advance_width(GlyphId::new(glyph))
                .unwrap_or_default();
            (width * 100_000.0 / f32::from(em)).round() as u32
        })
        .collect()
}

/// The glyphs of the ASCII characters.
fn ascii(font: &FontRef<'_>) -> Vec<(u32, char)> {
    let map = font.charmap();
    ('!'..='~')
        .filter_map(|character| Some((map.map(character)?.to_u32(), character)))
        .collect()
}

/// The numbers of `pdf` at which the installed font has the glyphs that the PDF means.
///
/// `pdf` has the numbers and widths of the glyphs in the text, in order. When a font gets new
/// glyphs or another order, a number stands for another glyph, and nearly always one with another
/// width. One width that differs therefore excludes the font.
///
/// Glyphs such as the digits have one width, and then a font with another order can have the right
/// widths. So the widths next to a number have to fit in one place of the font only.
///
/// Many fonts have rows of glyphs with one width, such as `u ú û ü`, and a number can stand for
/// another glyph of its row. So no glyph beside it may have its width, up to the next number in
/// the PDF with another width. An ASCII letter or digit ends the row too. Otherwise a text with
/// both `h` and `n` would lose them in many fonts, and `research/pdf-fonts` found no wrong
/// character that comes from this.
///
/// Fonts in the order `a á â ã` would lose most of their letters, so a glyph in `ascii` is left
/// out only for another one of these. With another version of a font, `u` can stand for `ú` then.
fn same_numbers(font: &[u32], ascii: &[(u32, char)], pdf: &[(u32, u32)]) -> Vec<u32> {
    // Glyph 0 stands for characters that a font does not have.
    let pdf = &pdf[pdf.partition_point(|(number, _)| *number == 0)..];
    let fits = |&(number, width): &(u32, u32), shift: i64| {
        usize::try_from(i64::from(number) + shift)
            .ok()
            .and_then(|glyph| font.get(glyph))
            .is_some_and(|own| own.abs_diff(width) <= ROUNDED)
    };
    if !pdf.iter().all(|glyph| fits(glyph, 0)) {
        return Vec::new();
    }

    let mut by_width: Vec<_> = (0_u32..)
        .zip(font)
        .map(|(glyph, width)| (*width, glyph))
        .collect();
    by_width.sort_unstable();
    let with_width = |width: u32| {
        let start = by_width.partition_point(|(own, _)| own.saturating_add(ROUNDED) < width);
        let end = by_width.partition_point(|(own, _)| *own <= width.saturating_add(ROUNDED));
        &by_width[start..end]
    };
    let places: Vec<_> = pdf.iter().map(|(_, width)| with_width(*width)).collect();

    let in_ascii = |number: u32| {
        let mut ascii = ascii.iter();
        ascii.find_map(|(glyph, character)| (*glyph == number).then_some(*character))
    };
    let is_alone = |place: usize| {
        let (number, width) = pdf[place];
        let is_same = |own: u32| own.abs_diff(width) <= ROUNDED;
        let ends_row = |(other, own): &&(u32, u32)| {
            !is_same(*own) || in_ascii(*other).is_some_and(|c| c.is_ascii_alphanumeric())
        };
        let (first, last) = (number.saturating_sub(NEAR), number + NEAR);
        let first = pdf[..place]
            .iter()
            .rev()
            .take_while(|(other, _)| *other >= first)
            .find(ends_row)
            .map_or(first, |(other, _)| other + 1);
        let last = pdf[place + 1..]
            .iter()
            .take_while(|(other, _)| *other <= last)
            .find(ends_row)
            .map_or(last, |(other, _)| other - 1);
        (first..=last)
            .filter_map(|glyph| Some((glyph, *font.get(glyph as usize)?)))
            .filter(|(glyph, own)| *glyph != number && is_same(*own))
            .all(|(glyph, _)| in_ascii(number).is_some() && in_ascii(glyph).is_none())
    };

    let (mut start, mut end) = (0, 0);
    pdf.iter()
        .enumerate()
        .filter(|(_, (number, _))| {
            check();
            while pdf[start].0 + NEAR < *number {
                start += 1;
            }
            while pdf
                .get(end)
                .is_some_and(|(other, _)| *other <= number + NEAR)
            {
                end += 1;
            }
            let near = &pdf[start..end];
            let Some((places, (rare, _))) = places[start..end]
                .iter()
                .zip(near)
                .min_by_key(|(places, _)| places.len())
            else {
                return false;
            };
            !places.iter().any(|(_, glyph)| {
                let shift = i64::from(*glyph) - i64::from(*rare);
                shift != 0 && near.iter().all(|glyph| fits(glyph, shift))
            })
        })
        .filter(|(place, _)| is_alone(*place))
        .map(|(_, (number, _))| *number)
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn collection() -> Collection {
        Collection::new(CollectionOptions {
            shared: false,
            system_fonts: false,
        })
    }

    #[test]
    fn a_family_is_known_in_its_usual_spellings() {
        let last_known = |name| numbered_family(name).map_or(0, |family| family.last);
        for name in [
            "Arial",
            "ArialMT",
            "Arial-BoldItalicMT",
            "Arial-ItalicMT,Italic",
            "Times New Roman",
            "TimesNewRomanPSMT-Identity-H",
            "TimesNewRoman,Bold",
            "CourierNewPS-BoldMT",
            "Tahoma-Bold",
        ] {
            assert_eq!(last_known(name), LAST_NUMBERED, "{name}");
        }
        for name in ["Arial-Black", "ArialNarrow-Bold", "TrebuchetMS"] {
            assert_eq!(last_known(name), 171, "{name}");
        }
        for name in [
            "",
            "ArialUnicodeMS",
            "Arial中",
            "Times-Roman",
            "Courier",
            "Calibri",
        ] {
            assert_eq!(last_known(name), 0, "{name}");
        }
        assert_eq!(NUMBERED.chars().count(), 255);
    }

    #[test]
    fn a_font_is_found_by_its_name_and_style_only() {
        let mut installed = collection();
        for font in [
            &include_bytes!("../../assets/fonts/OpenSans-Regular.ttf")[..],
            include_bytes!("../../assets/fonts/OpenSans-Semibold.ttf"),
        ] {
            installed.register_fonts(Blob::from(font.to_vec()), None);
        }
        let (mut installed, mut files) = (Fonts::new(installed), SourceCache::default());
        let mut weight = |name: &str| {
            let (data, index) = find(&mut installed, &mut files, name)?;
            let font = FontRef::from_index(data.as_ref(), index).unwrap();
            Some(font.attributes().weight.value())
        };
        for name in [
            "OpenSans",
            "Open Sans",
            "OpenSans-Regular",
            "OpenSans,Regular",
        ] {
            assert_eq!(weight(name), Some(400.0), "{name}");
        }
        for name in [
            "OpenSans-Semibold",
            "OpenSans-SemiBold",
            "Open Sans Semibold",
        ] {
            assert_eq!(weight(name), Some(600.0), "{name}");
        }
        for name in [
            "",
            "Open",
            "OpenSans-Bold",
            "OpenSans-Italic",
            "OpenSans-Semibold,Italic",
            "OpenSansLight",
            "OpenSansHebrew-Regular",
            "Sans",
        ] {
            assert_eq!(weight(name), None, "{name}");
        }
    }

    #[test]
    fn a_font_is_found_by_its_postscript_name_in_any_family() {
        let mut installed = collection();
        installed.register_fonts(
            Blob::from(include_bytes!("../../assets/fonts/OpenSans-Semibold.ttf").to_vec()),
            Some(fontique::FontInfoOverride {
                family_name: Some("Hiragino Sans"),
                ..Default::default()
            }),
        );
        let (mut installed, mut files) = (Fonts::new(installed), SourceCache::default());
        assert!(find(&mut installed, &mut files, "OpenSans-Semibold").is_some());
        assert!(find(&mut installed, &mut files, "OpenSans").is_none());
    }

    #[test]
    fn a_font_file_is_in_memory_only_once() {
        fn from_files() -> Installed {
            static FONTS: LazyLock<Installed> = LazyLock::new(|| {
                let mut fonts = collection();
                fonts.load_fonts_from_paths([concat!(env!("CARGO_MANIFEST_DIR"), "/assets/fonts")]);
                Arc::new(Mutex::new(Fonts::new(fonts)))
            });
            Arc::clone(&FONTS)
        }
        let resolver = resolver(from_files);
        let file = |numbers| {
            let query = FontQuery::Fallback(FallbackFontQuery {
                post_script_name: Some("OpenSans".to_owned()),
                numbers,
                ..Default::default()
            });
            resolver(&query).unwrap().data
        };
        let (one, other) = (file(vec![]), file(vec![(3, 26_000)]));
        assert_eq!((*one).as_ref().len(), 217_360);
        assert_eq!((*one).as_ref().as_ptr(), (*other).as_ref().as_ptr());
    }

    #[test]
    fn widths_have_the_unit_of_the_pdf() {
        let font = include_bytes!("../../assets/fonts/OpenSans-Regular.ttf");
        let font = FontRef::new(font).unwrap();
        let widths = advances(&font);
        let width = |character| widths[font.charmap().map(character).unwrap().to_u32() as usize];
        assert_eq!(
            (width(' '), width('W'), width('@')),
            (25_977, 92_578, 89_893)
        );
    }

    #[test]
    fn numbers_are_the_same_only_where_the_widths_fit_one_place() {
        // Ten digits of one width between letters, and far away ten more of these.
        let mut font: Vec<u32> = (0..200).map(|glyph| 20_000 + glyph * 300).collect();
        font[20..30].fill(55_000);
        font[180..190].fill(55_000);
        let digits: Vec<_> = (20..30).zip('0'..='9').collect();
        let widths = |numbers: &[u32]| -> Vec<_> {
            numbers
                .iter()
                .map(|number| (*number, font[*number as usize]))
                .collect()
        };

        assert_eq!(
            same_numbers(&font, &digits, &widths(&[0, 40, 41])),
            [40, 41]
        );
        // Ten digits in a row fit in this place only, if a letter is near.
        let text: Vec<_> = (20..32).collect();
        assert_eq!(same_numbers(&font, &digits, &widths(&text)), text);
        // The letter 31 tells the place of these two, but not which digits they are.
        assert_eq!(same_numbers(&font, &digits, &widths(&[21, 24, 31])), [31]);
        assert_eq!(same_numbers(&font, &digits, &widths(&[21, 24, 100])), [100]);
        // Rounded widths are the same.
        assert_eq!(same_numbers(&font, &digits, &[(40, font[40] + 99)]), [40]);
        // One other width, or a number that the font does not have, is another font.
        assert!(same_numbers(&font, &digits, &[(40, font[40]), (41, 90_000)]).is_empty());
        assert!(same_numbers(&font, &digits, &[(40, font[40]), (200, font[41])]).is_empty());
        assert!(same_numbers(&font, &digits, &[]).is_empty());
        assert!(same_numbers(&[], &digits, &[(1, 500)]).is_empty());
    }

    #[test]
    fn a_glyph_that_can_be_another_one_of_its_row_is_left_out() {
        // Such as `u ú û ü`.
        let mut font: Vec<u32> = (0..100).map(|glyph| 20_000 + glyph * 300).collect();
        font[60..64].fill(55_000);
        let shown = |ascii: &[(u32, char)], numbers: &[u32]| {
            let pdf: Vec<_> = numbers
                .iter()
                .map(|number| (*number, font[*number as usize]))
                .collect();
            same_numbers(&font, ascii, &pdf)
        };
        let u = [(60, 'u')];
        assert_eq!(shown(&u, &[50, 62, 70]), [50, 70]);
        // A text with all of them does not show their order.
        assert_eq!(shown(&u, &[59, 60, 61, 62, 63, 64]), [59, 60, 64]);

        // The ASCII letter is shown, also where the other ones are not.
        assert_eq!(shown(&u, &[50, 60, 70]), [50, 60, 70]);
        assert_eq!(shown(&u, &[50, 60, 62, 70]), [50, 60, 70]);
        // Two of these can have changed places, such as `<` and `>`.
        let signs = [(60, '<'), (61, '>')];
        assert_eq!(shown(&signs, &[50, 60, 70]), [50, 70]);
        assert_eq!(shown(&signs, &[50, 60, 61, 70]), [50, 70]);
    }
}
