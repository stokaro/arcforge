# Compact archive views and icon names

## GNOME Wayland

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

### Reproduce the GNOME replay

The probe builds clean source `379e2cab2f15601b96737b275ad661f69ad26749` with
`cargo build --locked -p arcforge -p arcforge-alert-gtk --target aarch64-unknown-linux-gnu`
using Rust 1.100.1. From the corresponding [probe scripts](https://github.com/stokaro/arcforge/blob/331543272c385d087962da2b1ecaad3917e55bca/.github/workflows/gnome-archive-views-probe.yml),
run `bash scripts/probe_gnome_archive_views.sh <binary> <new-output-directory> <source-commit>`
in the hosted GNOME test environment. The script starts a disposable Xvfb and
Wayland session and generates `ArchiveViews.zip` with four distinct documents
under `Docs` and one in the root. The visual observer uses XTEST to send real
pointer input and AT-SPI to confirm selection and focus. Only the observer's
OCR input is cropped and thresholded.

All eight view and appearance combinations passed in the same run. The first
probes isolated two observer issues. Dark OCR missed a visible Flat List name,
and a clipboard clear caused a temporary focus loss before Space reached the
workspace. The final probe recognizes archive rows at several thresholds and
clears the clipboard before opening ArcForge. [Run 47640780563](https://github.com/stokaro/arcforge/actions/runs/47640780563/artifacts/15984520192)

The [before-fix replay](https://github.com/stokaro/arcforge/actions/runs/47639672265)
opened the folder and selected the file when clicking the graphical icons.
Clicks on the printed names were intercepted by text selection. The regression
test `icon_names_select_files_and_open_folders` reproduces the failure without
depending on the desktop observer.

## Plasma Wayland

Plasma and KWin 6.6.7 on Ubuntu 26.04.1 x64 replayed the same four views in
both client appearances at a measured 900 × 660 point workspace and 1×
output scale. The observer checked pointer selection, both name targets in
Icons, Alt+Up in Columns, the detached Text clipboard, Escape focus return,
and source preservation. The original 1600 × 1000 PNGs include the nested
Plasma desktop and Breeze window decoration. The caption stayed light in
the dark-client frame, so this run does not qualify dark system chrome.

[Light Icons frame](plasma/light-icons-selection.png) ·
[Dark Icons frame](plasma/dark-icons-selection.png) ·
[Run 47641809128 with all eight view frames](https://github.com/stokaro/arcforge/actions/runs/47641809128/artifacts/15984581922)

The [Plasma runner](https://github.com/stokaro/arcforge/blob/41b1ec39/.github/workflows/plasma-archive-views-probe.yml)
builds the same clean source with `cargo build --locked -p arcforge --target x86_64-unknown-linux-gnu`
and runs `scripts/run_plasma_archive_views.sh` once per appearance.

## macOS and Windows icon names

Command+4 on macOS and Ctrl+4 on Windows selected Icons. A double click at the
native accessibility bounds of `Travel` opened the folder. A single click at
the bounds of `City.txt` selected it and showed 19 verified bytes. Space opened
its detached Preview, and Escape returned focus to the archive. Both replays
used the light appearance, retained actual window chrome, and checked that
the ZIP stayed byte-identical.

| Desktop | Workspace measurement | Selected name | Detached Preview | Source artifact |
| --- | --- | --- | --- | --- |
| macOS 26.7.2 (25G332) ARM64, Quartz input | 1280 × 800 points at 1× | [Frame](aarch64-apple-darwin/01-icon-name-selected.png) | [Frame](aarch64-apple-darwin/02-detached-preview.png) | [Run 47640574146](https://github.com/stokaro/arcforge/actions/runs/47640574146/artifacts/15984270863) |
| Windows Server 2025 (10.0.26100.0) x64, Win32 input | 900 × 620 client pixels at 96 DPI | [Frame](x86_64-pc-windows-msvc/01-icon-name-selected.png) | [Frame](x86_64-pc-windows-msvc/02-detached-preview.png) | [Run 47641135314](https://github.com/stokaro/arcforge/actions/runs/47641135314/artifacts/15984406562) |

The probe builds the same clean product commit with
`cargo build --locked -p arcforge --target <target>`. It writes a
synthetic `Icon Names.zip` containing `Travel/City.txt`. See the
[native replay workflow](https://github.com/stokaro/arcforge/blob/2fbb7d15/.github/workflows/native-icon-name-input.yml)
for the exact commands and input harness.
