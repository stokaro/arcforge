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
Apache-2.0. Only the parser is a changed copy.

| Crate | Version | Source |
| --- | --- | --- |
| hayro | 0.10.0 | crates.io |
| hayro-interpret | 0.10.0 | crates.io |
| hayro-font | 0.6.0 | crates.io |
| hayro-cmap | 0.1.2 | crates.io |
| hayro-postscript | 0.2.0 | crates.io |
| hayro-ccitt, hayro-jpeg2000 | 0.6.0 | crates.io |
| hayro-jbig2 | 0.5.0 | crates.io |
| hayro-syntax | 0.10.0 | [`vendor/hayro-syntax`](../../vendor/hayro-syntax), with the changes below |
| vello_cpu, vello_common | 0.4.0 | crates.io; egui uses the same version |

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

hayro contains the Foxit fonts for the 14 standard fonts of PDF, and uses them for
all fonts that a PDF names and does not contain. It finds a character by its name
or its Unicode value. Some PDFs have neither and give only glyph numbers of the
missing font. hayro would take these numbers for those of the Foxit font, which has
another order, and show other characters.

[`fonts.rs`](../../crates/ui-egui/src/preview_pdf/fonts.rs) gives hayro copies of
the Foxit fonts with two sets of glyphs. The glyphs for names have numbers that no
PDF uses. The low numbers have the glyphs that the missing font has there:

- Arial, Times New Roman, Courier New, Verdana, Georgia and Tahoma have the same
  characters from glyph 3 to 257.
- Arial Black, Arial Narrow, Comic Sans, Impact and Trebuchet have them up to 171.
- For other fonts and numbers the characters are not known. They are left out, and
  their space stays empty.

The table comes from the character maps in the fonts themselves, as macOS has them.
hayro asks for some of the fonts without the name of the missing one. The meter
sees that name in the glyphs of its first pass. If a page uses several missing
fonts that get the same Foxit font, only the numbers that are the same in all of
them are shown.

The Foxit fonts have about 230 Latin characters. Others, such as Greek and
Cyrillic, are left out as well.

## Known differences

Compared with the earlier renderer on the same files:

- Pages with many transparent objects, soft masks or pattern cells that it
  refused are drawn.
- Knockout groups are drawn as ordinary groups, as macOS does.
- Text in a missing font that has only glyph numbers is right for more fonts, and
  is left out where the earlier renderer showed other characters.
