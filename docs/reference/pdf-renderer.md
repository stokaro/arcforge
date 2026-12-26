# PDF preview renderer

ArcForge draws PDF previews with [hayro](https://github.com/LaurenzV/hayro)
0.10.0, a CPU renderer in Rust. The desktop passes verified entry bytes to it
and displays scrollable pages in the inspector and the preview window on macOS,
Windows and Linux. One worker holds the parsed document and draws visible pages
on demand. Both views share up to six page textures.

It draws the content of a page. It does not draw annotations or form fields,
and it has no JavaScript.

## Crates

hayro and its other crates come from crates.io as published, under MIT or
Apache-2.0. The parser and the crate for fonts are changed copies.

| Crate | Version | Source |
| --- | --- | --- |
| hayro | 0.10.0 | crates.io |
| hayro-interpret | 0.10.0 | crates.io |
| hayro-font | 0.6.0 | [`vendor/hayro-font`](../../vendor/hayro-font), with [the changes below](#changes-in-hayro-font) |
| hayro-cmap | 0.1.2 | crates.io |
| hayro-postscript | 0.2.0 | crates.io |
| hayro-ccitt, hayro-jpeg2000 | 0.6.0 | crates.io |
| hayro-jbig2 | 0.5.0 | crates.io |
| hayro-syntax | 0.10.0 | [`vendor/hayro-syntax`](../../vendor/hayro-syntax), with the changes below |
| vello_cpu, vello_common | 0.4.0 | crates.io; egui uses the same version |

kurbo 0.13.2 or later is needed. The version before it never ends with a line whose dashes
have a negative length ([#1127](https://github.com/stokaro/arcforge/issues/1127)).

The embedded Foxit fonts, the CGATS color profile and the Adobe character maps
have their own licenses. The
[bundled dependency notices](../../licenses/dependency-source-notices.md)
include them with the licenses of all crates.

Until 2026-12-24 ArcForge used eight changed crates from
[storytold/pdfcraft](https://github.com/storytold/pdfcraft/tree/059dbd6e00507cdfedd755bf6b712f883507fce0/vendor),
which were based on hayro 0.7.1 ([#1003](https://github.com/stokaro/arcforge/issues/1003)).
The PDF code of that project is now in
[storytold/craft-libs](https://github.com/storytold/craft-libs), still on changed
copies of the same old versions.

## Changes in hayro-syntax

hayro 0.10.0 has no limits for a whole document, and no way to stop. Streams are
inflated inside of the parser, so nothing outside of it can prevent that. The
copy in `vendor/hayro-syntax` is the published crate, without its example, and
with these changes:

- `src/limits.rs` is new. `watch` runs work and ends it when a flag is set or a
  limit is passed. It unwinds the stack with a payload of its own, which does not
  call the panic hook. A panic in the renderer ends in the same place.
- `src/filter/`: the Flate, LZW, run-length and ASCII 85 decoders stop at the
  limit. The image decoders get a size check and the stop flag, and JBIG2 a
  memory limit. JPEG 2000 headers may not ask for too many tiles or code blocks.
- `src/filter/dct.rs`: JPEG images are decoded at a reduced size when the page
  shows them small. This is upstream's
  [#2047](https://github.com/LaurenzV/hayro/pull/2047) from after 0.10.0. An image
  over the pixel limit has rules of its own, see below.
- `src/filter/scan.rs` is new. It reduces one-bit scans over the pixel limit.
  `src/filter/ccitt.rs` and `src/filter/jbig2.rs` give it their rows, and
  `src/object/stream.rs` the data of all other filters.
- `src/object/stream.rs`, `src/data.rs`, `src/xref.rs`, `src/page.rs` and
  `src/content/mod.rs` apply the limits and look at the stop flag.
- `src/sync.rs`: a lock stays usable after `watch` has ended work that held it.
- `src/crypto/mod.rs`: a document that encrypts only its attachments opens
  without the password. Its attachments cannot be read then.
- `src/crypto/absent.rs` is new. The `unpacker-free`
  [variant](../decisions/build-variants.md#arcforge-unpacker-free) builds it
  instead of `src/crypto/mod.rs`. It has the same types and refuses every
  encrypted document. `Cargo.toml` declares that `cfg`.

To update it, follow [keeping forks current](../development.md#keeping-forks-current).
Run upstream's own tests on the changed copy as well: copy the folder out of the
workspace and run `cargo test` there, with and without `--features unsafe`.

## Changes in hayro-font

hayro has a callback that finds fonts which a PDF does not contain. hayro 0.10.0 calls
it without the name of the font in most cases, and takes the glyph numbers of the
missing font for those of the font that it gets. The copy in `vendor/hayro-font` is the
published crate with these changes in `src`:

- `lib.rs`: a query always has the name in the PDF, the standard font that hayro
  would take, and the widths of the glyph numbers. The answer says what is known about
  these numbers. A font without a soft hyphen or a no-break space shows its hyphen or
  space for them.
- `cid.rs`: other glyph numbers are not drawn. If a `ToUnicode` map names a character
  that the font does not have, its glyph number is not tried. The character U+FFFD,
  control characters and those for private use count as unknown. The characters `·` and
  `˜` are found in the Foxit fonts, which have other names for them than hayro expects.
  The name in the query is that of the descendant font, because the name of a Type 0 font
  can end with that of its CMap.
- `standard_font.rs`: an OpenType font that stands in is asked for characters and not
  for glyph names, and a symbol font for codes. If the PDF has no widths, those of the font
  are used. The glyphs of a font such as Helvetica Neue are not stretched to the widths of
  Helvetica. `SymbolMT` and the styles of Symbol are the standard font Symbol.
  `character_width` gives the widths of the standard fonts to ArcForge.
- `outline.rs`: the box that a font has for missing characters is not drawn.
- `program/mod.rs` keeps the answer with the font.
- `program/substitutions.rs` is new ([#1127](https://github.com/stokaro/arcforge/issues/1127)).
  It has the same source as the copy in
  [stokaro/uturis](https://github.com/stokaro/uturis/blob/8ca3caae1edc18bbe7adbb3f3f9d4ff888c0c397/vendor/hayro-font/src/program/substitutions.rs).
  The auto-hinter of skrifa fits the edges of letters to the pixels. It reads the table of
  substitutions in a font, and nothing can stop it. A PDF of 90 KB with a few changed bytes
  kept it busy for 210 seconds. The new code counts the steps first. A font that needs more
  than 2²⁰ is drawn without the hinter, so its edges are a little softer. Of 1,936 fonts from
  Debian, the highest needs 50,231.

Update it like hayro-syntax. Its tests need no feature.

## Limits

| Limit | Value | Where |
| --- | --- | --- |
| Time to open a document | 3 s | [`raster.rs`](../../crates/ui-egui/src/preview_pdf/raster.rs) |
| Time to draw a page | 15 s | `raster.rs` |
| Size of the raster | 1600 pixels per side | `raster.rs` |
| Pages | 10,000 | hayro-syntax `limits` |
| One decoded stream, and the content of a page | 64 MiB | hayro-syntax `limits` |
| Object streams kept with the document | 512 MiB | hayro-syntax `limits` |
| Fonts, functions and meshes that one page decodes | 512 MiB | hayro-syntax `limits` |
| An image or mask with one bit for each pixel | 2²⁷ pixels, reduced to at most 2²⁴ | hayro-syntax `limits` |
| Any other image or mask, in the document and in its own data | 2²⁴ pixels | hayro-syntax `limits` |
| Outlines of a page | 16 million blocks of 4 × 4 pixels, about 500 MB | [`meter.rs`](../../crates/ui-egui/src/preview_pdf/meter.rs) |
| Pictures, soft masks and pattern cells of a page | 512 MB | `meter.rs` |
| Estimated time that nothing can interrupt | 5 s | `meter.rs` |
| An installed font file | 64 MiB | [`fonts.rs`](../../crates/ui-egui/src/preview_pdf/fonts.rs) |

hayro records a whole page before it fills the pixels, and cannot be stopped
while it fills them. A few bytes can ask for thousands of soft masks or a million
layers over the full page. The meter therefore interprets the page once without
drawing it, adds up estimates, and ends the work when they pass a limit. On
1,700 pages of the test files of hayro and pdf.js it took 0.9 ms per page on
average.

A page over a limit shows an error, and Hex remains available. Closing the
preview stops the work at the next operator, object or stream, in most cases
within a tenth of a second. Filling the pixels, evaluating a color function for a
large image and a few other steps run to their end first, for up to a few
seconds. They hold up neither the window nor work on the archive.

An image that cannot be decoded, or is over the limit, is left out of the page.
If the page is then white, the preview reports the image error. A page that is
blank by itself stays blank.

CCITT, JBIG2, JPEG and JPEG 2000 data have a size of their own. It may be larger than
the size in the document by an eighth and 16 pixels per side. The meter counts this
larger size, because it does not decode images. Data that is larger still is refused.

### Large JPEG scans

A JPEG over 2²⁴ pixels is decoded directly at a half, a quarter or an eighth of
its size. This works for a sequential grayscale or three-component JPEG with one
interleaved scan, at most 2²⁶ pixels, 16 MiB of compressed data and 16,384 pixels
per side. The result has at most 4 Mi pixels.

### Large one-bit scans

A page with 600 dots per inch has 35 million pixels as A4 (4960 × 7016), 34 million
as Letter (5100 × 6600) and 70 million as A3 (7016 × 9921). hayro uses one byte for
each pixel of a decoded image, so these are over the limit of 2²⁴ pixels.

A scan over that limit is therefore reduced while it still has one bit for each pixel.
Squares of 2 × 2 or 3 × 3 pixels become one gray pixel, whichever is the smallest that
stays within 2²⁴ pixels. A4 and Letter keep 300 dots per inch, and A3 keeps 200. The
raster of a page has at most 1600 pixels per side, which is less than any of them.

This works for images with one component and one bit, and for stencils and soft masks,
with any compression that PDF has for them: CCITT, JBIG2, Flate and LZW with or without
a predictor, run lengths, and none.

The memory for one scan is bounded by two numbers:

- The bits: at most 2²⁷ pixels, which are 16 MiB. CCITT needs only the current row. A
  JBIG2 page is kept as bits until it is complete. With its symbols it stays within the
  128 MiB that the JBIG2 decoder may use for any image. The data of the other filters is
  decoded first and then reduced. Its limit is that of any stream, 64 MiB, so data that
  is longer than the image needs can use more than 16 MiB.
- The gray pixels: at most 2²⁴ bytes, the same 16 MiB as for every other image.

The limit of 2²⁷ pixels is about twice the size of an A3 page with 600 dots per inch.
A scan with more pixels is refused, and so is any JPEG 2000 image over 2²⁴ pixels.

An image with an indexed color space has numbers of colors, and there is no number for a
color between two others. Its squares therefore become one of the two colors. What a
square has too much or too little goes to the next one, so that patterns of dots keep
their mean color. Images with a color key are reduced in the same way, because the key is
such a number.

hayro leaves out every image without a width or a height in its dictionary, also a small
one. PDF requires both, and Poppler refuses such an image as well. A CCITT image needs no
`Rows` in its parameters.

## Fonts that are not in the PDF

A PDF can name a font without containing it. The preview then looks for a font
with that name on the computer ([#1015](https://github.com/stokaro/arcforge/issues/1015)).
If there is none, it uses one of the Foxit fonts in hayro, as it does for the 14
standard fonts of PDF. The Foxit fonts have about 230 Latin characters, and no Greek
or Cyrillic. ArcForge adds no font to its download for this.

### Which installed font

[`fonts.rs`](../../crates/ui-egui/src/preview_pdf/fonts.rs) asks
[fontique](https://crates.io/crates/fontique), which gets the list from Core Text,
DirectWrite or fontconfig. eframe has the same crate for its own fallback fonts. The
list is made when the first PDF needs it, and kept until ArcForge quits.

A font is used if its PostScript name or its full name is the name in the PDF. Spaces,
hyphens and commas do not count, so `Calibri,Bold` is Calibri Bold. The name of a family
alone, or with the words for bold and italic, means that style of the family. No other
font takes its place: for `OpenSans-Bold` the regular Open Sans is not used. These are not
used either:

- Variable fonts in another style than their default one.
- Fonts without outlines, and files over 64 MiB.

The families whose names start the name in the PDF are searched first. The PostScript name
of a font can have nothing of its family: `HiraKakuProN-W3` is in Hiragino Kaku Gothic
ProN. So if this finds nothing, the PostScript names of all fonts are searched. This reads
a part of each font file once. It took 0.02 s for 291 files on Linux, and 1.2 s for all
fonts of macOS in a shared folder. Closing the preview stops it.

A document maps each font file into memory only once, however many names it has for it.

### Symbol fonts

The text of Wingdings, Webdings and similar fonts has codes that mean letters in every
other font, and PDFs often give them the encoding of letters. If such a font is installed,
its glyphs are found by the codes. If not, the text is left out. The Foxit font for Symbol
is used for `SymbolMT` too, and the one for Zapf Dingbats for all fonts with `Dingbats` in
their names, also where such a font is installed.

### Characters and glyph numbers

If the PDF says which characters its text has, by names, an encoding or a `ToUnicode`
map, the glyphs of these characters are used. A character that the font does not have is
left out.

Some PDFs give only the glyph numbers of the missing font. The same number can be
another glyph in another version of that font. Noto Sans 2.007 and 2.015 have the same
character at 419 of 2,840 numbers. A number is therefore shown in two cases only:

- Its character is known. Arial, Times New Roman, Courier New, Verdana, Georgia and Tahoma
  have the same characters from glyph 3 to 257. Arial Black, Arial Narrow, Comic Sans, Impact
  and Trebuchet have them up to 171. The table comes from the character maps in the
  fonts themselves, as macOS has them. It works with the Foxit fonts as well. Some programs
  give new numbers to the glyphs of a subset. So the table is not used if more than one in five
  ASCII characters have another width in the PDF than in the installed font. Fewer can differ
  in a right PDF, because some programs write the widths after kerning. Where Arial, Times New
  Roman or Courier New is not installed, the widths of the standard fonts are compared, which
  are the same. The other eight fonts cannot be checked if they are not installed.
- The widths in the PDF show that the installed font has the same glyph there. All widths
  that the PDF gives for the font have to be those of the installed font, and two conditions
  have to be met. The widths of a number and of its neighbors, up to 32 numbers away, must fit
  no other place in the font. Otherwise `124` could be `235`, because all digits have the same
  width. And no other glyph with the width of this one may lie between it and the next numbers
  in the PDF that have another width or are an ASCII letter or digit. Otherwise `ü` could be
  `û`: Asap 1.007 and 1.010 have these two in another order. For an ASCII character only
  other ASCII characters count here. So `u` is shown with `ú` beside it, but `<` is not shown
  with `>` beside it.

All other numbers are left out, and their space stays empty. So text with only a few
different digits stays empty, and so does text in a font with one width for all characters.

[`glyph_numbers.py`](../../research/pdf-fonts/glyph_numbers.py) tests this rule with
versions of 50 families from the history of Google Fonts. It takes random words in 20
languages and numbers, and three pages of English, and reads the glyph numbers of one version
in another. On 2026-12-25 two of 93,906 texts in 312 pairs of versions had a wrong character.
In three larger runs with other random words it was 35 of 2.3 million. Each time it was `u` for
`ú`, in text made with Asap 1.010 and shown with Asap 1.007. Without the second condition, 164 of
the 93,906 texts had a wrong character.

So a few wrong accents are possible: if the installed font is another version than that of the
PDF, a letter can be shown without its accent. The exception for ASCII characters is the reason,
and without it there was no wrong character. But then only 53% of a page of English was shown,
and 6% to 62% with Fira Sans, Montserrat and Lato. These have `a`, `á`, `â` and `ã` in a row, all
with one width.

With the version that the PDF was made with, this part of the text is shown on average:

| Text | Both conditions | Without the second one |
| --- | --- | --- |
| 1 word | 30% | 43% |
| 3 words | 42% | 59% |
| 20 words | 53% | 74% |
| A page of English with 3,000 characters | 89% | 93% |

For the words this is the part of the different characters, and for the page that of all
characters. The words are in all 20 languages, and most of what is left out there is not ASCII.
But ASCII characters can hide each other too: with Noto Sans, `Hello world` has no `l` and no
`d`, because `i` has the width of `l` and `b` that of `d`. The page depends on the font: 99% is
shown with Roboto, 95% with Lato, 94% with Open Sans and Noto Sans, and 89% with Montserrat. 21
of the 127 files show less than 80%. The worst are Fira Sans with 18% and 21% in two versions,
Libre Baskerville with 23% and Crimson Text with 57%, nearly all because of the first condition,
and Nunito and Nunito Sans with 64% to 68%. None of this concerns PDFs that say which characters
their text has.

### Where fonts can be read

| Program | Fonts |
| --- | --- |
| ArcForge on macOS, Windows and Linux | All installed fonts of the user and the system |
| Mac App Store editions | The same. The sandbox of macOS 27.3 lets every app read `/System`, `/Library` and `~/Library/Fonts` (`/System/Library/Sandbox/Profiles/application.sb`; read there, and not tried in a signed app). Fonts that a font manager activates from other folders cannot be read, and then the Foxit fonts are used |
| Quick Look extension, Windows preview handler | They show lists of files and draw no PDF |

On macOS the preview window can use the system viewer instead, which finds fonts on its
own.

## Known differences

Compared with the earlier renderer on the same files:

- Pages with many transparent objects, soft masks or pattern cells that it
  refused are drawn.
- Knockout groups are drawn as ordinary groups, as macOS does.
- Text in a missing font that has only glyph numbers is right for more fonts, and
  is left out where the earlier renderer showed other characters.
