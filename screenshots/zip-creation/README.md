# New Archive

The walkthrough starts with a staged edit in an existing archive. It plans a
combined ZIP with `Agenda.txt`, chooses Store and Automatic compatibility, and
tries an occupied filename. The same review displays the error and offers
another destination. After retry, ArcForge opens `Meeting Pack.zip` as a clean
document. The driver checks the exact prior staged edit, the original ZIP,
the input and the occupied file through the relevant scenes. Python `zipfile`
checks the new entry, CRC, Stored method, modification time and permission
attributes against an equivalent CLI archive.

The input and destinations are disposable fixtures returned at the picker
boundary. The native dialog observer drives the review and options. Window
captures show their actual platform dialogs, and client images show the
application's rendered inner area.

## macOS 26

Apple Silicon with macOS 26.7.2 (25G332) at 1× in light appearance. The
clean source was PR merge snapshot `46669a72ec8cf19609791165749277a1b09eeadf`
at head `2a68db6` with Rust 1.100.1 and locked dependencies. CoreGraphics
identified the exact AppKit sheets and their owner. The first five PNGs
capture each sheet's visible screen region. The final 1280 × 884 PNG includes
the native window frame and toolbar. The error path belongs to the public
CI fixture.
[macOS 26 capture manifest and original frames](https://github.com/stokaro/arcforge/actions/runs/46482799653/artifacts/15408541935)

| Scene | What to verify |
| --- | --- |
| [01 Review](aarch64-apple-darwin/01-review.png) | The 492 × 424 AppKit sheet shows the default settings, metadata policy and complete Agenda entry in the native read-only list. All five native buttons fit. |
| [02 Compression](aarch64-apple-darwin/02-compression.png) | Recaptured in PR #383 (see below). The 260 × 304 AppKit sheet fits the method descriptions, the note that one file can be compressed without a ZIP, and the Deflate, Store, Single-File Formats and Cancel actions. The observer selects Store. |
| [03 Compatibility](aarch64-apple-darwin/03-compatibility.png) | The 260 × 222 AppKit sheet fits Automatic, Classic ZIP and Cancel. The observer chooses Automatic. |
| [04 Selected settings](aarch64-apple-darwin/04-selected-settings.png) | The read-only list and five actions remain visible. The review shows Store and ZIP64 when needed before choosing a destination. |
| [05 Occupied destination](aarch64-apple-darwin/05-occupied-destination.png) | The 492 × 472 native sheet wraps the full path and keeps the Agenda entry and retry action visible. The prior workspace still holds the exact staged rename to Revised.txt. |
| [06 Created](aarch64-apple-darwin/06-created.png) | The native titlebar and toolbar remain aligned. The outline has one unmarked Agenda entry, readable column labels and full-height stripes. The idle inspector confirms one entry. The status reports successful creation. |

Reproduce in an interactive macOS desktop with `cargo xtask gui-capture --target aarch64-apple-darwin`.

## Linux

Ubuntu 24.04 x86-64 at 1× in light appearance, with Openbox 3.6.1, Xvfb,
libadwaita dialogs and software OpenGL. The clean source was PR merge snapshot
`95624ee78b79f38ca26513d1cffea9188ab976a0` at head `afa45c9` with Rust 1.100.1
and locked dependencies. The five dialog frames include the native borders.
The final 1280 × 800 PNG is the client area. The path in the error is a
disposable directory in the public CI run.
[Linux x86-64 capture manifest and original frames](https://github.com/stokaro/arcforge/actions/runs/46481006164/artifacts/15407064552)

| Scene | What to verify |
| --- | --- |
| [01 Review](x86_64-unknown-linux-gnu/01-review.png) | The 310 × 570 native dialog shows the file, default settings, and all five actions. Its labels fit in the vertical button layout. |
| [02 Compression](x86_64-unknown-linux-gnu/02-compression.png) | Recaptured in PR #383 (see below). The 310 × 367 dialog fits the method descriptions, the single-file note and four actions in the vertical layout. Deflate is suggested. The observer invokes Store. |
| [03 Compatibility](x86_64-unknown-linux-gnu/03-compatibility.png) | The 381 × 170 dialog explains when ZIP64 is needed and shows Automatic and Classic ZIP. The observer chooses Automatic. |
| [04 Selected settings](x86_64-unknown-linux-gnu/04-selected-settings.png) | The native review shows Store, ZIP64 when needed and the same input. Choose Destination remains the suggested action. |
| [05 Occupied destination](x86_64-unknown-linux-gnu/05-occupied-destination.png) | The 310 × 655 native review shows the complete error and keeps the settings, input and retry action visible. The exact earlier staged Agenda remains in the previous archive. |
| [06 Created](x86_64-unknown-linux-gnu/06-created.png) | The title, navigation, and status agree on Meeting Pack.zip. The outline shows one unmarked Agenda row, and the idle inspector shows one entry and both sizes. The toolbar stays aligned and the stripe area fills the outline. |

Reproduce scenes 55–60 with the owned X11 session launcher.

```sh
scripts/run_linux_gui_capture.sh --gui-capture \
  --target x86_64-unknown-linux-gnu --directory /tmp/arcforge-new-archive
```

Use a new output directory. The [capture documentation](../../docs/native-captures.md#new-archive) describes the fixture callbacks and driver.

## Windows 11

Windows build 26100.33828 x86-64, light appearance, 96 DPI at 1× scale.
The five TaskDialog images show the visible desktop pixels from
`CopyFromScreen` with the native frame. The 1024 × 768 result shows the
ArcForge client area. The clean merge snapshot and build match the Linux run.
The path in the error belongs to the public Windows CI fixture.
[Windows x86-64 capture manifest and original frames](https://github.com/stokaro/arcforge/actions/runs/46481006164/artifacts/15409230456)
[Windows ARM64 capture manifest and window-rendered frames](https://github.com/stokaro/arcforge/actions/runs/46481006164/artifacts/15408362294)

| Scene | What to verify |
| --- | --- |
| [01 Review](x86_64-pc-windows-msvc/01-review.png) | The 754 × 239 TaskDialog fits the proposed entry, ZIP settings, and five buttons in one row. Choose Destination has the default outline. |
| [02 Compression](x86_64-pc-windows-msvc/02-compression.png) | Recaptured in PR #383 (see below). The 440 × 179 system dialog fits the method descriptions, the single-file note and Deflate, Store, Single-File Formats and Cancel in one row. The observer invokes Store by verified button ID. |
| [03 Compatibility](x86_64-pc-windows-msvc/03-compatibility.png) | The 352 × 164 system dialog offers Automatic and Classic ZIP. The observer chooses Automatic. |
| [04 Selected settings](x86_64-pc-windows-msvc/04-selected-settings.png) | The review shows Store, ZIP64 when needed, the complete Agenda name and its permission projection. |
| [05 Occupied destination](x86_64-pc-windows-msvc/05-occupied-destination.png) | The 754 × 269 system dialog shows a warning icon and the full path, with Choose Destination ready for retry. The original staged Agenda and three protected files remain unchanged. |
| [06 Created](x86_64-pc-windows-msvc/06-created.png) | The clean archive title, one unmarked Agenda entry, idle inspector, and result status agree. The toolbar and pane boundaries remain aligned. The Kind column scrolls beyond this viewport. |

Reproduce in an interactive Windows CI desktop with `cargo xtask gui-capture --target x86_64-pc-windows-msvc`.

## Compression Method recapture

The three 02 Compression images were replaced when Single-File Formats was
added. They come from CI run 47016272851 on PR merge snapshot
`1a985752c7500cc503d003d1cafc3b04faa8c1b2` at head `67d4556`, on the same OS
images as the [stream creation gallery](../stream-creation/README.md), which
records the artifacts. The other scenes keep their original snapshots above.
