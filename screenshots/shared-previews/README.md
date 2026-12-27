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

| Scene | Image | What it shows |
| --- | --- | --- |
| 188 | `01-damaged-picture.png` | The picture with the number of missing rows |
| 189 | `02-damaged-pdf.png` | The first page, the second with the reason in its place, and the third if the window has room for it |

## Source and capture

The images are pending. CI records both scenes with the label
`ci-screenshots`, as the [capture procedure](../../docs/native-captures.md)
describes, and no system counts as checked before its images are here.
