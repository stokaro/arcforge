# macOS accessibility tree, placement and VoiceOver

These checks are part of #41. The
[keyboard-only workflow](../macos-keyboard-workflow/README.md) describes how the
package is built, the fixture and the display. The files here are the original
artifact files, copied without changes. The original #41 artifacts expire on 2026-12-25.

The original checks ran on packages of three product commits. The placement and alert sections identify their later replays.

| Product | Package | Change to the commit before it |
| --- | --- | --- |
| `3dd639c2` | [run 48736454305](https://github.com/stokaro/arcforge/actions/runs/48736454305), probe commit `eef67ee3` | |
| `a4601742` | [run 48747523996](https://github.com/stokaro/arcforge/actions/runs/48747523996), probe commit `5d37cfbe` | How the accessibility adapter reports a folder that a client opens or closes (#767) |
| `51262012` | [run 48755930903](https://github.com/stokaro/arcforge/actions/runs/48755930903), probe commit `3999e21f` | The width of four text areas in alerts and sheets (#769), and one unit test |

The checks on the earlier packages were not repeated. #767 changes only what the
adapter answers about an open or closed folder, and #769 only the width of text
areas.

| Check | Product | Run | macOS 26 | macOS 15 |
| --- | --- | --- | --- | --- |
| Accessibility tree, elements at their positions, placement | `51262012` | [48760114207](https://github.com/stokaro/arcforge/actions/runs/48760114207) | [26.7.2 (25G332)](macos-26-arm64/versions.txt), image 20261130.0538.1 | [15.8.2 (24H232)](macos-15-arm64/versions.txt), image 20261130.0572.1 |
| VoiceOver | `a4601742` | [48751145402](https://github.com/stokaro/arcforge/actions/runs/48751145402) | [26.7.2 (25G332)](macos-26-arm64/voiceover-versions.txt), image 20261130.0538.1 | [15.8.2 (24H232)](macos-15-arm64/voiceover-versions.txt), image 20261130.0572.1 |
| VO-Backslash, and the announcement of Load Full Preview | `a4601742` | [48747523996](https://github.com/stokaro/arcforge/actions/runs/48747523996) | [26.7.2 (25G332)](macos-26-arm64/disclosure-versions.txt), image 20261130.0538.1 | [15.8.3 (24H241)](macos-15-arm64/disclosure-versions.txt), image 20261207.0585.1 |
| Focus after a start and after Load Full Preview | `3dd639c2` | [48737997551](https://github.com/stokaro/arcforge/actions/runs/48737997551) | [26.7.3 (25G342)](macos-26-arm64/focus-versions.txt), image 20261207.0551.1 | [15.8.3 (24H241)](macos-15-arm64/focus-versions.txt), image 20261207.0585.1 |
| Keys in alerts with a list | `3dd639c2` | [48741048849](https://github.com/stokaro/arcforge/actions/runs/48741048849) | [26.7.3 (25G342)](macos-26-arm64/alert-versions.txt), image 20261207.0551.1 | [15.8.2 (24H232)](macos-15-arm64/alert-versions.txt), image 20261130.0572.1 |

All runners are ARM64 and show a 1600 × 1200 display at 1×.

## Accessibility tree

[check_macos_accessibility_tree.swift](../../scripts/check_macos_accessibility_tree.swift)
walks `AXChildren` from every window of the ArcForge process, with attached
sheets. It records each interactive element's role, subrole, name, value,
actions and frame. An element is a finding when it has no name, or when it has
neither an operating action nor a settable value. The parts of AppKit's scroll
bars have only a role description, as in every AppKit window, and are not
counted. The keyboard replay runs the audit in 14 states. No walk was
truncated.

| State | Nodes (26 / 15) | Findings (26 / 15) | Focused element | Files |
| --- | --- | --- | --- | --- |
| Archive window | 78 / 78 | 0 / 0 | AXOutline "Archive contents" | [26](macos-26-arm64/ax-workspace-opened.json) [15](macos-15-arm64/ax-workspace-opened.json) |
| Archive window, Information page | 86 / 86 | 1 / 1 | AXRow "Downloads" | [26](macos-26-arm64/ax-workspace-information.json) [15](macos-15-arm64/ax-workspace-information.json) |
| Archive window, staged rename | 93 / 93 | 1 / 1 | AXRow "Notes renamed.txt, Renamed from Notes.txt" | [26](macos-26-arm64/ax-workspace-staged-rename.json) [15](macos-15-arm64/ax-workspace-staged-rename.json) |
| ArcForge Settings | 107 / 107 | 1 / 1 | AXWindow "ArcForge Settings" | [26](macos-26-arm64/ax-settings.json) [15](macos-15-arm64/ax-settings.json) |
| Unsaved changes alert | 98 / 99 | 1 / 1 | AXSheet "alert" | [26](macos-26-arm64/ax-unsaved-changes-alert.json) [15](macos-15-arm64/ax-unsaved-changes-alert.json) |
| Save As panel | 104 / 103 | 1 / 1 | AXTextField "Save As:" | [26](macos-26-arm64/ax-save-as-panel.json) [15](macos-15-arm64/ax-save-as-panel.json) |
| Extract Archive sheet | 94 / 94 | 0 / 0 | AXTextField "Folder name" | [26](macos-26-arm64/ax-extraction-options.json) [15](macos-15-arm64/ax-extraction-options.json) |
| Extraction review alert | 83 / 84 | 0 / 0 | AXSheet "alert" | [26](macos-26-arm64/ax-extraction-review.json) [15](macos-15-arm64/ax-extraction-review.json) |
| Extraction report alert | 84 / 85 | 0 / 0 | AXSheet "alert" | [26](macos-26-arm64/ax-extraction-report.json) [15](macos-15-arm64/ax-extraction-report.json) |
| Command Availability alert | 104 / 105 | 0 / 0 | AXButton "Done" | [26](macos-26-arm64/ax-command-availability.json) [15](macos-15-arm64/ax-command-availability.json) |
| Filename review sheet | 110 / 110 | 0 / 0 | AXPopUpButton "Encoding" | [26](macos-26-arm64/ax-filename-review.json) [15](macos-15-arm64/ax-filename-review.json) |
| New Archive panel | 91 / 90 | 0 / 0 | AXTextField "Save As:" | [26](macos-26-arm64/ax-new-archive-save-panel.json) [15](macos-15-arm64/ax-new-archive-save-panel.json) |
| Archive password sheet | 89 / 90 | 0 / 0 | AXTextField "Password" | [26](macos-26-arm64/ax-new-archive-password.json) [15](macos-15-arm64/ax-new-archive-password.json) |
| Extraction conflict sheet | 108 / 108 | 0 / 0 | AXTable "Existing items" | [26](macos-26-arm64/ax-extraction-conflicts.json) [15](macos-15-arm64/ax-extraction-conflicts.json) |

The findings are the same on both systems, and all are text of the Inspector.
On the Information page it is the number 1 beside Volumes, because the audit does
not take 0 or 1 for a name. With the staged rename selected it is an empty
`AXStaticText` with zero width, in the place of the empty line after the file's
final newline.

The table "Paths" and the text area "Selected path" of the filename review, the
table "Existing items" and the text area "Note" of the conflict sheet, and the
text area "Details" of the Command Availability alert have names. So do the
pop-up buttons of every window.

The report says for some attributes if they can be set. That comes from
`AXUIElementIsAttributeSettable`, which reads what the element declares. It
does not prove that a setter works. The setters that the checks use are named
below with their effect.

## Elements at their positions

[check_macos_overlay_placement.swift](../../scripts/check_macos_overlay_placement.swift)
asks `AXUIElementCopyElementAtPosition` for the element at the center of each
control. Each position must return that control, as VoiceOver and other tools
need it. The check covers the buttons, rows, disclosure buttons and column
headings of Files and the archive list, the Inspector, the dividers and the
AppKit controls over them. With the Information page open 35 of 35 positions
passed on macOS 26 and 35 of 35 on macOS 15, with the Overview page 34 of 34
and 34 of 34. [placement.json](macos-26-arm64/placement/placement.json)
([macOS 15](macos-15-arm64/placement/placement.json)) lists them.

The same file records what the disclosure attributes answer. `AXDisclosedRows`
of an open folder with 200 entries returns the rows that are in the tree, the
visible ones and a few around them. Rows that cannot open also declare
`AXDisclosing` as settable. A file in Finder does not.

## Placement

The page control of the Inspector, Search Files, the Refresh button and the path
bar are AppKit views over the drawn workspace (#714). The check reads their
frames in seven states: an ordinary window, full screen, after full screen,
during and after a live resize, and with the toolbar hidden and shown again. In
each state each control lies inside its pane and answers at its own center,
with one exception. In full screen on macOS 26 the position of the path bar
returns the text of the window's title. That is recorded as a note, not as a
failure.

| State | macOS 26 | macOS 15 |
| --- | --- | --- |
| Full screen | [frame](macos-26-arm64/placement/02-full-screen.png) | [frame](macos-15-arm64/placement/02-full-screen.png) |
| Live resize | [frame](macos-26-arm64/placement/04-live-resize.png) | [frame](macos-15-arm64/placement/04-live-resize.png) |
| Toolbar hidden | [frame](macos-26-arm64/placement/06-toolbar-hidden.png) | [frame](macos-15-arm64/placement/06-toolbar-hidden.png) |
| Search with an open folder | [frame](macos-26-arm64/placement/10-outline-search.png) | [frame](macos-15-arm64/placement/10-outline-search.png) |
| A folder with 200 entries, scrolled | [frame](macos-26-arm64/placement/21-long-folder-scrolled.png) | [frame](macos-15-arm64/placement/21-long-folder-scrolled.png) |

The check also follows Tab through the window, and Shift-Tab back. The order is
the same on both systems:

- Keyboard navigation off: archive list → Search Files → Files buttons → Files tree → divider → Inspector → divider → location bar → archive list.
- Keyboard navigation on: archive list → path bar → Search Files → Refresh → Files buttons → Files tree → divider → page control → Open Preview Window → Inspector → divider → location bar → archive list.

Setting `AXFocused` on a row while Search Files has the keyboard gives the
keyboard to the row. A selection of several rows that includes the row stays.
Otherwise the row becomes the selection.

The [December 16 replay](https://github.com/stokaro/arcforge/actions/runs/49685425272)
ran [the placement observer](../../scripts/check_macos_overlay_placement.swift)
at `0b455c950` on Free for ARM64 from `3fe946241` (macOS 15.8.3 and
26.7.3, 1600 × 1200 at 1×). Each report contains seven states and 28
in-pane frame checks. Search Files, Refresh, the path bar and the page control
kept that order in the accessibility tree. The observer operated all four in
each stable state and checked their positions during the drag. Both keyboard
cycles above also passed in reverse. The View menu had one enabled window
command in each mode. **Browse Images in Full Screen** stayed in the report
as a separate command.

The [single-container trial](https://github.com/stokaro/arcforge/actions/runs/49685876433)
used the same observer and a separate Free build at
[`13a61ed31`](https://github.com/stokaro/arcforge/commit/13a61ed3141bd8c84e8e699993e28973bd1aaef4).
The prototype put the seven controls in one view above the renderer and
passed clicks in the gaps through to the renderer. Compare `states` by
name in each pair of `placement.json` reports. All 56 control frames and
all 14 window child lists matched. Both layouts logged the frame warning
on macOS 15 and returned the title at the path bar’s center in full screen
on macOS 26. The path bar still navigated into Docs and back on both.
These runs measured accessibility data and actions. They did not record
speech. See the [placement decision](../../docs/architecture.md#macos-workspace-control-placement).

| Layout | macOS 15 | macOS 26 |
| --- | --- | --- |
| Current | [Report and frames](https://github.com/stokaro/arcforge/actions/runs/49685425272/artifacts/16948288591) | [Report and frames](https://github.com/stokaro/arcforge/actions/runs/49685425272/artifacts/16949545022) |
| Trial | [Report and frames](https://github.com/stokaro/arcforge/actions/runs/49685876433/artifacts/16948822470) | [Report and frames](https://github.com/stokaro/arcforge/actions/runs/49685876433/artifacts/16950275273) |

The placement artifacts expire December 23, 2026. Each run's workflow
records its build or package source, display setup and replay command.

## Focus after a start and in the Inspector

[probe_macos_start_focus.swift](../../scripts/probe_macos_start_focus.swift)
started ArcForge with an archive 48 times on macOS 26 and 18 times on macOS 15:
from the process, activated at once or after 5 seconds, and through Launch
Services. Every time the outline "Archive contents" had the focus, a click gave
it to the row, and Return opened the name field
([macOS 26](macos-26-arm64/start-focus.json), [macOS 15](macos-15-arm64/start-focus.json)).

The second part opens a file over the automatic preview limit and requests its
preview, whose button goes away (#762). After Space on Load Full Preview the
group "Inspector" had the focus 0.2 s later and during the next 3 s, and Tab
went on to the page field of the preview. A click on Load Full Preview, on
"Filename and archive metadata" or on an empty place of the Inspector gave the
same. Down does not move the archive list then. All values are the same on both
systems ([macOS 26](macos-26-arm64/preview-focus.json),
[macOS 15](macos-15-arm64/preview-focus.json)).

## Alerts with a list

The [packaged replay](https://github.com/stokaro/arcforge/actions/runs/49688941004)
used Free at `a68279fcf` and the [focus observer](../../scripts/probe_macos_start_focus.swift)
at `07226b5ca` on Apple silicon. Both hosted desktops ran in light mode at
1600 × 1200, 1×. The reports record the focused element after each key and
confirm what happened after the sheet closed.

| System | Tab from Details | Shift-Tab back | Both reviews |
| --- | --- | --- | --- |
| macOS 15.8.3 | [Choose Destination](macos-15-arm64/review-keys/01-destination.png) | [Details](macos-15-arm64/review-keys/02-details.png) | [4 cases](macos-15-arm64/review-keys/review-keys.json) |
| macOS 26.7.3 | [Choose Destination](macos-26-arm64/review-keys/01-destination.png) | [Details](macos-26-arm64/review-keys/02-details.png) | [4 cases](macos-26-arm64/review-keys/review-keys.json) |

With Keyboard navigation off, **Details** starts with focus. One Return
opens the Save panel for **New Archive** or extracts the expected bytes of
`notes.txt` for **Extract with Metadata**. With navigation on, Tab moves from
the text to the primary button. Shift-Tab returns to the text, then to
**Cancel**. Another Tab reaches the text again and one Return confirms.
The images show the same New Archive sheet before and after the return to
the text. The button keeps its blue fill as the default. Its focus ring
disappears. The reports include the AX role and name at each stop for both
New Archive and extraction. The full-screen captures include the system
menu bar and Dock around a 1280 × 800 window. File times and the clock
vary. The short dashes on the dimmed toolbar on macOS 26 are visible in
the original frames.

Separate AppKit tests use hidden windows to check **Cancel** for a destructive
review, **OK** for a multipage report and **Cancel** for expanded details.

To repeat on a disposable GitHub-hosted Mac, use
[the replay workflow](https://github.com/stokaro/arcforge/blob/07226b5ca2c4fcf95dd5aad2ef0e7a5c515ea04c/.github/workflows/macos-review-keys-853.yml)
with `FOCUS_PART=review-keys`. It builds the app from the recorded product
commit and makes a five-entry ZIP with synthetic text. The replay changes
the runner's Keyboard navigation setting.

### Before the fix

The earlier Command Availability alert and New Archive contents review used
a read-only text area labeled “Details.” The probe sent keys to both alerts and
to a plain `NSAlert` with the same text area in its own process
([macOS 26](macos-26-arm64/alert-keys.json), [macOS 15](macos-15-arm64/alert-keys.json)).
All three behaved the same way.

| Focus | Key | macOS 26 | macOS 15 |
| --- | --- | --- | --- |
| Details | Tab | stays on Details | goes on and comes round |
| Details | Shift-Tab | goes to the last button | goes to the last button |
| Details | Return | the focus goes to the alert, a second Return closes it | the same |
| Details or a button | Escape | closes only an alert with Cancel | the same |
| A button | Return | closes the alert | the same |

[The baseline with the current commands](https://github.com/stokaro/arcforge/actions/runs/49677149907)
reproduced the second Return on both systems (#765). The current Settings
window no longer has Command Availability. The new replay covers extraction
and New Archive.

## VoiceOver

[check_macos_voiceover_row.swift](../../scripts/check_macos_voiceover_row.swift)
starts VoiceOver on the runner, opens an archive with `Docs/Readme.txt`,
`Guide.txt` and `Notes.txt`, and sends VoiceOver keys and plain keys.
`npx @guidepup/setup@0.30.0 setup --ci` turns on VoiceOver's AppleScript
control first. After each key the check records the phrases and their time, the
VoiceOver cursor, the focused element and the selection
([macOS 26](macos-26-arm64/voiceover.json), [macOS 15](macos-15-arm64/voiceover.json)).
The phrases come from `content of last phrase`, which one `osascript` process
reads without a break. They are the text that VoiceOver started to speak.

| Action | Phrases on both systems |
| --- | --- |
| Down to a file | "Guide.txt outline row" |
| Up to a closed and to an open folder | "Docs collapsed outline row", "Docs expanded. 1 item enclosed. outline row" |
| Right and Left on the folder | "4 visible rows · 3 archive entries", "3 visible rows · 3 archive entries" |
| Cursor on Search Files | "Search Files search text field" |
| Cursor on the page control | "Information selected radio button, 2 of 3" |
| Cursor on the checksum pop-up button | "CRC32 Checksum algorithm pop up button" |
| Its menu, then SHA-256 chosen | "menu (2 items)", "✓ CRC32", "SHA-256", and on the button "SHA-256 Checksum algorithm pop up button" |
| Cursor on the filename check box | "Override this entry's filename interpretation unchecked checkbox" |
| Filename review that it opens | "Only Guide.txt Scope pop up button", "Automatic Encoding pop up button" |
| Encoding pop-up button after Apply | "UTF-8 Filename encoding pop up button" |
| Its menu, Down, Escape | "menu (13 items)", "Automatic (use filename evidence)", and the button again |
| Load Full Preview | "Load Full Preview button", then "Previewed 31457280 bytes · CRC32 verified" |
| Command-W in the archive list | "Archive closed." |

The check also covers these points:

- The first entry of the VoiceOver cursor into the window changes nothing in
  Files, opens no folder and opens no other window (#746). In the archive list
  the selection follows the cursor, as in a native outline.
- The cursor enters the list in each of its views, goes from item to item and
  leaves it again. The keyboard is on the item under the cursor, so the next
  plain arrow key goes on from there. The same holds when the cursor goes
  straight to the list while Search Files or an AppKit button has the keyboard
  (#761). The text in Search Files stays.
- A selection of several rows stays when the cursor moves through it.
- Tab, Shift-Tab and Command-Option-Right leave the path bar.
- After Load Full Preview the focus is on the group "Inspector" (#762).

### Choosing a filename encoding

The [earlier replay](https://github.com/stokaro/arcforge/actions/runs/49687297481)
at `3fe946241` opened a 13-item pop-up menu. On both systems VoiceOver
reported “UTF-8 dimmed.” Return left **Automatic** selected, even though
the keyboard had reached **UTF-8**. Toolbar command validation had disabled
the form's choices. The form now controls which of its options are available.

The [replay after the fix](https://github.com/stokaro/arcforge/actions/runs/49693347222)
used the packaged Free edition at `9c6a92403`. Both runs used hosted Apple
silicon Macs with light appearance, 1600 × 1200 at 1×. The images show the
whole desktop, including the sheet or Inspector.

| System | Review before Apply | Inspector after Apply | VoiceOver before and after the fix |
| --- | --- | --- | --- |
| macOS 15.8.3 | [Encoding](macos-15-arm64/encoding/01-review.png) | [Filename encoding](macos-15-arm64/encoding/02-inspector.png) | [Phrases and values](macos-15-arm64/encoding/voiceover.json) |
| macOS 26.7.3 | [Encoding](macos-26-arm64/encoding/01-review.png) | [Filename encoding](macos-26-arm64/encoding/02-inspector.png) | [Phrases and values](macos-26-arm64/encoding/voiceover.json) |

To repeat, use the [VoiceOver observer](../../scripts/check_macos_voiceover_row.swift)
with the three entries listed above. In **Overview** for `Guide.txt`, open **Filename and
archive metadata**, turn on the override and open **Encoding** with VO-Space.
Press Down to UTF-8 and Return. Check the value in the sheet, press Return
to apply, then check **Filename encoding** in the Inspector. Both controls
reported UTF-8, and VoiceOver spoke the new value at both stops. Each JSON
file preserves the relevant values and phrases from `pop_up_buttons` and
the total problem count from each run. The observer records the start of
each phrase and cannot establish whether the user hears it to the end.

The [AppKit tests](../../crates/platform-macos/tests/form_window/popups.rs)
also open the extraction and conflict forms, update their menus and check
the individual choices. The placeholder stays disabled. These two forms
were tested without VoiceOver.

### Opening a folder with VO-Backslash

[probe_macos_disclosure.swift](../../scripts/probe_macos_disclosure.swift) starts
ArcForge twice and presses VO-Backslash twice on Docs in the archive list and
twice on Downloads in Files
([macOS 26](macos-26-arm64/disclosure.json), [macOS 15](macos-15-arm64/disclosure.json)).
Each of the 16 presses gave one `AXRowExpanded` or one `AXRowCollapsed`, and the
folder kept the new state.

Before `a4601742` each of 16 such presses opened and closed the folder within
about 60 ms (#767). VoiceOver sets `AXDisclosing` and reads it back at once. When
the old value comes back it calls the setter a second time. The adapter now
reports the requested state for up to one second, until the application's tree
confirms it.

VoiceOver says "row 1 expanded", "row 1 collapsed" or "collapsing Docs" after
the key. In 2 of the 16 presses, both opening Docs, the check read only
"4 visible rows · 3 archive entries", the status that ArcForge announces at the
same time.

### Load Full Preview

[probe_macos_preview_announcement.swift](../../scripts/probe_macos_preview_announcement.swift)
records the notifications of ArcForge and the phrases on one clock
([macOS 26](macos-26-arm64/preview-announcement.json), [macOS 15](macos-15-arm64/preview-announcement.json)).
In four requests per system, two with VO-Space and two with Space, ArcForge
posted "Reading and checking preview…", the focus change to "Inspector" and
"Previewed 31457280 bytes · CRC32 verified", in this order. VoiceOver said the
result every time. In two requests it said "Inspector group" about 0.2 s after
the start of the result.

The [High- and Low-verbosity captures](captions-macos-26-arm64/README.md)
record the actual caption panel on macOS 26. They include the checksum menu,
three full preview activations at each verbosity setting, and the Window Spots
rotor.

### What the phrases do not prove

- The check reads text, not sound. A phrase that the next one cuts off is in the
  list too, so a person must confirm that the result of Load Full Preview is
  heard to its end.
- The runners use VoiceOver's default voice, rate and verbosity. Braille
  displays and VoiceOver gestures were not tested.
- System Integrity Protection is off on the hosted runners.
- The check records "Archive closed." and does not judge it.
