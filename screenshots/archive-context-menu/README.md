# Archive context menus

The list's context menus come from the platform (#162, #178). On macOS the
menu is an AppKit `NSMenu`, on Windows a Win32 popup menu, and on Linux
ArcForge draws it the way GTK menus look. Three scenes:

- **Row menu.** Right-click the selected `Guide.txt`.
- **Folder menu.** Right-click below the rows. The selection clears and the
  menu acts on the open folder.
- **Row outside the selection.** Select one file and right-click another.
  On macOS the selection stays and the clicked row gets a ring, as Finder
  does. Windows and Linux select the clicked row, as Explorer and GNOME
  Files do.

| Scene | macOS 26 ARM64 | Windows x64 | Linux x64 |
| --- | --- | --- | --- |
| Row menu | [window](macos-26-aarch64-apple-darwin/01-row-menu-window.png), [menu](macos-26-aarch64-apple-darwin/01-row-menu.png) | [client](x86_64-pc-windows-msvc/01-row-menu-client.png), [menu](x86_64-pc-windows-msvc/01-row-menu.png) | [client](x86_64-unknown-linux-gnu/01-row-menu.png) |
| Folder menu | [window](macos-26-aarch64-apple-darwin/02-folder-menu-window.png), [menu](macos-26-aarch64-apple-darwin/02-folder-menu.png) | [client](x86_64-pc-windows-msvc/02-folder-menu-client.png), [menu](x86_64-pc-windows-msvc/02-folder-menu.png) | [client](x86_64-unknown-linux-gnu/02-folder-menu.png) |
| Row outside the selection | [window](macos-26-aarch64-apple-darwin/03-unselected-row-window.png), [menu](macos-26-aarch64-apple-darwin/03-unselected-row-menu.png) | [client](x86_64-pc-windows-msvc/03-unselected-row-client.png), [menu](x86_64-pc-windows-msvc/03-unselected-row-menu.png) | [client](x86_64-unknown-linux-gnu/03-unselected-row-menu.png) |

![The macOS menu for a row outside the selection, with the ring](macos-26-aarch64-apple-darwin/03-unselected-row-window.png)

## Keyboard on macOS

Open the synthetic `ArchiveKeyboard.zip` in Outline with no selection. Press
Shift+F10 to open the archive background menu and Escape to dismiss it.
Press Down Arrow to select `Guide.txt`, then Shift+F10 and Escape. The same
row stays selected, its text preview remains visible, and the archive
keeps its original bytes.

| Action | Original capture |
| --- | --- |
| Shift+F10 with no selection | [Background menu, 176 × 355](macos-keyboard/01-background-menu.png) |
| Shift+F10 after selecting `Guide.txt` | [Entry menu, 186 × 353](macos-keyboard/02-entry-menu.png) |
| Escape from the entry menu | [Workspace, 1280 × 800](macos-keyboard/03-workspace-after-escape.png) |

