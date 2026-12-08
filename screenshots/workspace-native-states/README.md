# Native workspace states

Seven matched states from the passing native GUI jobs on clean main
42890c6e. Each original PNG matches its capture report's SHA-256. The
[provenance record](record.json) preserves the scene, original file, capture
API, frame size, and exact commit. The tests use Light at 1× app zoom and
1× display scale with a generated workspace-demo.zip and the registered
Info-ZIP split set. [Workspace fixture](../../scripts/generate_ui_fixture.py) ·
[Split ZIP fixture](../../tests/fixtures/split-zip-sets.hex) ·
[Scene and readiness procedure](../../docs/native-captures.md)

| State | macOS 26 ARM64 | Windows 11 ARM64 | Ubuntu 24.04 X11 | Recorded interaction |
| --- | --- | --- | --- | --- |
| Empty after close | [Workspace](macos-arm64/empty-after-close.png) | [Workspace](windows-arm64/empty-after-close.png) | [Workspace](linux-x11/empty-after-close.png) | Close the archive and confirm that the drop target and Open and New Archive buttons are present. |
| Loaded | [Text preview](macos-arm64/loaded-preview.png) | [Text preview](windows-arm64/loaded-preview.png) | [Text preview](linux-x11/loaded-preview.png) | Select Documents/Guide.txt and wait for the full 170-byte CRC32-verified preview. |
| Dirty | [Staged rename](macos-arm64/staged-rename.png) | [Staged rename](windows-arm64/staged-rename.png) | [Staged rename](linux-x11/staged-rename.png) | Rename Guide.txt to Handbook.txt. The selection retains its identity and the pending-change count is one. |
| Read-only | [Volume information](macos-arm64/read-only-zip.png) | [Volume information](windows-arm64/read-only-zip.png) | [Volume information](linux-x11/read-only-zip.png) | Open Field.z01 and select Info. The Inspector names all three volumes and reports Save Copy as unavailable. |
| Error | [AppKit alert](macos-arm64/incomplete-zip-alert.png) | [Task dialog](windows-arm64/incomplete-zip-alert.png) | [GTK alert](linux-x11/incomplete-zip-alert.png) | Open the truncated Download.zip. The alert identifies an incomplete archive and offers to scan or reveal it. Dismiss it before resuming the sequence. |
| Cancel | [Returned outline](macos-arm64/add-canceled.png) | [Returned outline](windows-arm64/add-canceled.png) | [Returned outline](linux-x11/add-canceled.png) | Cancel adding a file. The original workspace-demo.zip outline returns with its five top-level rows and no staged disk input. |
| Completion | [Saved copy](macos-arm64/saved-copy.png) | [Saved copy](windows-arm64/saved-copy.png) | [Saved copy](linux-x11/saved-copy.png) | The edited copy opens with zero pending renames or removals. An independent ZIP reader checks the saved payload and CRC. |

The macOS frames show the AppKit window at 1280 × 800 pt. The toolbar
groups and archive title remain readable when the selection changes. The
selected row spans the central list, whose stripes continue below it.
The Inspector shows the text payload above the properties and closed
metadata disclosure. The Windows window captures include the system
caption and menu. Its staged, canceled, and saved images show the 960 × 640
client area. The 1280 × 800 Linux workspace images show the X11 client
area. The GTK alert is a separate composed-window image. The compact
Windows Ratio column meets the right edge, so the visual sample retains
the [separate horizontal-access replay](../desktop-workspace/windows-11-layout-125/README.md).

