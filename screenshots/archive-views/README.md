# Compact archive views on GNOME Wayland

Each replay opened a synthetic ZIP at a measured 900 × 695 point Wayland
window geometry, including the titlebar, on GNOME Shell 46.0 and Mutter 46.2
on Ubuntu 24.04.5 ARM64. The composed PNGs are the original 1600 × 1000 pixel
outer desktop frames from the nested session. The inner output measured
1440 × 900 points at 1× and 60 Hz. The default app zoom was 1×.

| View | Pointer interaction | Light | Dark |
| --- | --- | --- | --- |
| List | Click the full archive path `Docs/List.txt`. | [Frame](light/list-selection.png) | [Frame](dark/list-selection.png) |
| Flat List | Click the basename `Flat.txt`. | [Frame](light/flat-list-selection.png) | [Frame](dark/flat-list-selection.png) |
| Columns | Click `Docs`, select `Column.txt` in the next column, and use Alt+Up to return to the parent after preview. | [Frame](light/columns-selection.png) | [Frame](dark/columns-selection.png) |
| Icons | Double-click the name `Docs` below the folder icon, then single-click the name `Icon.txt` below its file icon. | [Frame](light/icons-selection.png) | [Frame](dark/icons-selection.png) |

Each file started unselected before the click. Space opened its detached
Text preview. Ctrl+A and Ctrl+C copied the entire entry and Escape returned
focus to the archive with the same file selected. The clipboard matched the
fixture's distinct bytes for each view. The archive stayed byte-identical.

## Reproduce the replay

The probe builds clean source `379e2cab2f15601b96737b275ad661f69ad26749` with
`cargo build --locked -p arcforge -p arcforge-alert-gtk --target aarch64-unknown-linux-gnu`
using Rust 1.100.1. From the corresponding [probe scripts](https://github.com/stokaro/arcforge/blob/f20cb00cded8e1568004793eb58d8dd195e76688/.github/workflows/gnome-archive-views-probe.yml),
run `bash scripts/probe_gnome_archive_views.sh <binary> <new-output-directory> <source-commit>`
in the hosted GNOME test environment. The script starts a disposable Xvfb and
Wayland session and generates `ArchiveViews.zip` with four distinct documents
under `Docs` and one in the root. The visual observer uses XTEST to send real
pointer input and AT-SPI to confirm selection and focus. Only the observer's
OCR input is cropped and thresholded.

| Sample | Source artifact | Result |
| --- | --- | --- |
| Light | [Run 47639891887](https://github.com/stokaro/arcforge/actions/runs/47639891887/artifacts/15983069811) | All four light scenes passed. The earlier dark OCR stopped at the printed Flat List name. |
| Dark | [Run 47640132473](https://github.com/stokaro/arcforge/actions/runs/47640132473/artifacts/15983534195) | All four dark scenes passed. During its light attempt the client trace shows a temporary focus change with no Space event delivered to ArcForge. |

The [before-fix replay](https://github.com/stokaro/arcforge/actions/runs/47639672265)
opened the folder and selected the file when clicking the graphical icons.
Clicks on the printed names were intercepted by text selection. The regression
test `icon_names_select_files_and_open_folders` reproduces the failure without
depending on the desktop observer.
