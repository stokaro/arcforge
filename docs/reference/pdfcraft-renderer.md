# PDF preview renderer

ArcForge uses the bounded CPU renderer from [storytold/pdfcraft, revision
`059dbd6e00507cdfedd755bf6b712f883507fce0`](https://github.com/storytold/pdfcraft/tree/059dbd6e00507cdfedd755bf6b712f883507fce0/vendor).
The desktop passes verified ZIP entry bytes to Hayro and displays scrollable
pages in the inspector and preview window on macOS, Windows, and Linux.
The PDF worker holds the parsed document and renders visible pages on demand.
Both views share up to six cached page textures.

The following directories are mapped from upstream `vendor/<crate>/` to
ArcForge's `vendor/pdfcraft-renderer/<crate>/`. Their code retains the
original MIT and Apache 2.0 license texts and copyright notices.

| Crate | Version | ArcForge modifications |
| --- | --- | --- |
| hayro | 0.7.1 | Cap source images at 2²⁴ pixels. Bound total soft mask raster pixels and each mask’s coverage. |
| hayro-interpret | 0.7.0 | Cap page content buffers at 64 MiB and source images at 2²⁴ pixels. Remove an unused import. |
| hayro-syntax | 0.7.2 | Cap decoded streams and images at 64 MiB. Apply that ceiling to the page content expansion limit. Limit the page tree to 10,000 pages plus an overflow sentinel. In the `unpacker-free` [variant](../decisions/build-variants.md#arcforge-unpacker-free), replace `src/crypto/mod.rs` with `src/crypto/absent.rs`, which has its types and refuses every encrypted document, and declare that `cfg` in `Cargo.toml`. |
| hayro-cmap | 0.1.0 | Retained as supplied. |
| hayro-jbig2 | 0.3.0 | Retained as supplied. |
| hayro-postscript | 0.1.0 | Retained as supplied. |
| vello_common | 0.0.8 | Retained as supplied. |
| vello_cpu | 0.0.8 | Retained as supplied. |

The embedded [Foxit base font license](../../vendor/pdfcraft-renderer/hayro-interpret/assets/LICENSE_FOXIT),
[CGATS ICC profile license](../../vendor/pdfcraft-renderer/hayro-interpret/assets/CGATS_LICENSE.txt),
and [CMap license](../../vendor/pdfcraft-renderer/hayro-cmap/assets/LICENSE.txt)
accompany their assets. Full texts are also included in the
[binary bundle notices](../../licenses/dependency-source-notices.md).

The desktop limits verified entry payloads to 25 MiB. PDF preview caps the
raster at 1600 pixels per side and applies separate limits to page coverage,
soft masks, and JBIG2 work. Each page has a 15-second rendering budget with
cooperative cancellation. Parsing has a separate three-second budget. The
parser and some decoder operations can return later. Over-budget results are discarded and Hex remains available.
A single in-process PDF worker keeps stalled rendering independent of archive
operations. It draws static page content without annotations or JavaScript.
