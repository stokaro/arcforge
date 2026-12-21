# Desktop controls in an archive workflow

[Review #680](https://github.com/stokaro/arcforge/issues/680) · December 20–21, 2026 · [Earlier workspace states](../workspace-native-states/README.md) · [Keyboard checks](../../docs/verification/native-controls.md)

The same two files exercise the Inspector, filename controls and extraction dialogs on four desktops. Open any link at the original resolution to compare text, focus, selection and spacing. Unless noted, each capture includes the native window frame and desktop. A dash means that the review did not ask for a separate frame on that system.

## Quick comparison

| State | macOS | Windows | GNOME | Plasma |
| --- | --- | --- | --- | --- |
| Checksum | [Checksum](macos/01-checksum.png) · [Menu](macos/02-checksum-menu.png) · [Escape then Space](macos/03-checksum-key.png) | [Checksum](windows/01-checksum.png) · [Menu](windows/02-checksum-menu.png) · [File tab](windows/03-checksum-return.png) | [Checksum](linux-gnome/01-checksum.png) · [Menu](linux-gnome/02-checksum-menu.png) · [Focus](linux-gnome/03-checksum-return.png) · [Space](linux-gnome/04-checksum-space.png) · [Enter](linux-gnome/05-checksum-enter.png) | [Checksum](linux-kde/01-checksum.png) · [Menu](linux-kde/02-checksum-menu.png) · [Focus](linux-kde/03-checksum-return.png) · [Space](linux-kde/04-checksum-space.png) · [Enter](linux-kde/05-checksum-enter.png) |
| Entry name | [Metadata](macos/04-metadata.png) · [Override sheet](macos/05-override.png) · [Encoding](macos/06-encoding.png) · [Menu](macos/07-encoding-menu.png) · [Escape then Space](macos/08-encoding-key.png) | [Metadata](windows/04-metadata.png) · [Override review](windows/05-override.png) · [Encoding](windows/06-encoding.png) · [Menu](windows/07-encoding-menu.png) · [Escape then Space](windows/08-encoding-key.png) | [Entry review](linux-gnome/06-override.png) · [Encoding](linux-gnome/07-encoding.png) · [Menu](linux-gnome/08-encoding-menu.png) · [Escape then Space](linux-gnome/09-encoding-key.png) | [Entry review](linux-kde/06-override.png) · [Encoding](linux-kde/07-encoding.png) · [Menu](linux-kde/08-encoding-menu.png) · [Escape then Space](linux-kde/09-encoding-key.png) |
| Archive names | — | [Filename encoding](windows/09-review.png) · [Review menu](windows/10-review-menu.png) | [Filename encoding](linux-gnome/10-review.png) · [Review menu](linux-gnome/11-review-menu.png) · [Escape then Space](linux-gnome/12-review-key.png) | [Filename encoding](linux-kde/10-review.png) · [Review menu](linux-kde/11-review-menu.png) · [Escape then Space](linux-kde/12-review-key.png) |
| Default encoding | — | — | [Settings](linux-gnome/13-fallback.png) · [Fallback menu](linux-gnome/14-fallback-menu.png) · [Escape then Space](linux-gnome/15-fallback-key.png) | [Settings](linux-kde/13-fallback.png) · [Fallback menu](linux-kde/14-fallback-menu.png) · [Escape then Space](linux-kde/15-fallback-key.png) |
| Settings | — | [General](windows/11-settings.png) · [Toolbar](windows/12-toolbar.png) · [Contrast General](windows/13-contrast.png) · [Contrast Toolbar](windows/14-contrast-toolbar.png) | — | — |
| Commands | — | [Find a Command](windows/15-commands.png) · [Last command](windows/16-end.png) · [Closed](windows/17-command-return.png) | — | — |
| Destination | [Extract](macos/09-options.png) · [Destination](macos/10-direct.png) | [Extract](windows/23-options.png) · [Placement](windows/24-placement.png) · [Destination](windows/25-direct.png) | [Folder picker](linux-gnome/16-destination.png) · [If a file exists](linux-gnome/17-options.png) · [Policy menu](linux-gnome/18-policy.png) · [Escape then Space](linux-gnome/19-policy-key.png) | [Folder picker](linux-kde/16-destination.png) · [If a file exists](linux-kde/17-options.png) · [Policy menu](linux-kde/18-policy.png) · [Escape then Space](linux-kde/19-policy-key.png) |
| Conflicts | [Review](macos/11-confirm.png) · [Existing items](macos/12-conflicts.png) · [One choice](macos/13-chosen.png) | [Review](windows/26-confirm.png) · [Existing items](windows/27-conflicts.png) | [Review](linux-gnome/20-confirm.png) · [Existing items](linux-gnome/21-conflicts.png) · [File action](linux-gnome/22-choice.png) · [Focus](linux-gnome/23-choice-focus.png) · [Space](linux-gnome/24-choice-space.png) · [Enter](linux-gnome/25-choice-enter.png) · [Canceled](linux-gnome/26-cancel.png) | [Review](linux-kde/20-confirm.png) · [Existing items](linux-kde/21-conflicts.png) · [File action](linux-kde/22-choice.png) · [Focus](linux-kde/23-choice-focus.png) · [Space](linux-kde/24-choice-space.png) · [Enter](linux-kde/25-choice-enter.png) · [Canceled](linux-kde/26-cancel.png) |
| No archive | — | [Empty workspace](windows/18-empty.png) | [Empty workspace](linux-gnome/27-empty.png) | [Empty workspace](linux-kde/27-empty.png) |
| Three volumes | [Earlier wrap](macos/14-old-wrap.png) · [Volume sizes](macos/15-volumes.png) · [File](macos/16-file.png) · [Info](macos/17-info.png) | [Volume sizes](windows/19-volumes.png) · [File](windows/20-file.png) | [Info](linux-gnome/28-info.png) · [File](linux-gnome/29-file.png) · [Volume sizes](linux-gnome/30-volumes.png) | [Info](linux-kde/28-info.png) · [File](linux-kde/29-file.png) · [Volume sizes](linux-kde/30-volumes.png) |
| Central directory missing | [Scan offer](macos/18-scan.png) · [Scan result](macos/19-scanned.png) | [Scan offer](windows/21-scan.png) · [Scan result](windows/22-scanned.png) | [Scan offer](linux-gnome/31-scan.png) · [Scan result](linux-gnome/32-scanned.png) | [Scan offer](linux-kde/31-scan.png) · [Scan result](linux-kde/32-scanned.png) |

### Extraction on high-density Windows displays

| State | Windows 150% | Windows 200% |
| --- | --- | --- |
| Destination | [Extract](windows-150/01-options.png) · [Placement](windows-150/02-placement.png) · [Destination](windows-150/03-direct.png) | [Extract](windows-200/01-options.png) · [Placement](windows-200/02-placement.png) · [Destination](windows-200/03-direct.png) |
| Conflicts | [Review](windows-150/04-confirm.png) · [Existing items](windows-150/05-conflicts.png) | [Review](windows-200/04-confirm.png) · [Existing items](windows-200/05-conflicts.png) |

The 150% and 200% frames show the second display at 2560 × 1440. Each run selected the prepared destination, reached both conflicts, then canceled without replacing either original. All three Windows scales show a vertical scroll bar in **Review notes** even when its text fits. This is the native read-only field. Check the right edge, the bottom action row and the labels at the left of the drop-down lists.

### Scan results after the change

These frames show a successful scan of the same damaged ZIP on three
systems. The red line names the damage. The next line reports 14 recovered
entries and read-only access. The Info tab explains why saving is unavailable
and what has been verified so far. A completed scan does not establish that
every entry's payload is intact.

| macOS 26.7.3 | Windows 11 | Ubuntu 24.04 |
| --- | --- | --- |
| [![Archive warning on macOS](macos/26-damage-warning.png)](macos/26-damage-warning.png) | [![Archive warning on Windows](windows/34-damage-warning.png)](windows/34-damage-warning.png) | [![Archive warning on Linux](linux-x11/01-damage-warning.png)](linux-x11/01-damage-warning.png) |

[Run 50696125769](https://github.com/stokaro/arcforge/actions/runs/50696125769)
built the clean GitHub test merge `3185e8e65` for PR head `707d5a635`.
To reproduce on a native desktop, run [the capture command](../../docs/native-captures.md#run-and-inspect)
and inspect scene 65. The harness cuts `workspace-demo.zip` at its central
directory (byte 3,134), opens the result as `Download.zip`, scans the
local headers and selects Info. The readiness record checks that the
workspace has a damage warning and no pending command error.

All three debug builds used `native-capture` on ARM64, a light
appearance and 1× scale. The 1280 × 800 Mac capture includes the native
window and uses Metal. Windows shows the 960 × 640 client area on an isolated Win32 desktop (build 26200.10251). Linux shows the 1280 × 800 client area
under Xvfb with Openbox and Mesa software OpenGL. The file list and both
status lines fit on each platform. These frames do not test high DPI.

### Scan results before owner review

On December 20, 2026 the owner chose to retain the red warning that the archive directory is missing or damaged. Show it alongside the count and read-only status. Keep the early stop visible too. The frames below document the earlier version with the count alone.

| State | macOS | Windows | GNOME | Plasma |
| --- | --- | --- | --- | --- |
| All complete headers | [Complete scan](macos/20-success.png) · [Details](macos/21-scan-info.png) | [Complete scan](windows/28-success.png) · [Details](windows/29-scan-info.png) | [Complete scan](linux-gnome/33-success.png) · [Details](linux-gnome/34-scan-info.png) | [Complete scan](linux-kde/33-success.png) · [Details](linux-kde/34-scan-info.png) |
| Partial header | [Early stop](macos/22-partial.png) · [Reason](macos/23-partial-info.png) | [Early stop](windows/30-partial.png) · [Reason](windows/31-partial-info.png) | [Early stop](linux-gnome/35-partial.png) · [Reason](linux-gnome/36-partial-info.png) | [Early stop](linux-kde/35-partial.png) · [Reason](linux-kde/36-partial-info.png) |

At `457f8d1e9`, the status row shows two recovered entries and the read-only state. The Inspector still explains what the missing directory means. In the second fixture, four bytes start another local header at offset 126. The two complete entries remain visible. A separate line reports the incomplete header, even when the Inspector is closed. Neither scan changed its input.

The Mac frames use an ad hoc Free release in a fresh macOS 26.6.2 VM. The Linux frames use the two Ubuntu sessions and build command below. Repeat with `Recovery.zip` and `Partial.zip`. The Windows frames come from the [installed ARM64 package](https://github.com/stokaro/arcforge/actions/runs/50640841638) at `7ff2c2b50` on Windows 11 Enterprise 25H2, build 26200.10251. The [desktop replay](https://github.com/stokaro/arcforge/actions/runs/50645700330) used the light appearance at 1024 × 768 and 96 dpi. It checked the status row through UI Automation and verified both inputs after closing.

### Two existing files after the wording change

On December 20, 2026 the owner approved “Choose an action” and “1 of 2 chosen” on Windows and macOS with each system’s own control sizes and layout.

| State | macOS | Windows |
| --- | --- | --- |
| Existing files | [Two pending](macos/24-two-pending.png) · [One chosen](macos/25-one-chosen.png) | [Two pending](windows/32-two-pending.png) · [One chosen](windows/33-one-chosen.png) |

Extract the review archive directly into the prepared folder. Leave both files undecided. Choose Replace for one, then cancel. The counter moves from “0 of 2 chosen” to “1 of 2 chosen.” The untouched row still says “Choose an action.” The archive and both original files matched their starting bytes after Cancel.

The Mac screenshots show the system sheet in the Full build at `275fecfd4` on macOS 26.6.2 ARM64, 1920 × 1080 at 1× in light appearance. The accessibility tree reported both counts and the placeholder. The Windows 11 ARM64 [desktop replay](https://github.com/stokaro/arcforge/actions/runs/50653412133/job/156299864623) used the [Full MSI](https://github.com/stokaro/arcforge/actions/runs/50647268433) at `c8c55d0c7` on build 26200.10251, 1024 × 768 at 96 DPI, light appearance. UI Automation reported two pending actions, then one Replace and one pending choice. SHA-256 checks confirmed all three files were unchanged.

## What to look for

- **Buttons and menus.** The Inspector keeps the checksum and encoding next to their values. macOS and Windows open system menus. The Linux menus use the same presentation as the app's context menus. The checkmark identifies the current choice even when keyboard focus moves. On Windows the File tab frame follows a separate tab selection. The encoding sequence demonstrates reopening with Space.
- **Keyboard focus.** On Linux, pressing Escape originally dismissed the checksum and conflict menus but left the next Space with no effect. The button now regains focus. Escape followed by Space and Escape followed by Enter each reopen the menu. The first arrow key moves to the next choice. Cancel preserves both files in the destination.
- **Conflicts.** On the Mac the names line up with the items in the list. The space above the bulk action leaves room for a warning without moving the buttons. The initial comparison shows “Needs a choice” on the Mac and “decided” on Windows. The updated dialog uses “Choose an action” and counts the choices on both systems.
- **Windows settings and commands.** In General and Toolbar, captions and controls use the page background in both standard and contrast appearances. Ctrl+Shift+P opens Find a Command, which replaced Command Availability. Tab to the list, press End to reach the final command, then press Escape. The last row remains visible above the action buttons.
- **Empty workspace.** Open and New have equal button outlines. Compare the sentence case on Windows with the capitalization used by the Linux desktop.
- **Inspector.** At narrow widths the Mac previously put “bytes)” on its own line. The compact layout now keeps the number and unit together. The Info and File captures show the selected tab and the corresponding contents after the click. A static image cannot establish frame timing.
- **Recovery.** The current status names the damage in red and gives the recovered count and read-only state on a separate line. The older two-file and partial scans above show the earlier presentation.

## Reproduce the review

From the repository root choose a new directory and run

```sh
python3 screenshots/desktop-control-review/fixtures.py review-samples
```

The [fixture builder](fixtures.py) creates `Review.zip`, `Recovery.zip` without its central directory, `Partial.zip` with the start of another header, the three [Field volumes](../../tests/fixtures/split-zip-sets.hex) and an `Extracted` folder with two existing files. The helper refuses an existing directory. The regenerated files matched the original samples byte for byte.

1. Open `Review.zip`. Select `Notes.txt`, switch to Info and open the checksum list. Dismiss it with Escape, then use Space or Return without a pointer click.
2. Switch to File. Expand Filename and archive metadata, enable the entry override, choose an encoding and open the selector again. On Windows and Linux also open Filename encoding from the File menu and cancel the review. On Linux open Settings with Ctrl+, and find Archive filename fallback.
3. Choose Extract All. Pick `Extracted`, set placement directly in the destination, keep Ask for existing items and continue. Inspect both conflicts, then cancel. Check that `Notes.txt` still contains “Existing file.” and `Drawings/Guide.txt` still contains “Existing guide.”
4. With no archive open compare the two start buttons. Open `Field.z01`, narrow the Inspector, and click Info then File. After each click leave the pointer still. Open `Recovery.zip` and choose Scan for Entries. Check the read-only status, the two names and the Inspector details.

## Builds and displays

These captures use the current branch to check changes since the [original comparison](../native-controls/README.md). The machines were isolated. All use the light appearance except for the two Windows contrast frames. Each system used its own window controls, text and pointer input.

- **Mac.** macOS 26.6.2 (25G83), Apple silicon VM, 1920 × 1080 at 1×. The Mac app window is 1280 × 800. The signed-for-local-use Free release at `69beb808c` supplied frames 04–14. The same package type at `749640b16` supplied frames 01–03 and 15–19. The Quick Look extension banner in some frames belongs to the guest desktop. This run does not measure a physical Retina display.
- **Windows.** Windows 11 Enterprise 25H2 ARM64, build 26200.10251, maximized at 1024 × 768 and 96 dpi. The [per-user installer](https://github.com/stokaro/arcforge/actions/runs/50609867022) came from `5d87983d1`. The guest used Mesa 26.3.1 for the app. Compare [Settings and contrast](https://github.com/stokaro/arcforge/actions/runs/50623569528), [Inspector and commands](https://github.com/stokaro/arcforge/actions/runs/50625876280), [the separate extraction replay](https://github.com/stokaro/arcforge/actions/runs/50626813063) and [the 144 and 192 dpi runs](https://github.com/stokaro/arcforge/actions/runs/50628206019). The first extraction attempt lost the folder picker to another window. Only the dedicated extraction replay supplied frames 23–27.
- **Linux.** Ubuntu 26.10 ARM64, nested Wayland sessions at 1× on virtual displays. GNOME Shell 51 ran at 1500 × 900 and KWin 6.7.5 at 1600 × 1000. The archive workspace was 1280 × 755. Build `cargo build --locked -p arcforge -p arcforge-cli`. Frames 06–15, 27 and 31–32 use `5d87983d1`. Frames 01–05, 16–26 and 28–30 use `749640b16` with the menu focus and compact size changes.
