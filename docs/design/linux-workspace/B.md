# B · Browse, search and select

[Linux gallery](README.md) · [Compare commands](Commands.md) · [Acceptance tests](Acceptance.md) · [Credits](NOTICES.md)

Proposed interaction states. Choose an ID to jump to a step. Each step includes the trigger, expected result and continuation.

- [B01–B07](#b01) · Overview and five views
- [B08–B12](#b08) · Columns, selection and independent search
- [B13–B18](#b13) · Sidebar, commands, context and filters
- [B19–B23](#b19) · Sort, Inspector and Plasma menu placement
- [B24–B26](#b24) · History, results and large icons

## B01

**Archive overview**

The directory in [A06](A.md#a06) is ready or the user clicks empty space below the rows.

![B01 · Archive overview](B01.png)

Place focus on the list without selecting the first item. The Inspector describes the archive. Extract All requests the entire archive. Select a member for [B02](B.md#b02).

[Full resolution](B01.png) · [Chapter index](B.md)

## B02

**Outline and image overview**

Expand Illustrations and click Alpine lake.png. Ctrl+2 selects Outline.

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

Choose View › Full Paths or press Ctrl+1.

![B04 · List with complete paths](B04.png)

The Name column includes the full path. Truncate interior path components before the basename. Retain the full path for help, accessibility and copying.

[Full resolution](B04.png) · [Chapter index](B.md)

## B05

**Columns**

Press Ctrl+3 and open Illustrations.

![B05 · Columns](B05.png)

The left column holds the parent context. Right enters the next column. Alt+Up returns to the parent. Respect folder history when switching views.

[Full resolution](B05.png) · [Chapter index](B.md)

## B06

**Icons and thumbnails**

Choose Ctrl+4 inside Illustrations.

![B06 · Icons and thumbnails](B06.png)

Arrow keys move between tiles. Shift extends a range. Space opens the focused image. Keep the target cell stable as thumbnails arrive.

[Full resolution](B06.png) · [Chapter index](B.md)

## B07

**Flat List**

Press Ctrl+5.

![B07 · Flat List](B07.png)

Each record shows its basename and folder. Keep duplicate names distinct. Reveal in folder returns to the correct physical member.

[Full resolution](B07.png) · [Chapter index](B.md)

## B08

**Column settings**

Right-click the header or use View › Visible Columns.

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

Press Ctrl+F and type .png.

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

Press Ctrl+Shift+F and enter maps while the archive search is active.

![B12 · Search in Files](B12.png)

The sidebar filters independently. Refresh scans its directory, not the archive. Tab leaves the search field. Ctrl+F returns to the archive query.

[Full resolution](B12.png) · [Chapter index](B.md)

## B13

**Folder actions in Places**

Right-click Projects in the sidebar.

![B13 · Folder actions in Places](B13.png)

Reveal it, refresh just that folder or unpin it. Unpinning leaves the folder intact. Manage display labels, ordering and per-command roles in [J08](J.md#j08).

[Full resolution](B13.png) · [Chapter index](B.md)

## B14

**An open archive in the sidebar**

Right-click the current archive in Downloads.

![B14 · An open archive in the sidebar](B14.png)

Show Archive Info clears the member selection. Rename and Trash target the whole file and run the pending-change check. Show in Folder selects the original on disk.

[Full resolution](B14.png) · [Chapter index](B.md)

## B15

**Find a Command**

Press Ctrl+Shift+P and enter extract.

![B15 · Find a Command](B15.png)

Match the command name, menu and synonyms. Enter invokes the selected enabled action once. Escape restores the previous focus. Do not mix this query with the archive filter.

[Full resolution](B15.png) · [Chapter index](B.md)

## B16

**Command scope on a single row**

Right-click the selected image.

![B16 · Command scope on a single row](B16.png)

Only the context command starts a preview, opens the file or requests extraction. Open as Archive remains an explicit alternative. Escape preserves focus.

[Full resolution](B16.png) · [Chapter index](B.md)

## B17

**A context menu for three files**

Select three adjacent images and Right-click any of those selected rows.

![B17 · A context menu for three files](B17.png)

Keep the range intact. Choosing Extract Selected acts on these three entries. Clicking outside the range retargets the menu. Escape restores the lead member.

[Full resolution](B17.png) · [Chapter index](B.md)

## B18

**Select by Filter**

Choose Edit › Select by Filter.

![B18 · Select by Filter](B18.png)

Open the rule editor in [J14](J.md#j14). Preview the actual matches before applying. Escape cancels the dialog without changing the existing selection.

[Full resolution](B18.png) · [Chapter index](B.md)

## B19

**Sort without changing identity**

Open View › Sort By.

![B19 · Sort without changing identity](B19.png)

Archive Order restores provider ordering. Direction is independent. Expose each visible column in Sort By, including Packed here. Keep the active sort when its column is hidden. Sorting by CRC-32 must never read a payload.

[Full resolution](B19.png) · [Chapter index](B.md)

## B20

**Inspector commands**

Choose View › Inspector Tab.

![B20 · Inspector commands](B20.png)

A chosen page also reveals a hidden Inspector. Keep the last valid mode. Info and Preview toggles the pane independently. Follow Info to [C01](C.md#c01) and Hex to [C04](C.md#c04).

[Full resolution](B20.png) · [Chapter index](B.md)

## B21

**Context on blank space**

Right-click below the last archive row.

![B21 · Context on blank space](B21.png)

Clear the selection. New Folder and Paste apply to the current container. Extract All explicitly uses the archive root. Dismissal leaves the list focused.

[Full resolution](B21.png) · [Chapter index](B.md)

## B22

**Discover toolbar overflow**

Open the overflow control to see secondary actions.

![B22 · Discover toolbar overflow](B22.png)

The same actions stay available from the menu bar, row menu and command search. Keyboard focus returns to the overflow control on Escape.

[Full resolution](B22.png) · [Chapter index](B.md)

## B23

**Linux menu in Plasma**

Press Alt+S in a Plasma session.

![B23 · Linux menu in Plasma](B23.png)

Configure ArcForge and Ctrl+, open [J01](J.md#j01). Other sessions expose Edit › Preferences. This choice changes one menu route. The document, settings and shortcut remain identical.

[Full resolution](B23.png) · [Chapter index](B.md)

## B24

**Navigate by path and history**

Enter Illustrations and select a child. Use the lower path bar or open Go.

![B24 · Navigate by path and history](B24.png)

Click any parent to navigate directly. Alt+Left and Alt+Right traverse history. Alt+Up moves to the enclosing folder. Restore scroll and the lead row where still valid.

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

[A · Open, collect and recover](A.md) · [C · Inspect and preview files](C.md) · [All chapters](README.md)
