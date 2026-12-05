# Open or add a dropped archive

Open `Original.zip`, then drag `Incoming.zip` from another application into
ArcForge. The system dialog identifies both files and offers **Open Archive**,
**Add to Archive**, and **Cancel**. Escape keeps the original open. Add starts
the input review with one file to add. Open replaces the document in the
current window and shows `Replacement.txt`. The two ZIP files remain
byte-identical through these scenes.

The fixture uses two ordinary stored ZIP files. `Original.zip` contains
`Guide.txt` and `Incoming.zip` contains `Replacement.txt`. Each member
contains the line `ArcForge disk drop fixture.`

The developer builds used product source
`2fcf2778871573a009bb92037d380d1912909788` and the pinned Rust toolchain.
The replays ran `cargo build --locked --target <target> -p arcforge` for
`aarch64-apple-darwin`, `x86_64-pc-windows-msvc`, and
`x86_64-unknown-linux-gnu`. The Linux build also included
`-p arcforge-alert-gtk`.
The original images show light appearance at 100% app zoom and include the
composed window controls.

## macOS 26 ARM64

A native AppKit drag source sent a file URL to ArcForge on macOS 26.7.2
(25G332). On a drop over the Inspector, Escape kept the original archive
open. A drop over the contents followed by **Add to Archive** showed
the single ZIP in the review. Separate replays dropped on Files and on
the contents, clicked **Open Archive**, then verified the new title and
replacement row. The 940 × 670 px originals include the AppKit toolbar and
attached sheet at 1× display scale.
[Inspector and Add](https://github.com/stokaro/arcforge/actions/runs/47540683693/job/145738033832) ·
[Open from Files and contents](https://github.com/stokaro/arcforge/actions/runs/47542782623)

[Inspector drop](macos-26-arm64/01-drop-over-inspector.png) ·
[Contents drop](macos-26-arm64/02-drop-over-contents.png) ·
[Input review](macos-26-arm64/03-add-review.png) ·
[Files drop](macos-26-arm64/04-drop-over-files.png) ·
[Incoming archive](macos-26-arm64/05-opened-incoming.png) ·
[Files replay](macos-26-arm64/replay-files.json) ·
[Contents replay](macos-26-arm64/replay-contents.json)

## Windows Server 2025 x64

The native OLE drag process put a disk file path on the Windows FileDrop data
object in build 26100 at 96 DPI. The user actions were Escape, clicking
**Add to Archive**, canceling the input review, and Return on the next drop
to open `Incoming.zip`. The 902 × 601 px originals capture the composed
DWM window and the TaskDialog. The compact archive table scrolls horizontally
for its trailing columns. [Hosted replay](https://github.com/stokaro/arcforge/actions/runs/47541538618/job/145740672257)

[Drop choice](windows-server-2025-x64/01-drop-choice.png) ·
[Input review](windows-server-2025-x64/02-input-review.png) ·
[Incoming archive](windows-server-2025-x64/03-opened-incoming.png) ·
[Replay result](windows-server-2025-x64/replay.json)

## Linux Openbox X11 x64

A separate GTK window advertised `Incoming.zip` by file URI through Xdnd
on Ubuntu 24.04 at 96 DPI.
The replay dropped over the Inspector and over the contents. Escape returned
to the original archive. Return opened the incoming archive, verified by the
X11 title and the visible replacement row. The 1450 × 900 px captures include
the Openbox caption, the native GTK question, and the drag source window.
[Hosted replay](https://github.com/stokaro/arcforge/actions/runs/47542265541/job/145742983826)

[Drop choice](linux-x11-x64/01-xdnd-over-inspector.png) ·
[Incoming archive](linux-x11-x64/03-opened-incoming.png) ·
[Replay result](linux-x11-x64/replay.json)
