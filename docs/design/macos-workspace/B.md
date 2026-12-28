# B · Browse, search and select

[macOS gallery](README.md)  ·  [Commands](Commands.md)  ·  [Image credits](NOTICES.md)

These are proposed macOS states. Choose an ID to jump to a step. Each step describes the trigger, the visible result and the expected continuation.

- **[B01–B07](#b01)** · Overview and five views
- **[B08–B12](#b08)** · Columns, hidden selections and search
- **[B13–B18](#b13)** · Sidebar, commands, contextual scope and filters
- **[B19–B23](#b19)** · Sort, Inspector and toolbar labels
- **[B24–B26](#b24)** · History, results and large icons

## B01

**Archive overview**

The directory in [A06](A.md#a06) is ready or the user clicks empty space below the rows.

![B01 · Archive overview](B01.png)

Place focus on the list without selecting the first item. The Inspector describes the archive. Command-R requests the entire archive. Select a member for [B02](B.md#b02).

[Full resolution](B01.png) · [Chapter index](B.md)

## B02

**Outline and image overview**

Expand Illustrations and click Alpine lake.png. Command-2 selects Outline.

![B02 · Outline and image overview](B02.png)

One member controls the path, preview and selection count. Space opens [C10](C.md#c10). Double-click invokes the configured open action. Shift-click through First light.png to reach [D01](D.md#d01).

[Full resolution](B02.png) · [Chapter index](B.md)

## B03

**View menu**

Open View from the menu bar.

![B03 · View menu](B03.png)

A checkmark indicates the active layout. Keep the same entry ID through [B04](B.md#b04)–[B07](B.md#b07) wherever visible. Escape dismisses the menu without changing view.

[Full resolution](B03.png) · [Chapter index](B.md)

## B04

**List with complete paths**

Choose View › as List or press Command-1.

![B04 · List with complete paths](B04.png)

The Name column includes the full path. Truncate interior path components before the basename. Retain the full path for help, accessibility and copying.

[Full resolution](B04.png) · [Chapter index](B.md)

## B05

**Columns**

Press Command-3 and open Illustrations.

![B05 · Columns](B05.png)

The left column holds the parent context. Right enters the next column. Command-Up returns to the parent. Respect folder history when switching views.

[Full resolution](B05.png) · [Chapter index](B.md)

## B06

**Icons and thumbnails**

Choose Command-4 inside Illustrations.

![B06 · Icons and thumbnails](B06.png)

Arrow keys move between tiles. Shift extends a range. Space opens the focused image. Keep the target cell stable as thumbnails arrive.

[Full resolution](B06.png) · [Chapter index](B.md)

## B07

**Flat List**

Press Command-5.

![B07 · Flat List](B07.png)

Each record shows its basename and folder. Keep duplicate names distinct. Reveal in folder returns to the correct physical member.

[Full resolution](B07.png) · [Chapter index](B.md)

## B08

**Column settings**

Control-click the header or use View › Columns.

![B08 · Column settings](B08.png)

Keep Name visible and first. Auto sizing samples the current view. Resizing, reordering and hiding columns preserve sorting and entry identity.

[Full resolution](B08.png) · [Chapter index](B.md)

## B09

**Collapse and clear hidden selection**

Collapse Illustrations while its only selected child is visible.

![B09 · Collapse and clear hidden selection](B09.png)

Move keyboard focus to the parent without selecting it. Reopening the branch must leave the hidden selection cleared. The Inspector returns to the archive summary.

[Full resolution](B09.png) · [Chapter index](B.md)

## B10

**Find inside the archive**

Press Command-F and type .png.

![B10 · Find inside the archive](B10.png)

Keep the matching files and their parent context. No automatic first selection. Escape clears this query and returns focus to the list. Selecting a result leads to [B25](B.md#b25).

[Full resolution](B10.png) · [Chapter index](B.md)

## B11

**No matches**

Change the archive query to summit.

![B11 · No matches](B11.png)

Do not reinterpret an empty filtered scope as all entries. Clear Search returns to the archive. A deliberate Extract All remains a distinct action.

[Full resolution](B11.png) · [Chapter index](B.md)

## B12

**Search in Files**

Press Option-Command-F and enter maps while the archive search is active.

![B12 · Search in Files](B12.png)

The sidebar filters independently. Refresh scans its directory, not the archive. Tab leaves the search field. Command-F returns to the archive query.

[Full resolution](B12.png) · [Chapter index](B.md)

## B13

**Folder actions in Favorites**

Control-click Projects in the sidebar.

![B13 · Folder actions in Favorites](B13.png)

Reveal it, refresh just that folder or unpin it. Unpinning leaves the folder intact. Manage display labels, ordering and per-command roles in [J08](J.md#j08).

[Full resolution](B13.png) · [Chapter index](B.md)

## B14

**An open archive in the sidebar**

Control-click the current archive in Downloads.

![B14 · An open archive in the sidebar](B14.png)

Show Archive Info clears the member selection. Rename and Trash target the whole file and run the pending-change check. Show in Finder selects the original on disk.

[Full resolution](B14.png) · [Chapter index](B.md)

## B15

**Menu command search**

Open the macOS Help search and enter extract.

![B15 · Menu command search](B15.png)

Locate the real menu command and its shortcut. Return invokes an enabled command. Escape closes the result list and returns to the original document.

[Full resolution](B15.png) · [Chapter index](B.md)

## B16

**Command scope on a single row**

Control-click the selected image.

![B16 · Command scope on a single row](B16.png)

Only the context command starts a preview, opens the file or requests extraction. Open as Archive remains an explicit alternative. Escape preserves focus.

[Full resolution](B16.png) · [Chapter index](B.md)

## B17

**A context menu for three files**

Select three adjacent images and Control-click any of those selected rows.

![B17 · A context menu for three files](B17.png)

Keep the range intact. Choosing Extract Selected acts on these three entries. Clicking outside the range retargets the menu. Escape restores the lead member.

[Full resolution](B17.png) · [Chapter index](B.md)

## B18

**Select by Filter**

Choose Edit › Select by Filter.

![B18 · Select by Filter](B18.png)

Open the rule editor in [J14](J.md#j14). Preview the actual matches before applying. Escape cancels the sheet without changing the existing selection.

[Full resolution](B18.png) · [Chapter index](B.md)

## B19

**Sort without changing identity**

Open View › Sort By.

![B19 · Sort without changing identity](B19.png)

Choose any supported key, including fields that are hidden. The order can be reversed independently. Archive Order restores provider ordering. Sorting by CRC-32 does not start a hash job.

[Full resolution](B19.png) · [Chapter index](B.md)

## B20

**Inspector commands**

Choose View › Inspector when focus is in the outline.

![B20 · Inspector commands](B20.png)

A chosen page also reveals a hidden Inspector. Keep the last valid mode. Command-I toggles the pane independently. Follow Information to [C01](C.md#c01) and Hex to [C04](C.md#c04).

[Full resolution](B20.png) · [Chapter index](B.md)

## B21

**Context on blank space**

Control-click below the last archive row.

![B21 · Context on blank space](B21.png)

Clear the selection. New Folder and Paste apply to the current container. Extract All explicitly uses the archive root. Dismissal leaves the list focused.

[Full resolution](B21.png) · [Chapter index](B.md)

## B22

**Icons and Text**

Choose Toolbar Icons and Text in View.

![B22 · Icons and Text](B22.png)

Keep the user’s tool order and consistent command names. Collapse search to a keyboard-accessible control if necessary. Customize Toolbar opens [J02](J.md#j02).

[Full resolution](B22.png) · [Chapter index](B.md)

## B23

**Text Only**

Choose Toolbar Text Only.

![B23 · Text Only](B23.png)

Keep the same actions, enabled states and menu routes. Restore Icons Only for the [B02](B.md#b02) layout. Option-Command-T toggles the toolbar.

[Full resolution](B23.png) · [Chapter index](B.md)

## B24

**Navigate by path and history**

Enter Illustrations and select a child. Use the lower path bar or open Go.

![B24 · Navigate by path and history](B24.png)

Click any parent to navigate directly. Command-[ and Command-] traverse history. Command-Up moves to the enclosing folder. Restore scroll and the lead row where still valid.

[Full resolution](B24.png) · [Chapter index](B.md)

## B25

**A selected search result**

Click Alpine lake.png in [B10](B.md#b10).

![B25 · A selected search result](B25.png)

The four matches remain in view. Extract Selected addresses one entry. Use its folder context to reveal the original member and clear the query when navigating away.

[Full resolution](B25.png) · [Chapter index](B.md)

## B26

**Large list icons**

Enable Large List Icons in View.

![B26 · Large list icons](B26.png)

Increase row and glyph size while keeping the text scale. Preserve the lead image, expanded branches and keyboard position. Scroll the last row fully above the footer.

[Full resolution](B26.png) · [Chapter index](B.md)

---

[A · Launch and open archives](A.md)  ·  [C · Inspector, Quick Look and external viewers](C.md)  ·  [All chapters](README.md)