The replay built application source `e489c174` on macOS 26.7.2 ARM64
(build 25G332) with the pinned Rust toolchain. The hosted desktop ran at
1600 × 1200 and 1× in light appearance. The two menu images are original
screen regions from distinct AppKit menu windows owned by ArcForge.
The workspace capture includes native window chrome. The fixture contains
`Guide.txt` and `Notes.txt`. [Replay result](macos-keyboard/replay.json) ·
[Background menu ownership](macos-keyboard/01-background-menu.json) ·
[Entry menu ownership](macos-keyboard/02-entry-menu.json) ·
[Workflow and fixture](https://github.com/stokaro/arcforge/blob/078b9b6f2230d17f0120fe5e7ad244be2b972959/.github/workflows/macos-archive-keyboard-menu.yml) ·
[Hosted replay](https://github.com/stokaro/arcforge/actions/runs/47821765650)

A follow-up on the same macOS version, display, and application source
focused the Name heading through AppKit accessibility. Shift+F10 showed
the column controls. Escape restored visible focus to Name and left the
selected `Guide.txt` and its preview intact.
[Column menu, 153 × 416](macos-keyboard/04-column-menu.png) ·
[Workspace after Escape, 1280 × 800](macos-keyboard/05-heading-after-escape.png) ·
[Menu ownership](macos-keyboard/04-column-menu.json) ·
[Focus replay result](macos-keyboard/column-replay.json) ·
[Hosted replay](https://github.com/stokaro/arcforge/actions/runs/47823600861)

## Capture details

The images came from
[native CI run 46274737507](https://github.com/stokaro/arcforge/actions/runs/46274737507),
which built the PR #179 merge checkout `33e56bc00f13e1e3e4daa804407fed39989dc972`
of head [`e30ca02`](https://github.com/stokaro/arcforge/tree/e30ca02). The
capture build uses the production Glow renderer with the development-only
`native-capture` feature, in light mode at scale 1.

| Platform | Images | Provenance |
| --- | --- | --- |
| macOS 26.7.2 ARM64 | 1280 × 884 windows with AppKit chrome; each menu alone, cut from the screen at its window bounds | [JSON](macos-26-aarch64-apple-darwin/capture-provenance.json) |
| Windows x64 | 1024 × 768 client areas; each menu alone, copied from the screen at the `#32768` window's bounds, with its items read through UI Automation | [JSON](x86_64-pc-windows-msvc/capture-provenance.json) |
| Linux x64 | 1280 × 800 X11 client areas, the drawn menu included | [JSON](x86_64-unknown-linux-gnu/capture-provenance.json) |

Scenes 11, 39 and 40 of the capture sequence produce these images. Their
validators check:

- the menu items in order, with no stray separators;
- the native menu on macOS and Windows, and the drawn one on Linux;
- on Windows, that UI Automation reports the same items and enabled
  states as the application;
- in scene 40, the selection and the clicked row for each platform.

Known differences:

- The Windows client captures do not show the popup, which is a separate
  window, so its image is next to them.
- Windows hides the access-key underlines until the menu is opened from the
  keyboard, as the system setting asks.
- The macOS menus cover part of the Modified column.
- On Linux the sidebar lists the runner's home folders.

## Windows Open with application icons

[Windows x64 scene 11](https://github.com/stokaro/arcforge/actions/runs/46795679755)
opened the [row menu](x86_64-pc-windows-msvc/04-open-with-parent.png) for
`Documents/Guide.txt` in the generated `workspace-demo.zip`. An OS pointer
hover opened the [native Open with submenu](x86_64-pc-windows-msvc/04-open-with-submenu.png).
The screenshot shows Notepad's system icon to the left of its name and
**Choose another app** below a separator. The observer matched the second
popup to the parent menu's submenu handle, and Win32 reported a bitmap on
the Notepad item. Both are unaltered desktop copies of their individual
popup windows at 96 DPI in light mode. The dimensions are 211 × 293 for the
row menu and 205 × 59 for the submenu.

The capture ran on Windows build 26100.33828 from
`4a0ab686e02541835b700223d72a3589dce59b54`, whose tree
`7b094e809bad862d86baed9792928c09e05940a4` matches
[#337](https://github.com/stokaro/arcforge/pull/337) at `7fa4c8b`. The
Windows ARM64 observer reported a covering `Windows.UI.Core.CoreWindow`
and skipped the hover. Selecting a handler and observing its launch
remains a separate native check.

### Windows display scaling

The 96 DPI captures above precede the display-scaling change. A native
Win32 regression test builds an ArcForge popup and reads back the attached
GDI bitmap through `GetMenuItemInfoW` and `GetObjectW`. The test passed at 16,
20, 24, 32, and 80 pixels on Windows Server 2022 Datacenter x64 (build
20348.5499). With the test added to base `2f96724`, the 16-pixel case passed
and the 20-pixel case returned no bitmap.

This test ran in a Windows Server Core container where
`Environment.UserInteractive` was false and Explorer was absent. The
interactive Windows 11 check remains open. On a desktop, open the row's
**Open with** submenu at 100% and 200%, and repeat after moving the window
between displays at those scales. Verify the application icons remain
visible and proportional to the native menu text.

### Windows x64 at 125%

[Desktop-scale probe 46976729508](https://github.com/stokaro/arcforge/actions/runs/46976729508)
used a Windows x64 hosted desktop on build 26100 in light appearance. It
built `788a4aef77a066a7fd7b53b56eeb1a54222b7c13`. The two files unique to
that commit are the probe workflow and its Display Settings script. The
application and capture observer match [PR #370](https://github.com/stokaro/arcforge/pull/370)
at `4b05bfceef0da7aaed523c43703f251d24aa69c7`.

The probe selected 125% in Windows Display Settings. A newly created
per-monitor-aware window, ArcForge's document window, and the submenu
each reported 120 DPI. In scene 11, the native mouse hovered over
**Open with** for `Documents/Guide.txt` in the generated
`workspace-demo.zip`. The in-process measurement and the desktop observer
matched the PID, the parent and submenu handles, and bitmap position 0.
The installed Notepad bitmap measured 20 × 20 pixels.

| Original desktop popup | Size | PNG SHA-256 |
| --- | --- | --- |
| [Row menu](x86_64-pc-windows-msvc/05-open-with-125-parent.png) | 256 × 347 | `ab093f49ec46c88cde0f18a4300ed76a5709a32b061732d15e4429682e4bb754` |
| [Open with submenu](x86_64-pc-windows-msvc/05-open-with-125-submenu.png) | 249 × 71 | `4479c6dda369dea148076dd1ed104c698baffd9a9a3c1f2a90b689a4a95cb91a` |

Both desktop copies passed the observer's nine-point occlusion check.
The submenu shows the Notepad icon at the left of its label, then a
separator and **Choose another app**. The report's `scale-200.json`
records 1600 × 1200 and 1920 × 1080 at 64 Hz. Both modes exposed 100%
and 125%. Desktop evidence at 200% and across a monitor move remains open.

### Packaged app logos in the Windows submenu

A [Windows ARM64 replay](https://github.com/stokaro/arcforge/actions/runs/47186833469)
hovered over **Open with** for `Documents/Guide.txt` in the generated
`workspace-demo.zip`. The app ran on a temporary interactive Windows
desktop and the runner restored the original desktop afterward. The
[original popup at 96 DPI](windows-packaged-open-with/01-arm64-before.png)
shows Notepad with an empty icon position. The observer and ArcForge
independently reported no item bitmap for the same native submenu.

The [Shell trace](https://github.com/stokaro/arcforge/actions/runs/47187864096)
found a packaged app resource reference for `NotepadAppList.png`.
`SHDefExtractIconW` reported `E_FAIL` before pixel conversion. ArcForge
now asks the Shell to resolve the installed package asset and decodes the
image with WIC. Ordinary executable and DLL icon resources continue to
use the Shell extractor. [Microsoft Shell API](https://learn.microsoft.com/en-us/windows/win32/api/shlwapi/nf-shlwapi-shloadindirectstring)

The [verification workflow](https://github.com/stokaro/arcforge/actions/runs/47189600374)
built application source `7eb477ec4c66486871d38b3690aaf7a80ddc82b3`
on both architectures. The capture-only checkout
`a1c26cb2904a101992fab69088d230d8bbcc2622` changes the observer and
the diagnostic capture path. Both desktops completed the full native
capture sequence at 96 DPI and restored the original Windows desktop.
The Open with pictures are original 205 × 59 pixel screen copies. In
each run the observer matches the native menu handles and observes a
16 × 16 bitmap on the Notepad item. [Replay results](windows-packaged-open-with/replay.json)

| System | Captured popup |
| --- | --- |
| Windows 11 ARM64, build 26200.9974 | [Notepad with its packaged app logo](windows-packaged-open-with/02-arm64-after.png) |
| Hosted Windows x64, build 26100.33828 | [Notepad with its installed app icon](windows-packaged-open-with/03-x64-after.png) |

Select the same archive entry, right-click, and hover over **Open with**
until the submenu appears. On a hosted desktop where a system window
covers the fixture, run the [probe workflow](https://github.com/stokaro/arcforge/blob/a1c26cb2904a101992fab69088d230d8bbcc2622/.github/workflows/windows-packaged-menu-icons-probe.yml)
on the disposable runner. It verifies the active test desktop and reads
the attached native menu bitmaps. Handler launch and moving between
display scales are separate checks.

## Open Preview from the row menu in Plasma Wayland

Right-click `README.txt` in the archive and choose **Preview**. KWin
opens a separate window titled **README.txt — Preview**, with the
verified text and Text and Hex tabs. The selected row remains visible
behind it. The [Wayland trace](plasma-wayland-preview/protocol-excerpt.txt)
records distinct toplevel IDs for the archive and preview. The fixture
was byte-identical after replay.

- [The file's context menu](plasma-wayland-preview/01-row-menu.png)
- [The separate preview window](plasma-wayland-preview/02-detached-preview.png)

The [ARM64 CI artifact](https://github.com/stokaro/arcforge/actions/runs/47063677718)
was built from merge checkout `d4e91a25014e049b789cc060d384201fc01b13f8`
of PR #386 at `8df87eb`. The app ran on Debian 13 ARM64, Plasma 6.3.6,
and KWin Wayland 6.3.6 with Breeze light at 1×. KWin ran in Weston
14.0.2 with a 1440 × 900 logical output. The original 1600 × 1000 PNGs
include the composed desktop and both windows' chrome. The archive
client was 1280 × 800 and the preview client was 780 × 540.

Generate the fixture with
`python3 scripts/generate_ui_fixture.py accessibility-demo.zip`.
Start ArcForge with fresh portable settings and open the fixture in
Outline. Right-click README.txt, then click Preview. In the composed
desktop the right click landed at `(465, 321)` and the Preview action
at `(515, 408)`. The macOS AppKit and Windows Win32 menu action paths
still need separate native interaction replays.

## Reproduce

Run `cargo xtask gui-capture --directory target/native-gui/context-menus` in a
[supported desktop session](../../docs/native-captures.md).

## Pending recapture for #502 menus

The Windows menus are now in sentence case, as Windows menus are: Open in
default app, Extract selected…, New folder, Delete selected, Extract all…,
Select all, as outline and as list. The Windows images above still show the
title case, until the next Windows capture of scenes 11, 39 and 40 replaces
them. macOS and Linux are unchanged.

## macOS right-click and drag replay

On macOS 26.7.2 (build 25G332), a GitHub-hosted arm64 desktop at 1× ran the
clean packaged `77c4f90f68252c473c5475193300f390337344fa` build in Light
appearance. The desktop was 1600 × 1200 points and the archive window was
1280 × 800 points. [Workflow and artifacts](https://github.com/stokaro/arcforge/actions/runs/47934370816)

| State | Composited desktop frame |
| --- | --- |
| The held secondary click opens the AppKit popup over `Beta.txt`. `Alpha.txt` stays selected and the clicked row has an outline. | [Selection and menu](macos-pointer/01-retained-selection-and-ring.png) |
| The pointer moves over Preview and releases. `Beta.txt — Preview` opens separately and takes focus. | [Detached Preview](macos-pointer/03-preview-opened-from-menu.png) |
| After Escape closes Preview, a second short context click and Escape leave the archive ready for a primary click on `Alpha.txt`. | [Selection after Escape](macos-pointer/04-selection-after-escape.png) |
| A primary drag stages the move to `Docs/Alpha.txt`. The original ZIP remains byte-for-byte identical. | [Staged move with full paths](macos-pointer/05-staged-drag-move.png) |

Reproduce with the [Quartz replay and fixture recipe](https://github.com/stokaro/arcforge/blob/a8417277/.github/workflows/macos-archive-pointer-180.yml)
and its [input observer](https://github.com/stokaro/arcforge/blob/a8417277/scripts/probe_macos_archive_pointer.swift).
The fixture contains `Alpha.txt`, `Beta.txt`, and `Docs/Readme.txt`. Core
Graphics HID events operate the popup and perform the drag. Accessibility
observations verify the selected rows, focused windows, and staged path.
The [replay report](macos-pointer/replay.json) also records the clicked-row
outline against the unhighlighted pixels. [#180](https://github.com/stokaro/arcforge/issues/180)
tracks this replay in the native capture jobs. External file-manager drops
are a separate scenario. The integrated macOS 26 replay also passed on the
CI merge revision `afc555ee`, using the native-capture debug binary recorded
in the artifact. [Integrated replay](https://github.com/stokaro/arcforge/actions/runs/47940664602/job/147053265028) ·
[Build record, original frames, and report](https://github.com/stokaro/arcforge/actions/runs/47940664602/artifacts/16113429111)

## Windows right-click and drag replay

The same clean packaged `77c4f90f68252c473c5475193300f390337344fa` build
ran in Light appearance on isolated hosted Win32 desktops with 900 × 660
client pixels at 96 DPI. Both replays used the same `Alpha.txt`, `Beta.txt`, and
`Docs/Readme.txt` fixture as macOS. [Workflow and artifacts](https://github.com/stokaro/arcforge/actions/runs/47936006280)

| Hosted Windows desktop | Context menu after release | Staged result | Report |
| --- | --- | --- | --- |
| Windows Server 2025 x64, build 26100 | [Composited menu](windows-pointer-x64/01-native-context-menu.png) | [List shows `Docs/Alpha.txt`](windows-pointer-x64/03-staged-drag-move.png) | [JSON](windows-pointer-x64/replay.json) |
| Windows 11 ARM64, build 26200 | [Composited menu](windows-pointer-arm64/01-native-context-menu.png) | [List shows `Docs/Alpha.txt`](windows-pointer-arm64/03-staged-drag-move.png) | [JSON](windows-pointer-arm64/replay.json) |

On Windows, the secondary button release opens the Win32 popup and selects
`Beta.txt`. Moving the pointer and choosing Preview opens a focused
[separate window](windows-pointer-x64/02-detached-preview.png). Escape closes
Preview. After a second context click and Escape, one primary click selects
`Alpha.txt` and a drag stages the move to `Docs/Alpha.txt`. Both runs observe
these states through Win32 and UI Automation and check that the source ZIP
bytes stay identical. The [native capture workflow](../../docs/native-captures.md#native-archive-context-menu-and-row-drag)
describes the shared fixture and reports.

### Windows replay startup recovery isolation

On CI merge revision `f164fd39`, both Windows architectures opened the
archive at 96 DPI with a 900 × 540 client on a 1024 × 768 desktop. A native
recovery dialog took the foreground before pointer input. The open-scroll
report also recorded an abandoned `zip-directory` work item in the runner's
shared temporary area. [Original CI failure](https://github.com/stokaro/arcforge/actions/runs/47946727492)

The pointer observer now gives the launched application its own temporary
directory, following the marquee and open-scroll observers. It removes only
that directory after its process exits. The recovery dialog remains available
during ordinary startup. The corrected observer passed both architectures
against the byte-verified package of the same revision. Each replay opened the
native popup, showed the clicked file in a detached Preview, selected a row
after Escape, and staged `Docs/Alpha.txt` with the original ZIP unchanged.
[Source-bound comparison](https://github.com/stokaro/arcforge/actions/runs/47952037058)

### Required CI results for #180

The required native jobs ran the OS-input scene against the same merge
checkout, `fd86f23d3ca2f17f1675302fab1396c2fd5dcbf9`. The hosted macOS 26 ARM64
Quartz replay used a 1280 × 800 pt window at 1×. Both Windows jobs used isolated
96 DPI desktops and a 900 × 540 px client. The reports record the platform's
menu timing, Preview of the clicked member, a primary click after Escape,
the staged `Docs/Alpha.txt` move, and source preservation.

| Desktop | Integrated report | Required job |
| --- | --- | --- |
| macOS 26 ARM64 | [Report](integrated-pointer/macos.json) | [Quartz input](https://github.com/stokaro/arcforge/actions/runs/47953361900/job/147096950904) |
| Windows Server 2025 x64 | [Report](integrated-pointer/windows-x64.json) | [Win32 input](https://github.com/stokaro/arcforge/actions/runs/47953361900/job/147097415142) |
| Windows 11 ARM64 | [Report](integrated-pointer/windows-arm64.json) | [Win32 input](https://github.com/stokaro/arcforge/actions/runs/47953361900/job/147097415196) |

## Run a command from each GNOME Wayland menu

The hosted GNOME Shell 46 desktop on Ubuntu 24.04.5 x64 ran the packaged
ArcForge from `26a33795137776149ac0746187a6e46e65616aaa`. It used light
appearance and a 1600 × 1000 capture at 1×. The original frames include
the nested GNOME desktop, ArcForge's window chrome, and the menu.
The eight-entry ZIP is generated by the replay.

| Menu and command | Right-click | Shift+F10 |
| --- | --- | --- |
| Delete Selected in the group menu | [Menu](gnome-wayland-actions/01-pointer-group-menu.png) · [Staged view](gnome-wayland-actions/01-pointer-group-deleted.png) | [Menu](gnome-wayland-actions/03-keyboard-group-menu.png) · [Staged view](gnome-wayland-actions/03-keyboard-group-deleted.png) |
| Select All in the background menu | [Menu](gnome-wayland-actions/02-pointer-background-menu.png) · [Selection](gnome-wayland-actions/02-pointer-background-select-all.png) | [Menu](gnome-wayland-actions/04-keyboard-background-menu.png) · [Selection](gnome-wayland-actions/04-keyboard-background-select-all.png) |
| Open With in the row menu | [Menu](gnome-wayland-actions/05-pointer-row-menu.png) · [Submenu](gnome-wayland-actions/05-pointer-open-with-submenu.png) | [Menu](gnome-wayland-actions/06-keyboard-row-menu.png) · [Submenu](gnome-wayland-actions/06-keyboard-open-with-submenu.png) |

Delete affected only the two nonadjacent selected rows and Undo restored all
eight. The background menu cleared the selection before Select All selected
every row. Open With launched a handler registered in the replay's private
desktop profile. The handler received the exact bytes for the selected member
on each route. All commands left the source ZIP byte-for-byte unchanged.
[Report](gnome-wayland-actions/replay.json) ·
[Hosted run](https://github.com/stokaro/arcforge/actions/runs/49402135485) ·
[Replay driver](../../scripts/check_wayland_archive_context_menus.py)

A separate run repeated all six GNOME commands on the package from
merged #846 at `194b69f10`. The two entries removed and restored, all eight
selected rows, and both Open With payloads matched the original run.
[Confirmed results](gnome-wayland-actions/merged-confirmation.json) ·
[Hosted frames](https://github.com/stokaro/arcforge/actions/runs/49402767755/artifacts/16815502734)

## Run a command from each Plasma Wayland menu

The merged #846 package on Plasma could lose an earlier selected row when
Ctrl was released just after the mouse button. The window received both
release events in order, and ArcForge read the frame's final modifier state.
The candidate uses the modifier state recorded on a single primary release.
The ArcForge test reproduced the previous single-row outcome and passed
with both rows selected after the correction.
[Exact main reproduction](https://github.com/stokaro/arcforge/actions/runs/49402767755/artifacts/16816660638)

The replay ran KWin and Plasma 6.6.7 Wayland on Ubuntu 26.04 x64 with
light appearance. It built the app from `ac72c406a95427632e9ed9b0a9966f5e1b548cba`,
which has the same selection code as `2a6268910`, and used the launcher
files from the merged bundle at `194b69f10`. The unaltered 1600 × 1000
frames include the nested desktop, ArcForge's window chrome, and the menu.
The compositor ran at 1×.

| Menu and command | Right-click | Shift+F10 |
| --- | --- | --- |
| Delete Selected in the group menu | [Menu](plasma-wayland-actions/01-pointer-group-menu.png) · [Staged view](plasma-wayland-actions/01-pointer-group-deleted.png) | [Menu](plasma-wayland-actions/03-keyboard-group-menu.png) · [Staged view](plasma-wayland-actions/03-keyboard-group-deleted.png) |
| Select All in the background menu | [Menu](plasma-wayland-actions/02-pointer-background-menu.png) · [Selection](plasma-wayland-actions/02-pointer-background-select-all.png) | [Menu](plasma-wayland-actions/04-keyboard-background-menu.png) · [Selection](plasma-wayland-actions/04-keyboard-background-select-all.png) |
| Open With in the row menu | [Menu](plasma-wayland-actions/05-pointer-row-menu.png) · [Submenu](plasma-wayland-actions/05-pointer-open-with-submenu.png) | [Menu](plasma-wayland-actions/06-keyboard-row-menu.png) · [Submenu](plasma-wayland-actions/06-keyboard-open-with-submenu.png) |

All six commands passed. Delete staged only the two selected entries and
Undo restored both. Select All marked every entry, and the local desktop
handler received the intended member's exact bytes on both routes.
The ZIP stayed byte-for-byte unchanged.
[Report](plasma-wayland-actions/replay.json) ·
[Hosted run](https://github.com/stokaro/arcforge/actions/runs/49407941031)
