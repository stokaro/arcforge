# Keyboard-only archive workflow on Linux

`scripts/check_linux_keyboard_workflow.py` starts ArcForge with no archive and
completes one workflow with XTEST keys only. AT-SPI confirms each step, and the
replay walks the AT-SPI tree at five points.

| Frame | Keys | Checked |
| --- | --- | --- |
| `00-fresh-start` | none | Empty workspace with keyboard focus |
| `01-system-open` | Ctrl+O | The native chooser (GTK portal on X11 and GNOME, KDE portal on Plasma) is open |
| `02-keyboard-browse` | chooser keys to `Desktop smoke.zip`, Return; Down, Down, Up | Same window, both rows. After each arrow key the selected row holds the AT-SPI focus and AT-SPI sends `object:state-changed:focused` for it (#681) |
| `03-search` | Ctrl+F, `notes` | Focused search field filters to `Notes.txt`; Ctrl+A, BackSpace and Escape restore both rows |
| `04-rename-draft` | Down, F2, `Renamed notes` | The inline editor holds the new stem |
| `05-staged-rename` | Return | The row reads `Renamed notes.txt, Renamed from Notes.txt` in AT-SPI and the title gains `*` |
| `06-system-save-as` | Ctrl+Shift+S | The native Save chooser, where ArcForge proposes `Desktop smoke edited.zip` |
| `07-saved-copy` | Save by keyboard | Python `zipfile` reads `Guide.txt` and `Renamed notes.txt` with the original bytes; the source ZIP is byte-identical |
| `08-file-extract-menu` | Alt+F, Down to Extract, Right | File and its Extract submenu, `Extract all…` focused |
| `09-extraction-chooser` | Return | The native folder chooser |
| `10-extraction-options` | chooser keys to `Extracted`; Tab to Continue | The drawn Extract window with Continue focused |
| `11-native-extract-confirmation` | Return | The GTK helper's confirmation with Extract focused |
| `12-extraction-complete` | Return | Both files written into `Extracted/Desktop smoke edited-extracted/` with the expected bytes, and the GTK report |
| `13-closed` | Return, Ctrl+W | The report closed, the archive closed in the same window, output unchanged |
| `14-settings` | Ctrl+, then Escape | Settings opens as its own window and closes with Escape |

`replay.json` lists every key, the checks and the focus events.
`accessibility-tree.json` lists the interactive AT-SPI nodes (role, name,
description, actions, states) of the main window with the Inspector, the File
menu with its Extract submenu, the drawn Extract window, the GTK confirmation
and report, and Settings. It marks shown nodes without a name and operable
roles without an action as findings; findings do not fail the replay.

## Results

| Desktop | Result | Frames |
| --- | --- | --- |
| Openbox X11 | All steps passed | [x11/](x11/) |
| GNOME Shell Wayland | All steps passed | [gnome/](gnome/) |
| Plasma Wayland | All steps passed | [plasma/](plasma/) |

The X11 frames come from `ed1f4332` and the GNOME and Plasma frames from
`1103b5ff`. Between the two, #688, #697 and #698 changed row roles, row
positions and scroll bars. The AT-SPI tree is the same on every desktop, except that
at-spi2-core 2.60 on Plasma reports push buttons with the role `button`.
The menu bar is a `menu bar`; File, Edit, View, Go and Help are
`menu item`s in it; the open File menu is a `menu` named File, and Extract
is a `menu item` whose child is the `menu` named Extract
([#689](https://github.com/stokaro/arcforge/issues/689)). Menu item names
still include the shortcut, such as `Close archive Ctrl+W`. The Settings
combo box is named `Archive filename fallback, Automatic`. The GTK
confirmation and report expose named buttons with the default one focused.

On X11 the audit also records scroll bars and the object attributes of
archive rows:

- Archive rows are `table row`s in the `tree table` named Archive contents.
  Each row carries `posinset` and `setsize`, for example `Guide.txt` 1 of 2
  and `Notes.txt` 2 of 2 ([#698](https://github.com/stokaro/arcforge/issues/698)).
- The archive view's scroll bars are named `Horizontal scroll bar` and
  `Vertical scroll bar` (#688).
- The File menu's 31 items are taller than the 700-pixel window. The menu
  scrolls, shows its scroll bar at the right in `08-file-extract-menu`, and
  the bar is named `Vertical scroll bar`
  ([#697](https://github.com/stokaro/arcforge/issues/697)).
- The Settings combo box is still named `Archive filename fallback,
  Automatic`, which carries the choice because AT-SPI has no text value for
  a combo box (#665).

On GNOME and Plasma the audit did not yet record scroll bars or row
attributes, and it reported no findings.

On `069f45cc` (run
[48583955041](https://github.com/stokaro/arcforge/actions/runs/48583955041))
the File menu was cut at the window edge with no visible scroll bar, and the
menu's scroll bar had no name (#697).

On `cfad2ae9` (run
[48570823801](https://github.com/stokaro/arcforge/actions/runs/48570823801))
the same replay passed, but the menu bar and the open menus were unnamed
`menu` nodes, the menu titles were `push button`s (#689), and the Settings
combo box had no name (#676).

## Setup

| Item | Value |
| --- | --- |
| Product source | X11: `p1/accessibility` `ed1f4332`, built from probe `4abc2344`. GNOME and Plasma: `1103b5ff`, built from probe `7e6a3cdc`. Each probe's `crates`, `apps`, `vendor`, `Cargo.lock` and `Cargo.toml` trees match its product commit, and `BUILD-INFO.json` reports a clean tree |
| Build | `cargo xtask package --target x86_64-unknown-linux-gnu`, checksum verified before launch |
| Replay | `scripts/run_linux_desktop_replay.sh <x11, gnome or plasma>` with `scripts/check_linux_keyboard_workflow.py` |
| Fixture | `Desktop smoke.zip` with `Guide.txt` (36 bytes) and `Notes.txt` (37 bytes), created by the replay |
| Openbox X11 | Ubuntu 24.04.5 x86_64, Openbox 3.6.1 on Xvfb 21.1.12, xdg-desktop-portal 1.18.4 with the GTK portal 1.15.1, GTK 4.14.5 |
| GNOME Shell Wayland | Ubuntu 24.04.5 x86_64, GNOME Shell 46.0 and Mutter 46.2 nested in Xvfb 21.1.12, GTK portal 1.15.1 |
| Plasma Wayland | Ubuntu 26.04.1 x86_64, KWin and Plasma 6.6.7 nested in Xvfb 21.1.22, KDE portal 6.6.7, GTK 4.22.4 for the helper |
| Window | 1040 × 700, Light, scale 1 |
| Frames | 1600 × 1000, the whole Xvfb screen with the native window frames, choosers and alerts |
| Pointer | The session script moves the pointer once to a corner before launch. The replay sends no pointer input |
| Runs | X11: [48589570736](https://github.com/stokaro/arcforge/actions/runs/48589570736), job `x11-keyboard`. GNOME and Plasma: [48578252308](https://github.com/stokaro/arcforge/actions/runs/48578252308), jobs `gnome-keyboard` and `plasma-keyboard` |

Earlier runs on main `ae347448` (runs
[48555372024](https://github.com/stokaro/arcforge/actions/runs/48555372024) and
[48559675991](https://github.com/stokaro/arcforge/actions/runs/48559675991))
stopped at the drawn Extract window, which Tab could not reach (#674). The PNGs
are the original captures, copied unaltered from the artifacts.
