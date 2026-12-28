# M · Adaptive layout, keyboard and accessibility

[macOS gallery](README.md)  ·  [Commands](Commands.md)  ·  [Image credits](NOTICES.md)

These are proposed macOS states. Choose an ID to jump to a step. Each step describes the trigger, the visible result and the expected continuation.

- **[M01–M04](#m01)** · Resizing and independent pane restoration
- **[M05–M09](#m05)** · Compact mode, long names and focus
- **[M10–M12](#m10)** · Outside release and full screen
- **[M13–M16](#m13)** · Window switching, contrast, Retina and VoiceOver

## M01

**Widen the Files sidebar**

Drag the Files divider to the right. Release with 313 points on the left of the 1,092-point window.

![M01 · Widen the Files sidebar](M01.png)

Keep the Inspector at 360 points. Preserve the lead member and table scroll. The sidebar can grow to half the window where the archive still has room. Save the user-selected width independently of the current scale.

[Full resolution](M01.png) · [Chapter index](M.md)

## M02

**Collapse Files while holding the divider**

Starting at [M01](M.md#m01) drag left to minimum width, then beyond the midpoint to the window edge. Keep holding the pointer.

![M02 · Collapse Files while holding the divider](M02.png)

Reversing the same drag reopens Files. Releasing while collapsed keeps it hidden. Command-B restores the width at the start of the drag in [M01](M.md#m01). Keep the sidebar control beside the window buttons.

[Full resolution](M02.png) · [Chapter index](M.md)

## M03

**Change the Inspector width independently**

Drag the Inspector divider to the right with Files at its ordinary width. The Inspector shown here is 287 points wide.

![M03 · Change the Inspector width independently](M03.png)

Keep the left divider fixed. A held drag across the collapse threshold can be reversed. Releasing while hidden remembers the original expanded width. Command-I restores the Inspector with its previous tab.

[Full resolution](M03.png) · [Chapter index](M.md)

## M04

**Work with both side panes hidden**

Hide Files and the Inspector using Command-B and Command-I. Turn on the additional Kind and Ratio columns.

![M04 · Work with both side panes hidden](M04.png)

The list receives the available space. Retain the selected row, expanded folders and preferred pane widths. A full slide takes 0.25 seconds. Reversals continue from the current position. With Reduce Motion, show this layout immediately.

[Full resolution](M04.png) · [Chapter index](M.md)

## M05

**Compact window with both panes**

Narrow the window with Files and the Inspector open. Keep the selected image visible.

![M05 · Compact window with both panes](M05.png)

Clamp displayed widths without overwriting preferences. Aim for at least 280 points for the archive when possible, and two thirds of the available space at very small effective widths. Horizontal scrolling reaches remaining columns. Restore widths when the window grows.

[Full resolution](M05.png) · [Chapter index](M.md)

## M06

**Reach toolbar overflow from Search**

With Keyboard navigation enabled, focus Search in the compact layout. Tab to the overflow button and open it.

![M06 · Reach toolbar overflow from Search](M06.png)

Use arrow keys and Return to invoke a command. Escape restores the button. Tab reaches the archive list. Shift-Tab reverses this path while focus remains in that list, including after an arrow key.

[Full resolution](M06.png) · [Chapter index](M.md)

## M07

**Protect long names at low width**

Narrow Files below 100 points and select a long filename in the archive. Rest the pointer on its shortened label.

![M07 · Protect long names at low width](M07.png)

Omit decorative icons and counts first in Files. Keep the accessible name and full tooltip. Preserve disclosure arrows, the Inspector preview button and the final path component. Never resolve a row from its abbreviated label.

[Full resolution](M07.png) · [Chapter index](M.md)

## M08

**VoiceOver in the archive group**

Move the VoiceOver cursor into Archive and onto an image row. The double outline represents the accessibility cursor.

![M08 · VoiceOver in the archive group](M08.png)

Expose Files sidebar, Archive and Inspector as three groups. Archive contents owns keyboard focus and the visible rows. Announce the name and selection. Avoid interrupting with automatic preview status. Report the visible part of clipped rows only.

[Full resolution](M08.png) · [Chapter index](M.md)

## M09

**Full Keyboard Access in the Inspector**

With Keyboard navigation enabled, press Option-Command-Right Arrow from the central view, then Tab to Open Preview Window.

![M09 · Full Keyboard Access in the Inspector](M09.png)

Press Space to activate the focused button. After dismissal restore it. If the triggering control disappears, focus the Inspector group and continue Tab from there. VoiceOver can reach this action even when ordinary Tab skips it.

[Full resolution](M09.png) · [Chapter index](M.md)

## M10

**Hold a rectangle outside the window**

Open a 200-file test archive. Start in blank space to the right of the second name. Drag down beyond the lower window edge and hold.

![M10 · Hold a rectangle outside the window](M10.png)

Scroll only while pressed. Update the count against member identities, including selected rows above the viewport. Keep painting inside the list. Release outside the window to reach [M11](M.md#m11).

[Full resolution](M10.png) · [Chapter index](M.md)

## M11

**Stop selection on outside release**

Release the pointer below the window while the list is moving in [M10](M.md#m10). Leave it there for two seconds.

![M11 · Stop selection on outside release](M11.png)

Remove the rectangle immediately and stop autoscroll. Preserve the selection and stationary count. Repeat in reverse near the bottom of the archive and release above the window. Verify both directions with normal and reduced motion.

[Full resolution](M11.png) · [Chapter index](M.md)

## M12

**Use the document in full screen**

Choose View › Enter Full Screen or press Control-Command-F. The menu bar is hidden in this frame.

![M12 · Use the document in full screen](M12.png)

Keep document identity, first responder, scroll and selection. The toolbar overflow follows the same keyboard route as [M06](M.md#m06). Exit full screen to restore the prior window frame. Full-screen image browsing is a separate viewer action.

[Full resolution](M12.png) · [Chapter index](M.md)

## M13

**Switch between document windows**

Bring Field notes.zip to the front while Postcards.7z is still open. Keep the inactive window visible behind it.

![M13 · Switch between document windows](M13.png)

Each document keeps its own selection, focus and state. Disable inactive selection styling without losing it. Switching back restores the correct menu state. Opening an already represented archive brings its window forward. Closing one leaves the other running.

[Full resolution](M13.png) · [Chapter index](M.md)

## M14

**Increase contrast and reduce transparency**

Turn on Increase Contrast and Reduce Transparency while an archive is open. Retain the list focus.

![M14 · Increase contrast and reduce transparency](M14.png)

Resolve system colours for dividers, semantic text, controls and selection. Replace translucent materials when requested. Preserve state when appearance changes. The selected row, focus ring and verified status remain distinguishable without colour alone.

[Full resolution](M14.png) · [Chapter index](M.md)

## M15

**Reflow on a Retina display**

Restore a larger window on another display. Turn on Large List Icons. The viewport and glyphs are recalculated in logical points.

![M15 · Reflow on a Retina display](M15.png)

Increase row and icon size without enlarging the body font. Restore the unclamped pane widths and selection. Verify text, hit regions and divider alignment at both display scales. Validate frame cadence on real Retina and ProMotion hardware.

[Full resolution](M15.png) · [Chapter index](M.md)

## M16

**Keep multi-selection when moving assistive focus**

Move the VoiceOver cursor to an already selected row in a three-file range. Keep the entire range selected.

![M16 · Keep multi-selection when moving assistive focus](M16.png)

Focus Blue hour.png without reducing the operation to one file. Expose all three selected identities. Entering Files must not select or open a filesystem item merely because the VoiceOver cursor reached it.

[Full resolution](M16.png) · [Chapter index](M.md)

---

[L · Mac App Store, direct builds and Unpacker](L.md)  ·  [N · Application menus and document lifetime](N.md)  ·  [All chapters](README.md)
