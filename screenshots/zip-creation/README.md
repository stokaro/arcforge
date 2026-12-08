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
| [02 Compression](aarch64-apple-darwin/02-compression.png) | Recaptured for PR #488 (see below). The 957 × 158 AppKit sheet is titled Compression Method. Its text describes Store, Deflate, a RAR archive, a TAR archive and single-file compression on three lines. Seven buttons share one row: Single-File Formats…, TAR Archive… and 7z Archive… at the leading edge, RAR Archive… alone between wider gaps, then Store, Cancel and Deflate… (default, with the accent fill) at the trailing edge. All labels fit. The observer selects Store. |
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
| [02 Compression](x86_64-unknown-linux-gnu/02-compression.png) | Recaptured for PR #488 (see below). The 310 × 581 dialog sets the same text in a centered column and stacks seven actions: Deflate… (suggested), Store, RAR Archive…, 7z Archive…, TAR Archive…, Single-File Formats… and Cancel. The observer invokes Store. |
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
| [02 Compression](x86_64-pc-windows-msvc/02-compression.png) | Recaptured for PR #488 (see below). The 788 × 179 TaskDialog has no icon and fits the same text on three lines and Deflate… (default), Store, RAR Archive…, 7z Archive…, TAR Archive…, Single-File Formats… and Cancel in one row. The observer invokes Store by verified button ID. |
| [03 Compatibility](x86_64-pc-windows-msvc/03-compatibility.png) | The 352 × 164 system dialog offers Automatic and Classic ZIP. The observer chooses Automatic. |
| [04 Selected settings](x86_64-pc-windows-msvc/04-selected-settings.png) | The review shows Store, ZIP64 when needed, the complete Agenda name and its permission projection. |
| [05 Occupied destination](x86_64-pc-windows-msvc/05-occupied-destination.png) | The 754 × 269 system dialog shows a warning icon and the full path, with Choose Destination ready for retry. The original staged Agenda and three protected files remain unchanged. |
| [06 Created](x86_64-pc-windows-msvc/06-created.png) | The clean archive title, one unmarked Agenda entry, idle inspector, and result status agree. The toolbar and pane boundaries remain aligned. The Kind column scrolls beyond this viewport. |

Reproduce in an interactive Windows CI desktop with `cargo xtask gui-capture --target x86_64-pc-windows-msvc`.

## Compression Method recapture

