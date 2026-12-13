# Test an archive

File > Test Archive reads every entry to its end and checks it. A clean
result is a line in the status bar; a damaged entry comes up in the
platform's own alert, which names the entry, offers to select it and ends
with OK. These pictures were taken when the archive window held
selection, archive commands and window closing until the report returned
its answer. Since #46 a test runs beside the window, and only closing the
window waits for it ([two operations at once](../queued-operations/README.md)).
The case shown is the demo
archive with one byte of `Documents/Guide.txt` inverted.

| Scene | macOS 26 ARM64 | Windows x64 | Linux x64 |
| --- | --- | --- | --- |
| A damaged entry | [PNG](macos-26-aarch64-apple-darwin/01-damaged-entry-alert.png) | [PNG](x86_64-pc-windows-msvc/01-damaged-entry-alert.png) | [PNG](x86_64-unknown-linux-gnu/01-damaged-entry-alert.png) |

![The test alert sheet on macOS 26](macos-26-aarch64-apple-darwin/01-damaged-entry-alert.png)

![The TaskDialog with the error icon on Windows](x86_64-pc-windows-msvc/01-damaged-entry-alert.png)

![The GNOME message dialog on Linux](x86_64-unknown-linux-gnu/01-damaged-entry-alert.png)

## What the images show

The fixture `Damaged.zip` is the demo archive with the byte at offset 153,
in the middle of `Documents/Guide.txt`'s data, inverted. Test Archive read
all 14 entries: 13 are intact and one is damaged. The status bar says so
("Tested “Damaged.zip”: 1 damaged entry · 13 intact"), and the alert names
the count and what damage means for an extracted file.

On macOS the alert is an AppKit sheet on the ArcForge window. OK is the
default button and Select Damaged Entries follows it; macOS 26 stacks them.
The harness captured the window with its sheet by window ID and answered
OK. NSAlert has no disclosure for the list of entries, so the entry and its
reason are in the capture's record (`test_failure.details`) and in the
inspector after Select Damaged Entries.

