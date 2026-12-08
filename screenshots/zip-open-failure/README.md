# Why a file did not open

When a file does not open, ArcForge reads its start and end and says what it
found, in the platform's own alert. The alert offers only the steps that can
work for that file; there is no placeholder text and no unexplained Open
Anyway. The case shown is a ZIP whose download stopped before its central
directory, which offers Scan for Entries and showing the file in the file
manager.

| Scene | macOS 26 ARM64 | Windows x64 | Linux x64 |
| --- | --- | --- | --- |
| An incomplete download | [PNG](macos-26-aarch64-apple-darwin/01-incomplete-download-alert.png) | [PNG](x86_64-pc-windows-msvc/01-incomplete-download-alert.png) | [PNG](x86_64-unknown-linux-gnu/01-incomplete-download-alert.png) |

![The open-failure alert sheet on macOS 26](macos-26-aarch64-apple-darwin/01-incomplete-download-alert.png)

![The TaskDialog on Windows](x86_64-pc-windows-msvc/01-incomplete-download-alert.png)

![The GNOME message dialog on Linux](x86_64-unknown-linux-gnu/01-incomplete-download-alert.png)

## What the images show

The fixture `Download.zip` is the demo archive cut off at its first central
directory record, as an interrupted download leaves it. The question names
the file and says it is incomplete; the text below says what that usually
means and what to do.

On macOS the alert is an AppKit sheet on the empty ArcForge window. macOS 26
stacks the buttons: Scan for Entries as the default, Show in Finder and
Cancel. A collapsed Details disclosure under the explanation holds the
provider's technical reason (#504), so the window behind the sheet shows no
error bar. The harness captured the window with its sheet by window ID and
answered Cancel.

