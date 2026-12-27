# PDF preview renderer

ArcForge draws PDF previews with `uturis-pdf`, a crate that it shares with other
programs. The desktop passes verified entry bytes to it and displays scrollable
pages in the inspector and the preview window on macOS, Windows and Linux. One
worker holds the open document and draws visible pages on demand. Both views
share up to six page textures. The core and `afc` do not use the crate.

The renderer below it is [hayro](https://github.com/LaurenzV/hayro) 0.10.0, a CPU
renderer in Rust, in changed copies. The
[record in Uturis](https://github.com/stokaro/uturis/blob/1d0c60c93c4e2da6953eb9c3a3038af279263d46/docs/pdf-renderer.md)
has the changes, how to update the copies, and the rules for large scans. Most of
it was on this page before the code moved
([#1129](https://github.com/stokaro/arcforge/issues/1129)).

## The dependency

The root `Cargo.toml` names one commit of
[stokaro/uturis](https://github.com/stokaro/uturis) for `uturis-base`,
`uturis-picture` and `uturis-pdf`. Move all three together, with the links to that
commit on this page and in `THIRD_PARTY_NOTICES.md` and the research crate that names
it. A test of `xtask` finds a place that is left behind. Then run
`python3 -B scripts/update_dependency_licenses.py`. `cargo xtask forks`
still looks for newer releases of the four hayro crates, and an update is made in
Uturis.

`uturis-pdf` has the feature `encryption` for documents that need no password.
[ArcForge Unpacker Free](../decisions/build-variants.md#arcforge-unpacker-free) is
built without it, has no ciphers, and refuses every encrypted document.

The crate ends its work by unwinding the stack, so ArcForge cannot be built with
`panic = "abort"`.

## What the preview says

The crate draws the content of a page. It does not draw annotations or form
fields, and it has no JavaScript. It reports what a result does not show, and the
line above the page says it:

- Images that could not be decoded, or are over a limit. If the page is white and
  has this line, it is not an empty page.
- Characters that were left out, because the PDF does not have the font and nobody
  knows how they look.
- Fonts in the PDF that could not be read.
- Annotations, such as notes, stamps, and form fields with a value.

A page that cannot be read keeps its number and shows an error in its place. If the
list of pages is damaged or cut off, a line above the pages says that some can be
missing. [`not_shown.rs`](../../crates/ui-egui/src/not_shown.rs) has the texts for
pages and pictures, and [`preview_pdf.rs`](../../crates/ui-egui/src/preview_pdf.rs)
those for errors.

## Limits

| Limit | Value | Where |
| --- | --- | --- |
| Time to open a document | 3 s | `uturis-pdf`, `OPEN_TIME` |
| Time to draw a page | 15 s | `uturis-pdf`, `DRAW_TIME` |
| Size of the raster | 1600 pixels per side, and 2 pixels for each point | [`preview_pdf.rs`](../../crates/ui-egui/src/preview_pdf.rs) |
| Pages | 10,000 | `preview_pdf.rs` |
| Memory, objects and estimated time of a page | [The list of the crate](https://github.com/stokaro/uturis/blob/1d0c60c93c4e2da6953eb9c3a3038af279263d46/crates/pdf/src/lib.rs) | `uturis-pdf` |

A page over a limit shows an error, and Hex remains available. Closing the
preview stops the work at the next operator, object or stream, in most cases
within a tenth of a second. Filling the pixels, evaluating a color function for a
large image and a few other steps run to their end first, for up to a few
seconds. They hold up neither the window nor work on the archive.

## Fonts that are not in the PDF

A PDF can name a font without containing it. The preview then looks for a font
with that name on the computer ([#1015](https://github.com/stokaro/arcforge/issues/1015)).
If there is none, it uses one of the Foxit fonts in hayro, as it does for the 14
standard fonts of PDF. The Foxit fonts have about 230 Latin characters, and no Greek
or Cyrillic. ArcForge adds no font to its download for this. The
[rules for names, symbols and glyph numbers](https://github.com/stokaro/uturis/blob/1d0c60c93c4e2da6953eb9c3a3038af279263d46/docs/pdf-renderer.md#fonts-that-are-not-in-the-file)
are in Uturis. [`glyph_numbers.py`](../../research/pdf-fonts/glyph_numbers.py) tests
the one for glyph numbers.

| Program | Fonts |
| --- | --- |
| ArcForge on macOS, Windows and Linux | All installed fonts of the user and the system |
| Mac App Store editions | The same. The sandbox of macOS 27.3 lets every app read `/System`, `/Library` and `~/Library/Fonts` (`/System/Library/Sandbox/Profiles/application.sb`; read there, and not tried in a signed app). Fonts that a font manager activates from other folders cannot be read, and then the Foxit fonts are used |
| Quick Look extension, Windows preview handler | They show lists of files and draw no PDF |

On macOS the preview window can use the system viewer instead, which finds fonts on its
own.
