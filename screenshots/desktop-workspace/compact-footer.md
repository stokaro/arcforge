# Compact Files controls and status in GNOME

The [native replay](https://github.com/stokaro/arcforge/actions/runs/47361337275)
built clean source `102bc0e8379da62f3aa1b203e530a0a734474a9a` with the
pinned Rust toolchain. The [build record](gnome-compact-footer/build-info.json)
identifies the executable. The [original run artifact](https://github.com/stokaro/arcforge/actions/runs/47361337275/artifacts/15854911889)
includes the compositor and client traces. The screenshots are unchanged
1600 × 1000 capture frames of an isolated nested desktop. They include the
window decorations and desktop. Ubuntu 24.04.5 ARM64 ran GNOME Shell 46.0,
Mutter 46.2, and Mesa 25.2.8. The 900 × 660 ArcForge client was on a 1× display.
The 2.4× value is ArcForge's UI zoom.

## Reproduction

1. Generate `workspace-demo.zip` with `python3 scripts/generate_ui_fixture.py
   workspace-demo.zip --images`. Its SHA-256 is
   `eef9fd6de48a3e465ab99dae9cdb5df13353e25056fe9365584d9e722d0da70e`.
2. Launch with fresh Files settings and both side panes visible. Capture empty
   startup and the archive with `Photos/Color-study.png` selected in Outline.
3. Press Ctrl+= 14 times from 1×. Check that the first Files row stays above
   Search and that the status text and version share the bottom row.
4. Click the Files actions button under Search. Check all six menu commands
   and their sensitivity, then dismiss the menu. Repeat in both appearances.

The [light](gnome-compact-footer/light/replay.json) and
[dark](gnome-compact-footer/dark/replay.json) reports record the AT-SPI bounds,
menu state, and unchanged fixture. In the archive scene the status message ends
at client x = 612 px, the version starts at x = 628 px, and the two share
client y = 604 px. At default zoom the Pin and Refresh controls remain available
in the Files footer. At 2.4×, Refresh and Pin are enabled in the menu without
a pinned folder selected. The other four commands depend on the selection.

At this combination of width and app zoom, the table can show only part of its
headers and the Inspector tabs wrap. These frames qualify the Files controls
and status strip. See the Windows and Plasma replays below for the same app zoom.

## Original frames

| Appearance | Workspace | Frame | PNG SHA-256 |
| --- | --- | --- | --- |
| Light | Startup | [Default zoom](gnome-compact-footer/light/empty/01-default-zoom.png) | `3a62aa29be6688f2951457af5ff4a35175843541dc5c399ab83d29c67427f058` |
| Light | Startup | [2.4× layout](gnome-compact-footer/light/empty/02-compact-files-and-status.png) | `b8339a7803e8a2d32dbe11053e299eaf8ff58f64950c6b870270b88ff8aaf61c` |
| Light | Startup | [Files actions](gnome-compact-footer/light/empty/03-files-actions.png) | `0d78983231384b0453f63265eb0b060f6e3a6e6641c5167d16c7c64dd3df308c` |
| Light | PNG selected | [Default zoom](gnome-compact-footer/light/archive/01-default-zoom.png) | `de19823d9b9f780cf242a2e803e5f38cbe988a43a90bc7cee61b8ea8b15afe7a` |
| Light | PNG selected | [2.4× layout](gnome-compact-footer/light/archive/02-compact-files-and-status.png) | `b7c10b6792a4b9cbe05ba0b5514da008e072381c1abfde4ac873fe34513b0c32` |
| Light | PNG selected | [Files actions](gnome-compact-footer/light/archive/03-files-actions.png) | `5f93cbf8ee8b62910eb1350078bfc1fe2559b5946a1b9ce0b7f064865c809b3b` |
| Dark | Startup | [Default zoom](gnome-compact-footer/dark/empty/01-default-zoom.png) | `772200a7203500c45e5c529e58db7e2d599d21063b32126d217991d4f527dcdb` |
| Dark | Startup | [2.4× layout](gnome-compact-footer/dark/empty/02-compact-files-and-status.png) | `3f5558aea87f6ddd3af11d38dfee030ff9b971f99a21660d05f43581c0800981` |
| Dark | Startup | [Files actions](gnome-compact-footer/dark/empty/03-files-actions.png) | `e4676325306531ea419bee3f084dd4079bf606f6dc757efb4d49b57f01fbe1b2` |
| Dark | PNG selected | [Default zoom](gnome-compact-footer/dark/archive/01-default-zoom.png) | `f23141ad8261fb50d8daf43395a816418eccfe6177c2b164e9f9d06a0045c7e3` |
| Dark | PNG selected | [2.4× layout](gnome-compact-footer/dark/archive/02-compact-files-and-status.png) | `7eff7f15efafba46aa1e5622ec1863de49549bd39e1ab66156992633d42374bb` |
| Dark | PNG selected | [Files actions](gnome-compact-footer/dark/archive/03-files-actions.png) | `8a4fdc7bc10726d5779444d6ab10f5607431be2f2f65c3045fe9eefdfa72907c` |

## macOS 26.7.2 ARM64

The [native GUI artifact](https://github.com/stokaro/arcforge/actions/runs/47362427033/artifacts/15855952608)
records two composed 900 × 800 window frames at OS scale 1×. The clean CI merge
commit `2f263f889376bf879ce88ad8469ac9d92a25f218` has the same tree
`d2084b628a7ec8aaee6765f679ba5eee6148af82` as PR head `8252dbca`.
The shared fixture opens in Outline with `Documents/Guide.txt` selected.
The 1× frame shows all five direct Files buttons. At 2×, the AppKit search
field and refresh button sit above the single Files actions button, clear of
the list. The still frames show the footer layout. Opening the macOS actions
menu in this scene and matching the GNOME 2.4× settings remain unverified.

| App zoom | Original frame | PNG SHA-256 |
| --- | --- | --- |
| 1× | [Composed window](macos-compact-footer/61-compact-toolbar-native-window.png) | `3f7d2c0831f8dac52eeca9591cbc02439d3c9a83f10c14d0447522f65a25abce` |
| 2× | [Composed window](macos-compact-footer/62-zoomed-workspace-native-window.png) | `904051212edffbd67d2589df8f1eaaac3c33dfa68ea6fa32d74313a3ca642f1e` |

## Debian 13 ARM64 with Plasma Wayland

The [Plasma replay driver](https://github.com/stokaro/arcforge/tree/2081912c237129902a2da55339b800f4da8a8c33/scripts/plasma-compact-ui-475) used KWin 6.3.6 with Breeze and an isolated
Weston 14.0.2 nested desktop. The 1440 × 900 compositor output is 1×. The
original 1600 × 1000 frames include native Breeze window decorations. The
900 × 660 ArcForge client moves from 1× to 2.4× app zoom. The
[Linux ARM64 release bundle](https://github.com/stokaro/arcforge/actions/runs/47362427033/artifacts/15855778342)
links clean source `2f263f889376bf879ce88ad8469ac9d92a25f218`, tree
`d2084b628a7ec8aaee6765f679ba5eee6148af82`. The application code is unchanged
from the macOS and GNOME cases. The bundle archive SHA-256 is
`5de766dd40415b73b5ff72342bc327bd051746fad7d314c47e224ff1b8f7f9f5`.

The [light](plasma-compact-footer/light/replay.json) and [dark](plasma-compact-footer/dark/replay.json)
reports cover startup and the selected PNG. Home stays visible above Search.
In all four cases, the status text and version are visible at client y = 604 px.
The replay calibrated pointer positions from actual Wayland motion and clicked
Files actions. Refresh and Pin are enabled, the four selection-dependent
commands are unavailable, and the archive remains unchanged.

| Appearance | Frame | PNG SHA-256 |
| --- | --- | --- |
| Light | [Startup: 2.4× layout](plasma-compact-footer/light/empty/02-compact-files-and-status.png) | `6b9e21494273b15e9b1f39321bc8ec5bdf08d2e9500a89bb0dfd05c0390c70c5` |
| Light | [Startup: Files actions](plasma-compact-footer/light/empty/03-files-actions.png) | `18742da8d093f61b27db9ce270316dc320de579b19bdf2770b2f8b0119f6ae79` |
| Light | [PNG selected: 2.4× layout](plasma-compact-footer/light/archive/02-compact-files-and-status.png) | `75c7d9b8c3df41db70081fd58435a7734fab586bcac25bcfaf550a270066876b` |
| Light | [PNG selected: Files actions](plasma-compact-footer/light/archive/03-files-actions.png) | `5443a652a433419ac0952b94952df691d5b46565bcdbba77d7db937ab122c74a` |
| Dark | [Startup: 2.4× layout](plasma-compact-footer/dark/empty/02-compact-files-and-status.png) | `bb0d008943501d382d7cf86f76281dac04c4cf77f97b186de4338d402e6e0f03` |
| Dark | [Startup: Files actions](plasma-compact-footer/dark/empty/03-files-actions.png) | `8a4d89a59dad016b77bc8e25d50e8aa4173f38e0267418c96896538b2cf31c71` |
| Dark | [PNG selected: 2.4× layout](plasma-compact-footer/dark/archive/02-compact-files-and-status.png) | `9fdeeb40fa94e64319e053b5afba6f92a5241dcc7ed3d16ad8ff4b365d3a0d7b` |
| Dark | [PNG selected: Files actions](plasma-compact-footer/dark/archive/03-files-actions.png) | `02382570f895cd1662226f09f351d5b8b3561da19c449b2b1dfb757e744cc1fc` |

## Windows 11 ARM64 at 125% display scale

The [native replay](https://github.com/stokaro/arcforge/actions/runs/47374907013)
opened the exact [Windows ARM64 release bundle](https://github.com/stokaro/arcforge/actions/runs/47362427033/artifacts/15855243368)
for clean source `2f263f889376bf879ce88ad8469ac9d92a25f218`. The archive
SHA-256 is `a4e662e5bba206f4711f9d36678c1d526a3ef8c1de5cb27a1419f5b1f9044462`.
Windows 11 build 26200 used a 1920 × 1080 isolated desktop and 120 DPI.
The default and compact cases use a 900 × 660 requested outer window and
include the Windows caption, menus, and the 1109 × 817 DWM frame. The native
popup is a separate, unaltered desktop capture. The [driver](https://github.com/stokaro/arcforge/blob/82a64305e52fcfd97caaf49dd97ea1fe5b76f072/scripts/probe_windows_workspace_475.ps1)
sends Ctrl+= 14 times and measures 2.4× growth of the Files search field.

Startup and the selected PNG passed in both themes. UI Automation measured
Desktop above Search Files and both status labels at y = 749 px relative to
the DWM frame. The real pointer click opened an ArcForge-owned native popup
with all six actions. Refresh and Pin are enabled, and the four pin-dependent
items are disabled until a folder is pinned. The archive remained unchanged.
The empty Inspector hint still breaks a word at this extreme zoom, and packed
columns and the startup actions have their own reachability checks.
[Replay](windows-compact-footer/replay.json) · [Display scale restored](windows-compact-footer/display-scale-restored.json)
· [Original run artifact](https://github.com/stokaro/arcforge/actions/runs/47374907013/artifacts/15860278501)

| Appearance | Workspace | Original capture | Pixels | PNG SHA-256 |
| --- | --- | --- | --- | --- |
| Light | Startup | [2.4× window](windows-compact-footer/light-900-empty/02-compact-files-and-status.png) | 1109 × 817 | `7aea0e94d2f6156dd898bd99b9a8593d22fe0a1cab20cf9139a97e72c54d6c2a` |
| Light | Startup | [Native Files actions popup](windows-compact-footer/light-900-empty/03-files-actions.png) | 262 × 162 | `9125d8aa8d205be7c5683fe4f0a5590d038794c34efb9afebc38f0686ad78775` |
| Light | PNG selected | [2.4× window](windows-compact-footer/light-900-archive/02-compact-files-and-status.png) | 1109 × 817 | `4c435d35163a140f5897427226fd5cf91a22f61c24ba4f1560d95e604c8ebdaa` |
| Light | PNG selected | [Native Files actions popup](windows-compact-footer/light-900-archive/03-files-actions.png) | 262 × 162 | `9125d8aa8d205be7c5683fe4f0a5590d038794c34efb9afebc38f0686ad78775` |
| Dark | Startup | [2.4× window](windows-compact-footer/dark-900-empty/02-compact-files-and-status.png) | 1109 × 817 | `d67900de90f99dcb262ea8954a9e7d625917f4661456ea2aa70b458652b2919b` |
| Dark | Startup | [Native Files actions popup](windows-compact-footer/dark-900-empty/03-files-actions.png) | 262 × 162 | `a55b45f72e4efebe9b03d048d84d60b2e72c57ce20311b3fc36025d581ef240e` |
| Dark | PNG selected | [2.4× window](windows-compact-footer/dark-900-archive/02-compact-files-and-status.png) | 1109 × 817 | `e8a6ba19db478ec5675e4b81254d4bdec92a32c44b691d2b9fba38b0eed2877f` |
| Dark | PNG selected | [Native Files actions popup](windows-compact-footer/dark-900-archive/03-files-actions.png) | 262 × 162 | `a55b45f72e4efebe9b03d048d84d60b2e72c57ce20311b3fc36025d581ef240e` |

## Pending recapture for #502 menus

The Windows Files actions popup is now in sentence case: Refresh folder,
Pin folder to sidebar, Unpin folder, Rename pinned folder, Move location up
and Move location down. The Windows popup images above still show the title
case, until the next Windows capture replaces them. GNOME, Plasma and macOS
are unchanged.