On Windows the alert is a TaskDialog owned by the ArcForge window: the
caption "ArcForge", the error icon (#191), the question as the main
instruction, the explanation
below it, Scan for entries and Open file location as buttons, Cancel, and
the technical reason under See details. The harness read the buttons through
UI Automation (control IDs 100, 101 and 2, the `IDCANCEL` button), captured
the dialog with its frame from the desktop and pressed Cancel with
`TDM_CLICK_BUTTON`.

On Linux the alert is the libadwaita message dialog of `arcforge-alert-gtk`, a direct child process of ArcForge installed next to it (#172). The window is transient for the ArcForge window and modal, with the dialog window type; the harness checked all three and that the helper sits in the application's directory. libadwaita draws its own title and buttons, so the image has no Openbox frame. The question is the heading, and the
buttons read Cancel, Show in Folder and Scan for Entries from left to right,
with Scan for Entries in the suggested style at the trailing edge, as the
GNOME guidelines place the affirmative action. The technical reason is under
the collapsed Details expander (#205). The harness closed it with
`WM_DELETE_WINDOW`, which ArcForge reads as Cancel.

## macOS recovery workspace

On macOS 26.7.2 ARM64, scene 65 runs the same ZIP scan as Scan for
Entries after dismissing the open error. The Info tab shows the
`zip-scan` provider, the reason Save copy is unavailable, and 14
recovered entries. The status identifies the document as read-only.
The original 1280 × 800 frame includes the AppKit toolbar and caption
at 1× in Light appearance. The completed run on `94f0a7b5` retained
the application binary bytes.

[Recovery workspace](macos-26-aarch64-apple-darwin/02-scanned-archive-info.png) ·
[Capture provenance](macos-26-aarch64-apple-darwin/recovery-provenance.json)

### Windows and Linux comparisons

The same clean revision and `Download.zip` fixture produced the same 14-entry
read-only result, provider, and Save copy explanation on Windows ARM64 and
Linux x64. These are Light appearance at 1×. Windows preserves the OS frame.
The Linux frame covers the application client under Openbox on X11. The
separate Plasma replay below shows the actual recovery action and its native
window.

| Desktop | Original frame | Provenance |
| --- | --- | --- |
| Windows 11 ARM64 at 96 DPI | [962 × 641 native window](aarch64-pc-windows-msvc/02-scanned-archive-info.png) | [Capture record](aarch64-pc-windows-msvc/recovery-provenance.json) |
| Ubuntu 24.04 x64 with Openbox on X11 | [1280 × 800 client area](x86_64-unknown-linux-gnu/02-scanned-archive-info.png) | [Capture record](x86_64-unknown-linux-gnu/recovery-provenance.json) |

## Plasma Wayland open failure and recovery

The [main Linux ARM64 bundle](https://github.com/stokaro/arcforge/actions/runs/47157320129/artifacts/15752806968)
at `e473964` opened a second KDE dialog when the user clicked Open in the
parent window. The first alert had an imported Wayland parent and a modal
request. The compositor still delivered a click to the parent. The
[before frame](plasma-wayland/01-picker-over-report.png) shows the chooser
that took keyboard focus from the report.

Build the fixed application at `ef335376ebd403f4437f292df306195b430e566d`
with Rust 1.100.1 and `CARGO_PROFILE_DEV_DEBUG=0 cargo build --locked -p arcforge`.
Both runs use the [installed Debian ARM64 KDE companion](https://github.com/stokaro/arcforge/actions/runs/47056651114/artifacts/15693654700)
from `1ccfbdc`. Its source matches both application revisions. Both packages
matched their published checksums.

Debian 13.8 ARM64 ran Plasma and KWin 6.3.6 in Weston 14.0.2 with Breeze
light at 1×. The 1280 × 780 client appears in the original 1600 × 1000
desktop captures with native window decorations. The fixture starts with
two Stored entries, `Guide.txt` and `Notes.txt`. Each contains
`ArcForge recovery fixture: <entry name>\n`. The file ends before the first
central directory entry.

| Scene | Observed result |
| --- | --- |
| [Click on the parent while Details is open](plasma-wayland/02-details-and-blocked-parent-click.png) | The Breeze dialog shows the technical reason. An XTEST click over Open neither opens a chooser nor moves keyboard focus from the report. |
| [Escape](plasma-wayland/03-canceled.png) | Cancel closes the report, restores keyboard focus, and leaves the archive workspace empty. |
| [Scan for Entries](plasma-wayland/04-recovered-info.png) | Ctrl+O opens the native KDE picker after dismissal. Choose the same fixture and press Return in the next report. ArcForge recovers two entries, and the Info tab explains that saving is unavailable. The input file stays byte-identical. |

[Replay results](plasma-wayland/replay.json) ·
[Wayland trace excerpts](plasma-wayland/protocol-excerpt.txt) ·
[Desktop package versions](plasma-wayland/versions.txt)

## Capture details

The PNGs came from
[native CI run 46310420220](https://github.com/stokaro/arcforge/actions/runs/46310420220),
which built the PR #202 merge commit `84e10ee`. Its tree, `3c01cae`, is the
tree of PR head
[`67df744`](https://github.com/stokaro/arcforge/tree/67df7448598b52380ec321c4902f27bfc4a510e9).
They replace the captures from #187, taken before the alerts had icons.
The macOS ARM64 PNG came later, from
[native CI run 47506754874](https://github.com/stokaro/arcforge/actions/runs/47506754874),
which built PR #516's merge snapshot `0b8fb98` at head `585eb860`, after the
AppKit sheet gained its Details disclosure.
The Linux PNG came later, from [native CI run 46318824240](https://github.com/stokaro/arcforge/actions/runs/46318824240), which built the PR #209 merge commit `b88c20f`. Its tree, `edb91ef`, is the tree of PR head [`5001a64`](https://github.com/stokaro/arcforge/tree/5001a64).
The same run captured Windows ARM64, Linux ARM64 and macOS on x86_64 with
the same layout. Each platform folder has a `capture-provenance.json` with
the runner image, fixture hashes, window and process IDs, button evidence
and image hash.

| Platform | Captured area | Renderer |
| --- | --- | --- |
| macOS 26.7.2, ARM64 | 1280 × 800 pixels, 1×, light. AppKit window with its toolbar, traffic lights and the 332 × 274 alert sheet | Metal with the native AppKit shell |
| Windows x64 | 479 × 189 pixels, 96 DPI, light. The TaskDialog with its native frame, copied from the desktop | Glow; the dialog is comctl32 v6 |
| Linux x64 | 456 × 214 pixels, light. The libadwaita dialog, client-side decorated | Glow; the dialog is libadwaita on Openbox under Xvfb |

## Reproduce

Run `cargo xtask gui-capture --directory target/native-gui/open-failure` in a
native desktop session at the checked revision; see the
[capture prerequisites](../../docs/native-captures.md). The harness writes
`Download.zip` next to the demo fixture. For an interactive run, generate the
fixture with `python3 scripts/generate_ui_fixture.py workspace-demo.zip --images`,
cut the copy before the first `PK\x01\x02` signature and open it.
