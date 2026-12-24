//! Stands in for the fonts that a PDF uses and does not contain.
//!
//! Such a PDF often has the glyph numbers of the missing font and nothing that says which
//! characters they are. hayro takes the glyphs with these numbers from its own fonts, which have
//! another order, and shows other characters. The fonts made here have the right character for a
//! number where it is known, and nothing where it is not.

use std::collections::HashMap;
use std::sync::{Arc, Mutex, PoisonError};

use hayro::hayro_interpret::FontResolverFn;
use hayro::hayro_interpret::font::{FontData, FontQuery, OutlineGlyph, StandardFont};

/// The characters of the glyphs from number 3 in Arial, Times New Roman and Courier New.
///
/// The middle dot and the macron are there twice, for two characters that look the same.
const NUMBERED: &str = " !\"#$%&'()*+,-./0123456789:;<=>?@ABCDEFGHIJKLMNOPQRSTUVWXYZ[\\]^_\
    `abcdefghijklmnopqrstuvwxyz{|}~ÄÅÇÉÑÖÜáàâäãåçéèêëíìîïñóòôöõúùûü†\
    °¢£§•¶ß®©™´¨≠ÆØ∞±≤≥¥µ∂∑∏π∫ªºΩæø¿¡¬√ƒ≈∆«»…ÀÃÕŒœ–—“”‘’÷◊ÿŸ⁄€‹›ﬁﬂ‡·\
    ‚„‰ÂÊÁËÈÍÎÏÌÓÔÒÚÛÙıˆ˜¯˘˙˚¸˝˛ˇŁłŠšŽž¦ÐðÝýÞþ−×¹²³½¼¾₣ĞğİŞşĆćČčđ¯·";
const FIRST_NUMBERED: u16 = 3;
const LAST_NUMBERED: u16 = 257;

/// Fonts with these numbers, up to the last one that is the same in all their styles.
const FAMILIES: [(&str, u16); 11] = [
    ("arial", LAST_NUMBERED),
    ("arialblack", 171),
    ("arialnarrow", 171),
    ("comicsansms", 171),
    ("couriernew", LAST_NUMBERED),
    ("georgia", LAST_NUMBERED),
    ("impact", 171),
    ("tahoma", LAST_NUMBERED),
    ("timesnewroman", LAST_NUMBERED),
    ("trebuchetms", 171),
    ("verdana", LAST_NUMBERED),
];
const STYLES: [&str; 7] = [
    "bold",
    "italic",
    "oblique",
    "regular",
    "ps",
    "mt",
    "identityh",
];

/// The characters of the first strings that the CFF format defines, from number 1.
const CFF_STRINGS: &str = " !\"#$%&’()*+,-./0123456789:;<=>?@ABCDEFGHIJKLMNOPQRSTUVWXYZ[\\]^_\
    ‘abcdefghijklmnopqrstuvwxyz{|}~¡¢£⁄¥ƒ§¤'“«‹›ﬁﬂ–†‡·¶•‚„”»…‰¿`´ˆ˜¯\
    ˘˙¨˚¸˝˛ˇ—ÆªŁØŒºæıłøœß¹¬µ™Ð½±Þ¼÷¦°þ¾²®−ð×³©ÁÂÄÀÅÃÇÉÊËÈÍÎÏÌÑÓÔÖÒÕŠ\
    ÚÛÜÙÝŸŽáâäàåãçéêëèíîïìñóôöòõšúûüùýÿž";
/// The number of the first string that a font defines.
const CFF_OWN_STRINGS: usize = 391;

/// Where the glyphs begin that are found by name. A PDF does not use these numbers: they are too
/// high for a glyph, and text has no characters with these codes.
const NAMED: u16 = 0xD800;

/// The last number for which a standard font has the glyphs of all the fonts that it stands for.
pub(super) type Numbers = HashMap<&'static str, u16>;

/// Finds out which missing fonts a page uses by number.
#[derive(Default)]
pub(super) struct Probe {
    /// The fonts that hayro got. It asks for some without the name of the missing font.
    given: Mutex<Vec<(StandardFont, FontData)>>,
}

impl Probe {
    pub(super) fn resolver(self: &Arc<Self>) -> FontResolverFn {
        let probe = Arc::clone(self);
        Arc::new(move |query| {
            let font = match query {
                FontQuery::Standard(standard) => {
                    let font = numbered(*standard, LAST_NUMBERED)?;
                    probe.given().push((*standard, Arc::clone(&font)));
                    font
                }
                FontQuery::Fallback(_) => missing(query, &Numbers::new())?,
            };
            Some((font, 0))
        })
    }

