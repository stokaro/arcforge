# M · Adaptive layout, keyboard and accessibility

[Linux gallery](README.md) · [Compare commands](Commands.md) · [Acceptance tests](Acceptance.md) · [Credits](NOTICES.md)

> Keyboard and accessibility frames specify intended focus and visible affordances. Verify real AT-SPI events, Orca speech, logical geometry and display transitions on installed builds.

Proposed interaction states. Choose an ID to jump to a step. Each step includes the trigger, expected result and continuation.

- [M01–M04](#m01) · Resizing and independent pane restoration
- [M05–M09](#m05) · Compact mode, long names, Orca and focus
- [M10–M12](#m10) · Outside release and maximization
- [M13–M16](#m13) · Window switching, contrast, scale and multi-selection

## M01

**Widen the Files pane**

Drag the Files divider right to 313 logical pixels in a 1,092-pixel window.

![M01 · Widen the Files pane](M01.png)

Leave the Inspector at 360 and keep the selected member and scroll position stable. Save the preferred Files width independently of output scale. Tighten metadata columns first. Keep Name readable. Offer horizontal scrolling when the columns no longer fit.

[Full resolution](M01.png) · [Chapter index](M.md)

## M02

**Reverse a held collapse**

Continue from [M01](M.md#m01). Drag below the effective 160-pixel Files minimum and keep holding the pointer.

![M02 · Reverse a held collapse](M02.png)

Reverse the drag to restore Files immediately. Release while collapsed to hide it. Ctrl+B or View › Files Pane restores the width at the start of the drag, also after restart. A show command ends the gesture.

[Full resolution](M02.png) · [Chapter index](M.md)

## M03

**Set the Inspector width separately**

Drag the right divider to leave the Inspector 287 logical pixels wide.

![M03 · Set the Inspector width separately](M03.png)

Keep Files at its previous width. Pull below the effective 280-pixel minimum to collapse. Reverse while pressed to reopen, or release to commit. View › Info and Preview restores the previous width and tab.

[Full resolution](M03.png) · [Chapter index](M.md)

## M04

**Hide both panes and use the full table**

Toggle Files with Ctrl+B and hide the Inspector with View › Info and Preview. Add Kind and Ratio under Visible Columns.

![M04 · Hide both panes and use the full table](M04.png)

Preserve folder expansion, selection and both preferred widths. Animate a full reveal in 250 ms. Reverse from the current position. Skip animation when the desktop requests reduced motion, including a zero animation duration on older Plasma.

[Full resolution](M04.png) · [Chapter index](M.md)

## M05

**Fit the workspace at 780 × 590**

Reduce the window with Files and the Inspector open. Leave 160 logical pixels for Files, 340 for the archive and 280 for the Inspector.

![M05 · Fit the workspace at 780 × 590](M05.png)

Apply temporary limits without changing saved widths. Keep archive actions reachable. Use one horizontal scroll position for headings and rows. Put Files actions below search. Restore preferred widths as space returns.

[Full resolution](M05.png) · [Chapter index](M.md)

## M06

**Reach commands in toolbar overflow**

In the narrow workspace, press Ctrl+F, then Shift+Tab to reach More. Open the menu and move to Test Archive.

![M06 · Reach commands in toolbar overflow](M06.png)

Arrows move through enabled commands. Enter runs the command and Escape returns to More. Keep names, availability and shortcuts in sync with the menu bar. Tab skips menu headings. [F10](F.md#f10) or Alt+F reaches the menu bar. Enter and Escape in Search archive retain the query and return focus to the list.

[Full resolution](M06.png) · [Chapter index](M.md)

## M07

**Reveal a long filename without widening the pane**

Select a long image name at compact width. Rest the pointer on its shortened label.

![M07 · Reveal a long filename without widening the pane](M07.png)

Preserve the extension and the complete accessible name. The tooltip adds no focus stop. Commands resolve the stable archive identity. The Inspector keeps Open preview visible and the status bar preserves the final component where space permits.

[Full resolution](M07.png) · [Chapter index](M.md)

## M08

**Navigate the archive with Orca**

In an Orca session, move into Archive contents and select Alpine lake.png. The outlined row shows the active item.

![M08 · Navigate the archive with Orca](M08.png)

Expose one named AT-SPI tree grid with keyboard focus, stable row identities and selected state. Name the visible disclosure actions Expand and Collapse. Report only visible row bounds. Announce the name and selection once. An automatic preview must leave focus in the grid.

[Full resolution](M08.png) · [Chapter index](M.md)

## M09

**Reach the Inspector by keyboard**

From the archive, press F6. Tab through Inspector controls to Open preview.

![M09 · Reach the Inspector by keyboard](M09.png)

Space activates the button. Return focus to the invoker after dismissal. If that control has disappeared, focus the Inspector and resume Tab there. Shift+F6 cycles in reverse. Skip hidden panes. F6 into Files focuses its search field.

[Full resolution](M09.png) · [Chapter index](M.md)

## M10

**Hold the selection drag below the window**

Open Journal.zip with 200 files. Start in blank space beside entry-002.txt. Drag below the window and hold until entry-031.txt appears.

![M10 · Hold the selection drag below the window](M10.png)

Autoscroll only while pressed. Clip the rectangle to the list. Count every selected identity, including those above the viewport. The 30 selected entries occupy 570 bytes. Release outside to reach [M11](M.md#m11).

[Full resolution](M10.png) · [Chapter index](M.md)

## M11

**Stop autoscroll on outside release**

Release below the window and leave the pointer still for two seconds.

![M11 · Stop autoscroll on outside release](M11.png)

Remove the rectangle immediately. Keep entry-016.txt at the top and the 30-member selection intact. Verify upward and downward drags, cancelled input, lost pointer capture and focus changes on Wayland and X11. No further scrolling until a new gesture.

[Full resolution](M11.png) · [Chapter index](M.md)

## M12

**Maximize within the desktop work area**

Maximize the document window with the window manager. Keep the menu, toolbar and status visible.

![M12 · Maximize within the desktop work area](M12.png)

Preserve the normal window dimensions separately from the maximized flag. Restore without covering panels where work-area data is available. Preserve the active pane, selection, scroll and archive identity. View › Browse Images in Full Screen remains a separate command.

[Full resolution](M12.png) · [Chapter index](M.md)

## M13

**Switch between independent archive windows**

Open a second window with Ctrl+Alt+N. Bring Field notes.zip forward while Postcards.7z stays open.

![M13 · Switch between independent archive windows](M13.png)

Retain selection and jobs per window. Route menu commands to the active document. Reopening an existing archive targets its window. Respect a compositor declining activation. Ctrl+W closes the archive in the active window. Quitting resolves staged edits one window at a time and stops on Cancel.

[Full resolution](M13.png) · [Chapter index](M.md)

## M14

**Distinguish focus, selection and verification**

Use an increased-contrast appearance and keep keyboard focus on the selected row while changing the desktop style.

![M14 · Distinguish focus, selection and verification](M14.png)

Preserve visible boundaries, an independent focus outline and explicit status text with an icon. Measure text contrast of at least 4.5:1 and control or marker contrast of at least 3:1. Test light and dark fallbacks when the desktop does not expose a preference.

[Full resolution](M14.png) · [Chapter index](M.md)

## M15

**Reflow at a new display scale**

Move the window from a 100% output to a 150% output, increase text size and enable View › Large List Icons.

![M15 · Reflow at a new display scale](M15.png)

After output and scale stabilize for 300 ms, recalculate the available size, hit targets and text layout. Keep the selected row visible. The icon setting changes row height independently of text size. Preserve stored pane widths. Test 100%, 125%, 150% and 200%, with X11 work areas and Wayland placement.

[Full resolution](M15.png) · [Chapter index](M.md)

## M16

**Keep a range while assistive focus moves**

Select the first three images, then move Orca focus to Blue hour.png inside the selection.

![M16 · Keep a range while assistive focus moves](M16.png)

Expose the active row and all three selected identities separately over AT-SPI. Actions still apply to all three images. Keep the range and its anchor across reflow. Entering Files with a reader must not open a folder, request access or change the archive selection.

[Full resolution](M16.png) · [Chapter index](M.md)

---

[L · Desktop and filesystem failures](L.md) · [N · Session and document lifetime](N.md) · [All chapters](README.md)
