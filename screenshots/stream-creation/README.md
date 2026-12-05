# Compress one file without a ZIP

New Archive plans `Agenda.txt` (26 bytes), opens Compression Options, chooses
Single-File Formats, XZ and level 0, reviews the plan and chooses a
destination. ArcForge writes `Agenda.txt.xz`, decodes the staged file before
publication, and opens it as a one-entry document. The capture driver checks
that the input is unchanged and that the stream appears only after success.
Python `lzma` decodes the output, `arcforge-cli test` verifies it, and the
equivalent `arcforge-cli create --format xz --level 0` writes identical bytes
(SHA-256 `59fb12035dbb63d394affd8e3120c3c01f23bf04b90c440e94fd0bd375892bd6`,
84 bytes).

The input and destination are disposable fixtures returned at the picker
boundary. The native dialog observer drives the choices. Window captures
show the actual platform dialogs, and client images show the application's
rendered inner area. The Compression Method dialog that leads here is scene
[02 Compression](../zip-creation/README.md) of the New Archive gallery.

All three platforms come from one CI run, 47016272851, on PR merge snapshot
`1a985752c7500cc503d003d1cafc3b04faa8c1b2` at head `67d4556`, built with
Rust 1.100.1, locked dependencies and the `native-capture` debug build.

## macOS 26

