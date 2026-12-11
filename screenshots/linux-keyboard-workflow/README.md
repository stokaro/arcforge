# Keyboard-only archive workflow on Linux

`scripts/check_linux_keyboard_workflow.py` starts ArcForge with no archive and
completes one workflow with XTEST keys. Between the steps it also checks three
pointer clicks, a few AT-SPI focus requests and keys that must do nothing; the
workflow needs none of them. AT-SPI confirms each step, and the replay walks
the AT-SPI tree at seven points.

| Frame | Keys | Checked |
| --- | --- | --- |
| `00-fresh-start` | none | Empty workspace with keyboard focus |
| `01-system-open` | Ctrl+O | The native chooser (GTK portal on X11 and GNOME, KDE portal on Plasma) is open |
| `02-keyboard-browse` | chooser keys to `Desktop smoke.zip`, Return; Down, Down, Up; then Tab until the list has focus again | Same window, both rows. After each arrow key the selected row holds the AT-SPI focus and AT-SPI sends `object:state-changed:focused` for it (#681). The Tab trail below is asserted |
| `02-f10-file-menu` | AT-SPI focus on the Inspector's File tab, pointer click on `Notes.txt`, Up; the same focus and click, Shift+Tab; AT-SPI focus on `Guide.txt`, Down, Up; F10 | The checks under Row focus and Menu bar below; the File menu is open from its focused heading |
| `02-menu-bar-arrow-keys` | Right, Left, Left, Escape; AT-SPI focus on Go; Right, Right, Left, Left | Go has the focus again after the walk along the closed headings. No menu is open and `Guide.txt` is still selected |
| `02-inspector-tab-menu` | Down, Escape; AT-SPI focus on `Guide.txt`; Alt+V, Down to Inspector Tab, Right, Down to Info | The View menu and its Inspector Tab submenu. Return selects the Info tab, and the same path selects File again |
| `02-menu-item-key` | AT-SPI focus on the toolbar's Files button; Alt+V, Down to Inspector Tab, Right, Down to Info, Return | The Info tab is selected, the Files button has the focus again and the Files pane is still shown |
| `03-search` | the same with File and Space; Alt+Return, Return, Return; AT-SPI focus on `Guide.txt`; Ctrl+F, `notes` | Focused search field filters to `Notes.txt` |
| `03-list-after-search` | Escape | The text and the filter stay, and the list has the focus with nothing selected |
| `04-rename-draft` | Ctrl+F, Ctrl+A, BackSpace, Return; Down, Down; the keys under Keys with other modifiers; F2, `Renamed notes` | The inline editor holds the new stem |
| `05-staged-rename` | Return | The row reads `Renamed notes.txt, Renamed from Notes.txt` in AT-SPI and the title gains `*` |
| `06-system-save-as` | Ctrl+Alt+S, then Ctrl+Shift+S | The native Save chooser, where ArcForge proposes `Desktop smoke edited.zip` |
| `07-saved-copy` | Save by keyboard | Python `zipfile` reads `Guide.txt` and `Renamed notes.txt` with the original bytes; the source ZIP is byte-identical |
| `08-file-extract-menu` | Alt+F, Down to Extract, Right | File and its Extract submenu, `Extract All…` focused |
| `09-extraction-chooser` | Return | The native folder chooser |
| `10-extraction-options` | chooser keys to `Extracted`; Tab to Continue | The drawn Extract window with Continue focused |
| `11-native-extract-confirmation` | Return | The GTK helper's confirmation with Extract focused |
| `12-extraction-complete` | Return | Both files written into `Extracted/Desktop smoke edited-extracted/` with the expected bytes, and the GTK report |
| `12-files-key-after-click` | Return closes the report; pointer click on `Empty shelf`, Left | `Empty shelf` is closed again and has the focus ring |
| `12-files-empty-folder` | Up, Shift+Tab; Tab back to the Files tree; Ctrl+Shift+F, Escape; End, Home, Down, Right | The Files tree below. `Empty shelf` is open and shows the text No archives |
| `12-files-tree` | Down, Up, Left, Left, Down, Down, Return, Right, Left, Right | `Files pane.zip` in the open folder `Replay shelf` has the keyboard; the open archive has not changed |
| `12-files-item-menu` | Shift+F10 | The item's menu with Show in File Manager and Open Archive. Escape returns to the item |
| `12-files-opened` | Return | `Files pane.zip` is open in the same window and the tree keeps the keyboard |
| `12-files-open-archive-mark` | Up | `Replay shelf` is the only selected item, and `Files pane.zip` keeps its bolder name |
| `12-several-rows-selected` | AT-SPI focus on the folder `Papers`; Right; Ctrl+A; AT-SPI focus on `Inside.txt`, then on `Papers` | All three rows of `Files pane.zip` are selected and `Papers` has the keyboard, see Several selected rows |
| `13-closed` | AT-SPI focus on `From Files.txt`, Down, Left; AT-SPI focus on `Papers`; Return, Alt+Up, Alt+Left, Alt+Right; Ctrl+W | The archive closed in the same window, output unchanged |
| `14-settings` | Ctrl+, then Escape | Settings opens as its own window and closes with Escape |

`replay.json` lists every key, the checks and the focus events.
`accessibility-tree.json` lists the interactive AT-SPI nodes (role, name,
description, actions, states) of the main window with the Inspector, the File
menu with its Extract submenu, the drawn Extract window, the GTK confirmation
and report, the Files tree with an open folder, and Settings. It marks shown
nodes without a name and operable roles without an action as findings; these
do not fail the replay. A miss of a check below does, and leaves a `miss-`
frame.

## Results

| Desktop | Result | Frames |
| --- | --- | --- |
| Openbox X11 | All steps passed | [x11/](x11/) |
| GNOME Shell Wayland | All steps passed | [gnome/](gnome/) |
| Plasma Wayland | All steps passed | [plasma/](plasma/) |

All three desktops ran `feat/p1-closeout` `e1087158` in one run. The
AT-SPI tree is the same on every desktop, except that at-spi2-core 2.60 on
Plasma reports push buttons with the role `button`. The audit reports no
findings in any of the seven scopes:

- The menu bar is a `menu bar`; File, Edit, View, Go and Help are
  `menu item`s in it; the open File menu is a `menu` named File, and
  Extract is a `menu item` whose child is the `menu` named Extract
  ([#689](https://github.com/stokaro/arcforge/issues/689)). Menu item names
  still include the shortcut, such as `Close Archive Ctrl+W`.
- Archive rows are `table row`s in the `tree table` named Archive contents, the
  only element with that name. It takes the focus and holds the rows.
  Each row carries the `posinset` and `setsize` object attributes, for example
  `Guide.txt` 1 of 2 and `Notes.txt` 2 of 2
  ([#698](https://github.com/stokaro/arcforge/issues/698)).
- Each row is a direct child of the `tree table`, and each item of the Files
  pane is a direct child of its `tree`, also in an open folder. The
  application has plain containers between them, which AT-SPI leaves out. The
  replay checks this at four points (`direct_parents` in `replay.json`).
- The archive view's scroll bars are named `Horizontal scroll bar` and
  `Vertical scroll bar` (#688).
- The File menu's 29 items are taller than the 700-pixel window. The menu
  scrolls, shows its scroll bar at the right in `08-file-extract-menu`, and
  the bar is named `Vertical scroll bar`
  ([#697](https://github.com/stokaro/arcforge/issues/697)).
- The Settings combo box is named `Archive filename fallback, Automatic`. The
  name carries the choice because AT-SPI has no text value for a combo box
  (#665).
- The GTK confirmation and report expose named buttons with the default one
  focused.

### Tab trail

After the arrow keys, the replay presses Tab until the list has focus again
and records the objects with `STATE_FOCUSED` and the focus events after each
press (`tab_trail` in `replay.json`). The trail is the same on every desktop
([#703](https://github.com/stokaro/arcforge/issues/703)):

1. the toolbar: Files, Open, Add files, Extract, Delete selected, View,
   Search archive and Inspector
2. the Files sidebar: Search Files, Refresh folder, Pin Folder to Sidebar, the
   Files tree and the Resize panel divider
3. the Inspector: the File, Info and Hex tabs, Open Preview Window (Space),
   Filename and archive metadata, and its Resize panel divider
4. the location bar's archive-name button `Desktop smoke.zip`
5. the list

The list is one stop of 21. When it takes focus, AT-SPI moves the focus and
sends `object:state-changed:focused` to the selected row `Guide.txt`, which is
the list's active descendant (#681). The Files tree works the same way: it is
one stop, and AT-SPI reports its item Home as focused. The first Tab from the
list goes to Files in the toolbar.

The replay asserts these points: the list is entered from the archive-name
button, the next Tab leaves it, and the list is one stop; the Files tree is one
stop right after Search Files, Refresh folder and Pin Folder to Sidebar
([#707](https://github.com/stokaro/arcforge/issues/707)); and rows, column
headers, menu headings
([#710](https://github.com/stokaro/arcforge/issues/710)) and the text No
archives are never stops.

### Row focus

A click on a row takes the keyboard from another pane
([#720](https://github.com/stokaro/arcforge/issues/720)). With the focus on the
Inspector's File tab, a click on `Notes.txt` focuses that row, and Up goes to
`Guide.txt`. After the same focus and click, one Shift+Tab goes to the
archive-name button.

Every archive row has a focus action, which AT-SPI shows as the state
`focusable` ([#712](https://github.com/stokaro/arcforge/issues/712)). From the
archive-name button an AT-SPI `grabFocus` on the unselected `Guide.txt` selects
it and focuses the list, and Down and Up then move the selection.

### Several selected rows

With several rows selected, a screen reader that moves to one of them gives
that row the keyboard, and all rows stay selected
([#733](https://github.com/stokaro/arcforge/issues/733)). In `Files pane.zip`
with `Papers` open, Ctrl+A selects the three rows and `Papers` keeps the focus.
An AT-SPI `grabFocus` on `Inside.txt`, `Papers` and `From Files.txt` in turn
focuses that row each time, and the three rows are still selected half a second
later. Down then goes on from `From Files.txt` and selects only `Papers`.

### Element at a point

A screen reader that follows the pointer asks AT-SPI for the element at a point
([#738](https://github.com/stokaro/arcforge/issues/738)). The replay asks for
the center of the menu headings, the toolbar, the text fields, the Files items
and buttons, the location bar, the column headers, the rows, the Inspector's
controls and the scroll bars. Each time the answer was that control. `hit_test`
in `replay.json` has the bounds, the point and the answer for each.

| State | Controls |
| --- | --- |
| `Desktop smoke.zip` after the arrow keys | 45 |
| `Replay shelf` open in Files | 47 |
| `Files pane.zip` with `Papers` closed | 46 |
| `Files pane.zip` with `Papers` open | 47 |

The controls and their bounds are the same on the three desktops. The archive
rows are wider than the list, and their bounds end at its right edge, before the
Inspector. The button Expand Papers or Collapse Papers lies inside the row
`Papers`. AT-SPI finds the button at the button's center and the row at the
row's center.

The points are in window coordinates on every desktop. A Wayland client does
not know its place on the screen, so the screen coordinates of the AT-SPI
bridge start at the window there.

### Menu bar

Tab passes over the headings (#710). F10 opens File, Right and Left go to Edit,
File and Help, and each time the heading has the focus. Escape closes the menu
and returns to the row. An AT-SPI `grabFocus` on Go focuses that heading.

With an archive open and no menu open, Left and Right move between the
headings and leave the selection in the list alone
([#721](https://github.com/stokaro/arcforge/issues/721)). From Go, Right goes to
Help and then around to File, and Left goes back to Help and Go. Down on the
closed heading opens its menu, and Escape returns to the heading.

The View menu has one item each named Columns, Visible Columns and Inspector
Tab ([#708](https://github.com/stokaro/arcforge/issues/708)).

The key that chooses a menu item does not also press the button that had the
focus ([#724](https://github.com/stokaro/arcforge/issues/724)). With the focus on
the toolbar's Files button, Return on View > Inspector Tab > Info and Space on
File select that tab. The focus is then on the button again, the button is
still on, the Files pane is shown and no chooser is open.

### Focus with nothing selected

While no row is selected, AT-SPI reports the `tree table` Archive contents as
focused, and not the window
([#728](https://github.com/stokaro/arcforge/issues/728)). The replay checks this
right after Open, after Escape in Search with the text `notes` still in the
field, and after Return in the empty field. No row becomes selected.

### Keys with other modifiers

ArcForge must leave the keys in this table alone
([#729](https://github.com/stokaro/arcforge/issues/729)). `unused_keys` in
`replay.json` records each one and whether ArcForge could receive it. On
Wayland the client trace must hold the key and its modifiers. On X11 the script
checks that no other client has grabbed the key.

| Keys | State | Result | Desktops |
| --- | --- | --- | --- |
| Alt+F2, Alt+Delete | `Notes.txt` selected | No editor, no staged deletion, same focus | all |
| Super+F2, Super+Delete | `Notes.txt` selected | The same | X11 |
| Super+Delete and at once a plain Delete | `Notes.txt` selected | The plain Delete stages the deletion, and Ctrl+Z undoes it | X11 |
| Ctrl+Alt+S | a staged rename | The rename is still staged and the file is unchanged | all |
| Alt+Return | focus on the toolbar's Files button | The button stays on. A plain Return then turns it off and the next one on | all |

Alt with a menu's access key still opens it (Alt+V and Alt+F above). In the
folder `Papers` of `Files pane.zip`, Alt+Up goes to the root, Alt+Left back into
the folder and Alt+Right to the root again.

### Files tree

The replay's HOME holds the empty folder `Empty shelf`, the folder
`Replay shelf` with `Files pane.zip`, and `Side archive.zip`. Both archives hold
`From Files.txt` and the folder `Papers` with `Inside.txt`. The sidebar lists
the folders and archives in a `tree` named Files, the only tree, list or panel with that name
(#707). `files_tree` in `replay.json` records each step.

- A click on the closed `Empty shelf` opens it and leaves the keyboard on it
  ([#719](https://github.com/stokaro/arcforge/issues/719)): Left then closes it
  and Up goes to Home. The first key after the click shows the focus ring
  ([#725](https://github.com/stokaro/arcforge/issues/725)). The frames
  `12-files-key-after-click` show the ring; the script does not check it.
- Its folders and archives are `tree item`s with `posinset` and `setsize`, for
  example `Replay shelf` 3 of 4, and 3 of 5 once it is open.
- The item with the keyboard is the only selected one at every step, also when
  it is an archive ([#727](https://github.com/stokaro/arcforge/issues/727)).
- A folder has the description Expanded or Collapsed. An archive has its path,
  and the archive in this window has "Open in this window" and a bolder name.
  It keeps both when Up moves the selection to its folder.
- While `Side archive.zip` is selected, Unpin Folder, Rename Pinned Folder, Move
  Location Up and Move Location Down are off and have the description "Select a
  pinned folder first."
- Down, Up, Home and End move. Moving onto a folder selects it and does not
  open it.
- Right opens a folder and then goes to its first item. Left closes it, or goes
  to the parent. Return opens a folder or an archive.
- Ctrl+Shift+F focuses Search Files, and Escape there goes to the tree (#728).
- No archives is a `label` with no action and no description. It is not
  counted, and Down passes over it.

### Not covered

- The AT-SPI bridge exports neither the level nor the expanded state of a tree
  item, so the replay cannot check the level.
- Closing a folder of the archive over its selected item
  ([#701](https://github.com/stokaro/arcforge/issues/701)).
- Super on GNOME and Plasma, and other plain keys with Alt, Ctrl or Super.
- The element at a point in a list that is scrolled. All rows fit in the
  height of their list, so no row was scrolled out of view and no scroll bar lay
  over the center of a row. The replay did not ask for the pane dividers, with a
  menu open, in a second window or in another view than Outline, and did not use
  screen coordinates (#738).
- A screen reader itself. The replay sends the AT-SPI requests that one would
  send.

### Earlier product states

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
| Product source | `feat/p1-closeout` `e1087158`, built from probe `3cce5ec6`, whose `crates`, `apps`, `vendor`, `Cargo.lock` and `Cargo.toml` trees match `e1087158`. `BUILD-INFO.json` reports a clean tree |
| Build | `cargo xtask package --target x86_64-unknown-linux-gnu`, checksum verified before launch |
| Replay | `scripts/run_linux_desktop_replay.sh <x11, gnome or plasma>` with `scripts/check_linux_keyboard_workflow.py` |
| Fixture | `Desktop smoke.zip` with `Guide.txt` (36 bytes) and `Notes.txt` (37 bytes), and the HOME described under Files tree, created by the replay |
| Openbox X11 | Ubuntu 24.04.5 x86_64, Openbox 3.6.1 on Xvfb 21.1.12, xdg-desktop-portal 1.18.4 with the GTK portal 1.15.1, GTK 4.14.5 |
| GNOME Shell Wayland | Ubuntu 24.04.5 x86_64, GNOME Shell 46.0 and Mutter 46.2 nested in Xvfb 21.1.12, GTK portal 1.15.1 |
| Plasma Wayland | Ubuntu 26.04.1 x86_64, KWin and Plasma 6.6.7 nested in Xvfb 21.1.22, KDE portal 6.6.7, GTK 4.22.4 for the helper |
| Window | 1040 × 700, Light, scale 1 |
| Frames | 1600 × 1000, the whole Xvfb screen with the native window frames, choosers and alerts |
| Pointer | On X11 and GNOME the session script moves the pointer once to a corner before launch. The replay clicks three times, twice on `Notes.txt` and once on `Empty shelf`, and moves the pointer back each time |
| Function keys | F2 and F10 are sent as X key codes. xdotool on Ubuntu 26.04 adds Alt when it looks them up by name |
| Desktop shortcuts | The session script removes the shortcuts that could keep a tested key from ArcForge: Alt+F2 and Ctrl+Alt+S in GNOME Shell, and Super+F1 to Super+F4 in Openbox |
| Run | [48707245878](https://github.com/stokaro/arcforge/actions/runs/48707245878), jobs `x11-keyboard`, `gnome-keyboard` and `plasma-keyboard` |

On `0d61e398` (run
[48695649146](https://github.com/stokaro/arcforge/actions/runs/48695649146))
the replay of that time passed. It had no check for #733, for the element at a
point (#738) or for the direct children of the lists. Focused text fields had no
border, and the next row covered the lower edge of the rename editor
([#740](https://github.com/stokaro/arcforge/issues/740)). The new frames
`03-search` and `04-rename-draft` show both fixed; the script does not check it.

Run [48694022250](https://github.com/stokaro/arcforge/actions/runs/48694022250)
on the same product passed on X11 and GNOME and stopped on Plasma, because the
script did not find the row `Guide.txt`. The frame shows the row drawn and
selected. The script had looked once, right after the Files pane opened, and now
waits for the row; the cause was not examined further.

On `2d9f65c1` (run
[48685605252](https://github.com/stokaro/arcforge/actions/runs/48685605252))
Return on an Inspector Tab item also pressed Open in the toolbar on all three
desktops (#724). Run
[48687694496](https://github.com/stokaro/arcforge/actions/runs/48687694496)
on that commit passed because the script focused the list first.

On `c1596745` (run
[48675516037](https://github.com/stokaro/arcforge/actions/runs/48675516037))
the replay of that time passed. It had no check for #719, #720 or #721.

On `ac84fd7c` (run
[48600309142](https://github.com/stokaro/arcforge/actions/runs/48600309142))
the workflow passed, but the menu headings, Home and No archives were Tab stops
(#707, #710). In that run and the earlier Plasma runs the rename started with
Alt+F2, because xdotool added Alt; run 48675516037 is the first on Plasma with
plain F2.

Earlier runs on main `ae347448` (runs
[48555372024](https://github.com/stokaro/arcforge/actions/runs/48555372024) and
[48559675991](https://github.com/stokaro/arcforge/actions/runs/48559675991))
stopped at the drawn Extract window, which Tab could not reach (#674). The PNGs
are the original captures, copied unaltered from the artifacts.
