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
| An image or mask, in the document and in its own data | 2²⁴ pixels | hayro-syntax `limits` |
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

### Large JPEG scans

A JPEG over 2²⁴ pixels is decoded directly at a half, a quarter or an eighth of
its size. This works for a sequential grayscale or three-component JPEG with one
interleaved scan, at most 2²⁶ pixels, 16 MiB of compressed data and 16,384 pixels
per side. The result has at most 4 Mi pixels.

## Known differences

Compared with the earlier renderer on the same files:

- Pages with many transparent objects, soft masks or pattern cells that it
  refused are drawn.
- Knockout groups are drawn as ordinary groups, as macOS does.
- Text in a font that is not embedded and that names its characters only by the
  glyph numbers of Arial or Times New Roman can show wrong characters. The earlier
  renderer had tables for these two fonts.
