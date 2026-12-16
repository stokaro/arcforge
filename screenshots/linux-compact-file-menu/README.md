# Reach Settings from the compact Linux File menu

These captures show the former location of Settings. The [current menus](../linux-settings-menu/README.md) put it under Settings on Plasma and Edit on other Linux desktops. File still scrolls to Quit.

The debug application from clean source `fb610674985ec55a3deda7a4f62015df62f58b69`
ran on Ubuntu 24.04.5 ARM64 with GNOME Shell 46.0 and Mutter 46.2. The
nested 1440 × 900 Wayland output used system scale 1×. ArcForge used a 900 × 660
requested client size and 2.4× app zoom. The original 1600 × 1000 PNGs
include the composed GNOME desktop and window controls.
[All 16 original frames and raw replay](https://github.com/stokaro/arcforge/actions/runs/47471276460/artifacts/15911539744)

| Scene | Capture |
| --- | --- |
| Top of File with an archive open and a PNG selected | [Light](light/archive/01-file-menu.png) |
| Settings exposed by clicking the scrollbar track | [Light](light/archive/02-pointer-revealed-settings.png) |
| Up reveals Settings from the top of File at empty startup | [Dark](dark/empty/03-keyboard-revealed-settings.png) |
| Enter opens a focused Settings window | [Dark](dark/empty/04-focused-settings.png) |

The replay passed at empty startup and with `Photos/Color-study.png`
selected, in light and dark. It confirmed Settings opens from both mouse
and keyboard, Escape restores keyboard focus to the workspace, and
reopening File or switching File → Edit → File returns to the first row.
The ZIP bytes stayed unchanged. The overlay scrollbar can cover part of
the shortcut label while hovered. The nested compositor did not deliver
the synthetic wheel event in a separate run. Native wheel input and the
Windows portable-menu fallback remain unverified here.
[Replay results](replay.json) · [Earlier wheel attempt](https://github.com/stokaro/arcforge/actions/runs/47470772066)

## KDE Plasma Wayland at 200% system scale

The unmodified debug binary from source `4f1d309d9a4a9a1dfb6867d8559e6e1498b8d288`
ran on Debian 13.8 ARM64 with Plasma and KWin 6.3.6 inside Weston 14.0.2.
KScreen reported 2880 × 1800 at 2× and the application received a Wayland
preferred scale of 240. The original 3200 × 2200 PNGs include the
Breeze-decorated window and outer desktop.

| Scene | Capture |
| --- | --- |
| Scroll track exposes Settings with the fixture open | [Breeze Light](plasma-wayland/light/archive/02-pointer-revealed-settings.png) |
| Arrow navigation exposes Hide toolbar at startup | [Breeze Dark](plasma-wayland/dark/empty/05-view-toolbar-command.png) |

Use the same 900 × 660 client, fixture, and app zoom as below. In each
appearance, run both the empty and selected-PNG scenarios. After returning
from Settings, open View with Alt+V and press Up to reveal Hide toolbar.
Click it, then use Alt+V, Up, and Enter to restore the command strip.
All four scenes passed, retained workspace focus, and preserved the
original ZIP. The baseline `0afbfb12` showed Settings offscreen and
no File scrollbar in the same four scenes. The successful replay on
`4f1d309d` precedes the additional wheel-input isolation change.
[Exact executable](https://github.com/stokaro/arcforge/actions/runs/47473844812/artifacts/15913350804) · [Replay results](plasma-wayland/replay.json)

## Reproduce

Use the [GNOME replay workflow and driver](https://github.com/stokaro/arcforge/blob/65e2eae45df3a16e5144c4884fb30143c779711e/.github/workflows/gnome-workspace-475-probe.yml).
Build the recorded source with `cargo build --locked -p arcforge`.
Generate the fixture with
`python3 scripts/generate_ui_fixture.py workspace-demo.zip --images`.
The generated archive has SHA-256
`eef9fd6de48a3e465ab99dae9cdb5df13353e25056fe9365584d9e722d0da70e`.

Open an empty window or select the PNG in the fixture, then press Ctrl+=
14 times. Open File with Alt+F, click near the bottom of its scroll track,
click Settings, and close it with Escape. Reopen File with F10 and press
Up to reveal Settings. Press Right, Left, Up, and Enter to check that
switching menus resets File and that keyboard activation opens Settings.
The replay observes AT-SPI menu and scrollbar bounds and Wayland keyboard
focus before and after each Settings window.

## Nested File menus on GNOME Wayland

The clean ARM64 package from `9a723e80b87aa3bb1855ca0480f29af518c8944e`
ran on Ubuntu 24.04.5, GNOME Shell 46.0 and Mutter 46.2. The nested Wayland
output was 1440 × 900 at 1×. The 900 × 660 ArcForge client used 2.4× app
zoom and a 35-point window caption. The 1600 × 1000 PNGs preserve the original composed output.

Generate the same workspace fixture with images and make 12 copies named
`Recent-01.zip` through `Recent-12.zip`. Open the first at startup and the
others in order through File → Open by path. Zoom with Ctrl+= 14 times.
Open File → Open recent with the keyboard. In the submenu, Up wraps to
the oldest archive and scrolls it into view. Enter opens it in the same
workspace.

Open File → Export listing → Full archive → CSV. The last submenu fits
on the left of its parent at this width. Text is still visible and the
selection-only scope is disabled with no file selected. The GTK portal
Save dialog focuses the proposed `Recent-01 full archive listing.csv`
name. Escape returns focus to the archive and writes no file.

Reopen the menu, click CSV with the pointer, and press Return in the Save
dialog. The CSV contains the 14 archive entry records in source order.
Both appearances preserved all twelve source ZIPs byte for byte.

| Scene | Capture |
| --- | --- |
| The oldest archive is focused at the bottom of Open recent | [Light](gnome-nested/light/02-recent-last-row.png) |
| The third menu level shows CSV and Text | [Dark](gnome-nested/dark/03-export-menu.png) |
| GTK Save with the proposed CSV name | [Light](gnome-nested/light/04-export-save.png) |
| The archive regained focus and reports 14 exported records | [Dark](gnome-nested/dark/05-export-completed.png) |

[Measured results](gnome-nested/results.json) ·
[Original captures and protocol traces](https://github.com/stokaro/arcforge/actions/runs/47512703000/artifacts/15929760782) ·
[Replay driver](https://github.com/stokaro/arcforge/blob/e66f0cc3/scripts/probe_gnome_nested_menu.py)

During an earlier dark replay, Open by Path showed the in-window fallback
after eleven archives had been opened. The next run used the owned GTK
path dialog for every preparation step in both appearances. The later
investigation traced the fallback to a valid exported Wayland parent
handle ending in a colon. [Earlier dark report and frame](https://github.com/stokaro/arcforge/actions/runs/47512119339/artifacts/15928494396) ·
[Parent handle fix and replay](https://github.com/stokaro/arcforge/pull/530)

## Nested File menus on KDE Plasma Wayland

The [clean Linux x64 package](https://github.com/stokaro/arcforge/actions/runs/47510893690/artifacts/15928388929)
from `9a723e80b87aa3bb1855ca0480f29af518c8944e` ran on Debian 13.8 x64
with Plasma and KWin 6.3.6 and Breeze 6.3.5. The native Wayland client
was 900 × 660 at 2.4× app zoom on a 1440 × 900 output at 1×. KWin hosted
the Wayland session directly on a 1600 × 1000 Xvfb desktop. The original
PNG captures include the Breeze window caption and the unused outer
desktop area. The [Debian KDE companion](https://github.com/stokaro/arcforge/actions/runs/47508902634/artifacts/15927977332)
was built at `86bd1e95d5460561d6da949ae55e52f315b61931` and its source
is unchanged at the application revision.

Use the GNOME fixture and menu sequence above in both appearances.
During preparation, each Open by path command used the owned KDE
companion. In the compact workspace, Alt+F and the arrow keys reached
the oldest item in Open recent and Enter reopened it. The three-level
export menu exposed both CSV and Text. Enter and a pointer click opened
the Save dialog with the proposed CSV name. Escape restored archive
focus and left no output. Save wrote the 14 archive entry records in
source order. Both appearances preserved all twelve source ZIPs byte
for byte.

The KDE portal advertised FileChooser. In this container the portal
rejected access to the caller's `/proc/<pid>/root`, so ArcForge used its
GTK system-dialog fallback. This replay verifies the File menu and the
fallback under Plasma. KDE portal Save requires a replay in a session
that permits the portal to inspect the caller.

At this width and zoom, the Inspector tabs wrap, File search and status
text are truncated, and additional archive columns require horizontal
scrolling. [Shared workspace verification](https://github.com/stokaro/arcforge/issues/475)

| Scene | Capture |
| --- | --- |
| The oldest archive is focused at the bottom of Open recent | [Light](plasma-nested/light/02-recent-last-row.png) |
| The third menu level shows CSV and Text | [Dark](plasma-nested/dark/03-export-menu.png) |
| GTK Save fallback with the proposed CSV name | [Light](plasma-nested/light/04-export-save.png) |
| The archive regained focus and reports 14 exported records | [Dark](plasma-nested/dark/05-export-completed.png) |

[Measured results](plasma-nested/results.json)

## Compact application menus on GNOME and Plasma Wayland

The replay used the clean [release-profile packages](https://github.com/stokaro/arcforge/actions/runs/47659551831)
from main at `ae685e2856078b961948fcae3425125bb2de8340` and the synthetic
`workspace-demo.zip`. It verified the package checksum and build manifest
before launch. GNOME Shell 46.0 and Mutter 46.2 ran on Ubuntu 24.04.5
ARM64. Plasma and KWin 6.6.7 ran on Ubuntu 26.04.1 x64. Both nested
Wayland sessions reported 1× scale. The replay requested a 900 × 660
client area and sent 14 app zoom-in steps. The original frames include
the compositor's window decoration and desktop. The Plasma session kept
a light window frame in the dark application capture.

In each appearance, the replay selected `README.txt` and opened File,
Edit, View, Go, and Help by keyboard. Down reached Settings, Search in
Files, Customize toolbar, and Command availability in their respective
menus. Go displayed four disabled commands while the file was selected
at the archive root and the session had no navigation history. Escape
closed each menu. All four replays retained the file selection and the
source ZIP bytes.

| Desktop | Light File menu | Dark View menu | Reports |
| --- | --- | --- | --- |
| GNOME | [Settings focused](inventory/gnome/light/file-last-command.png) | [Customize toolbar focused](inventory/gnome/dark/view-last-command.png) | [Light](inventory/gnome/light/replay.json), [dark](inventory/gnome/dark/replay.json) |
| Plasma | [Settings focused](inventory/plasma/light/file-last-command.png) | [Customize toolbar focused](inventory/plasma/dark/view-last-command.png) | [Light](inventory/plasma/light/replay.json), [dark](inventory/plasma/dark/replay.json) |

The observer recorded 22 File, 7 Edit, 17 View, and 7 Help focus stops
on GNOME. On Plasma it recorded 18, 7, 16, and 7 respectively.
That observer omitted five Plasma submenu headings. This replay covered
Go with the commands disabled. The follow-up below exercises both.

[Replay workflow](https://github.com/stokaro/arcforge/blob/a7cbd8dd4efdf8be54dbd9ce32209e9eb99fdffc/.github/workflows/wayland-compact-menu-inventory.yml)
· [GNOME original evidence](https://github.com/stokaro/arcforge/actions/runs/47685266381/artifacts/16003060453)
· [Plasma original evidence](https://github.com/stokaro/arcforge/actions/runs/47685266381/artifacts/16003126299)
· [Shared workspace verification](https://github.com/stokaro/arcforge/issues/475)

## Enter submenus and navigate archive history

A second replay used the same packaged source and synthetic archive at a
requested 900 × 660 client area and a measured Wayland scale of 1×.
The window received the same 14 app zoom-in steps. Down focused Open
recent, Extract, Export listing, Update from disk, and Appearance. Right
moved focus to a child of each submenu. The replay dismissed each menu
without running the child command and kept the selected file. Plasma's
accessibility tree reports the focused anchors as buttons. GNOME reports
them as push buttons.

After selecting Documents, the replay invoked Open Folder, Back,
Forward, and Enclosing Folder by keyboard from the Go menu. Guide.txt
marked Documents and README.txt marked the root. The markers alternated
after each command and the archive bytes stayed unchanged. All four
light and dark runs passed on GNOME and Plasma. The frames retain the
desktop and window caption. At this zoom, the Inspector can wrap a long
name inside a word.

| Desktop | Light Go menu | Dark submenu | Reports |
| --- | --- | --- | --- |
| GNOME | [Open Folder focused](submenu-and-go/gnome/light/go-1-focused.png) | [Full archive focused](submenu-and-go/gnome/dark/submenu-export-listing.png) | [Light](submenu-and-go/gnome/light/replay.json), [dark](submenu-and-go/gnome/dark/replay.json) |
| Plasma | [Open Folder focused](submenu-and-go/plasma/light/go-1-focused.png) | [Full archive focused](submenu-and-go/plasma/dark/submenu-export-listing.png) | [Light](submenu-and-go/plasma/light/replay.json), [dark](submenu-and-go/plasma/dark/replay.json) |

[Reproducible driver](https://github.com/stokaro/arcforge/blob/1f3dd3f0a622d0b6cf2e42bf8407b08c59dfaef9/scripts/probe_wayland_compact_menu_inventory.py)
· [GNOME original evidence](https://github.com/stokaro/arcforge/actions/runs/47689368857/artifacts/16004696512)
· [Plasma original evidence](https://github.com/stokaro/arcforge/actions/runs/47689368857/artifacts/16004801456)