Apple Silicon with macOS 26.7.2 (25G332) at 1× in light appearance, GitHub
image macos26 20261130.0538.1. CoreGraphics identified the AppKit sheets and
their owner. The first three PNGs capture each sheet's visible screen region.
The final 1280 × 800 PNG includes the native window frame and toolbar.
[macOS 26 capture manifest and original frames](https://github.com/stokaro/arcforge/actions/runs/47016272851/artifacts/15678035850)

| Scene | What to verify |
| --- | --- |
| [01 Format](aarch64-apple-darwin/01-format.png) | The 260 × 322 AppKit sheet explains that the result stores no name, date or permissions. gzip is the default button, followed by XZ, Zstandard, Other Formats and Cancel. The observer chooses XZ. |
| [02 Level](aarch64-apple-darwin/02-level.png) | The 260 × 322 sheet names level 6 as the default and says levels 7 to 9 are not offered because they need up to 674 MiB to compress. The observer chooses Level 0. |
| [03 Review](aarch64-apple-darwin/03-review.png) | The 492 × 374 sheet is titled Review New Compressed File and shows XZ level 0, One file, without a ZIP, and the stream's metadata note. The read-only list names Agenda.txt with no ZIP time or permissions. The actions are Choose Destination, Compression Options, Add More Inputs and Cancel. |
| [04 Created](aarch64-apple-darwin/04-created.png) | The title and path bar show Agenda.txt.xz. The single row has no modification time, because XZ stores none, and a 323% ratio, because 26 bytes become 84. Delete, New Folder and the other edit tools are dimmed; Test stays available. The Info tab shows stream-rs, Save copy Unavailable, Check CRC-64 of each block and why the stream cannot be saved. |

Reproduce in an interactive macOS desktop with `cargo xtask gui-capture --target aarch64-apple-darwin`.

## Linux

Ubuntu 24.04 x86-64 at 1× in light appearance, GitHub image ubuntu24
20261129.29.1, with Openbox, Xvfb, libadwaita dialogs and software OpenGL.
The three dialog frames include the native borders. The final 1280 × 800 PNG
is the client area.
[Linux x86-64 capture manifest and original frames](https://github.com/stokaro/arcforge/actions/runs/47016272851/artifacts/15677357119)

| Scene | What to verify |
| --- | --- |
| [01 Format](x86_64-unknown-linux-gnu/01-format.png) | The 310 × 393 dialog wraps the explanation and suggests gzip. XZ, Zstandard, Other Formats and Cancel follow in the vertical layout. |
| [02 Level](x86_64-unknown-linux-gnu/02-level.png) | The 310 × 393 dialog shows the level note in full and suggests Level 0. |
| [03 Review](x86_64-unknown-linux-gnu/03-review.png) | The 310 × 459 dialog shows the settings, the metadata note and Agenda.txt alone. Choose Destination is the suggested action; there is no per-input ZIP action. |
| [04 Created](x86_64-unknown-linux-gnu/04-created.png) | The outline, path bar, Info tab and status agree on Agenda.txt.xz, one entry and 84 bytes. Add, Save and Delete are dimmed in the toolbar. |

Reproduce scenes 56 and 66–69 with the owned X11 session launcher.

```sh
scripts/run_linux_gui_capture.sh --gui-capture \
  --target x86_64-unknown-linux-gnu --directory /tmp/arcforge-stream-creation
```

Use a new output directory. The [capture documentation](../../docs/native-captures.md#new-archive) describes the fixture callbacks and driver.

## Windows 11

Windows build 26100.33828 x86-64, GitHub image win25-vs2026 20261123.321.1,
light appearance, 96 DPI at 1× scale, with Mesa llvmpipe software OpenGL. The
three TaskDialog images show the visible desktop pixels from `CopyFromScreen`
with the native frame. The 960 × 671 result shows the ArcForge client area.
[Windows x86-64 capture manifest and original frames](https://github.com/stokaro/arcforge/actions/runs/47016272851/artifacts/15678046183)

| Scene | What to verify |
| --- | --- |
| [01 Format](x86_64-pc-windows-msvc/01-format.png) | The 494 × 164 TaskDialog fits the explanation and five buttons in one row, with gzip as the default. |
| [02 Level](x86_64-pc-windows-msvc/02-level.png) | The 466 × 164 TaskDialog fits the level note and five buttons. |
| [03 Review](x86_64-pc-windows-msvc/03-review.png) | The 588 × 239 TaskDialog shows the settings, the metadata note and Agenda.txt, with four buttons and Choose Destination as the default. |
| [04 Created](x86_64-pc-windows-msvc/04-created.png) | The title reads Agenda.txt.xz - ArcForge. The outline, Info tab and status agree on one entry and 84 bytes. Add files is dimmed. |

Reproduce in an interactive Windows CI desktop with `cargo xtask gui-capture --target x86_64-pc-windows-msvc`.

## Known gaps

The Files sidebar lists only `.zip` files, so a folder that holds only
compressed streams shows No ZIP archives. Streams open through File > Open.
The status line that reports progress
while a large file is compressed is not captured here; the fixture is too
small to show it. Unit tests cover its text and the Stop action.

## Type in the save panel (#502)

The single-file formats are now file types in the New Archive save panel, so
the capture answers that panel with XZ file and the levels follow: scene 66
(`66-new-stream-default-level`) offers Level 6 and Other Levels…, and scene 67
offers Level 0, Level 1 and Other Levels…. The images in this folder still
show the Single-File Format alert and levels 0 to 2 until the next CI capture
replaces them. Scene 68's review now offers Choose Destination…, Add More
Inputs… and Options…, which opens the level at once; the 03 Review image still
shows Compression Options… until then.

## Separate Outputs as compressed files (#379)

Scene 94 (`94-separate-streams-review`) starts from scene 69's Agenda.txt.xz.
New Archive plans Agenda.txt and the Station Log folder, and the capture
chooses One ZIP per Input…, then Format…, gzip Files and Level 6 behind the
review's Options… before either review is shown. The native warning dialog
Review New Compressed Files names Agenda.txt.gz, lists Station Log/ as skipped
because a gzip file holds one file, and offers Use Eligible Items…, Add More
Inputs… and Options…. The observer cancels it, so nothing is written, and the
driver checks that no Agenda.txt.gz exists.

Not captured yet: this folder has no image of scene 94 on any platform. The
scene was added without access to a desktop session that allows screen
recording, so its macOS, Windows and Linux images need the next CI capture
run. The scene's readiness record is checked by a unit test
(`separate_streams_scene_reviews_a_gzip_file_and_skips_the_folder`), which
proves the state, not the pixels.
