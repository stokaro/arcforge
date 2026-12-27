# Previews of damaged files

The Inspector shows what is left of a damaged picture and says how much is
missing (#1122). A page of a PDF that cannot be shown keeps its place and has
the reason there, and the other pages are drawn (#1129). Both previews are the
same code on every system. See
[images](../../docs/reference/limits.md) and
[PDF pages](../../docs/reference/pdf-renderer.md).

## Reproduce the scenes

Both files are in [`tests/fixtures/previews`](../../tests/fixtures/previews).
[`generate_preview_fixtures.py`](../../scripts/generate_preview_fixtures.py)
draws them.

1. Put `harbor-cut.jpg` and `boarding-passes.pdf` in a ZIP and open it.
2. Select the picture. The file ends after two thirds of its rows. The note is
   above the picture, and the rest of the picture is gray.
3. Select the PDF. The object of its second page is missing.

The harness gives the files the names `Harbor.jpg` and `Boarding passes.pdf` in
`Ferry trip.zip`.

| Scene | macOS | Windows | Linux |
| --- | --- | --- | --- |
| The picture with the number of missing rows (188) | [PNG](aarch64-apple-darwin/01-damaged-picture.png) | [PNG](aarch64-pc-windows-msvc/01-damaged-picture.png) | [PNG](x86_64-unknown-linux-gnu/01-damaged-picture.png) |
| The first page, the second with the reason in its place, and the third if the window has room for it (189) | [PNG](aarch64-apple-darwin/02-damaged-pdf.png) | [PNG](aarch64-pc-windows-msvc/02-damaged-pdf.png) | [PNG](x86_64-unknown-linux-gnu/02-damaged-pdf.png) |

![The damaged picture on macOS](aarch64-apple-darwin/01-damaged-picture.png)

![The damaged PDF on macOS](aarch64-apple-darwin/02-damaged-pdf.png)

## Source and capture

The images of macOS and Linux are from the
[run](https://github.com/stokaro/arcforge/actions/runs/52074119817) of commit
`91a13caf1` on the runners of CI, macOS 15 on Apple silicon and Ubuntu 24.04
with Openbox on X11, at 100%. Those of Windows are from the
[run](https://github.com/stokaro/arcforge/actions/runs/52090440641) of commit
`47156cb21`, on Windows 11 on ARM64 at 100%.
