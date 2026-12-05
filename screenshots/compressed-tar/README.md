# Compressed TAR archives

Scenes 87 and 88 of the native capture sequence open a TAR inside a gzip
stream in one step (#79) and show a member's TAR metadata and the archive's
Info tab. The [TAR contract](../../docs/tar.md) describes the variants,
opening, metadata and editing.

Before the run the harness writes `Field Notes.tar.gz` with the `tar` 0.4
crate and flate2, not with ArcForge: two folders, then `Field Notes/About.txt`
and `Field Notes/Data/readings.csv` with USTAR headers, each after PAX records
for its time (2025-11-30 00:00:00.25 UTC) and the extended attribute
`user.origin`, owners 0 and unnamed, in a gzip stream whose header names
`Field Notes.tar`. It has SHA-256
`d0a9fc60693c3f6b30301b30b2abef71c4e8d008a29feb30eff12716415e0fd6` on every
platform. The driver records the hash before the run and checks after each
scene and after the run that the file is unchanged and that no stage is left.

Scene 87 opens the file in place of scene 85's volume set, expands Field
Notes/Data, selects readings.csv and shows the File tab. The readiness record
requires the `tar-rs` provider, the `tar-pax` format, 4 entries and the
deflate codec of the gzip around the TAR, and the driver checks that the scene
no longer shows scene 85's snapshot. A TAR records no checksum of a member, so
the preview is not reported as CRC-checked; the checksum tab, which these
scenes do not show, says Not recorded. Scene 88 is the same snapshot with the
selection cleared and the Info tab chosen. The
[capture documentation](../../docs/native-captures.md#run-and-inspect) lists
the readiness record of each scene.

All three platforms come from one CI run, 47432192990, on PR merge snapshot
`88a279419088650331df1a1ff7c5f8e48a6a61bc` at head `85169a5`, with no local
changes, built with the pinned Rust 1.100.1 toolchain, locked dependencies and
the `native-capture` debug build. That head differs from the PR #488 head
`32a3831` only in a Windows CI script and in the text of the alert for private
folders that a crashed session left, which no scene here shows. Every scene is
in the light appearance at 1×. The PNGs are the unaltered artifact files;
their SHA-256 values match the run's `capture-run.json`.

| Scene | Capture | File |
| --- | --- | --- |
| 87 | TAR member in the File tab | `01-entry.png` |
| 88 | Archive Info | `02-info.png` |

## macOS 26

Apple Silicon with macOS 26.7.2 (25G332), GitHub image macos-26-arm64
20261130.0538.1. The helper set the runner desktop to 1600 × 1200 for the
session. Both PNGs are 1280 × 800 captures of the native window by its
CoreGraphics window ID, with the window frame and AppKit toolbar and without
the shadow.
[macOS 26 capture manifest and original frames](https://github.com/stokaro/arcforge/actions/runs/47432192990/artifacts/15894986203)

| Scene | What to verify |
| --- | --- |
| [01 Entry](aarch64-apple-darwin/01-entry.png) | The title reads Field Notes.tar.gz and Files highlights the same file in the pinned capture folder. Field Notes and Data are expanded and readings.csv has the full-row selection; every row shows 2025-11-30 00:00:00 and a dash for Ratio. The File tab shows 31 bytes over the three-line CSV preview, then Path Field Notes/Data, Kind CSV file, Size 31 bytes, Compressed Unknown, Modified, Attributes -rw-r--r--, a dash for Ratio, and the TAR rows Member type File, Header USTAR, Name stored in Header, Mode 0644, Owner 0, Group 0, Modified (exact) 2025-11-30 00:00:00.25 UTC, Extended attributes user.origin (7 bytes) and Header offset 3072. The closed Filename and archive metadata disclosure follows. View and Delete are available; Add, Save and New Folder are dimmed. The path bar ends at readings.csv. |
| [02 Info](aarch64-apple-darwin/02-info.png) | Nothing is selected and the Info tab is chosen. Archive metadata lists Provider tar-rs 0.1.0-dev, Save copy Supported, Opened as TAR (PAX) archive, Can also open as gzip stream archive, TAR format PAX, Compression gzip stream, Check CRC-32 and size of each gzip member, Stored name Field Notes.tar, Decoded size 6 KiB (6,144 bytes) and End of archive Two zero blocks, then Implementation Native Rust, bundled, and the payload integrity note. There are no Volumes or encryption rows. No operation is listed as unavailable. View and Delete are dimmed. |

Reproduce in an interactive macOS desktop with `cargo xtask gui-capture --target aarch64-apple-darwin`.

## Windows Server 2025 x64

Build 26100.33828, GitHub image win25-vs2026 20261129.326.1, 96 DPI at 1×
scale, with Mesa 26.3.1 llvmpipe software OpenGL. Both PNGs are the 960 × 640
client area and exclude system chrome, so the caption buttons are not in them.
[Windows x86-64 capture manifest and original frames](https://github.com/stokaro/arcforge/actions/runs/47432192990/artifacts/15895578754)

| Scene | What to verify |
| --- | --- |
| [01 Entry](x86_64-pc-windows-msvc/01-entry.png) | Client area. The title band reads Field Notes.tar.gz - ArcForge. The outline and preview match macOS. The File tab gives the preview its floor of 111 pixels and uses the compact 22-pixel rows (#435), and the rows end at Group, which is cut by the bottom of the inspector; Modified (exact), Extended attributes, Header offset and the disclosure need scrolling. The readiness record holds this layout. The status bar reads 1 selected and Previewed 31 bytes. |
| [02 Info](x86_64-pc-windows-msvc/02-info.png) | Client area. The Info tab lists the same rows as on macOS down to End of archive. The Implementation row is cut by the bottom of the inspector, and the payload integrity note needs scrolling. The status bar shows only the version. |

Reproduce in an interactive Windows CI desktop with `cargo xtask gui-capture --target x86_64-pc-windows-msvc`.

## Linux x64

Ubuntu 24.04 x86-64, GitHub image ubuntu24 20261129.29.1, with Xvfb, Openbox
3.6.1, an isolated D-Bus and Mesa software OpenGL. Both PNGs are the
1280 × 800 client area and exclude the Openbox frame and title.
[Linux x86-64 capture manifest and original frames](https://github.com/stokaro/arcforge/actions/runs/47432192990/artifacts/15895190646)

| Scene | What to verify |
| --- | --- |
| [01 Entry](x86_64-unknown-linux-gnu/01-entry.png) | Client area. The outline and preview match macOS. The File tab rows run to Extended attributes, at the bottom edge of the inspector; Header offset needs scrolling. Files highlights Field Notes.tar.gz. The window title, recorded as Field Notes.tar.gz — ArcForge, is in the Openbox frame outside the image. The status bar reads 1 selected and Previewed 31 bytes. |
| [02 Info](x86_64-unknown-linux-gnu/02-info.png) | Client area. The Info tab lists every row as on macOS, then Implementation and the payload integrity note. |

```sh
scripts/run_linux_gui_capture.sh --gui-capture \
  --target x86_64-unknown-linux-gnu --directory /tmp/arcforge-compressed-tar
```

Use a new output directory.

## Other targets in the same run

In the Windows 11 ARM64 client scenes the window is inactive: the title is
dimmed and the File menu title is drawn pressed. In scene 87 the About.txt
icon is faint and the preview shows a horizontal scroll bar. The Linux ARM64
Info scene matches x64, and its entry scene differs only in the preview's
scroll bar. None is committed.
[Windows ARM64](https://github.com/stokaro/arcforge/actions/runs/47432192990/artifacts/15895121930) ·
[Linux ARM64](https://github.com/stokaro/arcforge/actions/runs/47432192990/artifacts/15894056650)

## Review against the design quality bar

Toolbar and title: the archive opens editable, so Delete is available for the
selected member and Save copy is Supported; Add stays dimmed.

Typography: macOS draws the System Font at 13 pt with SF Mono at 12 pt in the
preview, Windows uses Segoe UI 12 px and Consolas 13 px, and Linux uses
ArcForge's bundled Open Sans at 14.67 px with Noto Sans Mono. Text is crisp at
1×.

Proportions: the panes are 230, 627 and 422 points wide on macOS and Linux
(18%, 49% and 33%) and 173, 470 and 317 pixels on the 960-pixel Windows
window.

Rows: list rows are 20 pt on macOS, 24 px on Windows and 28 px on Linux, with
16 px icons at 1×, continuing stripes and full-row selection.

Inspector: the selected basename is centered, quiet labels align against
right-aligned values, and the TAR rows follow the common ones. The exact time
keeps the quarter second that the PAX record carries, next to the rounded
Modified row. Header USTAR names the member's own header block; the PAX
records before it give the exact time and the extended attribute, and Info
reports the archive as PAX. Info shows only the facts a TAR has.

Changed state: the scene shows a format that opened through a compressed
stream in one step, with the stream kept as Can also open as.

## Known gaps and defects

- On the 960 × 640 Windows window the File tab's rows from the cut Group row
  on, and the Info tab's Implementation row and note, need scrolling. On
  Linux Header offset does. The File tab scrolls as the
  [design reference](../../docs/reference/betterzip-6.md#windows-and-linux-desktop-controls--2026-12-02)
  describes for a TAR member's rows.
- Windows covers Windows Server 2025 at 96 DPI only, and Linux covers Openbox
  on X11 only.