    /// Adds what `glyph` says about the numbers.
    pub(super) fn see(&self, glyph: &OutlineGlyph, numbers: &mut Numbers) {
        let given = self.given();
        if given.is_empty() || !(1..u32::from(NAMED)).contains(&glyph.glyph_id().to_u32()) {
            return;
        }
        let Some(font) = glyph.font_data() else {
            return;
        };
        if let Some((standard, _)) = given.iter().find(|(_, data)| Arc::ptr_eq(data, &font.data)) {
            let last = font.postscript_name.as_deref().map_or(0, last_known);
            numbers
                .entry(standard.postscript_name())
                .and_modify(|known| *known = last.min(*known))
                .or_insert(last);
        }
    }

    fn given(&self) -> std::sync::MutexGuard<'_, Vec<(StandardFont, FontData)>> {
        self.given.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

pub(super) fn resolver(numbers: Numbers) -> FontResolverFn {
    Arc::new(move |query| Some((missing(query, &numbers)?, 0)))
}

fn missing(query: &FontQuery, numbers: &Numbers) -> Option<FontData> {
    let (standard, last) = match query {
        FontQuery::Standard(standard) => {
            (*standard, numbers.get(standard.postscript_name()).copied())
        }
        FontQuery::Fallback(query) => (
            query.pick_standard_font(),
            query.post_script_name.as_deref().map(last_known),
        ),
    };
    numbered(standard, last.unwrap_or(0))
}

/// The last glyph number of the font `name` with a known character.
fn last_known(name: &str) -> u16 {
    if !name.is_ascii() {
        return 0;
    }
    let mut name = name.to_ascii_lowercase();
    name.retain(|c| c.is_ascii_alphanumeric());
    let is_family = |family: &str| {
        name.strip_prefix(family).is_some_and(|mut style| {
            while let Some(rest) = STYLES.iter().find_map(|word| style.strip_prefix(word)) {
                style = rest;
            }
            style.is_empty()
        })
    };
    FAMILIES
        .iter()
        .find(|(family, _)| is_family(family))
        .map_or(0, |(_, last)| *last)
}

/// A copy of a standard font that also has the glyphs of `NUMBERED`, up to the number `last`.
fn numbered(standard: StandardFont, last: u16) -> Option<FontData> {
    let (font, _) = standard.get_font_data();
    Some(Arc::new(renumber((*font).as_ref(), last)?))
}

fn renumber(font: &[u8], last: u16) -> Option<Vec<u8>> {
    let (_, names_end) = read_index(font, usize::from(*font.get(2)?))?;
    let (dicts, dicts_end) = read_index(font, names_end)?;
    let (strings, _) = read_index(font, dicts_end)?;
    let dict = Dict::read(dicts.first()?)?;
    let (glyphs, _) = read_index(font, dict.glyphs)?;
    let names = read_names(font.get(dict.names..)?, glyphs.len())?;
    let glyph = |character: char| {
        let name = if character == '€' {
            CFF_OWN_STRINGS + strings.iter().position(|string| *string == b"Euro")?
        } else {
            CFF_STRINGS.chars().position(|known| known == character)? + 1
        };
        let index = names.iter().position(|known| usize::from(*known) == name)?;
        glyphs.get(index).copied()
    };

    const NOTHING: &[u8] = &[14];
    let mut all = vec![NOTHING; usize::from(NAMED)];
    for (number, character) in (FIRST_NUMBERED..=last).zip(NUMBERED.chars()) {
        if let Some(glyph) = glyph(character) {
            all[usize::from(number)] = glyph;
        }
    }
    all.extend(glyphs.get(1..)?);

    // One range for the numbers, with names that the font does not have, and one for each name.
    let mut new_names = vec![2];
    let ranges = names[1..].iter().map(|name| (*name, 0));
    for (name, more) in [(1000, NAMED - 2)].into_iter().chain(ranges) {
        new_names.extend(name.to_be_bytes());
        new_names.extend(more.to_be_bytes());
    }

    // The numbers in the new dictionary always have the same length.
    let head = |names: usize, glyphs: usize, private: usize| {
        let dict = dict.write(names, glyphs, private);
        [&font[..names_end], &write_index(&[&dict])].concat()
    };
    let start = head(0, 0, 0).len();
    let rest = &font[dicts_end..];
    let names_start = start + rest.len();
    let mut new = head(
        names_start,
        names_start + new_names.len(),
        start + dict.private.checked_sub(dicts_end)?,
    );
    new.extend(rest);
    new.extend(new_names);
    new.extend(write_index(&all));
    Some(new)
}

/// The parts of the top dictionary of a CFF font that say where the others are.
struct Dict<'a> {
    names: usize,
    glyphs: usize,
    private_size: i32,
    private: usize,
    others: Vec<&'a [u8]>,
}