The three 02 Compression images were first replaced in PR #383, when
Single-File Formats was added, and again for PR #488, which adds TAR Archive…
(#79) next to RAR Archive… and 7z Archive…. The current images come from CI
run 47432192990 on PR merge snapshot
`88a279419088650331df1a1ff7c5f8e48a6a61bc` at head `85169a5`, with no local
changes, Rust 1.100.1, locked dependencies and the `native-capture` debug
build. That head differs from the PR #488 head `32a3831` only in a Windows CI
script and in the text of the alert for private folders that a crashed session
left, which no scene here shows. They used macOS 26.7.2 (25G332) on GitHub
image macos-26-arm64 20261130.0538.1, Windows Server 2025 build 26100.33828 at
96 DPI on win25-vs2026 20261129.326.1, and Ubuntu 24.04 on ubuntu24
20261129.29.1 with Openbox, Xvfb and libadwaita 1.5, all at 1× in the light
appearance. The macOS PNG is the sheet's visible screen region, the Windows
PNG a desktop copy of the TaskDialog with its frame, and the Linux PNG an X11
capture of the dialog window. They are the unaltered artifact files.
[macOS 26](https://github.com/stokaro/arcforge/actions/runs/47432192990/artifacts/15894986203) ·
[Windows x86-64](https://github.com/stokaro/arcforge/actions/runs/47432192990/artifacts/15895578754) ·
[Linux x86-64](https://github.com/stokaro/arcforge/actions/runs/47432192990/artifacts/15895190646)

Known gaps: with seven buttons, AppKit lays the macOS sheet out as one row
957 points wide, almost twice the 492-point review sheets, and the Windows
TaskDialog is 788 pixels wide. Apple's alert guidelines expect a few buttons.
The text describes no 7z archive although 7z Archive… is offered, on every
platform. [#502](https://github.com/stokaro/arcforge/issues/502) tracks the
seven-button alert. The other scenes keep their original snapshots above.

## Type in the save panel (#502)

New Archive no longer offers other types in the Compression Method alert.
Choose Destination opens the platform save panel, whose Format control lists
ZIP, 7z, RAR, the TARs and, for one file, the single-file formats; Compression
Method keeps Deflate… and Store. The capture now records that panel as scene
56 (`56-new-archive-format`) and the two-button Compression Method as scene 57
(`57-new-archive-method`). The 02 Compression images above still show the
seven-button alert and the old scene names from the older capture. The [Wayland replay below](#typed-tar-destination-on-gnome-and-plasma-wayland)
records the current native format path.

The review now asks one question with three buttons besides Cancel: Choose
Destination… (the default), Add More Inputs… and Options…. Compression…, One
ZIP per Input… and ZIP Write Limits… are behind Options…, and scene 57 is
reached through Options… and Compression…. The 01 Review and 03 Destination
images still show Compression Options… and One ZIP per Input… in the review
in the older capture.

## Typed TAR destination on GNOME and Plasma Wayland

Both desktops used clean packages from main
`77c4f90f68252c473c5475193300f390337344fa`. With
`Before Creation.zip` still open, Ctrl+N opened the owned New Archive
question. Add Files used the desktop's system picker and selected
`Meeting.txt` from disk. Review Contents listed the one entry.
Escape in the system Create Archive picker returned to the ZIP review.
The original workspace and ZIP stayed intact, and the proposed
`Meeting.txt.zip` had not been created.

The next Create Archive picker received `Meeting Pack.tar`. GTK
continued to show the initial ZIP filter. KDE changed its displayed
filter to TAR as the name was typed. Both took the same ArcForge route:
choose PAX, review the TAR with the same input, and reopen the picker
with the chosen name. Until the last Save, the TAR was absent and
the original workspace title remained visible behind the dialog.
The new archive opened in the same workspace. An independent reader
verified the uncompressed TAR, its one input's exact bytes, and the
PAX timestamp. The original ZIP and input file stayed unchanged.

| Session | Typed TAR in native picker | TAR review | Reopened archive and replay |
| --- | --- | --- | --- |
| GNOME Shell 46, Mutter 46.2, ARM64 at 200% | [GTK picker](gnome-wayland-arm64/04-typed-tar.png) | [Light](gnome-wayland-arm64/light-tar-review.png) · [Dark](gnome-wayland-arm64/dark-tar-review.png) | [Output](gnome-wayland-arm64/07-created-tar.png) · [Light report](gnome-wayland-arm64/light-replay.json) · [Dark report](gnome-wayland-arm64/dark-replay.json) · [Artifact](https://github.com/stokaro/arcforge/actions/runs/47918409535/artifacts/16103759354) |
| Plasma and KWin 6.6.7, x64 at 100% | [KDE picker](plasma-wayland-x64/04-typed-tar.png) | [Light](plasma-wayland-x64/light-tar-review.png) · [Dark](plasma-wayland-x64/dark-tar-review.png) | [Output](plasma-wayland-x64/07-created-tar.png) · [Light report](plasma-wayland-x64/light-replay.json) · [Dark report](plasma-wayland-x64/dark-replay.json) · [Artifact](https://github.com/stokaro/arcforge/actions/runs/47917565673/artifacts/16101754573) |

These are unaltered composed desktop captures at 3000 × 1940 pixels
on GNOME and 1600 × 1000 on Plasma. The GTK picker used a light surface
in both application appearances. The owned TAR review followed the
application appearance. Earlier GNOME Dark observation stopped after
an AT-SPI node retired between the picker and review. A follow-up
queried the live tree again and passed both themes.
