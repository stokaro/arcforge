# RAR volume sets

Scenes 85 and 86 of the native capture sequence open a RAR volume set from its
last volume and ask for a volume that is missing (#84). The
[contract](../../docs/zip-browser.md#rar-volume-sets) describes how ArcForge
finds the other volumes and asks for a missing one.

Before the run the harness copies the six volumes that RAR 7 wrote with
`rar a -ma5 -s -v2k` as `tests/fixtures/rars/rar50/solid_multivol.part01.rar`
to `part06` into the capture folder's `Volume sets` folder as
`Survey.part01.rar` to `Survey.part06.rar`. It also copies
`rar50/multivol.part1.rar` and `part3` there as `Holiday.part1.rar` and
`Holiday.part3.rar`, and leaves out the second volume. The driver records every
volume's SHA-256 before the run, and checks after scenes 85 and 86 and after
the run that none changed, that `Holiday.part2.rar` did not appear and that no
stage is left beside them. `Survey.part06.rar` has SHA-256
`36b1ebc5e9904878322291bc7f8442a30d7dce0918baaece486553c5b3312f54` and
`Holiday.part1.rar` has
`daf44e40f3e69f8b6d9f47c690075090defdc32ab5c55cc8c98b013f422cd35a`; the run's
`capture-run.json` lists the others.

Scene 86 runs early, from the empty window after scene 82: opening
`Volume sets/Holiday.part1.rar` presents the native alert. Its readiness record
holds the question, the detail with the missing name and the folder that was
searched, Choose File… and the file manager's Show action, and the attached
technical reason, with no document open. Nothing opens and nothing beside the
set is read. The harness answers Cancel, which leaves the window empty for
scene 45. Scene 85 runs late, in place of scene 80's archive: ArcForge opens
`Survey.part06.rar`, and with nothing selected the Info tab shows the set. Its
readiness record requires the `rars` provider, the `rar` format, 2 entries, no
selection, the Info tab, the six volumes in order and the opened volume. The
[capture documentation](../../docs/native-captures.md#run-and-inspect) lists
the readiness record of each scene.

All platforms come from one CI run, 47432192990, on PR merge snapshot
`88a279419088650331df1a1ff7c5f8e48a6a61bc` at head `85169a5`, with no local
changes, built with the pinned Rust 1.100.1 toolchain, locked dependencies and
the `native-capture` debug build. That head differs from the PR #488 head
`32a3831` only in a Windows CI script and in the text of the alert for private
folders that a crashed session left, which no scene here shows. Every scene is
in the light appearance at 1×. The PNGs are the unaltered artifact files;
their SHA-256 values match the run's `capture-run.json`.

| Scene | Capture | File |
| --- | --- | --- |
| 85 | Info for a six-volume set | `01-volume-set-info.png` |
| 86 | Missing volume alert | `02-missing-volume-alert.png` |

## macOS 26

Apple Silicon with macOS 26.7.2 (25G332), GitHub image macos-26-arm64
20261130.0538.1. The helper set the runner desktop to 1600 × 1200 for the
session. Both PNGs are 1280 × 800 captures of the native window by its
CoreGraphics window ID, with the window frame and AppKit toolbar and without
the shadow. 02 includes the attached 260 × 302 sheet, which CoreGraphics
identified with its owner window.
[macOS 26 capture manifest and original frames](https://github.com/stokaro/arcforge/actions/runs/47432192990/artifacts/15894986203)

| Scene | What to verify |
| --- | --- |
| [01 Volume set info](aarch64-apple-darwin/01-volume-set-info.png) | The title reads Survey.part06.rar. The outline lists bigtext_64k.bin (64.0 KiB, BIN file, 14%) and tiny.txt (9 B, Plain text, 166%). Nothing is selected and the Info tab is chosen. Archive metadata lists Provider rars 0.13.2+arcforge, Volumes 6, Encrypted entries 0, Save copy Unavailable, Version RAR 5, Volume names Numbered parts (.part1.rar), Volume files, Size of all volumes 10.9 KiB (11,150 bytes), Opened from volume 6 (Survey.part06.rar), Solid Yes, Recovery record No, Content encryption No, Header encryption No and Dictionary 1 MiB, then Implementation Native Rust, bundled. Volume files ends in an ellipsis after 1. Survey.part01.rar (2 KiB); 2. Survey.part02.; ArcForge shows the full list on hover, which the scene does not capture. Below the card, ArcForge cannot save this RAR archive, so editing is turned off for it., the payload integrity note, and Editing is turned off: it is a volume set, which ArcForge reads but does not edit.; its second line is cut by the bottom edge of the window. Add, Save, View, Delete and New Folder are dimmed in the toolbar. Files shows the pinned capture folder with Volume sets. |
| [02 Missing volume](aarch64-apple-darwin/02-missing-volume-alert.png) | The window is titled Untitled and holds the sheet “Holiday.part1.rar” needs its volume 2, which is missing. The detail names “Holiday.part2.rar”, the runner's `Volume sets` folder wrapped over several lines, and says Put it beside the archive, or choose it. The archive was not changed. Choose File… is the default with the accent fill, followed by Show in Finder and Cancel. Behind the dimmed window the red error bar repeats the detail with the technical reason, and the status bar repeats the question. |

Reproduce in an interactive macOS desktop with `cargo xtask gui-capture --target aarch64-apple-darwin`.

## Windows Server 2025 x64

Build 26100.33828, GitHub image win25-vs2026 20261129.326.1, 96 DPI at 1×
scale, with Mesa 26.3.1 llvmpipe software OpenGL. 01 is the 960 × 640 client
area and excludes system chrome, so the caption buttons are not in it. 02 is a
453 × 189 desktop copy (`CopyFromScreen`) of the foreground TaskDialog with
its native frame. UI Automation read each button's label and ID, and the
observer pressed the verified Cancel button.
[Windows x86-64 capture manifest and original frames](https://github.com/stokaro/arcforge/actions/runs/47432192990/artifacts/15895578754)

| Scene | What to verify |
| --- | --- |
| [01 Volume set info](x86_64-pc-windows-msvc/01-volume-set-info.png) | Client area. The title band reads Survey.part06.rar - ArcForge beside File, Edit, View, Go and Help. The outline and Info tab show the same rows and values as on macOS, down to Content encryption, which is cut by the bottom of the inspector. Header encryption, Dictionary, Implementation and the notes need scrolling. Volume names fits; Volume files ends in an ellipsis earlier than on macOS. The Ratio column is cut at the right edge of the list: its header reads Ratic. Files is scrolled to the archives of the capture folder. The status bar reads 2 visible rows · 2 archive entries. |
| [02 Missing volume](x86_64-pc-windows-msvc/02-missing-volume-alert.png) | The caption reads ArcForge. The error icon sits beside the main instruction “Holiday.part1.rar” needs its volume 2, which is missing. The detail shows the folder elided in the middle, `D:\a\_temp/arcforge-native-gui-47432192990-1/x86_64-pc-windo...\Volume sets`; the mixed separators come from the CI output directory. A collapsed See details holds the technical reason. Choose file… (default outline), Open file location and Cancel share one row. |

Reproduce in an interactive Windows CI desktop with `cargo xtask gui-capture --target x86_64-pc-windows-msvc`.

## Linux

Ubuntu 24.04, GitHub images ubuntu24 20261129.29.1 (x86-64) and ubuntu24-arm64
20261129.199.1 (ARM64), with Xvfb, Openbox 3.6.1, an isolated D-Bus, Mesa
software OpenGL and the libadwaita 1.5 dialogs of `arcforge-alert-gtk`
(GTK 4.14). 01 is the 1280 × 800 client area and excludes the Openbox frame
and title. 02 is an X11 capture of the dialog window. libadwaita draws its own
decorations, so it has no Openbox frame. The observer checked that the dialog
was transient for the ArcForge window and closed it with `WM_DELETE_WINDOW`,
which ArcForge reads as Cancel. The two architectures drew the dialog at
different heights, so both are committed; their client scenes match.
[Linux x86-64 capture manifest and original frames](https://github.com/stokaro/arcforge/actions/runs/47432192990/artifacts/15895190646) ·
[Linux ARM64 capture manifest and original frames](https://github.com/stokaro/arcforge/actions/runs/47432192990/artifacts/15894056650)

| Scene | What to verify |
| --- | --- |
| [01 Volume set info](x86_64-unknown-linux-gnu/01-volume-set-info.png) | Client area, x86-64. The outline and Info tab show the same rows and values as on macOS, down to Implementation. Volume names fits and Volume files ends in an ellipsis. The first note below the card is cut by the status bar, and the others need scrolling. The status bar reads 2 visible rows · 2 archive entries. |
| [02 Missing volume, x86-64](x86_64-unknown-linux-gnu/02-missing-volume-alert.png) | The 429 × 343 dialog has the heading “Holiday.part1.rar” needs its volume 2, which is missing. over two lines, the centered detail with the runner's folder, and a collapsed Details expander. About 50 pixels of empty space sit above and below the detail. Cancel, Show in Folder and Choose File… read from left to right, the last in the suggested style. |
| [02 Missing volume, ARM64](aarch64-unknown-linux-gnu/02-missing-volume-alert.png) | The same dialog is 429 × 255 on ARM64, with the detail directly under the heading and no empty bands. |

```sh
scripts/run_linux_gui_capture.sh --gui-capture \
  --target x86_64-unknown-linux-gnu --directory /tmp/arcforge-volume-sets
```

Use a new output directory.

## Other targets in the same run

The Windows 11 ARM64 job captured the same alert, but it was not in the
foreground, so its observer rendered it with `PrintWindow`, which draws a
classic frame. In its client scene the window is inactive: the title is
dimmed, the File menu title is drawn pressed, and the tiny.txt icon is faint.
Neither is committed.
[Windows ARM64](https://github.com/stokaro/arcforge/actions/runs/47432192990/artifacts/15895121930)

## Review against the design quality bar

Toolbar and title: the set opens read-only. On macOS, Add, Save, View, Delete
and New Folder are dimmed; on Windows and Linux, Add files is dimmed.

Typography: macOS draws the System Font at 13 pt, Windows uses Segoe UI 12 px
and Linux ArcForge's bundled Open Sans at 14.67 px. Text is crisp at 1×.

Proportions: the panes are 230, 627 and 422 points wide on macOS and Linux
(18%, 49% and 33%) and 173, 470 and 317 pixels on the 960-pixel Windows
window.

Rows: list rows are 20 pt on macOS, 24 px on Windows and 28 px on Linux, with
16 px icons at 1×, continuing stripes and no selection.

Inspector: quiet labels align against right-aligned values. The rows that
belong to a set (Volumes, Volume names, Volume files, Size of all volumes,
Opened from) sit among the RAR rows, and the reason editing is off follows the
card.

Dialogs: each platform uses its own alert. Choose File… is the default or the
suggested action, and Cancel is present everywhere.

## Known gaps and defects

- Volume files ends in an ellipsis on every platform, so the six volume
  names and their sizes are readable only in the hover text, which no scene
  captures. The readiness record holds the full text.
- The last note, Editing is turned off: it is a volume set, which ArcForge
  reads but does not edit., repeats the first, ArcForge cannot save this RAR
  archive, so editing is turned off for it.
- On macOS the last note is cut by the bottom edge of the window, and on
  Linux the first note is cut by the status bar. On the 960 × 640 Windows
  window the last rows and the notes need scrolling.
- The Windows TaskDialog elides the searched folder in the middle, so the
  user cannot read which folder was searched without See details.
- The Linux x86-64 dialog is 88 pixels taller than the ARM64 dialog with the
  same text, with empty bands above and below the detail.
- The Windows Ratio column is cut at the edge of the list without an
  ellipsis (Ratic). The Files pane on Windows cuts long names, such as Field
  Notes copy.rar, at the pane edge without an ellipsis.
- Windows covers Windows Server 2025 at 96 DPI only, and Linux covers Openbox
  on X11 only.