impl<'a> Dict<'a> {
    fn read(bytes: &'a [u8]) -> Option<Self> {
        let mut dict = Self {
            names: 0,
            glyphs: 0,
            private_size: 0,
            private: 0,
            others: Vec::new(),
        };
        let (mut start, mut at) = (0, 0);
        let mut operands: Vec<i32> = Vec::new();
        while at < bytes.len() {
            let byte = |offset: usize| bytes.get(at + offset).copied().map(i32::from);
            let first = byte(0)?;
            let (value, length) = match first {
                28 => (byte(1)? << 8 | byte(2)?, 3),
                29 => (
                    byte(1)? << 24 | byte(2)? << 16 | byte(3)? << 8 | byte(4)?,
                    5,
                ),
                30 => (
                    0,
                    2 + bytes[at + 1..].iter().position(|byte| byte & 15 == 15)?,
                ),
                32..=246 => (first - 139, 1),
                247..=250 => ((first - 247) * 256 + byte(1)? + 108, 2),
                251..=254 => (-(first - 251) * 256 - byte(1)? - 108, 2),
                _ => {
                    at += if first == 12 { 2 } else { 1 };
                    let offset = usize::try_from(operands.last().copied().unwrap_or(0));
                    match first {
                        15 => dict.names = offset.ok()?,
                        17 => dict.glyphs = offset.ok()?,
                        18 => {
                            dict.private_size = *operands.first()?;
                            dict.private = offset.ok()?;
                        }
                        _ => dict.others.push(bytes.get(start..at)?),
                    }
                    operands.clear();
                    start = at;
                    continue;
                }
            };
            operands.push(value);
            at += length;
        }
        Some(dict)
    }

    fn write(&self, names: usize, glyphs: usize, private: usize) -> Vec<u8> {
        let mut dict = self.others.concat();
        let mut entry = |operands: &[usize], operator| {
            for operand in operands {
                dict.push(29);
                dict.extend((*operand as u32).to_be_bytes());
            }
            dict.push(operator);
        };
        entry(&[names], 15);
        entry(&[glyphs], 17);
        entry(&[self.private_size as usize, private], 18);
        dict
    }
}

/// The items of the CFF index at `at`, and where it ends.
fn read_index(font: &[u8], at: usize) -> Option<(Vec<&[u8]>, usize)> {
    let count = usize::from(read_u16(font, at)?);
    if count == 0 {
        return Some((Vec::new(), at + 2));
    }
    let size = usize::from(*font.get(at + 2)?);
    let data = at + 2 + (count + 1) * size;
    let offset = |item: usize| {
        let bytes = font.get(at + 3 + item * size..)?.get(..size)?;
        let offset = bytes
            .iter()
            .fold(0, |sum, byte| sum << 8 | usize::from(*byte));
        Some(data + offset)
    };
    let items = (0..count).map(|item| font.get(offset(item)?..offset(item + 1)?));
    Some((items.collect::<Option<_>>()?, offset(count)?))
}

fn write_index(items: &[&[u8]]) -> Vec<u8> {
    let mut index = (items.len() as u16).to_be_bytes().to_vec();
    index.push(4);
    let mut offset = 1_u32;
    index.extend(offset.to_be_bytes());
    for item in items {
        offset += item.len() as u32;
        index.extend(offset.to_be_bytes());
    }
    index.extend(items.iter().copied().flatten());
    index
}

/// The string numbers of the glyph names.
fn read_names(charset: &[u8], glyphs: usize) -> Option<Vec<u16>> {
    let format = *charset.first()?;
    let mut names = vec![0];
    let mut at = 1;
    while names.len() < glyphs {
        let first = read_u16(charset, at)?;
        let more = match format {
            0 => 0,
            1 => u16::from(*charset.get(at + 2)?),
            _ => return None,
        };
        at += 2 + usize::from(format);
        names.extend(first..=first.checked_add(more)?);
    }
    names.truncate(glyphs);
    Some(names)
}

fn read_u16(bytes: &[u8], at: usize) -> Option<u16> {
    Some(u16::from_be_bytes([*bytes.get(at)?, *bytes.get(at + 1)?]))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_family_is_known_in_its_usual_spellings() {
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
    }

    #[test]
    fn each_standard_font_can_have_other_numbers() {
        use StandardFont::*;

        assert_eq!(NUMBERED.chars().count(), 255);
        assert_eq!(CFF_STRINGS.chars().count(), 228);
        for font in [
            Helvetica,
            HelveticaBold,
            HelveticaOblique,
            HelveticaBoldOblique,
            Courier,
            CourierBold,
            CourierOblique,
            CourierBoldOblique,
            TimesRoman,
            TimesBold,
            TimesItalic,
            TimesBoldItalic,
            ZapfDingBats,
            Symbol,
        ] {
            assert!(numbered(font, LAST_NUMBERED).is_some(), "{font:?}");
        }
    }
}