The native GUI traces preserve the original ZIP and the split set. The
complete captures contain earlier and later states around each frame.
[macOS artifact](https://github.com/stokaro/arcforge/actions/runs/48057816292/artifacts/16167786093) ·
[Windows artifact](https://github.com/stokaro/arcforge/actions/runs/48057816292/artifacts/16168379111) ·
[Linux X11 artifact](https://github.com/stokaro/arcforge/actions/runs/48057816292/artifacts/16167873177)

## macOS archive filter

The matching package at 42890c6e ran on macOS 26.7.2 ARM64 in Light and
Dark. Quartz Command-F focused the native AppKit Search field. Typing
readme left only Readme.txt in Outline. Command-A and Delete cleared
Search, restored Guide.txt and Readme.txt, and left both the application
and Search field focused. The ZIP stayed byte-identical. The composed
frames include the toolbar and the complete 1280 × 800 pt window at 1×.
The filter changes the visible Outline rows and keeps the Inspector's
archive-wide count at two.

| Appearance | Active query | Cleared query | Report |
| --- | --- | --- | --- |
| Light | [Filtered](macos-arm64/filter-light/01-filtered-archive.png) | [Restored](macos-arm64/filter-light/02-filter-cleared.png) | [Replay](macos-arm64/filter-light/replay.json) |
| Dark | [Filtered](macos-arm64/filter-dark/01-filtered-archive.png) | [Restored](macos-arm64/filter-dark/02-filter-cleared.png) | [Replay](macos-arm64/filter-dark/replay.json) |

[Native driver](https://github.com/stokaro/arcforge/blob/262f536d6de2e21a36bdaf9ffefce989aadd28ca/scripts/check_macos_archive_filter.swift) ·
[Light artifact](https://github.com/stokaro/arcforge/actions/runs/48087141409/artifacts/16178553948) ·
[Dark artifact](https://github.com/stokaro/arcforge/actions/runs/48087141409/artifacts/16178667909)

## GNOME and Plasma Wayland startup and archive flow

The Linux x86_64 package at 42890c6e ran in GNOME Shell 46.0 on
Ubuntu 24.04.5 LTS and KDE Plasma 6.6.7 on Ubuntu 26.04.1 LTS. The Light
frames retain native window chrome. ArcForge ran at 1× within the
1440 × 900 compositor output and the original 1600 × 1000 outer frames.

| State | GNOME Wayland | Plasma Wayland | Verified interaction |
| --- | --- | --- | --- |
| Fresh start | [Empty workspace](gnome-wayland/00-fresh-start.png) | [Empty workspace](plasma-wayland/00-fresh-start.png) | A new portable profile starts with the archive actions and empty Inspector. |
| Loaded | [Focus after Preview](gnome-wayland/04-workspace-focus.png) | [Focus after Preview](plasma-wayland/04-workspace-focus.png) | The desktop's Open portal loaded the fixture. The detached Preview copied all 36 bytes, and Escape returned focus and selection to Guide.txt. |
| Filtered | [Notes only](gnome-wayland/08-filtered-outline.png) | [Notes only](plasma-wayland/08-filtered-outline.png) | Search focused and typing notes reduced Outline to Notes.txt. Archive Info retained the two-entry total. |
| Filter cleared | [Both files](gnome-wayland/09-filter-cleared.png) | [Both files](plasma-wayland/09-filter-cleared.png) | Ctrl+A and Backspace cleared the focused search and restored both rows. |

Canceling the GTK and KDE Save As portals preserved the staged deletion.
Saving on retry opened a new archive whose sole entry passed independent
content and CRC checks. The original ZIP stayed byte-identical throughout.
At this width Ratio sits at the right edge in both desktops.

- [GNOME replay](gnome-wayland/replay.json) · [Capture provenance](gnome-wayland/capture.json) · [Original artifact](https://github.com/stokaro/arcforge/actions/runs/48091066934/artifacts/16182880003)
- [Plasma replay](plasma-wayland/replay.json) · [Capture provenance](plasma-wayland/capture.json) · [Original artifact](https://github.com/stokaro/arcforge/actions/runs/48092127415/artifacts/16181359994)
- [Native driver and fixture](https://github.com/stokaro/arcforge/blob/804a8e46bf4254a0e2ce405982fc24ba14b5093d/scripts/check_wayland_open_preview_save.py) · [Passing CI run on both desktops](https://github.com/stokaro/arcforge/actions/runs/48092127415)

### Read-only and incomplete ZIP states

Both desktops opened the registered three-volume fixture from Field.z01.
Info listed all three volumes, identified volume 1 as the opened part,
and showed that Save copy was unavailable. The baseline 300-point
Inspector truncated the first volume size and the combined size.

| State | GNOME Wayland | Plasma Wayland |
| --- | --- | --- |
| Read-only split ZIP | [Info](gnome-wayland/10-split-zip-read-only.png) | [Info](plasma-wayland/10-split-zip-read-only.png) |
| Incomplete ZIP | [Native alert](gnome-wayland/11-incomplete-zip-alert.png) | [Native alert](plasma-wayland/11-incomplete-zip-alert.png) |

Opening Download.zip without its central directory displayed the packaged
GTK alert in both desktops. Plasma used the portable package's GTK
fallback with the Breeze GTK theme. The optional KDE companion was
outside this replay. Escape returned focus to the same empty archive
workspace. The complete split set and the incomplete ZIP stayed
byte-identical.

- [GNOME replay](gnome-wayland/archive-alert-replay.json) · [Capture provenance](gnome-wayland/archive-alert-capture.json)
- [Plasma replay](plasma-wayland/archive-alert-replay.json) · [Capture provenance](plasma-wayland/archive-alert-capture.json)
- [Passing native replay on both desktops](https://github.com/stokaro/arcforge/actions/runs/48097310795)

## Remaining coverage

- The matched empty state follows Close. The [fresh-start replays](../compact-startup-workspace/README.md)
  separately exercise both appearances at compact widths and elevated zoom.
- The [system Open and Save As replays](../native-archive-workflow/README.md)
  record native pickers, Preview, cancellation, and original-byte
  preservation on macOS, Windows, GNOME Wayland, and Plasma Wayland.
  Their provenance and viewport dimensions are in the individual reports.
- The [Windows x64 filter replay](../close-archive-search/README.md#windows-server-2025-x64)
  records an active filter on a hidden-toolbar workspace and the two rows
  restored by Close Search. The [Japanese-search replays](../windows-archive-search/README.md)
  retain Unicode filtering on Windows ARM64 and Server 2022 x64. The
  [filtered-listing replays](../scoped-listing/README.md) also verify which
  displayed rows are exported on Windows, GNOME, and Plasma.
- The [compact split ZIP replays](../split-zip-appledouble/compact-volume-sizes/README.md)
  show all three volume sizes and the total at a 300-point Inspector on
  macOS, both Windows architectures, and both Wayland desktops.
- The [recovered ZIP workspace](../zip-open-failure/README.md#macos-recovery-workspace)
  shows the same read-only result after scanning on macOS, Windows, and Linux X11. The
  [Plasma recovery replay](../zip-open-failure/README.md#plasma-wayland-open-failure-and-recovery)
  exercises the actual Scan for Entries action and confirms source preservation.
- The [password prompt gallery](../rar-support/README.md) shows the native
  initial prompt, wrong-password retry, and cancellation on each platform.
  The [Save As review replay](../zip-save-review/README.md#automated-desktop-expiration-case)
  records the owned review and expiry while keeping both original ZIPs
  intact. The [extraction conflict replays](../zip-extract-into/README.md)
  verify a partial Keep Both decision with Extract disabled and no writes
  on macOS, Windows, and Linux. Each gallery identifies its exact source,
  real input where exercised, and the window or client area captured.