On Windows the alert is a TaskDialog owned by the ArcForge window, with the
error icon (#191), the question as the main instruction, Select damaged
entries and OK, and the entries with their reasons under See details. OK
is the default and has the `IDCANCEL` ID, so Escape and the close box
choose it. The harness read the buttons through UI Automation (control IDs
100 and 2), captured the dialog with its frame from the desktop and pressed
OK with `TDM_CLICK_BUTTON`.

On Linux the alert is the libadwaita message dialog of `arcforge-alert-gtk`, a direct child process of ArcForge installed next to it (#172). The window is transient for the ArcForge window and modal, with the dialog window type; the harness checked all three and that the helper sits in the application's directory. libadwaita draws its own title and buttons, so the image has no Openbox frame. The question is the heading, OK and Select Damaged
Entries follow from left to right, and the entry with its
reason is under the collapsed Details expander (#205). There is no icon, as
libadwaita intends. The harness closed it with `WM_DELETE_WINDOW`, which
ArcForge reads as OK.

Known difference: on macOS the list of entries is not in the alert.

The [clean ZIP replay](../inspector-checksums/README.md#gnome-and-plasma-wayland)
ran Test Archive from File on GNOME and Plasma Wayland in both appearances.
The status confirmed both entries were intact and the selected row and
source bytes were preserved.

## Clean test and Stop on Windows

The [native replay](https://github.com/stokaro/arcforge/actions/runs/47897135403)
verified the package digest and clean main revision `77c4f90f68252c473c5475193300f390337344fa`
before launching ArcForge on an isolated Win32 input desktop. These Light
captures are 902 × 661 pixels with the native frame at 96 DPI and a
900 × 660 pixel client area. The driver verified that the original desktop was restored.

Open `Checksum Replay.zip`, select `notes.txt`, and choose **File >
Test archive** through the native menu. Windows Server 2025 x64 and
Windows 11 ARM64 both report two intact entries. For Stop, open
`Stop Replay.zip`, select the same text entry and start the same command.
The fixture adds three intact 1 GiB Deflate members to give the button time
to appear. The driver locates the enabled Stop button through UI Automation
and clicks in its bounds with native pointer input.

| Desktop | Clean ZIP | Stop during Test Archive |
| --- | --- | --- |
| Windows Server 2025 x64, build 26100 | [Intact result](windows-x64/01-clean-test.png) · [Report](windows-x64/clean-replay.json) | [Canceled result](windows-x64/02-canceled-test.png) · [Report](windows-x64/stop-replay.json) |
| Windows 11 ARM64, build 26200 | [Report](windows-arm64/clean-replay.json) | [Stop during the read](windows-arm64/02-testing-with-stop.png) · [Canceled result](windows-arm64/03-canceled-test.png) · [Report](windows-arm64/stop-replay.json) |

Each passing case retained the selected text file, returned to the
workspace, and preserved the original ZIP bytes. On x64 the first replay
observed Stop while the test was reading, captured that state, and then
observed the normal intact result. A [follow-up replay](https://github.com/stokaro/arcforge/actions/runs/47897786205)
clicked Stop before capturing the frame. Both x64 and ARM64 then reported
cancellation. [x64 artifact](https://github.com/stokaro/arcforge/actions/runs/47897135403/artifacts/16093354044) ·
[Successful x64 follow-up artifact](https://github.com/stokaro/arcforge/actions/runs/47897786205/artifacts/16092489801) ·
[ARM64 artifact](https://github.com/stokaro/arcforge/actions/runs/47897135403/artifacts/16093563268) ·
[Fixture source](https://github.com/stokaro/arcforge/blob/63bc010077cde5a3e4e060f329be68911d419b31/scripts/generate_windows_test_archive_fixtures.py)

## Stop on GNOME Wayland

The [native replay](https://github.com/stokaro/arcforge/actions/runs/47898423293)
used the same `Stop Replay.zip` and clean main revision as the Windows
replay. On GNOME Shell 46.0 and Mutter 46.2, Ubuntu 24.04.5 ARM64 at 200%,
Alt+F opened File. The driver clicked Test Archive, then clicked Stop while
the test was running. AT-SPI supplied the control bounds and XTEST sent the
pointer input. Both appearances reported cancellation, retained keyboard
focus and the selected `notes.txt` row, and preserved the original ZIP bytes.

- Light [composed frame](gnome-wayland-arm64/light-canceled-test.png) · [Report](gnome-wayland-arm64/light-replay.json).
- Dark [composed frame](gnome-wayland-arm64/dark-canceled-test.png) · [Report](gnome-wayland-arm64/dark-replay.json).

The original desktop frames are 3000 × 1940 pixels and include the GNOME
window caption. [Desktop versions](gnome-wayland-arm64/versions.txt) ·
[Original GNOME artifact](https://github.com/stokaro/arcforge/actions/runs/47898423293/artifacts/16094664607) ·
[Replay driver](https://github.com/stokaro/arcforge/blob/4fe1e4938851f649b07bfb1bed7ad4f8a42cd000/scripts/probe_wayland_stop_test.py)

## Stop on Plasma Wayland

The Plasma job of the same replay ran on KDE Plasma and KWin 6.6.7,
Ubuntu 26.04.1 x64 at 100%. The command and Stop both received XTEST
pointer input in the active Wayland session. Light and Dark both reported
cancellation, kept the selected text file and its preview, and preserved
the original ZIP. The 1600 × 1000 captures include the Breeze window
caption and the desktop panel. Dark refers to the application appearance
in this replay.

- Light [composed frame](plasma-wayland-x64/light-canceled-test.png) · [Report](plasma-wayland-x64/light-replay.json).
- Dark [composed frame](plasma-wayland-x64/dark-canceled-test.png) · [Report](plasma-wayland-x64/dark-replay.json).

See the [desktop versions](plasma-wayland-x64/versions.txt) and the [original Plasma artifact](https://github.com/stokaro/arcforge/actions/runs/47898423293/artifacts/16095866637).

## Modal regression build

[Native CI run 46929061313](https://github.com/stokaro/arcforge/actions/runs/46929061313)
built source `a0c7bd2b3b90594cc3aa7fcca5f523de06a19630` and used the
same damaged demo fixture. Both scenes use the light appearance.

- The [AppKit sheet on macOS 26.7.2 ARM64](macos-26-aarch64-apple-darwin/02-modal-regression-build.png)
  shows the default OK and Select Damaged Entries buttons. The harness
  captured the sheet on the 1280 × 800 native window at 1× and dismissed it.
- The [TaskDialog on Windows Server 2025 x64](x86_64-pc-windows-msvc/02-modal-regression-build.png)
  shows the error icon, collapsed details, Select damaged entries and the
  default OK. The native capture is 367 × 174 pixels at 96 dpi.
- The [labwc Wayland scenes](../kde-alerts/README.md#archive-report-modality-on-labwc-wayland)
  exercise the click and close behind the Qt report.

## Capture details

The PNGs came from
[native CI run 46310420220](https://github.com/stokaro/arcforge/actions/runs/46310420220),
which built the PR #202 merge commit `84e10ee`. Its tree, `3c01cae`, is the tree of PR head
[`67df744`](https://github.com/stokaro/arcforge/tree/67df7448598b52380ec321c4902f27bfc4a510e9).
The Linux PNG came from [native CI run 46318824240](https://github.com/stokaro/arcforge/actions/runs/46318824240), which built the PR #209 merge commit `b88c20f`. Its tree, `edb91ef`, is the tree of PR head [`5001a64`](https://github.com/stokaro/arcforge/tree/5001a64).
Each platform folder has a `capture-provenance.json` with the runner image,
fixture hashes (including `Damaged.zip` and the inverted byte's offset),
window and process IDs, button evidence and image hash.

| Platform | Captured area | Renderer |
| --- | --- | --- |
| macOS 26.7.2, ARM64 | 1280 × 884 pixels, 1×, light. AppKit window with its toolbar, traffic lights and alert sheet | Glow with the native AppKit shell |
| Windows x64 | 367 × 174 pixels, 96 DPI, light. The TaskDialog with its native frame, copied from the desktop | Glow; the dialog is comctl32 v6 |
| Linux x64 | 429 × 221 pixels, light. The libadwaita dialog, client-side decorated | Glow; the dialog is libadwaita on Openbox under Xvfb |

## Reproduce

Run `cargo xtask gui-capture --directory target/native-gui/archive-test` in a
native desktop session at the checked revision; see the
[capture prerequisites](../../docs/native-captures.md). The harness writes
`Damaged.zip` next to the demo fixture. For an interactive run, generate the
fixture with `python3 scripts/generate_ui_fixture.py workspace-demo.zip --images`,
invert one byte in the middle of `Documents/Guide.txt`'s data, open the copy
and choose File > Test Archive. `arcforge-cli test Damaged.zip` reports the
same entry and exits with 10.
