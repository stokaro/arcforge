# Archives inside an archive

Scenes 112 to 114 of the native capture sequence open a ZIP stored inside
another ZIP in the same window, as one more navigation level, and go back to
the parent (#54). The
[contract](../../docs/zip-browser.md#archives-inside-the-archive) describes
the navigation, the private copy and save-back workflow, and the
[decision record](../../docs/decisions/nested-archives.md) the choices behind
them. The frames below record the earlier read-only workspace. The
editable child and its save-back flow await native screenshots.

Before the run the harness writes `Project files.zip` with the `zip` crate,
not with ArcForge (`xtask/src/gui_capture/nested.rs`): a README and a plan,
then `Releases/Field Notes 1.0.zip` (6,292,083 bytes, with a 6 MiB stored
sample file so that its copy reports part way) and
`Releases/Field Notes 1.1.zip`. Every entry is stored, with the fixed time
2026-11-28 09:30:00. The file has SHA-256
`bcd3e5ee6f307867a639b6fbed981229d1dc2be7bbf024d1f457547b4cd6d045` on macOS
and Linux and
`ad26acc6f06d434fd46310159eeb4303e52f0abffa7ae481403bd324cb84e4fe` on
Windows, because the `zip` crate writes the host system into each entry's
"version made by" field. The driver checks after each scene and after the run
that the file is unchanged.

Scene 112 selects `Field Notes 1.0.zip` in `Releases` and opens it. The scene
is taken while the private copy runs: its readiness record requires the copy
in progress, Back and Forward unavailable, and the parent still on screen.
Scene 113 is the child once it has opened, in its `Notes` folder with the Info
tab chosen. Its record requires depth 1, the title and the macOS subtitle, the
full path and the Inside value. Scene 114 goes Back: the parent's `Releases`
folder with the entry selected, Forward available, and the File tab. The
[capture documentation](../../docs/native-captures.md#run-and-inspect) lists
the readiness record of each scene.

All three platforms come from one CI run,
[48136002247](https://github.com/stokaro/arcforge/actions/runs/48136002247),
on probe branch `probe/nested-54-4` at `d7c60875`, the head of this branch's
code, with no local changes. It was built with the pinned Rust 1.100.1
toolchain, locked dependencies and the `native-capture` debug build. Every
scene is in the light appearance at 1×. The PNGs are the unaltered artifact
files; their SHA-256 values match the run's `capture-run.json`.

| Scene | Capture | File |
| --- | --- | --- |
| 112 | Copy of the inner ZIP, with progress and Stop | `01-copy-progress.png` |
| 113 | Inner ZIP in the same window | `02-nested-archive.png` |
| 114 | Back to the parent with the entry selected | `03-back-to-parent.png` |

## macOS 26

Apple Silicon with macOS 26.7.2 (25G332), GitHub image macos-26-arm64
20261130.0538.1. The helper set the runner desktop to 1600 × 1200 for the
session. The PNGs are 1280 × 800 captures of the native window by its
CoreGraphics window ID, with the window frame and AppKit toolbar and without
the shadow.
[macOS 26 capture manifest and original frames](https://github.com/stokaro/arcforge/actions/runs/48136002247/artifacts/16201468983)

| Scene | What to verify |
| --- | --- |
| [01 Copy](aarch64-apple-darwin/01-copy-progress.png) | The title reads Project files.zip. Field Notes 1.0.zip is selected in Releases, and the list, Back, Forward, the parent's name in the navigation bar and every toolbar button are dimmed while the copy runs. The status bar shows the spinner, Stop, 1 selected and Copying the archive to a private file… 16.0 KiB of 6.0 MiB. The inspector keeps the entry's File tab with Load preview. |
| [02 Inner ZIP](aarch64-apple-darwin/02-nested-archive.png) | The title reads Field Notes 1.0.zip with the subtitle in Project files.zip › Releases. The navigation bar shows Field Notes 1.0.zip / Notes with Back available, and the path bar at the bottom reads Project files.zip › Releases › Field Notes 1.0.zip › Notes. The list shows Readings.csv and Station log.txt. Info lists Provider zip-rs 9.8.2, Volumes 1, Save copy Unavailable and Inside Project files.zip › Releases/Field Notes 1.0.zip, then the note This archive is inside “Project files.zip”. Saving changes back into the enclosing archive is not available yet. Add, Delete, New Folder and the other edit buttons are dimmed; Extract and Test are available. |
| [03 Back](aarch64-apple-darwin/03-back-to-parent.png) | The title reads Project files.zip again. Releases shows both entries with Field Notes 1.0.zip selected, and Back and Forward are both available. The File tab shows the generic ZIP icon with Preview unavailable for this file and View in Hex, then the entry's rows. |

Reproduce in an interactive macOS desktop with `cargo xtask gui-capture --target aarch64-apple-darwin`.

## Windows Server 2025 x64

Build 26100.33828, GitHub image win25-vs2026 20261129.326.1, 96 DPI at 1×
scale, with Mesa llvmpipe software OpenGL. The three scene PNGs are the
960 × 640 client area and exclude system chrome. Scene 113 also has a
962 × 641 capture of the window with its native frame,
`02-nested-archive-native-window.png`.
[Windows x86-64 capture manifest and original frames](https://github.com/stokaro/arcforge/actions/runs/48136002247/artifacts/16207102782)

| Scene | What to verify |
| --- | --- |
| [01 Copy](x86_64-pc-windows-msvc/01-copy-progress.png) | Client area. The title band reads Project files.zip - ArcForge. The list, Back, Forward, the parent's name, Open, Add files, Extract, Test and Delete are dimmed. The status bar shows the spinner, Stop and the same copy progress as on macOS. |
| [02 Inner ZIP](x86_64-pc-windows-msvc/02-nested-archive.png) | Client area. The title band reads Field Notes 1.0.zip - Project files.zip - ArcForge. The navigation bar, path bar, list and Info rows match macOS; Add files is dimmed and Extract is available. The status bar reads 2 visible rows · 4 archive entries. [The framed capture](x86_64-pc-windows-msvc/02-nested-archive-native-window.png) shows the same title in the native caption. |
| [03 Back](x86_64-pc-windows-msvc/03-back-to-parent.png) | Client area. Releases with Field Notes 1.0.zip selected, Back and Forward available, and the File tab with the shell's ZIP icon and Preview unavailable for this file. The status bar reads 1 selected and Previewed 6292083 bytes · CRC32 verified. |

Reproduce in an interactive Windows CI desktop with `cargo xtask gui-capture --target x86_64-pc-windows-msvc`.

## Linux x64

Ubuntu 24.04 x86-64, GitHub image ubuntu24 20261129.29.1, with Xvfb, Openbox,
an isolated D-Bus and Mesa software OpenGL. The PNGs are the 1280 × 800
client area and exclude the Openbox frame and title.
[Linux x86-64 capture manifest and original frames](https://github.com/stokaro/arcforge/actions/runs/48136002247/artifacts/16207560620)

| Scene | What to verify |
| --- | --- |
| [01 Copy](x86_64-unknown-linux-gnu/01-copy-progress.png) | Client area. The list, Back, Forward, the parent's name and the toolbar buttons are dimmed, and the status bar shows the spinner, Stop and the copy progress. |
| [02 Inner ZIP](x86_64-unknown-linux-gnu/02-nested-archive.png) | Client area. The navigation bar, path bar, list and Info rows match macOS, and the Inside value fits. The window title, recorded as Field Notes 1.0.zip — Project files.zip — ArcForge, is in the Openbox frame outside the image. |
| [03 Back](x86_64-unknown-linux-gnu/03-back-to-parent.png) | Client area. Releases with Field Notes 1.0.zip selected, Back and Forward available, and the File tab with the placeholder icon and Preview unavailable for this file. |

```sh
scripts/run_linux_gui_capture.sh --gui-capture \
  --target x86_64-unknown-linux-gnu --directory /tmp/arcforge-nested-archives
```

Use a new output directory.

## Review against the design quality bar

Toolbar and title: the child names itself first and its chain after it, in
the macOS subtitle and in the Windows and Linux window title, as a document
inside a folder would. Its edit buttons stay visible and dimmed rather than
disappearing, so the toolbar does not change shape between levels.

Typography: macOS draws the System Font at 13 pt, Windows uses Segoe UI 12 px
and Linux uses ArcForge's bundled Open Sans at 14.67 px. Text is crisp at 1×.

Rows: list rows are 20 pt on macOS, 24 px on Windows and 28 px on Linux, with
16 px icons at 1×, continuing stripes and full-row selection.

Inspector: Info adds a single Inside row and one sentence that says why the
level is read-only; the rest matches a ZIP opened from a file.

Changed states: during the copy the whole parent is dimmed and only Stop
acts, so nothing the user does can cancel the copy silently. After Back the
selection, the folder and the inspector tab come back as they were.

## Known gaps and defects

- The macOS AppKit path control at the bottom of the window is not dimmed
  during the copy; it refuses clicks while the copy runs.
- On Windows the Inside value ends in an ellipsis in the 960-pixel window.
- The "Preview unavailable" icon is the shell's ZIP icon scaled to about
  128 px on Windows, which looks blurry, and a placeholder drawing on Linux.
  Both predate #54 and show here because scene 114 selects a ZIP.
- On Windows and Linux the dimmed Back in scene 112 is a shade darker than the
  dimmed Forward.
- The status bar on Windows and Linux writes the previewed size without digit
  grouping (6292083 bytes), unlike the inspector.
- Windows covers Windows Server 2025 at 96 DPI only, and Linux covers Openbox
  on X11 only.
