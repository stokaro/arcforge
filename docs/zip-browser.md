# ZIP browsing, extraction, and staged editing

ArcForge supports ZIP/ZIP64 browsing, reviewed filename interpretation, opt-in remembered choices, bounded previews, and extraction into a new or an existing folder. Single-disk ZIP and ZIP64 also support staged rename, moving between folders, deletion, archive comments and explicit UTF-8 filename conversion with Undo, Redo, Save and Save As. The [M1 epic](https://github.com/stokaro/arcforge/issues/1) and [filename-policy issue](https://github.com/stokaro/arcforge/issues/7) track the remaining work.

## Desktop use

### Windows workspace

Use the caption to search this archive. Files has its own search. At narrow widths the list takes priority over Files, and very narrow windows show the extraction plan on its own. Preview, Info and Hex share the selection. A staged edit adds an Undo and Save strip above the footer. Review deletions lists the removed source entries until the change is undone or saved.

The Windows Extract split button opens a draft in the Inspector. The current folder or filtered results and the whole archive are distinct scopes. The draft can start at the archive parent, at a preset destination or at a folder chosen in Files. Nested archives may need a picker. Browse keeps the layout choices. For **Extract results**, the proposed placement comes from the matching archive entries after filtering, even if some other rows are selected. An explicit placement overrides the proposal. Create a subfolder controls the wrapper, while Keep folder structure controls paths inside the output. The sample shows up to three complete paths. **Show all** wraps small sets and gives larger lists a horizontal scrollbar so you can read the end of long paths. Expand More options to review existing files, folders, metadata and the download mark. **Output limits** shows the disk reserve and the maximum path depth and length. If the preset or Settings leaves out the download mark, the warning remains visible in the short form. In Settings under Extracting, **Show more options when extracting** starts each new review expanded. The default is off. Switching between forms in a review leaves the preference alone. Opening a draft, changing the destination or pressing Escape does not start a write.

Under **More options**, choose **Filters…** to narrow just this extraction. Pick a saved filter or choose Custom and enter name patterns. For example, include `*.png` and exclude `First light.png`. The Inspector recalculates the count and size without changing which rows are selected. **Back** and Escape discard the draft filter. **Apply** returns to the preview, where the short form also shows the rule. Clear both custom fields and apply to remove it. Any preset filter still applies. Confirmation uses the exact entries from the checked plan.

A changed selection invalidates a selected draft. A new search invalidates a results draft. Recheck the intended scope before continuing. Disappearing collisions still require an explicit write decision. The writer validates the source and destination again. Activity and the final report describe the actual operation. See the [live evidence](../screenshots/windows-workspace/README.md).

Run `cargo run --locked -p arcforge -- archive.zip`, choose a file through native **Open** (`Ctrl+O` / `Cmd+O`), drop one archive into the workspace, or, on macOS, open it from Finder or the Dock ([below](#opening-files-from-the-system)). The normal Open flow is a system file panel parented to the application window. **Open by Path** remains a deliberate advanced fallback. Native panel selections, startup paths and dropped paths retain OS path bytes independently of display text. Cancelling the picker leaves the current document, selection and preview intact; stale results after another open/close are discarded.

Dropping one recognized archive while an editable archive is open asks whether to **Open Archive** in this window or **Add to Archive** as a file in the open folder. Open uses the usual save prompt for staged edits. Add uses the input review before staging anything. **Cancel** or Escape leaves the current document open. On macOS the drop instruction ends with the first question. Canceling the save prompt preserves the edits and any newer status message. Dropping a folder, a regular file, or several items keeps the normal input review.

Filesystem path labels use native separators: Windows shows `C:\Downloads\Projects` and preserves the two leading backslashes of UNC paths. Controls and bidirectional overrides stay escaped; invalid Unix bytes appear as `\xNN` and unpaired Windows UTF-16 units as `\u{NNNN}`. Unix literal backslashes remain escaped. Titles, recents, Favorites, extraction destinations/progress/results and save results share this display policy; archive member names keep their existing escaping. **Copy destination** copies a Unicode path verbatim, or an escaped label when the native path cannot be represented by a text clipboard. These labels never become filesystem-operation inputs. Existing core error payloads store paths as Unicode strings, so those diagnostics retain their current non-Unicode fidelity limit.

On Linux, native Open, Save As, and extraction-parent panels use the desktop FileChooser portal. When its request fails, the bundled GTK helper presents the chooser and attaches it to ArcForge when the compositor supports the parent handle. If both routes fail, the workspace reports the error and retains the current document and selection. Development builds without the helper can still use the standard picker. Startup paths and the headless CLI work independently of the chooser. [Linux runtime prerequisites](development.md#linux-native-file-panels-at-runtime)

The Linux window backend delivers disk drops on X11. winit 0.30 has no Wayland drop, and Mutter sends a client's drags only to the data device it created last, which is the clipboard's. So under Wayland the clipboard's data device takes a drag that offers a file list (`text/uri-list`) as a copy, for the archive window only, and the files go through the same review as on X11 ([clipboard inventory](reference/smithay-clipboard.md), [ArcForge #55](https://github.com/stokaro/arcforge/issues/55)).

The workspace follows ArcForge's [design reference](reference/betterzip-6.md), with macOS the primary visual target: the Files sidebar on the left, central archive contents, and Info/Preview on the right. Open visual and native-integration gaps are recorded there; the broad arrangement is not a claim that the design work is complete. Duplicate central-directory records stay separate. Search is case-insensitive substring matching over decoded names; outline ancestors remain visible. Prepared rows are virtualized. In Outline, a narrow Name column reduces the indentation step to keep short names readable. The step uses the full tree depth, so expanding, scrolling or filtering the list leaves each level aligned. Selection supports modifiers, ranges, and Select All. For a single pointer click, you can release the selection keys as soon as the mouse button is up. The inspector exposes sizes, method, CRC, filename evidence, diagnostics, and original bytes. Read-only cancellation invalidates the request; extraction cancellation keeps its ticket until the terminal report is received. Close waits for an active file operation; with staged edits it asks Save, Don't Save or Cancel in a native alert. On macOS a request to quit from outside ArcForge, such as Quit in the Dock, logging out or another app's quit request, brings the window forward and closes it the same way, with the same questions; AppKit would otherwise end the process at once. While the document has unsaved changes (staged edits or a typed comment that is not yet staged), macOS shows the dot in the close button and "Edited" under the document name in the title bar, as document apps do; Windows and Linux put `*` before the window title.

Choose a mode from **View** or use **Command/Ctrl+1–5**. **List** (1) shows complete archive paths. **Outline** (2) shows an expandable tree. **Columns** (3) keeps the parent folders beside the current folder. **Icons** (4) shows a grid of the current folder, with a small picture in place of the type icon for an image that needs no password and is not larger than 16 MiB. **Flat List** (5) lists files by basename and can show their paths in a separate column. Search in Columns uses the full-path list for results.

Use Up and Down to move the selection. In Outline, Right expands a folder or selects its first child. Left collapses an open folder or selects the parent. Columns can move between parent and child lists, and the icon grid follows the direction of the arrow.

An item whose row disappears leaves the selection, so Delete, Extract and the
other commands never act on something the list does not show as selected. This
applies to a search, a change of view or folder, and to a folder that closes
over the item. After a folder closes, the arrow keys go on from its row, and a
screen reader follows them there. The folder is not selected, because Delete
would then stage everything in it, and opening it again does not bring the old
selection back. An AppKit outline view (measured on macOS 27.2) also drops the
hidden item, selects nothing in its place and restores nothing. Finder's list
view does the same on macOS 15.8 and 26.7. ArcForge differs from the AppKit
view in one point: Down there starts at the first row of the outline. File
Explorer's tree selects the folder instead.

**View > Appearance** chooses **System**, **Light** or **Dark** ("Use system setting" on Windows, "Follow System Style" on Linux, as Windows Terminal and GNOME apps label it). System is the default and follows the system as it changes: macOS and Windows tell the window, and on Linux ArcForge reads `color-scheme` from the desktop's Settings portal (`org.freedesktop.appearance`) and watches it. A chosen appearance also sets the native window's: on macOS the title bar, toolbar, menus and sheets, on Windows the title bar, the context menus and ArcForge's own dialogs (Windows 10 version 1903 and later). On Linux the unsaved-changes alert follows it through zenity's environment; the Windows task dialog stays light, because Windows has no dark task dialog. The choice is saved in `settings.json` in ArcForge's folder of the user configuration directory (`~/Library/Application Support/ArcForge` on macOS, `%APPDATA%\ArcForge` on Windows, `$XDG_CONFIG_HOME/ArcForge` on Linux). Setting `ARCFORGE_PORTABLE_HOME` to an absolute directory keeps the same bounded file there and never falls back to the user profile if the value is invalid. ArcForge replaces a supported settings file in one rename and preserves unknown keys. It reads the choices it understands from a newer schema and leaves the file byte for byte as it was. The status bar and Settings say that changes last until you quit. ArcForge leaves an unreadable file as it is and reports it in the status bar. Both appearances meet WCAG AA contrast: 4.5:1 for text and 3:1 for the staged-change markers.

On Windows, restart ArcForge after changing **Accessibility > Text size**.
This setting enlarges the text independently of the display scale and app
zoom. When Search needs more height, it moves below the toolbar. Narrow
Files panes keep folder names and expansion arrows visible ahead of counts.

ArcForge opens the way it was left. The same file keeps whether Favorites and the Inspector are shown, their preferred logical widths, the ordered custom Favorites and their display-only labels, whichever command changed them (#212), and the archive view; the next archive, and a reverted one, opens in that view (#213). The current window always clamps the preferred widths so primary archive actions remain reachable, without replacing the saved preference at a narrow width or different display scale. On macOS AppKit keeps the window's size and place, and the toolbar's layout, label mode and visibility; **View > Customize Toolbar…** and the toolbar's context menu change them, and **View > Hide Toolbar** (Option-Command-T) hides it (#211, #214). **Find** brings back a hidden toolbar, and a search field removed by customization, since macOS has no other search field; the field stays in the toolbar afterwards. On Windows and Linux the settings file keeps the size of the normal window, in points at the default zoom, and whether it was maximized. An oversized window is reduced to fit when it opens or when the monitor size or native display scale changes (#214, #822). On Windows and X11 the window counts with its frame, and the space is what the taskbar and the panels leave free, so the status bar stays visible on a small display. A new window is also moved into that space (#974). Wayland does not tell a program about panels: there, a window as high as the monitor gets 90% of it. After a change the new monitor and scale must remain steady for 300 ms. On Windows this wait starts after the frame drag ends, including with a standard title bar. Linux uses the steady monitor and scale alone. On Windows a window that takes another monitor's scale goes to the place and size that Windows suggests, so it stays on that monitor and changes scale once per move (#683). The window manager places it so the app does not restore a position on a disconnected display.

Choose **Filename Encoding…** from the archive menu or press **Command/Ctrl+Shift+E**. A count and a direct review action appear when the archive does not say the encoding of some names. On macOS, the review opens as an AppKit sheet attached to the archive window. The review appears in the workspace on other platforms. Select the entire archive, selected files/folders, or one entry; examine full previous/proposed paths, decoding state, header-qualified evidence and portable destination collisions. Normal fallback leaves declared Unicode intact. Recovery deliberately decodes original bytes despite declarations; a concrete header-qualified candidate can resolve conflicts. **Apply** accepts a verified preview. Use **Return** in the macOS sheet or **Ctrl+Enter** in the workspace review. **Cancel** or **Escape** leaves the document and archive unchanged. **Reset** proposes Automatic: an archive reset clears entry overrides, and a scoped reset makes only that scope Automatic independently of the archive fallback.

Reinterpretation retains entry IDs, source evidence and staged edits. It rebuilds folders/search state on the worker and never dirties the archive. Open in Default App and conversion route unresolved affected entries to the same review before producing paths, and Extract [uses the names as they are shown](#names-in-an-unknown-encoding); explicitly choosing CP437 accepts a provisional CP437 interpretation. Listing, whole-archive Test and safe ID-addressed previews remain usable without that decision. Invalid names and conflicts need a valid resolution; Apply cannot bypass path/collision checks. Automatic reset may restore unresolved browsing, but placement still requires resolution.

**Remember for this archive** is opt-in. The workspace shows when remembered choices are active and offers Forget. Matching uses verified provider/format, metadata revision and entry count, including local-header evidence, without storing source paths, passwords or payloads. Encrypted archives remain session-only, and so do archives opened from inside an encrypted one. Reading, remembering, resetting and forgetting are non-dirty operations. The [profile contract](filename-profiles.md) documents rename/copy behavior, retention, atomic storage, corrupt-store diagnostics and explicit CLI loading.

The **Files** sidebar lists folders and the files whose extension belongs to
a format ArcForge opens: ZIP, RAR and the compressed single files such as
`.gz`, `.xz` and `.zst`. The format support records name the extensions, and
a planned format such as 7-Zip or TAR is not listed until it opens. A ZIP
inside another file type, such as a DOCX, is not listed either. Opening
still goes by the file's content. Scrolling to the end of
a partial folder listing loads more entries in the background. The listing
is bounded to 4,096 entries per folder and may stop earlier on slow storage.
When a folder changes on disk or is refreshed, its rows stay in place until
the new listing arrives.
Hover over a folder to see whether its listing is incomplete, or how many
archives it holds. Any other file opens through **Open**. On macOS, AppKit provides **Search Files**
and the **Refresh Folder** button. Search Files filters the sidebar.
As the sidebar narrows, the placeholder shortens to **Search** and then
leaves just the magnifying glass. The tooltip and VoiceOver still identify
the field as **Search Files**. Resizing keeps the query and keyboard focus.
The directory scan starts its time budget after the folder opens and its
first read returns, so time spent answering a system access prompt does
not exhaust the budget.

Right-click a Files row, or Control-click it on macOS, for actions on that
folder or archive. Reveal shows the item in the system file manager. Folder
actions expand or collapse the folder, refresh its listing, pin it to the
sidebar as a top-level location, and toggle the archive counts. **Unpin Folder**
removes the saved location from the sidebar. An archive can be opened from its
menu. For the archive already open, **Show Archive Info** clears the file
selection. Its rename and Trash actions follow the same save and cancellation
flow as the toolbar commands. On macOS, the path hint in Files stays hidden
while the menu or a confirmation is open. Move the pointer after dismissal
to see the hint again.

### Sort and configure the archive list

In **List** (Command/Ctrl+1), the **Name** column shows each path from
the archive root, including the file name. For example, two entries
can appear as `Projects/September/Report.txt` and
`Projects/October/Report.txt`. Auto sizing uses these paths. When one
exceeds the available width, the cell shortens the parent path and
the row tooltip shows the full path. In **Outline**, the tree shows
the folder hierarchy and each row shows its own name. A folder's
directory record shares the folder's row, also when the format names
the folder without a trailing slash, as RAR does.

Click a column heading to sort. Click it again to reverse the order. From
the keyboard, choose a column, **Archive Order**, **Ascending** or
**Descending** in **View > Sort By**. Turn on
**Folders First** from **View** or the column header menu to put folders
ahead of files in either direction. Outline applies the split among siblings
at each level, keeping every folder with its children. Columns applies it
within each folder pane.

On macOS, **View > Sort By** lists all 14 fields, including columns
hidden in the document. Sorting leaves column visibility unchanged.
**CRC-32** uses recorded values without starting a checksum job.
**Archive Order** clears the sort key and disables both directions.

Right-click a heading to choose visible columns or toggle **Auto Size
Columns**; **View > Columns** offers the same choices from the keyboard.
On Windows and Linux that submenu is **View > Visible Columns** (**Visible
columns** in Windows capitalization), because **Columns** there is already
the view. GNOME Files uses this name for the same choice. File Explorer's
**Choose details…** opens a dialog, so its name does not fit a submenu of
check marks (#708). Every menu title is in title case on macOS and Linux,
as the platforms' guidelines ask, and in sentence case on Windows.
The archive list is one Tab stop, as a native list or outline view is: Tab
moves into it after the location bar and out of it to the next control,
and the arrow keys move the selection inside it (#703). The rows, the
column headings, the folder disclosure triangles and the path bar below
the list are not Tab stops. A screen reader can still focus a heading;
**Shift+F10** or the **Menu** key then opens its menu, and Escape returns
focus to the heading. The file selection stays in place. Drag a heading's right
divider to set a manual width and switch off auto sizing. ArcForge remembers the manual widths when auto sizing is
turned back on. Drag a heading itself to move its column, with a line that
shows where it goes, or choose **Move Left** or **Move Right** in the
heading's menu. Escape puts a dragged heading back. **Settings > Columns**
has the same choices as a list, with **Move Up** and **Move Down**, for the
keyboard. **Name** always stays visible and is the first column. Auto sizing samples the
filtered list and holds widths steady while you scroll.
On Windows and Linux, Outline and Flat List with the standard columns let
metadata columns use less space when the pane narrows. Name keeps at least
its usual width. When auto sizing measures every row and none has a date,
the standard metadata columns fit their headings, sort arrows and values.
Name gets the extra space.
If the columns still overflow, scroll sideways to reach them.

**Size** shows the entry's uncompressed bytes, or the sum for an Outline
folder. **Packed** shows the stored compressed bytes. **Total Size** adds
conventionally named AppleDouble metadata stored under `__MACOSX/`.
ArcForge reads those sizes from the archive directory.

The folders and archives in the Files sidebar are one Tab stop too, a tree as
in File Explorer's navigation pane or an AppKit sidebar (#707). Up, Down, Home
and End move in it. Right opens a folder or moves to its first item, Left
closes it or moves to its parent, and Return opens an archive or opens and
closes a folder. Moving onto a folder only selects it: ArcForge reads a
folder when it is opened, so passing over Desktop or Documents on macOS asks
for no permission. Notices such as "No archives" are text.

Files has at most one selected item (#727). On macOS, entering the tree
or moving VoiceOver to a row leaves the selection and command target
unchanged. The next arrow key starts at that row. Return acts on that
occurrence even if the same path also appears under another pin. The archive that is
open in the window has a bolder name, also while another item is selected. A
screen reader reads "Open in this window" for it. **Unpin Folder**, **Rename
Pinned Folder** and the two Move commands under the tree change the selected
pinned folder. With an archive selected they are off, because its folder is not
the selected item. **Refresh Folder** then refreshes the folder that holds the
archive.

For assistive technology, the element that takes the keyboard is also the one
that holds the rows, in the archive list and in Files. It is named "Archive
contents" or "Files", and no second pane or list has that name. On macOS the
rows and controls are in three groups, "Files sidebar", "Archive" and
"Inspector". The VoiceOver cursor stops at each group and goes into it and out
of it as in any other group (#717). While nothing is selected, as after an
archive opens, a screen reader is on the list and not on the window (#728).
When a control of the Inspector goes away, as **Load Full Preview** does, the
Inspector gets the focus and Tab goes on from there. On macOS a screen reader
is also there after a click in the Inspector (#762).

A screen reader that follows the pointer or a finger finds the control that
shows at that point. The list and the tree report the area of their rows, not
of their pane, and a row that a scroll area cuts off reports only the part that
shows (#738). A reader that moves to one row of a larger selection gives that
row the keyboard, and all rows stay selected (#733). On an open folder,
VoiceOver says how many items are directly in it, also when most of them are
out of view (#739). The VoiceOver cursor goes into the list or the tree while
nothing is selected. In the archive list it selects the row it reaches, as in a
native list, and the list takes the keyboard (#746, #753). The list also takes
it when that row is selected already, and so does each other control that
VoiceOver gives the focus (#761). In Files the cursor selects and opens
nothing. The tooltip of a control is no element of its own, so
VoiceOver names the control and then says its help (#747). A preview that
starts with the selection is not announced on macOS, because its status took
the place of the file's name. A preview that you ask for is (#755). In the
Icons view each item is one element (#754). On macOS each pop-up button has the
name of the label beside it, also in Settings, in the filename review and in
the panel that saves an archive. The tables and the text areas of the sheets
have names too (#676).

On Windows and Linux, Tab passes over the headings of the menu bar, as over a
native menu bar. F10 and Alt with an access key reach them (#710). While a
heading has the keyboard, Left and Right move between the headings, not in the
archive list, and Down opens the menu (#721).

A key acts only with the modifiers it is meant for: Alt+F2 belongs to the
desktop on Linux and does not rename, Alt+Delete does not delete, and
Ctrl+Alt+S, which types a letter on some keyboard layouts, does not save (#729).
An extra Shift is ignored, because some layouts need it for a digit or a comma.

Escape and Return in **Search archive** on Windows and Linux move the keyboard
to the archive list, and Escape in **Search Files** moves it to the Files tree
(#728). The search text stays.

On macOS, Escape in the toolbar's search field clears the search and returns
the keyboard to the archive list. Tab reaches **Search Files** before the
Files tree, and Tab and Shift-Tab leave either search field for the
workspace (#711). With **Keyboard navigation** on in System Settings, Tab also
stops at **Refresh**, the path bar, the Inspector's page control and **Open
Preview Window**, each where it is in the window. With the setting off, Tab
passes over these controls, but VoiceOver can still put the keyboard on one.
Tab and Shift-Tab then go to the stop after or before it (#718). In Settings
and in the filename review, **Keyboard navigation** lets Tab reach each control
(#758).

On macOS, a narrow window has some of the toolbar's buttons in the menu of the
**»** button. With **Keyboard navigation** on, Tab in the toolbar's search
field goes to that button first, and from there to the archive list. Shift-Tab
goes back the same way while the keyboard is still on the list, also after an
arrow key. After the keyboard has been elsewhere, Shift-Tab in the list goes to
the stop before the list, as it does without the **»** button. The order is the
same in full screen (#781).

On macOS, **Share** beside Inspector opens the system picker for the whole
saved archive. Selecting a member leaves that choice unchanged. To send
one member, extract it first. Save pending edits before sharing. A nested
archive, a set of volumes or a recovery listing needs its own saved copy.
The app checks the original file again before opening the picker. Escape
dismisses it without choosing a service or changing the archive selection.
The separate **Share → ArcForge** extension takes files into a new archive.

On macOS, **View > Large List Icons** changes the archive list's icons and row
height while retaining the text size and the application's zoom commands.
The macOS path bar below the list follows a single selected item. It uses
small system labels and the same type icons as the file list. Icons come
from the background worker. While it looks up a type, a square system
symbol keeps the spacing stable. The archive, including each nested
archive, has its own file type. A folder always uses a folder icon.
No archive entry is treated as a path on disk. Click a
folder once to navigate to it, or click the archive name to go to its root.
The mouse's Back and Forward buttons follow the same folder history as the
navigation arrows.

On Windows, right-click **Back** or **Forward**, or focus the arrow and
press **Shift+F10**, to see folders visited in that direction. The nearest
visit comes first. Use the arrow keys and **Enter** to return to a visit,
or **Escape** to stay here. Returning to an earlier visit keeps the later
ones available through **Forward**. The list covers the current archive
level only. Use the regular Back and Forward commands to cross levels.
The menu stays hidden when names are encrypted or an enclosing layer
protects them.

On macOS, use Command-Down to open a selected folder and Command-Up
to go to its parent. Command-[ and Command-] revisit earlier and later
locations. Each visit remembers the keyboard row and scroll position
in the unfiltered view. Returning selects only the lead item if it
was selected and is still visible. A focus-only row stays unselected.
If the layout changed, ArcForge brings the surviving item into view.
Canceling a move leaves the current history step in place.

On macOS, the Inspector's first tab shows the preview below the selected
file's name. If ArcForge reads the file but cannot render its contents, the tab shows its system icon with a **View in Hex** link. The link
opens the **Hex** tab using the verified bytes already in memory. A file
over the 25 MiB desktop preview limit shows its size and the limit. Clicking a
blank area below the archive rows clears the selection and returns the
inspector to the archive overview. Clicking the open archive in Files also
clears the selection and shows the archive overview.

The **Information** tab shows the CRC32 recorded for the entry and offers
a copy control. It says **Not recorded** when the entry has no CRC32. The
preview and status line say **Data verified** when the provider checked
the data using the format's checksum. Plain-text CLI reports use the same
wording for verified data. The historical JSON field names stay compatible.
**View > Inspector** chooses **Overview**, **Information** or **Hex** from
the keyboard. On Windows and Linux, **View > Inspector tab** chooses
**File**, **Info** or **Hex**. Either item shows a hidden Inspector on that
page (#705). On macOS the page control, Search Files with its Refresh
button, and the path bar below the list are AppKit controls next to the
workspace view, so VoiceOver reaches them in the window's accessibility
tree.

### Select by rules

**Edit > Select by Filter…** chooses entries by name, path, kind, size and date, with exceptions, and lists every entry it takes before anything happens to them. From there they can be selected, extracted or staged for deletion. [Filters](filters.md) describes the rules, the patterns and the saved filters.

### Open a file in the default app

The built-in viewer shows an image at up to 2,048 pixels a side. It decodes
an image whole when the pixels take at most 96 MiB. A larger JPEG, PNG or
TIFF is reduced while it is decoded: the JPEG decoder builds a smaller
picture, and the rows, strips or tiles of a PNG or TIFF are averaged one by
one, so the full picture is never in memory. A PNG of 8000 × 6000 pixels
needed 67 MiB that way and 153 MiB whole, in the same time (release build,
macOS ARM64, largest resident size of a separate decoder process). Choosing
another entry stops the decoder. Other formats can only be decoded whole;
above the limit the preview names the picture's size, the memory it needs
and the limit, and the Hex tab keeps the bytes.

A single click selects a row and loads the built-in preview. Double-click a file in the archive to open it in the app associated with its file type. A plain archive, such as a `.zip` or `.7z` file, opens in the same window instead, and ArcForge asks about a file of another app that is an archive as well (see [Archives inside the archive](#archives-inside-the-archive)), unless a preferred editor is chosen for its extension. An encrypted file needs the archive's password. On macOS an explicit external open asks for approval before requesting that password. Choose **Preferred Editor** in a file's row menu to use a listed app for that filename extension in ArcForge. **System Default** clears the choice. **Open in Default App** can still open a file once with the system association. Double-click an Outline folder to enter it.

### Archives inside the archive

An archive stored in the open archive opens in the same window, as one
more level of its navigation (#54; the
[decision record](decisions/nested-archives.md) gives the evidence).
Double-click a plain archive, such as `inner.zip` or `data.tar.gz`, choose
**Go > Open** (Command-Down on macOS, Enter on Windows and Linux), or choose
**Open Archive** (**Open archive** on Windows) at the top of its row menu.
Any other file goes to the default app or the preferred editor, and its row
menu offers **Open as Archive** after Open With, for an archive under
another name or inside other content. A preferred editor chosen for an
archive's extension keeps the double-click too, and Open Archive moves
below Open in Default App. Go > Open does what a double-click does.

**Files that are an archive as well (#1057).** An Android app, a comic or a
disk image belongs to another app, and its contents are an archive that
ArcForge reads. A double-click on such a file asks "How do you want to open
“game.xapk”?" in the system's alert:

- **Open as Archive** shows its files in this window. Return chooses it
  except for protected files on macOS, where Return cancels.
- **Open in** the app, by its name, gives that app a temporary copy. When
  the system does not tell the name, the button is **Open in Default App**.
- **Cancel**, or Escape, opens nothing and leaves no copy.

ArcForge asks each time and remembers nothing. No app starts before the
answer. The contents determine whether the file is an archive. On macOS
the question omits a protected name and explains how the app could keep
the decrypted data. A protected file that opens only in its app still
requires permission to send that app a decrypted copy.

ArcForge looks at the contents where they are when the archive has the file
in one piece: a file without compression in a ZIP or a plain TAR, and most
files in a disc or disk image. It makes a temporary copy of such a file only
when an app gets it. Any other file has to be decoded first, so ArcForge
looks at the temporary copy that the app would get. A copy that needs more
memory than is available asks for it, as an extraction does, and then goes
on. When the temporary folder cannot keep the
[download mark](#downloaded-from-the-internet-mark) of a downloaded archive,
no app gets the file; an archive in it still opens in the window.

The choice between opening as an archive and using another app is skipped for

- plain archives: ZIP, 7z, RAR, TAR and its compressed forms, single
  compressed files such as `.gz` and `.xz`, LHA, ARJ, ARC, ACE, StuffIt,
  cabinets, WIM, `cpio`, `ar`, XAR and Apple Archive files, also with the names
  of ARJ and ACE volumes, such as `.a01` and `.c00`. They open in the window
- archives of games and programs that no other app opens: ASAR, `.vpk`, `.mpq`,
  `.rpa` and the RGSSAD files of RPG Maker. They open in the window
- types listed under **Not archives** in Settings, and types with a
  preferred editor. They open in their app
- old Office documents and other compound files, programs and libraries, and
  a single compressed file under another name, such as `.svgz`. ArcForge can
  list their parts, but they are not archives. They open in their app
- a file that no other app opens, or whose app is ArcForge. It opens in the
  window. ArcForge asks the system for the app before it makes a copy
- a partition or a volume of a disk image, a snapshot, or a track of a disc
  image. Nobody packed it as a file, so it opens in the window, where it is
- a file in an archive with staged changes. An archive inside opens from the
  saved file only, so the file goes to its app

Files that run code when they are opened, such as `.exe`, are not given to
another app, as before. The commands of the row menu say what they do and do
not ask.

The entry's content decides how it opens. For a [disk partition](disk-images.md),
ArcForge can inspect the selected range directly, including a supported
[file system](disk-images.md#file-systems-108) inside that partition. It makes a private copy
in its session folder for other entries or readers that need a separate file.
The copy runs on the worker with the open's progress in the status bar
and **Stop**; the parent stays on screen and holds still until the child
opens, as for any file operation. Back, Forward, the path bar, search, the
view and File > Open are dimmed until then. A file dropped on the window,
an archive chosen in the Files sidebar and any other open are refused with
"Wait for “inner.zip” to open, or request cancellation." Closing the
window stops the copy. Stop,
a failure or a parent that changed on disk leaves the parent as it was,
and the copy goes with the job. The copy reads the entry with the parent's
decoders, so it may take the memory the user agreed to for the parent.
The child's own open is a file's open: it takes only what the user agreed
to for the child, so a child that needs more than is available asks,
whatever the parent was given.

When a child cannot open, the message names the entry and its parent.
If no action is available, the workspace shows the reason inline.
[Unpacker](../screenshots/unpacker-free/README.md#inside-an-unencrypted-zip)
does this for an encrypted ZIP. **Extract Selected…** can still copy the
ZIP itself. When there is a choice, an alert offers the applicable actions.
These include **Open in Default App** for a file another application might
read and Open As for an archive inside other content. **Open Anyway**
can grant a decoder more memory to copy the entry from its parent or
open the child. The amount
goes with that document, so after a copy that needed it the parent's
extraction and Forward take it too without asking. An amount agreed for
the child goes with the child's level: Forward opens a new copy and asks
again. An empty entry, a folder and an entry the archive
cannot read are not opened, with the reason in the status bar. A password
the enclosing entry needs is asked first with the parent's prompt; a
child whose list of files is encrypted asks for its own, naming
“inner.rar” in “outer.zip”. The parent's password is tried first, as the
CLI does. A child's password is never remembered, since the store names
files; it goes when the level is left.

A child opens at its root. The title names the chain: on macOS the window
title is the child, `inner.zip`, and the subtitle under it says where it
is, "in outer.zip › docs"; Windows shows `inner.zip - outer.zip -
ArcForge` and Linux the same with em dashes. The macOS path control and
the path bar at the bottom of the window on Windows and Linux list the
outer levels first: the file, its folders, the inner archive and its
folders. A click on an outer component returns to that level and folder.

**Back** at the child's root, **Enclosing Folder** there and the path bar
return to the parent, in the folder that holds the entry, with the entry
selected and scrolled into view; the parent's selection, view, search,
inspector tab and the entry's preview are as they were; a preview not read
yet is read as for a selection. **Forward** then opens the child again,
from a new copy, in the folder it was left in, and down the chain when
several levels were left at once. Opening another folder of the parent
drops what was ahead. Two entries with the same name open their own
children: the window keeps the entry's ID, and Info shows which one it is
("2 of 2 named “dup.zip”") beside **Inside**, the nesting path.

Preview, Test, SHA-256, Extract and Export Listing work inside a child.
Test names the chain in its report. ZIP and ZIP64 children support staged
edits when they were copied as whole archives and the chain was opened
without decrypting an enclosing entry or its filename list. Other
children show the read-only reason in Info.

**Save** and **Save As** in an editable child ask for a new file in the
system Save panel. ArcForge writes and verifies the copy, then stages it
in the exact enclosing ZIP entry and returns to that entry. **Save** the
enclosing archive separately to publish the replacement. In a chain, repeat
that step once per level. Undo in the enclosing archive removes the staged
replacement while the separate child copy stays at the chosen path.
The input review tells you when pasted items cut from another ArcForge
window will be copied, with the original items kept in the source.

If the enclosing archive changed, or its format cannot accept the
replacement, the saved child remains at the chosen path and ArcForge
reports where it is. Canceling before publication retains the staged edits
in the current child. Save or revert them before navigating back. If a
close request starts a child save that stages the replacement, the window
stays open on the enclosing archive for that archive's own Save decision.

Commands for the enclosing file, including Move, Rename, Trash, Repair,
Rebuild Volumes and Forget Password, are unavailable inside a child.
**Open As…** there offers the other readings of the child: it opens the
same entry again and keeps the levels around it. It is off while the
enclosing archive has staged changes or has changed on disk. Open Archive needs a parent with no staged changes because opening
copies the entry from the saved file. Extraction proposes a folder named
after the child, beside the file.

Leaving a level releases its document, its private copy and its decrypted
temporary copies. What an archive inside an encrypted one holds was
decrypted to be read, whether its entry was encrypted in the parent or the
parent's list of files was, at every level below: a file opened from it in
another app is a decrypted copy, which keeps no name in its record and
goes when its level is left, and Quick Look is not offered for it.
Opening another file or closing the window releases every level. Forward
finds the entry by its ID in the parent: after a new reading of the
parent's filenames it opens the same entry under its new name. If the
file changes on disk while a child is open, reads inside the child fail
with "changed on disk" and leaving the child shows the parent as changed;
**Reopen** opens the file again, and Forward opens the chain again while
the file still holds each entry under the same ID and name, and, for one
of several entries with that name, as the same one of as many. Otherwise
Forward says "“inner.zip” is no longer in this archive." Saving a child
back into its parent is later #54 work.

### Open a file with another application

A file's row menu has **Open With** (**Open with** on Windows) below **Open in Default App**. It lists the applications the platform offers for the file's type, the default first, then a chooser for any other application:

| Platform | List | Default | Chooser |
| --- | --- | --- | --- |
| macOS 12 and later | Launch Services with system application icons. For names with no registered extension, it looks up an empty stand-in with the same basename. | marked "(default)", as in Finder | **Other…**: an Open panel of applications in /Applications |
| Windows | The shell's recommended handlers for the extension (`SHAssocEnumHandlers`) | first, unmarked, as in Explorer | **Choose another app**: Windows' own "How do you want to open this file?" |
| Linux | shared-mime-info's type for the name, then `mimeapps.list` defaults and associations and the desktop entries that claim the type or a type it is a kind of | marked "(default)" | **Other Application…**: the desktop's chooser through the OpenURI portal |

The list is looked up once per type on a thread of its own and kept for the session. ArcForge asks for it as soon as a single file is selected. A macOS or Windows menu cannot change once it is open, so it waits up to 300 ms for a list that is still being looked up and otherwise shows "Looking for Applications…"; the Linux menu, which ArcForge draws, fills in as the list arrives. On Linux the submenu slides in place of the menu with a row back at its top, as GTK 4 popover menus do. A list the platform cannot give, such as on macOS 11, shows its reason as a dimmed line; ArcForge never invents one. Without a session bus Linux leaves the chooser out.

The chosen application receives the same temporary copy as Open in Default App, with the same download mark (see [Downloaded-from-the-internet mark](#downloaded-from-the-internet-mark)). On Linux a listed application is started with `gio launch`, which needs GLib 2.72 or later. **Other Application…** opens the desktop's chooser in the archive window and waits for its result. Dismissing the chooser releases the temporary copy. **Stop** also cancels a pending Linux chooser. If the desktop may have opened the file, ArcForge keeps the copy and reports that it could not confirm the handoff.

### Save changes from another application

Save in the other application as usual. ArcForge waits for consecutive matching checks of the temporary copy before asking what to do. Large files can take several checks to fingerprint in the background. ArcForge then asks once for the settled version: **Do you want to update “notes.txt” in “Project.zip”?** A decrypted copy is named only by its archive: **Do you want to update a decrypted file in “locked.zip”?** Choose **Update** after the editor finishes saving. ArcForge verifies the approved bytes from the same file and stages them for the original entry, including after a staged rename or move. Changes to filesystem status before Update can pass when the file identity, size, modification time, and content digest match. ArcForge discards the staged copy if the editor changes the file during that read. Undo and Redo work as they do for other staged changes. Use Save or Save As to write the archive. After Save, the copy belongs to the saved archive, and the next change can update it in the same way. After Save As, the copy still belongs to the original archive, so the question offers **Keep…** instead.

**Not Now** keeps the copy and asks again after the next change. **Stop Watching** keeps the temporary copy and ends the watch. If the original document has closed, its source changed, the entry was renamed, deleted or replaced, or a different replacement is already staged, the question says that the archive cannot be updated and why. **Keep…** then writes a checked copy to a place you choose and leaves the editor file in place; neither the archive nor the edit is overwritten. The same applies to an entry inside a nested archive, which ArcForge opens read-only, and to a format ArcForge cannot rewrite. Temporary-copy recovery still applies when the archive or app closes.

A change that is still undecided, because it was answered with **Not Now** or not asked about yet, is asked about again before it could be lost. **Close Archive**, opening another archive and **New Archive** first ask **Do you want to update “notes.txt” in “Project.zip” before closing it?** when the archive could take the change now. **Update in Archive** keeps the archive open and stages the change, and Save writes it; with several changed files it asks about each one. **Don't Update** goes on without the change, and **Cancel** keeps the archive open. A dragged-out ordinary file stays watched after the close, and its archive can still be reopened for it while the archive is unchanged on disk since the drag, or since a Save wrote this file's change into it. When quitting, the question about changed temporary copies adds **Update in Archive** for the first changed file the archive can take: quitting stops, every copy stays watched, and the change is staged for Save.

An ordinary file dragged out of an archive onto an app stays watched after **Close Archive**. **Update** checks the original archive on disk, reopens it through the usual document flow, and stages the editor version for Save. If the archive was moved or replaced, **Keep…** keeps the edit separately. Copies made by **Open in Default App** keep the closed-document behavior above.

If an editor saves a document package, use Save As in the editor to keep the package outside ArcForge.

To stage changes automatically, configure the editor's successful-save hook to
run `afc editor-saved FILE SHA256` with the full filename and the digest
of the exact bytes that save wrote. The hook must capture the digest as part of
the completed save, before another save can change the file.
Then turn on **Automatically Stage Confirmed Editor Saves** in the file's row
menu. This choice applies to the current editor copy. The hook ignores ordinary
files and tells ArcForge which exact version the editor finished writing. Use
Save or Save As in ArcForge to write the archive. Turn the option off to
review edits from an editor without a save hook.

Right-click a row in the archive contents, or Control-click on macOS, to open its context menu. A file offers **Open in Default App** and **Preview**; a file named as an archive offers **Open Archive** first, and any other file **Open as Archive** (see [Archives inside the archive](#archives-inside-the-archive)). A folder offers **Open Folder**. Every row menu then has **Extract Selected…**; **Rename…** and **New Folder**; **Cut**, **Copy** and **Paste**; **Delete Selected**; and **Show Inspector** on macOS, **Properties** on Windows and Linux, as the macOS menu bar, Explorer and GNOME Files name it. **Add Files…** and **Add Folder…** are available in editable ZIP and ZIP64 folder menus. The **Update from Disk** submenu offers Update, Freshen, and Synchronize. Commands apply to the selection. Right-clicking a selected row keeps the whole selection. Right-clicking an unselected row selects that row on Windows and Linux, as Explorer and GNOME Files do. On macOS it keeps the selection and draws a ring around the clicked row, as Finder does; a chosen command then selects that row and acts on it alone, and a dismissed menu leaves the selection as it was. The menu opens when the button is pressed on macOS and Linux, so pressing, moving onto an item and releasing chooses it. On Linux a release within half a second of the press leaves the menu open, and a later release outside the menu closes it, as GTK menus do. On Windows the menu opens on the release. While the Linux menu is open it takes the keyboard. A menu opened with the pointer on another row ends an inline rename as a click elsewhere does (see [Staged editing](#staged-editing-save-and-save-as)). **Escape** dismisses the menu.

Right-clicking the empty part of the list clears the selection and opens a menu for the open folder: **New Folder** and **Paste**; **Extract All…** and **Select All**; the view, **as Outline** or **as List**, with the current one marked (a check mark on macOS, a dot on Windows and Linux); and the inspector item. **Shift+F10** opens the focused column heading's menu, the selected row's menu, or the open folder's menu when no row is selected. The **Menu** key does the same on keyboards that have one. The row menu opens by the selected row when it is visible. On Linux, where ArcForge draws the menu, the arrow keys move the highlight, **Return** or **Space** chooses and **Escape** dismisses. On Windows each item has an access key, the standard letter where Explorer has one (T for Cut, C for Copy, P for Paste, D for Delete, M for Rename), and Open is the bold default item.

The menus are the platform's own on macOS (AppKit) and Windows (Win32) and are drawn in the window on Linux. Windows writes every menu item and submenu title in sentence case, as Explorer and its own menus do, in the menu bar, the row, folder, column header and Files menus alike: **Open in default app**, **Extract selected…**, **Update from disk**, **Total size**, **Pin folder to sidebar**. Names keep their case: a file's or an application's, File Explorer, the Recycle Bin, ZIP, CRC-32. macOS and Linux keep the names this guide uses. An item without a standard access key gets the first free letter that starts a word, and a free letter inside a word only when no initial is free. Items use the same command state as the toolbar and menu bar. Add commands are available for an editable document. Only the Linux menu shows shortcuts, as GNOME Files does; the macOS and Windows guidelines leave them to the menu bar.

ArcForge extracts just the clicked entry into a new folder of its private session folder (see [Temporary copies and recovery](#temporary-copies-and-recovery)), preserving its name and extension. The copy keeps the archive's downloaded-from-the-internet mark (see [Extraction](#downloaded-from-the-internet-mark)). It checks paths, source identity, free space and CRC32 before sending the file to the desktop. This uses the extraction defaults, which have no size limit, so files larger than the built-in preview limit open too. The action supports regular, unencrypted Stored or Deflate entries with resolved names. Common executable, script and shortcut formats require explicit extraction for external use.

Each open gets its own copy. Edits made in the external app are local to that copy. A copy of an ordinary entry stays available when you close or switch archives and is released when ArcForge quits. A decrypted copy is released when its archive closes or another archive opens in the window, and when ArcForge forgets the archive's password. Releasing removes a copy that is as it was written; a copy that was changed, or whose archive is no longer on disk, is asked about first (see below). **Stop** cancels preparation before the system handoff. A successful handoff leaves the copy available even if cancellation arrives during dispatch. On Linux the feature uses `gio open` and the desktop's registered file association.

The [proposal for opening files with their neighbors](decisions/open-related-files.md)
is deferred. It does not change the current single-file behavior.

### Temporary copies and recovery

Every file ArcForge hands to another app lives in one recovery root per user in the system's temporary folder: `arcforge-<uid>` on macOS and Linux, `arcforge-sessions` on Windows. Each running ArcForge has a session folder there, `session-<32 hex digits>`, and each copy a folder of its own inside it. The root and the session folders are private to the user: mode 0700 on macOS and Linux, with inherited ACL entries cleared on macOS, and on Windows a protected access list that grants only the current user, inherited by everything created inside. A root that is a link, a reparse point or a folder of another user is refused, and Open in Default App then reports the folder instead of writing elsewhere.

A session holds an exclusive lock on `session.lock` for as long as its process runs, then writes `session.json` with its process ID, start time, user and random ID. The system releases the lock when the process ends, however it ends, so a later session tells a session that ended from a running one without trusting a process ID that may have been reused. Each copy has a `copy.json` record with the archive's path, the entry ID, the document generation and revision, and the size, modification time, file identity, and the SHA-256 of what was written. A copy is **sensitive** when its entry is encrypted, or when the archive's names are encrypted. Its record never holds the entry's name, and no record holds a password.

Releasing compares the copy with its record. An unchanged copy whose archive still exists is removed. Otherwise a native alert asks **Do you want to keep the changes made to “notes.txt”?**, or, for a decrypted copy, **… made to a decrypted file from “locked.rar”?**, since an alert's text can reach a helper process's command line. **Keep…** opens the native Save panel in the archive's folder with the file's name, or a folder panel for several copies, and moves the copy there; a name that is taken in a chosen folder gets a number, as the platform file managers do. **Delete** removes it. **Cancel** keeps the copy until ArcForge quits; when quitting, it cancels quitting. ArcForge leaves a copy in place if it cannot verify it within ten seconds or if another app holds it open on Windows.

A file dragged out to another app is never deleted while that app may still use it. Closing the archive leaves the copy in place and watched. Quitting leaves an unchanged copy in place and asks about a changed one. The next start removes an unchanged dragged copy only once it is a day old, and offers a changed one for recovery, with **Update in Archive** when its archive is unchanged on disk. The system may clear its temporary folder sooner, for example at a restart or after a period of disuse, and a copy goes with it. The quit alert offers **Try Again** or **Quit Anyway**. Quit Anyway leaves the copy in the private folder for the next start.

On macOS, a changed drag copy may still be open in an editor when you quit.
**Try Again** checks the file after you save or close it. **Cancel** stops
quitting and keeps the copy under observation. **Quit Anyway** leaves the
private copy available for recovery if macOS keeps the temporary folder.
The app checks for advisory locks. Direct downloads also ask the system
which processes hold the file, using the volume and file numbers so the
command line never names the entry. Store builds skip that process check.
ArcForge checks again before moving or discarding a copy, including during
recovery. If a checked file is busy, the check fails, or an editor replaces
the version you reviewed or saves another file beside it, ArcForge leaves
the affected files in place. These checks cannot detect an app that has
closed the file and plans to save later.

On Mac, recovering a dragged file makes an independent copy and reads
it back before removing the working name. Allow space for both copies.
If an editor reopens a sibling during recovery, an earlier version can
already be in the destination. Check the next recovery offer for the
later edits. A file that fails verification can remain in the destination
because another app might have changed it. Keep the original until the
new file has been checked.

At startup ArcForge looks for sessions of the same user that ended without cleaning up, within fixed bounds: 64 sessions, 4096 entries per folder, 256 copies per session, 1 GiB hashed and 10 seconds. It never touches a running session (its lock is held), a folder or marker of another user, a name that is not an ArcForge session, or a link or reparse point, and it deletes only through folder handles opened inside the recovery root. Copies that are unchanged and still in their archive are removed without asking. Changed copies, copies whose contents cannot be verified within the recovery bounds, and the only copy of an archive that is gone are offered: **Do you want to recover 2 files from a session that ended unexpectedly?** lists each archive with its ordinary files by name and its decrypted files by count. **Recover…** moves them to a folder you choose without replacing anything there; **Discard** deletes them; **Cancel** asks again at the next start. Private folders other parts of ArcForge keep in a session, such as the spool copies of archives opened inside other archives, the copy of a large ZIP directory and a large TAR index, are only offered for deletion, and so are spool folders that earlier builds left beside the recovery root once they have been unchanged for a day. A session that holds nothing but such private folders, as a killed CLI run leaves, is also removed without asking by the next ArcForge process, CLI or desktop, that stages an extraction in a session folder of its own; a session with any copy that might be worth keeping is left for this offer. A failure to remove something is reported with the folder where it stays.

A save stages its new archive beside the target, not in the recovery root (see [Staged editing](#staged-editing-save-and-save-as)), and records the stage in its session (#39). If ArcForge stops during a save, the archive on disk is either as it was or the new one, fully written and checked, and the next start looks at the stage. One that was never checked is partial output and is deleted with the session; the leftover names of a save that finished go the same way. A checked archive that is not in place, because the save stopped before giving it its name or could not give it, is offered: **Do you want to recover an archive that ArcForge did not finish saving?** names the archive, its folder, and whether a file is already there, and offers **Recover…**, which moves the new archive (each volume of a set) to a folder you choose without replacing anything there, **Discard**, which deletes it, and **Cancel**. When the session also left copies, one alert lists both. A save that could not publish its checked archive keeps it for this offer even when ArcForge then quits normally. ArcForge never finishes such a save itself and never deletes the archive a save would have replaced, so no cleanup removes the only good copy of an archive.

On macOS, the alert leaves an existing destination in place. Recover
uses the first free name, such as `Revised (recovered 2).zip` if both
earlier names are taken. Cancel postpones the decision until the next
launch. Discard removes only the offered stage. If a volume changes
after the alert appears or a drive disconnects, ArcForge keeps the
recovery record. Reconnect the drive and review the offer again.

If macOS granted access to a file alone, the verified stage can be in
a separate replacement directory. Recover copies its data into a new
file with owner-only permissions and carries the download mark where
supported. Allow enough space for that copy. ArcForge reads the copy
back and compares it with the original before removing the stage.

ArcForge keeps archives inside the recovery root out of its recent archives, and it keeps no thumbnails on disk. The system and the other app may still record a decrypted copy: macOS Quick Look and the Recent Items list, the app's own recent documents, Windows Recent Items and jump lists, and Linux `recently-used.xbel`. The copy keeps its entry's name inside the private folder so the app can recognize its type. On Linux `/tmp` may be a tmpfs that a restart clears, and recovery then finds nothing. On Windows an elevated ArcForge creates folders owned by the Administrators group; the owner check accepts the user or the process's default owner, so an unelevated session leaves those folders alone. Another process of the same user can still race the path-based steps, as with extraction.

Open, indexing, search, reinterpretation, and preview use one worker with bounded request/result channels and at most one latest pending request. Each result carries a document generation and request identity; the UI applies it only if both are current. Superseded/cancelled work cannot replace a newer view or preview. Preview and filename/search preparation run off the UI thread. While an archive opens, the empty window shows **Opening archive…** with what the worker is doing under it, and the status bar repeats it beside **Stop**: reading the directory (bytes of the directory, or how far into the file a RAR or a scan has come), checking and then verifying the entry headers (entries of the count the archive records), reading the names, and preparing the list. Reports come at most every 100 ms. **Stop**, or **Cancel Operation** in the menu, cancels the open at the next check in any of those steps, including while rars reads RAR headers; the window keeps the archive it had, or none, and opening writes no temporary file. Extract All/Selected uses the same worker, progress, and core validation as the CLI. Extraction and Save As keep their operation ticket through the terminal result.

**Keep…** and **Recover…** preserve the copy's [download mark](#downloaded-from-the-internet-mark) on macOS and Windows, including across volumes that support the mark. A numbered copy in a folder keeps it too. See [the cross-volume regression](development.md#cross-volume-download-mark).

### Move, rename or trash the archive file

The toolbar's **Move** button on macOS, and **File > Move Archive To** on Windows and Linux, move the opened archive file itself; entries inside the archive move by drag and drop or Cut and Paste. The menu has **Move to Trash** (**Move to Recycle Bin** on Windows), the Documents, Desktop and Downloads folders that exist on the computer, the folders you added to Files (with their paths where two have the same name), **Other Folder…**, which opens the platform's folder panel, and **Edit Places…**, which opens Settings at that list of folders. A folder that was not there when Files last looked is off in the menu. Clicking the button itself on macOS opens the same panel. The macOS File menu adds the document commands **Rename…** and **Move To…**; on Windows and Linux File has **Rename Archive…**. Rename opens the save panel in the archive's folder with its current name. On Windows, where Explorer hides file name extensions by default, a name typed without one keeps the archive's.

When the archive has staged edits, ArcForge first asks Save, Don't Save or Cancel, as it does before closing. Save writes the archive in place and moves the saved file. Don't Save keeps the edits until the file has moved, so a failed move loses nothing.

On macOS, when both copies remain after a move, a warning shows the
verified destination and the original location. **Show in Finder**
selects the original. **OK** dismisses the warning. Neither choice
removes a file. The status bar asks you to check the original location.
Another app may already have renamed or moved the original.

A move on one volume is a rename. Across volumes the file is copied to a hidden name beside the destination, compared with the original by SHA-256, given its modification time, and then put in place; only then is the original removed. If the original changed during the copy, or anything fails or is cancelled (**Stop**) before that point, the copy is removed and the original stays where it was. If the copy is in place but the original cannot be removed, the status bar says so and the archive opens from the new place. A file of the same name in a chosen folder opens the save panel there, which asks before replacing it; a folder is never replaced.

After a move the window opens the archive from its new path, and Open Recent points there. After Move to Trash the window closes the archive and Open Recent forgets it. The Trash is the system's: macOS `NSFileManager.trashItemAtURL`, so Finder's Put Back works; on Windows the shell's Recycle Bin with Undo, which asks before deleting for good on a volume without one; on Linux `gio trash`, which follows the freedesktop Trash specification and fails rather than delete on a volume without a Trash. The move runs on its own thread, and the rest of the window waits for it.

### Opening files from the system

Finder’s Open With, the Dock, and `open -a ArcForge archive.zip` deliver files to the running macOS application. The Windows and Linux desktop launcher can take multiple native paths on its command line. Each distinct archive opens in its own document window. Within one ArcForge process, opening a file already held by ArcForge reuses its window, including through a link to the same file. A background request does not activate ArcForge. On macOS, if the application is hidden, the document opens in the background and its window appears when the application is shown again.

On macOS, the direct-download ArcForge app adds **Compress with ArcForge**, **Extract with ArcForge**, and **Test with ArcForge** to Finder’s **Services** menu. Compress opens **New Archive** with the selected local files or folders. Select one supported archive for **Extract** or **Test**. Extract opens the normal destination chooser and review. Test checks the archive on disk and reports the result in ArcForge. Both actions reuse the window that already holds the archive. Save or discard staged changes before running Extract through Finder.

On Linux, choose **Compress with ArcForge…** in Dolphin's context menu to start **New Archive** with the selected local files or folders. If ArcForge already has an archive open, its workspace keeps its selection and unsaved edits while New Archive opens in a separate workspace. **Create** writes the archive beside the files, or into the folder of the default preset.

For one selected local archive of any [registered type](release.md#application-icon), **Extract with ArcForge…** uses the normal extraction destination and review, including the default extraction preset. **Test with ArcForge** checks the archive on disk and reports the result in ArcForge. Both actions reuse a workspace that already holds the archive. Save or discard staged changes before extracting from that workspace through Dolphin.

On Windows, the MSI installs the same File Explorer commands for a single
selected file or folder. Extract and Test are available on archive types
registered for those operations. On Windows 11, open **Show more options**
to find the commands. **Extract with ArcForge** opens the system folder
picker for the selected archive unless the preset supplies a destination.
Choosing a folder opens the extraction plan for review in that archive's
window. In the workspace, **Extract all** opens the plan directly with a
suggested destination. Both routes wait for confirmation before writing.

Choose **Help > Desktop Setup…** to check desktop integration. The report includes ZIP **Open With**, the desktop commands shipped for your platform, and completion notifications. It gives steps for missing or disabled integrations. Use **Copy Report** to share it. The check changes no associations, sends no notification, and leaves out file paths and account names. The CLI’s **doctor** command continues to report archive engine capabilities.

On Linux, opening archives from a file manager or another command sends the paths to the running ArcForge over the desktop's session bus. The settings profile and display session scope the request, so separate portable profiles keep their own windows. Relative names are resolved in the sending process and non-UTF-8 path bytes are preserved. When the launcher supplies a startup token, ArcForge passes it to the last requested document window. On Wayland this asks the compositor to focus that window. On X11 Dolphin's archive actions request startup notification. ArcForge uses the launcher’s user-event timestamp, when present, to request focus for the receiving window and completes the startup notification. Queued actions still run when the window manager declines activation or the launcher supplies no token. Without a session bus, ArcForge opens the command in its own process.

On Windows, a second launch of the same installed or portable executable sends its native UTF-16 paths to the ArcForge already running in that profile and desktop. The launcher resolves relative paths first and asks Windows to transfer foreground permission. Windows can decline to raise the target window while ArcForge still opens the files. Give a side-by-side installation a separate portable profile to run it independently. On both Windows and Linux the receiving process acknowledges the queued request. The archive window reports any later error opening the file.

**File > New Window** creates an empty workspace. **Open** and **Open Recent** use the current window unless the file is already open elsewhere. Opening a different file in the same window asks about staged edits with Save, Don't Save and Cancel. Closing a window leaves the other archives and their jobs open. Application Quit resolves windows one at a time and stops on Cancel.

- A file that does not open is reported as for Open ([below](#when-a-file-does-not-open)). A file whose content, length or identity changes while it opens, such as one still being downloaded, fails at once as a changed file. An archive that is open stays usable when only its status changes: macOS notes in a file that it was opened or where it was downloaded from, Finder adds tags, and a user may change the permissions. None of these changes the content, so the window does not report them ([how ArcForge tells](architecture.md#sources-detection-and-nesting)).
- A file the system cannot find, such as one deleted since Finder listed it or on a volume that is not mounted, is counted in the message line: *1 file could not be found.* A request of such files only says so and opens nothing.

The system hands ArcForge the native path bytes, including spaces, leading hyphens, and precomposed names. When typing paths in a shell, quote names with spaces and use `--` before a name with a leading hyphen. Finder offers an app under Open With only for the document types it declares. ArcForge declares every archive type it reads at rank `Alternate`, so it is listed under Open With and opens a format on double-click only when no other app claims that format or the user chose ArcForge in Get Info ([decision](decisions/macos-dmg.md#file-types-and-default-apps)). Finder actions for compressing and extracting are [#56](https://github.com/stokaro/arcforge/issues/56). [Checking cold and warm opens](development.md#macos-open-documents-check)

### Drop Bar and Collect Mode

A window without an archive shows a **Drop Bar** under Open Archive and New Archive (#103): **Test** and up to six saved presets, as dashed tiles with the preset's name. A preset is in the Drop Bar when **Show in the Drop Bar** is on in its window; the Presets list says so in its Drop Bar column, and the tiles follow the order of that list. A preset that cannot be used, for example one written by a newer ArcForge, is left out of the bar. The bar is hidden while the window opens an archive, when the window is too small for all of it, and in an edition without presets.

While files are dragged over the window, the tile under the pointer is highlighted and says what a drop there does; elsewhere the window's own drop area is highlighted, and a drop there opens the archive as before. A drop on:

- **Test** tests each dropped archive where it is, as Test with ArcForge does, one queued operation in the Activity window for each archive. Nothing is extracted or changed. When the last test ends, one alert lists each archive: intact, with problems (with the problem), or not tested (with the reason, such as a file that is not an archive). A file dropped twice is tested once. The result has one **OK** button. Testing has already finished, so there is nothing left to cancel.
- **a preset for new archives** starts New Archive with that preset and the dropped files and folders, in the same window as a preset chosen in File > New Archive with Preset.
- **a preset for extraction** opens the dropped archive and extracts it with that preset, through the same review as Archive > Extract with Preset. It takes one archive at a time; a drop of more says so and does nothing.

The window learns where the files are while they are dragged from the system's drop target: macOS, Windows and X11 report the drag position through ArcForge's copy of winit ([winit record](reference/winit.md), item 8), and Wayland through its copy of smithay-clipboard. On Wayland the tile follows the last position even if the list of files arrives after the pointer stops. A drop whose position the system did not report opens the files, as a drop on the window did before.

**File > Collect Copied Files** turns on **Collect Mode** in a window without an archive. While it is on, the window gathers the files and folders copied in Finder, File Explorer or a Linux file manager into a list, from as many folders as needed, and files dropped on the window join the list instead of opening. What the clipboard held when the mode was turned on is not taken. The window reads only the clipboard's list of files, about once a second, and never its text, so a copied password is never collected. Each path is listed once, in the order it was copied; ArcForge's own temporary copies are left out; the list holds up to 10,000 items, and the status says how many were left out beyond that. The mode is not saved: it ends when the window closes, and ArcForge starts without it.

The window says the mode is on: the list fills the window under the title "Collecting Copied Files", File > Collect Copied Files is checked, and the window's subtitle on macOS, or the status bar on Windows and Linux, reads "Collecting copied files: 3 items". On macOS the Collect segment of the Modes group, which Customize Toolbar adds, is selected. A click selects an item, Command-click or Ctrl+click adds one to the selection, Delete or Backspace takes the selected items out of the list, and the context menu offers **Remove from Collection**, **New Archive from Collection…** and **Clear Collection**. Removing an item never touches the file.

**Create Archive…** under the list, or File > New Archive from Collection…, starts New Archive with the collected items on its first page: the same pages, filter, metadata and conflict rules. An item that is no longer where it was copied from is left out, and the status says how many. When the archive is written it opens in the window and Collect Mode ends. A canceled or failed New Archive keeps the collection. **Stop Collecting** ends the mode and drops the list; the files stay where they are. Collect Mode needs an edition with presets and a window that can read the clipboard's files; otherwise File > Collect Copied Files is unavailable and its tooltip says why. See the [decision](decisions/drop-bar.md).

### Recent archives

On macOS, the **Window** menu distinguishes open archives with matching
names by adding the shortest useful part of the parent path to each title.
For example, two windows can show **Field notes.zip — Coast** and
**Field notes.zip — Lake**. Close one and the other returns to **Field notes.zip**.
The menu follows open documents, including windows in the Dock. An
unsuccessful open leaves the current document's name in place.

**File > Open Recent** keeps the last 12 successfully opened archive paths across launches. When two archives have the same filename, the menu shows their paths. Use **Remove from Recents** to forget a single archive or **Clear Recent Archives** to forget the whole list. Archives with encrypted names and archives opened from a managed temporary copy, including through a link, stay out of the list.

On macOS, choosing a recent archive first brings forward any window that
already owns it. If the file is missing, **Locate…** opens the system
file panel. Canceling either the question or that panel keeps the current
archive, its edits and both recent paths when two names match. **Remove
from Recents** forgets just the selected path. An access refusal still
uses the ordinary permission request.

The sandboxed macOS editions can keep a security-scoped bookmark for each
recent archive. The bookmark gives read-only access to that file. If Save
needs write permission, the system file panel asks for the open archive.
Operations on a different file or folder ask for access to that item when
needed. If the bookmark cannot be used to open the archive, ArcForge asks
for access again. Removing a recent archive also removes its bookmark.
When a ZIP save replaces the file, ArcForge renews the recent bookmark for
the verified output. If the recent path is a link, ArcForge keeps that entry
when it still names the published file.

### When a file does not open

On macOS, when you open a different archive in the same window,
ArcForge keeps the previous document until the new listing is ready.
Canceling a password retry, a request for a missing volume, a permission
request or a scan leaves the original selection, preview and unsaved
changes in place. A successful **Scan for Entries** replaces the
document with a read-only listing. The incomplete file stays untouched.

When a file does not open, ArcForge reads its first and last bytes to say why, whatever its extension, and asks in the platform's own alert: an AppKit sheet on macOS, a task dialog on Windows and a GNOME message dialog on Linux. The question names the case:

| Case | Example question | Offered |
| --- | --- | --- |
| Empty file | “notes.zip” is empty. | Show in Finder |
| Not an archive, with the kind found when known (PNG, JPEG, SQLite, a program, text and others) | “photo.zip” is a PNG image, not an archive. | Open in Default App, Show in Finder |
| A PDF, which is no archive but can have [files in it](pdf.md) | “report.pdf” is not an archive, but ArcForge can look inside. | Look Inside, Open in Default App |
| A ZIP whose end record is missing: an unfinished download or copy | “Download.zip” is incomplete. | Scan for Entries, Show in Finder |
| A recognized format that this build does not read | “photos.zip” is a StuffIt X archive, which ArcForge cannot open yet. | Show in Finder |
| A ZIP whose directory cannot be used | “backup.zip” is damaged. | Scan for Entries, Show in Finder |
| A file that cannot be read, such as one without permission | “secret.zip” could not be read. | Show in Finder |
| A file that changed while ArcForge read it, such as one another application is still writing | “Download.zip” changed while ArcForge was reading it. | Show in Finder |
| An archive that does not start the file, such as a ZIP appended to an image, or more than one way to read it | “Cover.png” has an archive inside it. | Open as ZIP, Open as RAR (one button per interpretation), then Open in Default App for an image or other known content, or Show in Finder |
| A file the archive needs beside it, such as its next volume, is missing or was refused | “set.part1.rar” needs its volume 2, which is missing. | Choose File… (Choose file… on Windows), Show in Finder |
| A WIM that has only what is new since another one. It is open already, and the question comes once ([Files whose data is in another WIM](wim.md#files-whose-data-is-in-another-wim)) | The data of 2 files is not in “New.wim”. | Choose File… |
| A layout of several files that ArcForge recognizes and does not read from where it is: a file of a split ZIP that cannot be read with its set (inside another archive, or named otherwise than its set names it, #491), a RAR recovery volume (.rev, #83), one volume of a RAR set inside another file, or one volume of an InstallShield 3 archive (#1018) | “Notes.bin” is part of a split ZIP archive, which ArcForge opens only from its own files in a folder. | Show in Finder |
| A split ZIP whose files are out of order, a copy of one another or cut short | “Notes.z01” is damaged. | Show in Finder |

A file can change, be cut short, be replaced or disappear while ArcForge opens, tests, previews, extracts or saves it. What it then reads looks like damage, like a wrong password, or like a format it does not know. Before ArcForge reports one of these, it looks again whether the path still names the same unchanged file, and if not, it says that the file changed. This holds for every format, and for an archive inside another one. An edit that ArcForge saves over a file that another program changed behind the same headers ends the same way, and leaves the file as it is. A disk or a server that fails is not damage either: the error of the system is shown, and no other reading of the file is tried.

Choose File… opens the platform's open panel in the archive's folder, titled with the name the archive needs. The chosen file is allowed for that name only, and the archive opens again on a background thread with every file chosen so far for it. The chosen file is used for the name before any file beside the archive, so the right file chosen from elsewhere wins over a wrong one with the name. A chosen file that is not the part the archive needs, such as another volume or a part of the wrong length, is refused as a choice: the alert says so and offers Choose File… again, and the choice is forgotten. An open that fails for another reason than a missing or refused part, a password or a choice of reading forgets the chosen files too, so a wrong choice can be made again. Once the archive is open, a part read again is opened where it was found, the chosen file or the one beside the archive, and must still be that file unchanged; a file put under its name since does not take its place. Cancelling the panel leaves the window empty. A file that the resolver refused because choosing it would answer the question, such as a link, offers the same action; a name with a folder, an absolute path or a cycle does not. An archive whose headers are encrypted asks for its password again after a file is chosen. The CLI names a file the same way with `--sidecar NAME=PATH`, which may be repeated. The name is kept as the file system has it, from the error to the chosen file: on Linux a name that is not UTF-8 shows with a replacement character, and the file chosen for it, or given with `--sidecar` with the name's own bytes, is used for the name itself.

<a id="self-extracting-rar-archives"></a>
A program can carry a RAR archive. A Windows, Linux or macOS program that no
provider claims by its first bytes is searched for one in its first 8 MiB,
the range rars searches. When an archive starts there, the file opens as a
self-extracting RAR: it lists, previews, tests and extracts like the archive
alone, and Info shows **Self-extracting** and **Archive starts at**. A RAR
signature in the program's own code does not count: ArcForge tries up to 32
signatures in order and takes the first one where an archive whose headers
check out starts. A RAR 1.3 archive, whose headers have no checksum, counts
only after the `RSFX` marker of RAR 1.4's self-extractor. A program without
such an archive, or with a damaged one, is reported as a program. The search
reads at most 8 MiB in 64 KiB pieces, counts against the open's read limit
when a script sets one, and can be canceled after each piece. When it reads
more than 1 MiB, the status shows how much it has read (“Looking for the
archive… 1.5 MiB of 8.0 MiB”). Detection searches the file, and the open
searches it again to find the archive; both report. An archive further into the file is not found.

A program can carry a 7z archive after its end, as the self-extracting 7z
archives do that ArcForge for Windows and `7z a -sfx` on Linux create. The
headers of a Windows, Linux or macOS program say where it ends. The 7z
provider looks at most 64 KiB past that place, and a candidate counts only
when its start header and next header match their CRCs. The program stays the
file's default view; the archive is an Open As choice
(`--open-as 7z@OFFSET`), read-only, and Info shows **Self-extracting** and
**Archive starts at** ([7z archives](sevenz.md#self-extracting-archives-for-windows)).
A program without a view of its own, such as a Linux program without sections,
opens as the archive.

A ZIP after a program is an Open As choice in the same way
(`--open-as zip@OFFSET`). It has to end the file. In a signed Windows program
it ends where the certificates start, with up to 7 zeros between them, or has a
comment that covers them, as some tools that sign a program with a JAR make it.
It lists the same files as before signing. ArcForge does not check the
signature.

<a id="archives-after-a-program"></a>
A program can carry an [ARJ](arj.md), [LHA](lha.md), [ARC](arc.md),
[ACE](ace.md) or [CAB](cab.md) archive. It opens as the archive, and the view of
a Windows program stays under **Open As**. One search serves the five formats,
and it runs nothing:

- The headers of a DOS, Windows, OS/2 or Linux program say where it ends. The
  archive has to start there or in the 4 KiB after it.
- Programs of CP/M, the Amiga, the Atari ST and the X68000, and DOS programs
  without a header, do not say it. Their first 64 KiB are searched, and only
  if nothing else in the file is recognized. A DOS or CP/M program without a
  header also needs a name that ends in `.com` or `.exe`.
- A cabinet counts when its version is 1.3, it has files, and its length and the
  place of its files fit the program. It is also found in the `CABINET` resource,
  where IExpress puts it.
- ARJ and ACE count when the CRC of the main header is right. LHA and ARC count
  when one header leads to the next. Where the program does not end right
  before the archive, the headers must lead to the end of the archive.
- When a ZIP, 7z, RAR, TAR, `cpio` or `ar` archive starts first, the search
  ends. An old archive stored in it is not taken for the one after the program.
- When an installer that ArcForge reads starts first, the file opens as that
  installer.

A `.run` file of [makeself](setup-programs.md#makeself) is a shell script with an
archive behind its last line.

<a id="open-as"></a>
**Open as ZIP** and **Open as RAR** open the file as that interpretation, as the CLI's `--open-as` does (see [Archives inside files](#archives-inside-files)). The alert has one button per interpretation and names each in its text with its byte offset; two of the same format also carry the offset in the button (**Open as ZIP at Byte 4,096**; sentence case on Windows). The Windows task dialog, ArcForge's GTK alert and zenity show any number of buttons; on KDE the alert comes from the GTK helper, since kdialog has room for two and no technical detail. On macOS the alert is ArcForge's own NSAlert sheet, which shows any number of buttons. An image with an archive appended also offers **Open in Default App**, which opens it in the image's application. The archive opens read-only, and the Info tab shows **Opened as**, **Can also open as** and, for an archive inside another, **Inside** with the nesting path, followed by the reason saving is off. A program with exactly one ZIP archive after it opens without the question, read-only, with the same rows; a self-extracting RAR opens as before.

A file that opened and lists **Can also open as** is reopened another way with **File > Open As…** (Open as… on Windows), which asks with the same native alert, or from the Info card's context menu, which lists each interpretation. Both are available while nothing is staged and no task runs; the document is replaced only if it is still the one the choice was made for. The files beside an archive are resolved only by plain name in its own folder; a missing or refused one is reported with Choose File…, which opens the platform's open panel for it, and Show in Finder (see the table above). An entry of an open archive opens as an archive in the same window, read-only (see [Archives inside the archive](#archives-inside-the-archive)); the CLI's `--inner` reaches one too. Editing a child and saving it back stay in #54.

**Open in Default App** goes by what the file contains, not by its name. A PDF named “report.zip” would otherwise go back to the archiver its extension points at, possibly ArcForge itself. ArcForge asks the platform for the applications of the detected type (Launch Services on macOS, the shell's handlers on Windows, the XDG MIME database on Linux, as Open With does), passes over ArcForge, and opens the file with the default one. It is offered for documents, images, audio, text and the archive formats ArcForge does not read, and never for programs, installer packages (XAR, RPM, Debian), disk images, databases, web pages or older Office files, which share their format with installers.

Show in Finder is **Open file location** on Windows and **Show in Folder** on Linux; Windows writes the other buttons in sentence case. Every alert ends with Cancel. When nothing but Cancel would be left, for example in a build without a file manager hand-off, there is no alert, and the window says the same. The status bar repeats the question. The technical reason, for a bug report, is under the alert's details: **See details** in the Windows task dialog, a closed **Details** disclosure in the macOS sheet, the GTK alert's Details control, and after the explanation in a zenity question (#504). The error bar shows it only when there is no alert, or when the alert cannot be shown. A helper for more formats (#144) is not offered yet.

**Scan for Entries** reads the entries from the local header in front of each one, starting at the beginning of the file. It stops at the central directory, at the first byte that is not a header, or at a limit, and the window says where. It never writes to the file. The listing is read-only: it can be browsed, previewed, tested and extracted, but not edited or saved. Every entry carries the warning that it was recovered from its local header and that the archive's directory does not confirm it. Stored and Deflate entries that are not encrypted are read, and each is checked against its size and CRC as it is read; an entry cut off by the end of the file is listed but cannot be read. Names, sizes and dates come from the local headers, sizes stored after the data come from the entry's data descriptor (with its signature, or without one when the next ZIP record or the end of the file follows and the data matches the descriptor's size and CRC; an encrypted entry or one in a method ArcForge does not read cannot be decoded for that comparison, so its descriptor is taken as written and the entry stays unreadable), and links and Unix permissions, which only the directory records, are not restored. The user starts the scan and can stop it, so like opening an archive it has no entry, metadata, read or time limit, and it shows how far into the file it has come, also while it reads a long entry, and the entries it found when it stops. Finding an entry whose sizes are written after its data means reading that data, as Finder and many other writers record every entry, so the scan may read the whole file: when a script sets limits, the read limit is the one given plus twice the file's length, and the time limit the one given plus one second for every 32 MiB. The search for each entry's end starts with a 512-byte read and doubles, so small entries cost small reads. The scan can be cancelled, and the reads stop if the file changes.

After a scan finds entries, the status row reports how many it found and marks the listing read-only. A red warning says that the archive's directory is missing or damaged. It stays visible with the listing even if a later command clears its own error. The Inspector explains what the local headers can establish. An early stop adds a visible warning with its reason even when the Inspector is hidden. Finding no entries still reports a failure.

### Encrypted RAR archives

RAR archives can encrypt their files' contents, and also their headers, so
that even the list of entries needs the password. ArcForge reads both in
RAR 5 (AES-256) and RAR 2.9 to 4 (AES-128), and files encrypted with the
older RAR 1.3, 1.5 and 2.0 ciphers. Info shows the two kinds separately: **Content encryption**
counts the encrypted entries and names the cipher, **Header encryption** says
whether the list is encrypted, and **Password** says whether one was given and
whether the archive's check value accepted it.

The desktop asks with the platform's own prompt: an AppKit sheet with a
secure text field on macOS, a Win32 dialog with a password edit control on
Windows, and on Linux the GTK helper's alert with a password entry, the KDE
companion's password dialog, or `kdialog --password` and `zenity --password`
where those are missing. The prompt names the archive and offers OK and
Cancel. Opening a file with encrypted headers asks before anything is listed.
An archive whose headers are not encrypted opens and lists at once; the
preview of an encrypted entry offers **Enter Password…**, and Open, Test
Archive and Extract ask before they read an encrypted entry. Checking the
password runs on the archive worker and waits for the job before it, so the
prompt never cancels another job; while the prompt is open the window keeps
running.

The password is kept for the open document only, unless you choose to
remember it (see below). It is used for every encrypted entry of the same
archive, tried once per entry, and nothing else is tried. ArcForge never
writes it to a file of its own, a log, a report, a preset or job history,
or passes it on a command line; Revert to Saved reopens the file with it.
Closing the document drops it, and the buffers that held it are cleared.

#### Remembered passwords

Where the system has a credential store, the prompt has a check box to
remember the password there ([#49](https://github.com/stokaro/arcforge/issues/49)):
**Remember this password in my keychain** on macOS (the login keychain),
**Remember in Credential Manager** on Windows, and **Remember password in
the keyring** on Linux, through a freedesktop Secret Service such as GNOME
Keyring, KWallet or KeePassXC; under Plasma the KDE password dialog shows
its own **Remember password** box. kdialog and zenity, the last fallbacks,
cannot show one. It starts unchecked. A password is stored
only after the archive accepted it: its check value, or a read that
decrypted and checked an entry. The status line then adds “Password
remembered in the keychain”.

The next time an archive needs its password, ArcForge looks in the store
first, once, and tries what it finds once; the status line says “Used the
password remembered in the keychain.” If the archive refuses it, the item
is deleted from the store and the prompt says that the remembered password
does not open the archive, with the check box checked, so the password you
type replaces it. Asking again never looks in the store again. Every store
call runs on a thread of its own, so the window keeps running while the
store answers or shows its own unlock prompt (the keychain's password or
Touch ID prompt, Windows' logon-protected vault needs none, the keyring's
unlock dialog).

A store that is locked and not unlocked does not stop the archive: the
prompt says the store is locked, still offers to remember, and if that
fails too, the window says the password was not remembered and is kept only
while the archive is open. A store that cannot be used, such as a Linux
session without a Secret Service or a Windows service account without a
logon session, gives the prompt no check box and keeps the password for the
session. No store is installed on other systems.

**Forget Remembered Password** (Archive menu) deletes the open archive's item;
the open document keeps its password until it closes. **Forget All
Remembered Passwords…** asks first, in a native alert, and deletes every
password ArcForge remembered, including those of archives that were moved
or renamed since. Both appear only where a store is installed. ArcForge's
items can also be seen and deleted in Keychain Access, Credential Manager or
Seahorse: each is named “ArcForge archive password” and names no file (see
the [store schema](architecture.md#remembered-passwords)).

The page Protection of New Archive on macOS and Windows, and the password
prompt that it opens on Linux, have **Suggest Password**
(**Suggest** on Windows and in the GTK dialog), which fills both fields with
six random words from the EFF large word list joined by hyphens, about 77
bits ([passphrase suggestions](reference/passphrase-words.md)); a way to
show what the fields hold (**Show Password** on macOS, **Show password** on
Windows, the fields' own icons in the GTK dialog); and a line that says
whether the two fields match. Create, and OK in the prompt, stay disabled
while they differ. Under Plasma, KDE's new-password dialog has its own match line and strength meter
and no Suggest button. New Archive also offers to remember the password,
which is stored once the new archive is written and verified. In the GTK
dialog, reveal a field with its eye icon to compose text with an input method.
Hiding it restores GTK's password input mode. The field requests private input
and disables spell checking in both states.

The CLI does not look for an archive's remembered password in the store: it
reads a password only when a command asks for one, as described below. It
reads the store in one case, the [preset](presets.md#passwords) of a `create`
or `extract` that names a password kept there. **Forget All Remembered
Passwords** deletes those too.

On macOS, opening a protected file in another app requires approval each
time. **Cancel** is the default. **Open Copy** lets the app read an
unencrypted working copy. That app can keep its own copy or remember the
file in its recent items. For a file that can also open as an archive,
the same question offers **Open as Archive** to stay inside ArcForge.
Changing the source or replacing the document invalidates a pending
decision. Canceling starts no editor watch.

Open in Default App and Open With hand another app a decrypted copy. That
copy is removed when the document closes, when another archive opens in the
window, and when the password is forgotten after a refused read, and a copy
the other app changed is asked about first ([Temporary copies and
recovery](#temporary-copies-and-recovery)). Its record names the archive and
the entry ID, never the entry's name or the password.

A wrong password, a missing password, unsupported encryption and damage are
told apart. A RAR 5 archive records a check value for the password, so a
wrong one is refused at once and the prompt asks again, saying the password
is not correct. RAR 4 records none, so a wrong password shows only when the
decrypted data fails its checksum: the message then says the password may be
wrong or the archive damaged, the password is forgotten, and the next read
asks again. A RAR 5 entry whose data fails its checksum with a password its
check value accepts is reported as damaged.

The page Protection of New Archive has **No password**, **A password for the
files** and **A password for the files and their names**. The last one also
encrypts the headers of a RAR or 7z archive. The password is typed twice, and
the read-back that verifies every new archive decrypts it with that password.
A ZIP archive cannot hide names (see [encrypted ZIP
archives](#encrypted-zip-archives)). A format that ArcForge writes without a
password keeps the password that was typed but writes nothing: Create is off,
and the page offers a format that has a password, or **No password**.

The CLI reads a password only when asked to: `--ask-password` prompts on
the terminal without echo, up to three times after a wrong password, and
`--password-stdin` reads one line from standard input, which must not be a
terminal. Neither reads a password from the command line or the
environment. `create --format rar|rar4` takes the same options and asks
twice on the terminal; `--encrypt-names` also encrypts the headers. Without
a password option an encrypted archive gives exit code 15, and a refused
password exit code 14.

Ctrl+C typed at the prompt cancels it. A signal sent from elsewhere, such
as SIGTERM, or Ctrl+Break and closing the window on Windows, ends the
command at once, as no work has started that could stop by itself (see
[stopping a command](automation.md#stopping-a-command)); the prompt's
terminal settings are put back first, so the shell gets its echo back.

With `--inner`, each archive is first tried with the password the archive
around it took. `--password-stdin` reads one password, which is then used
for the selected archive and for every `--inner` archive. `--ask-password`
asks again for each archive that needs another one, because its headers are
encrypted or because the next `--inner` entry or the entries the command
reads are, and names it in the prompt, for example “Password for entry 0
(“enc.rar”) of “outer.zip”:”. Each archive has three tries.

```sh
afc list locked.rar --ask-password
printf '%s\n' "$PASSWORD" | afc extract locked.rar --output out --password-stdin
afc create private.rar project --ask-password --encrypt-names
```

### Encrypted ZIP archives

ZIP encrypts the data of each file, never its name, size or date. ArcForge
reads WinZip AES, in its AE-1 and AE-2 forms with 128, 192 and 256-bit keys,
and the traditional PKWARE cipher, ZipCrypto
([#77](https://github.com/stokaro/arcforge/issues/77)). Info shows
**Content encryption** with the cipher, such as AES-256 or ZipCrypto (weak).
An archive in PKWARE's strong encryption, or with an AES header that is not
WinZip's, is listed, and its encrypted files are reported as unsupported,
not as needing a password.

A ZIP opens and lists without its password. Preview, Open, Test, Hash and
Extract ask with the same native prompt as for RAR when they reach an
encrypted file, and the password is used for every encrypted file of the
archive and remembered as described above. The password is the UTF-8 bytes
of what was typed, as 7-Zip, libarchive and pyzipper take it; 7-Zip writes
no ZIP under a password that is not ASCII, and other programs may read such
a password in another encoding.

The four outcomes stay apart, in the window and in the CLI:

- **Missing password**: the prompt, or exit code 15 and `password_required`.
- **Wrong password**: AES stores a two-byte check of the password and
  ZipCrypto one byte, so most wrong passwords are refused before any data
  is read: the prompt asks again, or exit code 14 and `wrong_password`
  with `check_value`. One wrong ZipCrypto password in 256 passes its check
  byte; its CRC-32 then fails, and the result says that the password may be
  wrong or the file damaged (`checksum`).
- **Unsupported encryption**: exit code 4 and `unsupported`.
- **Damage**: an AES file whose authentication code does not match, with a
  password its check accepted, is damaged, as is an AE-1 file whose CRC-32
  then fails. Test reports it as damaged (exit 10), and extraction
  [leaves it out](#damaged-files), as any damaged file.

No preview, test or hash reports a file as verified before its
authentication code (AES) or its CRC-32 (ZipCrypto, AE-1) was checked at
the end of its data. AE-2 records no CRC-32, so its authentication code is
the check.

#### Methods

Besides Stored (method 0) and Deflate (8), ArcForge reads Deflate64 (9),
BZIP2 (12), LZMA (14), Zstandard (93), XZ (95) and PPMd version I revision 1
(98), with or without encryption. Each uses a pure-Rust decoder (see the
[format page](formats.md#zip-zip)) under the stream decoders' memory rules:
a dictionary, window or model larger than 256 MiB is refused. ArcForge
compresses new files with Stored or Deflate only, the two methods every ZIP
reader takes, including the ones built into Windows and macOS; the others are
not offered when creating. A file that stays in a saved archive keeps its
method, also when its password changes, so a reader that lacks the method,
such as CPython for Deflate64 or PPMd, still cannot read it.

#### Creating and saving with a password

New Archive's ZIP password is typed twice as RAR's, with
Suggest Password. Every file is encrypted with AES-256 in WinZip's AE-2
form; 7-Zip 26.06, libarchive 3.8.11 and pyzipper 0.4.0 decrypt what
ArcForge writes. The names stay readable, and the page Protection of New
Archive says so. The salt of every
file is new, from the system's random generator, and the zip crate does the
encryption. The read-back that verifies every new ZIP decrypts each file with
the password and checks its authentication code before the archive is
published. **A password for the files and their names** is off for a ZIP. A
preset that asks for hidden names in a ZIP writes nothing before 7z, RAR or a
password for the files only is chosen.

ArcForge never writes ZipCrypto. It is broken by known-plaintext attacks,
so a file encrypted with it is not protected, and every reader that takes
ZipCrypto also takes AES. The CLI has no option for it.

Save and Save As keep the encryption of the archive:

- Files that stay are copied byte for byte, still encrypted, after their
  password was checked; the save asks for the archive's password first
  when it does not have it.
- Added and replaced files are encrypted with AES-256 under the archive's
  password when the archive has encrypted files, and written without
  encryption otherwise.
- **Archive > Set Password…** stages a new password for every file, typed twice.
  On an archive with encrypted files it first asks, in a native alert,
  whether to change the password or remove it. Undo and Redo take the change
  back and forth like any other. The save decrypts each file with the old
  password, encrypts it with the new one, or writes it plain, and verifies
  the result with the new password before it replaces anything.
  On macOS, **Stage Change** applies to the draft. Choosing **Remove
  Password…** opens a second confirmation naming the ZIP and explaining who
  can read it after the save. Return or Escape cancels that confirmation.
  **Stage Removal** leaves the original protected until Save. In Direct
  Mode, **Save Change** and **Remove Password** warn that saving starts
  immediately and cannot be undone. Cancel leaves the archive unchanged.
- An archive whose files have different passwords is not saved: one
  password must open every encrypted file the saved archive keeps.

The save's review and its status line say what happens, such as "New
password; 3 files encrypted with AES-256". A wrong current password, a
confirmation that differs, a full disk, Stop, a source that changed or an
authentication code that fails leaves the original as it was, and the
password does not appear in a report, a log, JSON or an error.

The CLI does the same with `create --format zip --ask-password` or
`--password-stdin`, and `password` changes or removes it:

```sh
afc create private.zip project --ask-password
afc password private.zip --ask-password --ask-new-password --output rekeyed.zip
afc password private.zip --ask-password --remove-password --in-place
```

With `--password-stdin` and `--new-password-stdin` together, the first line
of standard input is the current password and the second the new one.
Canceling the current password prompt with Ctrl+C ends the password command
with exit code 15. It leaves the archive unchanged and skips the new prompt.

#### Packages: JAR, APK, Office files, EPUB and comics

JAR, WAR and EAR files, Android packages (APK, AAB, AAR), apps for iPhone and
iPad (IPA), Office Open XML documents (DOCX, XLSX, PPTX), EPUB books and CBZ
comics are ZIP files, and ArcForge opens, tests and extracts them as such. It
does not install a package, and does not check that it is valid or its
signature genuine.

An XAPK, APKS or APKM file is a ZIP file too, with the APK files of one app and
sometimes its data. An APK in it opens in the same window with a double-click,
and in `afc` with `--inner`.

The system offers ArcForge under Open With for APK, XAPK, APKS and APKM files
([#1053](https://github.com/stokaro/arcforge/issues/1053)), and the preview pane
of File Explorer and Quick Look on macOS list what is in them, as for a ZIP
file. ArcForge does not take them from a program that opens them now;
**Settings > Formats** shows which one does and can choose ArcForge. On Linux, XAPK, APKS and APKM files
have no type of their own: the desktop finds out that they are ZIP files, and
the program for ZIP files opens them. The system does not offer ArcForge for
JAR, WAR, EAR, AAB, AAR and IPA files and comics.

The Files list shows packages and comics by their extension, and what a file
holds decides whether it opens. Office documents and EPUB books are not in the
list, as their own programs open them; **Settings > Files** has the list of
such documents. An OBB file of an Android game can hold anything, so it is not
in the Files list either. Open it with File > Open.

Before ArcForge writes anything, a save refuses a change that would make a
signature invalid:

- A JAR, WAR, EAR or v1-signed APK with signature files in `META-INF`, an
  Office file with a package signature in `_xmlsignatures`, and an EPUB or
  OpenDocument file with `META-INF/signatures.xml` are saved only when the
  same save deletes the signature files, which leaves the package unsigned
  by choice.
- An APK with a signing block (scheme v2 and later) is read only, because
  the block covers every byte of the file.
- The `mimetype` entry of an EPUB or OpenDocument file stays first, stored
  and unencrypted: renaming, deleting or encrypting it is refused.

CBR, CB7 and CBT comics are RAR, 7z and TAR archives and open as those.

### Copy a file's SHA-256

Select one saved file in the archive and open **Info** in the inspector.
On Mac, **Information** shows its path, size, compression, attributes and
recorded CRC32 above the checksum controls. When the image header is
available, Dimensions shows the original first frame in pixels, even if
the preview has been reduced. The archive's own metadata
follows below. A staged replacement keeps the saved member's properties
until the replacement has been saved.
In the checksum menu, choose **SHA-256**, then **Compute**. Use **Copy SHA-256**
to copy the full hexadecimal digest. On Mac the Inspector confirms a
SHA-256 or CRC32 copy only after AppKit accepts the text. If writing
fails, the checksum stays available for another attempt.

The operation reads the selected file's complete uncompressed contents using
the same streaming check as the CLI. The status shows progress, and **Stop**
requests cancellation. Damage, cancellation, and a source change leave no
digest to copy. On Mac this includes a result still waiting for the
Inspector when you press Stop. Save a staged replacement before hashing
its new contents.
The **CRC32** choice continues to show the checksum recorded in the archive.

### Test an archive

**Test Archive** (Archive > Test Archive, and the toolbar's Test button on macOS) reads every entry of the file on disk to its end without writing anything. It checks the uncompressed size where recorded and uses the archive's integrity checks. It runs in the background like an extraction: the status bar counts the entries, and Cancel Operation (Command-period or Escape) stops it. Staged edits are not part of the file yet, so the test covers the archive as saved.

A test that finds nothing wrong uses a native completion report on macOS, where the idle workspace has no persistent status strip. Windows and Linux say so in the status bar, for example “Tested “report.zip”: all 12 entries are intact.” Damaged entries, entries that could not be checked, or a test that stopped at a limit are reported in the platform's alert:

| Case | Alert | Icon on Windows | Action |
| --- | --- | --- | --- |
| A damaged entry | “report.zip” has a damaged entry. | Error | Select Damaged Entries |
| An entry where the disk or the server failed, and none that is damaged | An entry in “report.zip” could not be read. | Error | Select Unreadable Entries |
| An archive that is damaged after its last complete entry | “report.tar” is damaged after its last complete entry. | Error | None |
| Entries whose data is in a file that is missing, such as a cabinet beside an installer. The alert names the file | Some entries in “Setup.msi” could not be checked. | Warning | Select Unchecked Entries |
| Encrypted entries, or a method ArcForge does not read | Some entries in “report.zip” could not be checked. | Warning | Select Unchecked Entries |
| A limit stopped the test | The test of “report.zip” stopped before the end. | Warning | None |

The alert ends with OK, its default. The Windows task dialog lists the entries and their reasons under **See details**, and the Linux dialog under **Details**. The action selects the entries in the list and opens the folders they are in, and the inspector shows each entry's result, such as “Damaged: the CRC32 does not match”. A result belongs to the version of the archive it tested: opening the archive again, Revert to Saved, a staged edit, a save or a change to the file on disk drops it. While the alert is open, Test Archive is unavailable.

Escape and the close button choose OK on Windows and Linux. AppKit gives Escape only to a button named Cancel, so on macOS the alert closes with Return or a click.

On macOS, if a single entry is damaged, the alert shows its name and
the reason even with Details collapsed. Long paths keep their filename
visible. Details retains the full path and reason. **Select Damaged
Entries** reveals the exact record and shows the failed test first in
the Inspector. If ArcForge detects that the archive has changed on disk,
it discards the old selection request.

The Mac report counts read errors separately from confirmed damage.
Test Archive checks the saved file. If all affected records are already
marked for deletion, the alert explains how to undo the deletion and
leaves the selection alone.

A listing from Scan for Entries can be tested too. Its entries are checked against their own headers, and even when all of them are intact the result says the archive is still damaged, because its directory is missing.

Windows shows the error or warning icon in alerts that report a problem, and none in a question such as the unsaved-changes alert, following the Windows guidelines. The GNOME message dialog on Linux has no icon, as the GNOME guidelines and libadwaita intend; the zenity fallback shows its error or warning icon for the same alerts and its question icon for questions. macOS alerts keep the application icon, which is what AppKit shows for every alert that does not risk data loss.

### Help

Open **Help** from the application menu. On macOS, AppKit adds a search field.

- **ArcForge Help** (Command-? on macOS, **View help** or **Help** with F1 on Windows and Linux) opens this guide online, at the commit a release bundle was built from, or at `main` for a development build. **ArcForge Unpacker Help** opens the [unpacking guide](unpacker.md) for that edition.
- **Release Notes** and **License and Notices** open [release-notes.md](release-notes.md) and `THIRD_PARTY_NOTICES.md` from the bundle when available. If either file is missing, the command opens its copy on GitHub. On a Mac, the app includes the notices. The release notes can be beside the app in the downloaded ZIP, so moving just the app may require a connection to read them.
- **Report an Issue…** opens the project's new-issue form with the ArcForge version, edition when applicable, operating system and architecture in the URL. GitHub receives those details when the form opens. Review the report before submitting it.
- **Copy Diagnostics** puts on the clipboard the version, the build's commit, the operating system, the renderer and display scale, the menu presentation, the providers with their formats, and the settings changed from their defaults. It never contains a path, a file or archive name, or a user or computer name; a test opens an archive with a sentinel name and checks the report.
- **Show Settings File in Finder** (**Open settings file location** on Windows, **Show Settings File** on Linux) selects `settings.json` in Finder, Explorer, or the file manager that answers the `org.freedesktop.FileManager1` D-Bus interface, falling back to opening its folder. Before any setting is saved it shows the settings folder, or says there is nothing to show yet.

What ArcForge did with your archives is in the [Activity window](#activity), not in a log folder.

### Settings

On macOS, choose **ArcForge > Settings…** or press **Command-Comma**.
On Windows, choose **File > Settings…**. On KDE Plasma, choose
**Settings > Configure ArcForge…**. On other Linux desktops, choose
**Edit > Preferences…**. On Windows and Linux, **Ctrl+,** opens the same
window, and searching for either “settings” or “preferences” in **Find a
Command…** finds the command.

Settings has one page per task. On macOS and Linux it stays open beside the archive window. On Windows it is a dialog of the archive window, which waits until you close it. A change works at once and is saved; there is no OK button.

| Page | What it has |
| --- | --- |
| General | Appearance, how sizes are written (KB of 1,000 bytes or KiB of 1,024), relative dates, hidden items in Files, every volume of a set |
| Toolbar (Windows and Linux) | Whether the toolbar is shown, its labels, and which buttons it has in which order. macOS has its own Customize Toolbar |
| Columns | Which columns the archive list has, and their order |
| Extracting | Leave out the download mark, what Extract does with macOS metadata |
| Creating and Saving | The ZIP write limit |
| Opening Files | The filename encoding of the open archive, the types that are not archives, the applications chosen in Open With |
| Formats | What ArcForge can do with each format, what does it, and which application opens it |
| Places | The folders you added to Files and the Move menu: add, remove, reorder and rename |
| Filters | The saved [filters](filters.md): make, edit, rename, duplicate, remove and copy as JSON |
| Presets | The saved [presets](presets.md) for new archives and for extractions: make, edit, duplicate, remove, import and export, and choose the defaults |
| Passwords | Forget every remembered password, where the system has a password store |
| Advanced | Concurrent operations, how long to keep the activity log, Show Activity, Reset Settings |

The search field finds a setting by its name, its explanation or a synonym, such as "quarantine" for the download mark, and shows the page with the result marked. Each setting says in one line what it does. Settings lists only what ArcForge can do now.

**Reset Settings…** asks first. It returns every choice, the panes and the folders in Files to their defaults, removes the saved filters, and leaves archives and remembered passwords alone. The settings are in `settings.json`; Help > Show Settings File selects it. A damaged file, or one with values from a newer version, gives defaults for what cannot be read, and ArcForge does not overwrite a file it cannot read.

On Windows, pressing Escape in the reset confirmation returns to Settings. Confirming returns to General. Reset is unavailable while the settings file cannot be read or belongs to a newer version.

If the Settings page in ArcForge for Windows reports that it could not read `settings.json`, changes and Activity stay in memory. Choose **Open settings file location** to find the original. After repairing it, choose **Retry**. ArcForge reads the file again in the background. A failed read leaves the file alone. A successful read replaces temporary choices with the repaired preferences on the same page. **Back to archive** returns to the current document.

#### Formats

The page has a row per format, and one for Android packages, with its extensions, what this build can do with it on this computer, and the application the system opens it with. The column says "Extract" for a format that can be browsed, extracted and tested, and names these only when one is missing. Select a row to read which provider does the work and its version, every operation with its limits, and the reason when a part is unavailable here. The [format page](formats.md) has the same records. Filters narrow the list to formats ArcForge can create, can edit, or opens by default.

Click a column title to sort the list by that column. A second click turns the order around, and the title shows the direction. The order ignores case, compares the numbers in a name by their value, and puts formats without a value in that column last both ways. For example, a format without an extension is last under Extensions, and one without an application is last under Opens With. Until you click a title, common formats come first.

**Search Formats**, the field over the list, finds text in every column, in all the extensions of a format, also those that the column has no room for, and in its other names. `.xz` and `xz` find the same formats. Several words must all match. The search works together with the filters. The arrow keys move through the found formats while you type, and Escape clears the search. A selected format stays selected when the order changes. When a search or a filter hides it, its details go away, and they come back with it. The order and the search stay while you look at another page, until you close Settings.

The column titles and the search field work with the keyboard. On Windows and Linux, Tab goes from the search field and the filters to the titles, the Left and Right arrow keys choose a title on Windows, and Space or Return sorts by it. On macOS, VoiceOver and Full Keyboard Access press the titles.

- On macOS **Always Open with ArcForge** makes ArcForge the default application for the types of the selected format. macOS may ask you to confirm each one, and ArcForge must be in an application bundle. It needs macOS 12 or later.
- On Linux the same button sets the default with `gio mime`, or with `xdg-mime` when `gio` is missing. It needs the installed desktop entry.
- Windows does not let an application change this. The button opens ArcForge's page in the Default apps settings of Windows, where you choose.

#### Types that are not archives

A DOCX, XLSX, ODT, EPUB or Pages file is a ZIP inside, but you normally want the document. **Opening Files > Not archives** lists such types; by default they are `docx`, `docm`, `xlsx`, `xlsm`, `pptx`, `pptm`, `odt`, `ods`, `odp`, `pages`, `numbers`, `key` and `epub`. For a type on the list:

- A file that the system hands to ArcForge, a file named at the start and a file dropped on the window ask before they open as an archive. **Open as Archive** shows the contents.
- Files does not list it as an archive.
- Opening such a file inside an archive uses its application. **Open as Archive** in the context menu still shows the contents.
- Dropped into an archive that can be edited, it is added like any other file.

File > Open does not ask, because you chose the file there. Separate the extensions with commas or spaces. An empty list turns the question off.

### Operations that run at once

Testing an archive, extracting, converting and writing a new archive run beside the window. While a test or a conversion runs, and while an extraction runs in the background, browsing, previews and other operations go on. Once an extraction starts writing, choose **Continue in Background** in its progress sheet to free the archive window. On Linux this control is in the owned GTK progress window when the helper and window owner are available. The same operation keeps its progress and **Stop** in Activity. The status bar shows a running operation with its progress and **Stop**, or **N Operations…** when there are several, which opens Activity. Progress shows the bytes done and the current file, the percentage only when the total is known, and the speed once a second has been measured. It shows the time left only when the total is known, the archive is not read as one solid stream, and the speed has held steady for 5 seconds.

Use **Settings > Advanced > Concurrent operations** to choose how many
archives each window can create, extract, test or convert at once. **Automatic**
starts one operation for every two processor threads, with a minimum of one
and a maximum of four. Choose **1** to run one at a time, or **2**, **3** or
**4** for a fixed limit. A higher limit can start queued work immediately.
Lowering it lets running operations finish. The choice survives a restart.
Up to 64 more operations can wait in the queue.

A question about memory, conflicts, a password or macOS metadata frees a
slot for unrelated work. With a fixed limit, an answered operation may show
**Queued** until a slot opens. In **Automatic**, an interrupted decoder can
resume immediately, even while another operation uses its slot.

Memory alerts come one at a time: a second operation's question waits until the first is answered. An operation asks about memory only while its archive is open in the window; otherwise it ends with the reason and writes nothing. **Stop** ends an operation that waits for an answer at once; on the extraction the sheet shows, or the archive New Archive writes, it acts as their own Stop. A password is asked before an operation starts, or, when the archive turns out to need one, before it starts again. Operations that write the same folder, or the archive that another one reads, run one after the other. Save waits for no operation: it refuses while one still reads the archive. Extracting again while an extraction writes moves the first one to the background, and its result appears in the status bar and Activity. Closing the window stops the operations and waits until they have ended. Operations are not kept across a restart; Activity keeps the result of each one that ended.

### Activity

The Activity window lists what ArcForge did with your archives: extract, test, create, save, export a listing, repair and rebuild volumes. Open it with **Window > Activity** (Option-Command-0) on macOS and **View > Activity** (Ctrl+J) on Windows and Linux, or choose **Details…** beside the result in the status bar, which selects that operation.

Operations that still run or wait come first, with their progress; **Stop** ends the selected one, and an operation that has not started yet never starts. A row has the start time, the operation, the archive and the result. A canceled or failed operation has a row too. The text under the list is the full report: source and destination, duration, the counts, the warnings and, up to 500 of each kind, the files that were skipped, replaced, kept twice or got a new name. Search and the filters narrow the list. **Copy** copies the report of the selected row and **Copy All** the whole log, for a bug report for example. Read it first: a report has paths. **Show in Finder** (**Open file location**, **Show in Folder**) shows the output, or the archive when there is none.

The log never has a password. For an archive that keeps its file names secret it has the counts only, without the names of its files or the texts of its warnings.

On Mac, **Copy All** includes reports hidden by search or a filter. Use
**Copy** to share just the selected report. **Clear Log…** also works when
only damaged copies remain. Cancel keeps the current report selected.
Clearing the log leaves running operations alone. Their results appear as
they finish. If ArcForge cannot remove a saved copy, Activity explains
the problem and lets you try again.
If ArcForge could not read Settings, clearing affects only this session.
The confirmation says that saved history will stay on disk.

Mac windows using the same profile share finished reports. If you close
a window during extraction, open **Window > Activity** in a remaining
window to see the result and any files left on disk. Stop and questions
about work in progress stay with the window that started it. If the
log changes while you are confirming Clear Log, review it again before
clearing it.

On Mac, **Show in Finder** for an extraction selects the files ArcForge
wrote, including a partial new file. If you stopped a replacement, the
original stays out of that selection. Activity reports the bytes written
to the temporary copy and any problem removing it. If files are missing
or have been replaced, ArcForge warns you instead of showing the new
owners of their names. Older reports, private names, folders without
regular files and large selections fall back to the destination when
available. Activity keeps up to 500 regular filenames per extraction
with a combined limit of 64 KiB.

**Advanced > Keep the activity log** chooses how much stays for the next start: nothing, the last 100 operations or the last 1,000. The log is `activity.jsonl` beside `settings.json`. A damaged file is renamed to `activity.damaged-1.jsonl`, and a new log starts with the operations that can still be read. **Clear Log…** asks first and removes the log with the damaged files that were set aside, never archives or output. The choice to keep nothing removes them too. ArcForge keeps no log on disk while it cannot read `settings.json`.

### Find a command

Every command is in a menu with its shortcut; [commands.md](commands.md) lists them for each system. **Help > Find a Command…** (Ctrl+Shift+P) on Windows and Linux searches them by name, menu or synonym. Enter runs the selected command. A command that cannot run now is listed but unavailable. On macOS the search field in the Help menu finds a command by its name.

### Linux application menu keyboard shortcuts

Press **F10** to open **File**. **Alt+F**, **Alt+E**, **Alt+V**, **Alt+G**,
and **Alt+H** open **File**, **Edit**, **View**, **Go**, and **Help**.
On Plasma, **Alt+S** opens **Settings** between **Go** and **Help**. Use
**Left** and **Right** to move between headings, **Up** and **Down** to
highlight items, and **Enter** to choose. **Right** enters a highlighted
submenu and **Left** returns from it. **Escape** or **F10** dismisses the
menu and returns keyboard focus to the previous control. **Shift+F10**
opens the archive row menu when the application menu is closed.

## CLI use

The command-line program is `afc`. On its own it shows the commands used
most; `afc --help` lists all of them, `afc COMMAND --help` explains one with
examples, and `afc help TOPIC` covers a subject, such as `afc help exit-codes`
or `afc help formats`. Help needs no network, no display and no terminal, and
it is the text of the installed version. `afc completion bash`, `zsh`, `fish`
or `powershell` prints a completion script, and `afc completion --help` says
where to save it.

The archive comes first, then what goes in or comes out. A mistake writes
nothing, exits with code 2 and names one next step: the closest command or
option, the missing argument, or the help page.

```sh
afc formats
afc formats --json
afc list archive.zip --json
afc list archive.zip --container --json
afc list archive.zip --csv > listing.csv
afc inventory archive.zip > mc-inventory.json
afc info archive.zip --json
afc test archive.zip --json
afc test archive.zip --entry 0 --entry 3 --json
afc hash archive.zip > SHA256SUMS
afc hash archive.zip --check SHA256SUMS
afc hash archive.zip --entry 0 --expect SHA256 --json
afc preview archive.zip --entry 0 --json
afc convert archive.zip --output converted.7z --dry-run
afc convert archive.zip --output converted.7z --allow-comment-loss
afc extract archive.zip --output new-output --json
afc extract archive.zip --output selected-output --entry 0 --entry 3 --json
afc extract archive.zip --output photos --include '*.jpg' --exclude 'raw/' --list-affected
afc extract archive.zip --into Downloads --dry-run
afc extract archive.zip --into Downloads --if-exists keep-newer --choice Docs/a.txt=replace --json
afc extract archive.zip --output photos --flat --if-exists keep-both
afc delete archive.zip --entry 1 --entry 2 --output edited.zip --json
afc delete archive.zip --entry 1 --in-place --json
afc rename archive.zip --folder Documents --name Manuals --output renamed.zip --json
afc rename archive.zip --entry 0 --name Notes.txt --output existing.zip --overwrite --json
afc move archive.zip --entry 0 --folder Drafts --to Archive --output moved.zip --json
afc move archive.zip --entry 3 --to / --in-place
afc mkdir archive.zip Documents/Reports --output with-folder.zip --json
afc copy archive.zip --entry 3 --folder Drafts --to Archive --output copied.zip --json
afc update archive.zip ~/Reports notes.txt --to Documents --dry-run
afc update archive.zip ~/Reports --to Documents --output with-reports.zip --json
afc update archive.zip ~/Sites/site --to site --mode sync --in-place
afc comment archive.zip --text "Release 2.1" --output commented.zip --json
afc comment archive.zip --text-file notes.txt --in-place
afc comment archive.zip --clear --output plain.zip
afc create Photos.rar Photos --volume-size 700m --recovery-record 3% --recovery-volumes 10%
afc create Photos.zip Photos --volume-size 100m --dry-run
afc create Photos.7z Photos --volume-size 2g
afc create --preset Release --preset-destination Photos --dry-run
afc extract archive.zip --preset Inbox
afc preset list
afc volumes check Photos.part01.rar --json
afc volumes rebuild Photos.part01.rar --output rebuilt
afc repair damaged.rar --output repaired.rar --json
afc list legacy.zip --filename-encoding cp866
afc list broken.zip --filename-encoding windows-1251 --filename-encoding-mode force
afc preview archive.zip --entry 0 --max-bytes 1048576
afc create Reports.zip Reports --after-move-sources Archived
afc list -- -option-like-filename.zip
```

Entry IDs are zero-based central-directory ordinals. They are scoped to an opened snapshot, not derived from decoded paths. `list` includes both an ephemeral `id` for the open snapshot and a reproducible `metadata_revision`; `info` and `preview` expose `snapshot_id` and `metadata_revision`. A revision is SHA-256 over source length, directory location, original central records, footer/comment, and every retained original local fixed header, filename and extra field. It binds entry ordering and the full collected filename evidence independently of decoding policy. It is not a hash of every payload byte.

`--preset` uses the named settings the desktop saved. [Presets](presets.md) has their format, which value wins, and how programs in them are approved.

`list`, `test`, `hash`, `extract`, `delete`, `create` and `update` also choose by rules: names, paths, kinds, sizes and dates. [Filters](filters.md#on-the-command-line) has the options and the JSON form. `--list-affected` prints the entry IDs a filter takes and does nothing else.

Each `list --json` entry also has a `container` object with the provider-neutral facts: `size`, `packed_size`, `checksums` and `codec`, where `null` means the format does not record the value. `list --container --json` prints the [container entry model](architecture.md#container-entry-model) instead: parents, explicit synthetic folders for paths without a directory record, and the same facts. `formats` prints the [format support records](formats.md) with this machine's provider availability.

### Inventory for external adapters

`inventory` writes one compact UTF-8 JSON object followed by LF. The envelope
has schema `arcforge.archive-inventory` and integer version `1`. Readers can
ignore fields they do not recognize within that version and must check the
schema and version before using the data. A successful inventory uses stdout.
Usage and archive failures use stderr with the documented CLI exit codes.
Discard any incomplete stdout object if the process or output stream fails.

| Field | Contract |
| --- | --- |
| `source` | `metadata_revision`, a display label, and the original native path. Decode the path's `hex` as raw bytes for `unix-bytes` or little-endian 16-bit code units for `windows-utf16le`. Pass the reconstructed OS path directly as an argument. |
| `view_revision` | Reproducible SHA-256 over this protocol version, native path, provider identity and variant, metadata revision, and explicit filename policy. Retain the view revision when retaining entry IDs. It guards metadata and interpretation. Payload integrity is checked when bytes are read. |
| `filename_policy` | Effective archive and per-entry decisions. The policy can come from the normal explicit filename options or a metadata-bound filename profile. |
| `capabilities` | The opened provider, format variant, and effective supported operations and codecs. Planned operations stay unadvertised. Entry-level encryption and compression can restrict an otherwise supported operation. |
| `entries` | Central-directory order, with a separate ID for every record, including duplicate names. Each record includes interpreted name and state, raw central-name hex, kind, sizes, ZIP compression method, CRC32, encryption flag, modification-time fields, and POSIX permissions. Unknown time or permissions remain JSON null. |

`name.display` is suitable for display. `name.path` contains the exact
interpreted name for resolved entries and JSON null for provisional,
conflicting, or invalid names. Adapters still validate path safety,
representability, and uniqueness before exposing a filesystem view.

### Verified export of one entry

```sh
afc export entry archive.zip --entry 1 --view-revision VIEW_SHA256 --output member.bin
```

Pass the native archive path, entry ID, and revision from one inventory and
repeat its filename policy options or profile. Any per-entry filename decisions
still require the metadata revision. A different view fails before publication.
The output is exactly the caller's filename in an existing folder. Only regular
files can be exported. The operation reads the selected record, even when
several records use the same name. The provider verifies the output size and
CRC and rejects unsupported codecs and encrypted entries.

The streaming limits bound the entry count, entry and total bytes, physical
archive reads (including source revalidation), and elapsed time. The CLI
first opens archive metadata under the separate inventory limits. The export
uses an exclusively created stage on the destination volume and rechecks the
source metadata before publication. The stage is a private folder or, on a
[volume that keeps no owners](#volumes-without-owners-and-permissions), a
hidden file beside the output. Publication is an exclusive rename. Where the
file system has none, it is a rename over an empty placeholder that ArcForge
created under the name and checks just before.
On macOS and Windows the export carries the source download mark when present.
The export fails if that mark cannot be saved. macOS applies inherited file
ACLs before publication. An ACL that prohibits the final rename causes the
export to fail. Windows requires a filename that ordinary Windows applications
can open and refuses device names.
Existing output files, directories, and links cause a conflict. An adapter
must choose a new output name. Ordinary `extract` has its own selection,
path, conflict, and publication rules.

Success is one compact JSON object followed by LF with `kind: "entry_export"`.
Its `data` contains `entry_id`, `view_revision`, `bytes_written`,
`crc32_verified`, and `warnings`. Errors go to stderr with the documented exit
codes. Decode, integrity, cancellation, and source conflicts leave the requested
name untouched. If ArcForge cannot safely clean up its stage, the structured
result includes a warning. A publication whose name cannot be confirmed
reports a destination error.

#### Midnight Commander temporary export

The macOS and Linux core expose a separate API for an extfs adapter. The
adapter passes the host process's `MC_TMPDIR` and the exact callback path to
`McTemporaryOutput::open`. The path must be a direct child with the MC extfs
temporary filename shape.
MC may omit the sanitized basename suffix, so the prefix plus six random
characters can be the complete filename. The directory must be owned by the user with mode
`0700`, and the empty placeholder must be a mode-`0600` regular file owned by
the same user with one link. macOS also checks for extended ACLs. The adapter
must obtain these paths from the host callback. Filesystem checks establish
the write boundary and the caller supplies the host context. The open file
takes an exclusive `flock`. A lock that is held is tried again for up to two
seconds, because a process that another thread starts holds a copy of every
open file until it runs its program; a lock held longer is another writer, and
the export does not start.

`export_entry_to_mc_temporary` checks the same entry ID, revision, stream
limits, and CRC as ordinary entry export. It decodes to a private stage,
then writes the verified bytes through the held placeholder descriptor.
It flushes those bytes and rechecks the archive, placeholder, and name
before it returns success. On macOS, the source quarantine can be added at
the end. A different existing quarantine mark is preserved and the export
fails. On a failed transfer, ArcForge resets its data only when the held
placeholder has its expected length and modification time and still has one
link. A detected competing write, added link, or failed reset is reported.
An unrelated replacement at the name is preserved.

This contract requires a host that waits for the helper and rejects its
failure before consuming the temporary file. The host owns cleanup after
forced termination and F5 placement, metadata, and conflict handling at
the final destination. Support for stock MC archive panels remains gated
on the [extfs compatibility checks](https://github.com/stokaro/arcforge/issues/28).
The public `export entry` command always requires a new file.

### Filename policy and metadata revisions

For a per-entry override in another invocation, pass the revision from `list` or `info`:

```sh
afc list mixed.zip --json
# Substitute the metadata_revision returned above:
afc list mixed.zip --metadata-revision REVISION --entry-encoding 3=windows-1251 --json
afc preview mixed.zip --entry 3 --metadata-revision REVISION --recover-entry 3=cp866 --json
afc list mixed.zip --metadata-revision REVISION --entry-name 3=local-unicode:0 --json
```

`--entry-encoding` sets a fallback for that ordinal; `--recover-entry` overrides declarations explicitly. `--entry-name ID=CANDIDATE` selects one validated representation from that entry’s `name.candidates` list, preserving its provenance. All three require `--metadata-revision`. A changed revision fails without success output. A representation choice cannot be combined with an entry encoding/recovery choice for the same ID. Repeated conflicting options, unknown codecs, invalid IDs, and recovery without a concrete codec are errors. A syntactically valid but absent/invalid candidate remains unresolved; it never silently falls back. `--metadata-revision` may also guard list, info, preview, extract, delete, rename, move, new-folder, test, hash and export-listing requests. IDs without a revision select the archive as opened by the current invocation.

When an archive does not open, the CLI reports the same case as the desktop alert with its own exit code, and JSON errors add `data.open_failure` with `kind` (`empty`, `not_archive`, `incomplete`, `unsupported_format`, `unsupported_layout`, `damaged`, `broken_archive`, `unreadable`, `changed`, `provider_unavailable`, `wrong_password`, `password_required`, `interpretation_required`, `missing_sidecar`, `sidecar_denied` or `other`), the detected `content` or `format` where known, the `layout` not read (`split_zip`, `rar_recovery_volume`, `enclosed_rar_volume` or `installshield_volume`), the `interpretations` to choose from, the `sidecar_kind`, `reference`, `searched` folders, `reason` and `selectable` of a missing or refused file, with `native_reference`, the name's bytes as the file system has them (`encoding` and `hex`, as the inventory's `native_path`), so a script can pass back a name that is not UTF-8, and the `technical` reason. The text names the file to give with `--sidecar NAME=PATH`; a name with anything but letters, digits and `._+-,@%:/` is shown quoted for a POSIX shell, as `$'…'` with `\xNN` for a byte that is not UTF-8 or not printable, so it can be pasted back as the same bytes. On Windows a `NAME=PATH` with a space or a character that cmd or PowerShell treats specially is shown in double quotes as a whole, because PowerShell splits `"NAME"=PATH` after the closing quote. `--scan-entries` makes `list`, `info`, `preview`, `extract`, `test` and `hash` read the entries from their local headers, as Scan for Entries does; its snapshot reports the format `zip-recovered` and supports nothing else.

```sh
afc list Download.zip
# error: “Download.zip” is incomplete.
# The end of this ZIP archive is missing, ... (exit code 8)
afc extract Download.zip --scan-entries --output recovered
```

### Archives inside files

ArcForge starts with the file signature. A compressed stream whose first decoded block is a TAR header opens as the TAR, with the stream as an alternative (`--open-as gzip`). A supported [program or object file](object-files.md) opens in its outer view. Use Open As for a checked archive appended to a program. A PDF opens as a document, and `--open-as pdf` lists [the files in it](pdf.md). A stub without an outer view or a sectionless ELF opens a single checked payload directly. When a file has no default [interpretation](architecture.md#sources-detection-and-nesting), as with a ZIP appended to an image, the error lists the choices with their IDs and evidence and exits with 16.

For a [headerless compressed stream](streams.md#headerless-input), use
`--open-as deflate-raw` or `--open-as lzma2-raw` when you know the format.
ArcForge cannot detect either one. Both report unchecked data.

`--open-as INTERPRETATION` chooses one, by the ID the error or `info` gives (`zip@4096`), or by a format, label or provider that names exactly one. When none of those match, a format family names the interpretations whose ID starts with it, before the first `-` or `@`: `--open-as tar` chooses `tar-pax@0`, and `zip`, `rar`, `gzip` or `split` work the same way. Case does not matter. A choice that names none, or more than one, such as `zip` for two ZIP archives at different offsets, exits with 16 and lists them again.

`--inner ID[=INTERPRETATION]` opens entry `ID` of the archive as an archive and runs the command on it. Repeat it to go one archive deeper each time; each step can choose its own interpretation after `=`. A [disk partition](disk-images.md) can open as a bounded byte range. Other entries and readers that require a separate file use a private temporary copy of just the selected entry. The command removes the copy when it ends. The copy is kept in a private folder of the process's temporary session (see [temporary copies](#temporary-copies-and-recovery)): mode 0600 in a 0700 folder on Unix, and on Windows a folder whose protected access list grants only its owner, which the copy inherits. If the process is killed, the desktop's next start offers to delete what it left, without naming the file. Ctrl+C, SIGTERM and closing the console window stop the command and remove the copies before it ends; on Unix it then ends by the signal, which a shell reports as 130 for Ctrl+C, and on Windows it exits with 130 ([work over an opened archive](#work-over-an-opened-archive) describes the two steps). The command then also removes its own session folder in the private temporary folder, as it does when it ends normally, so running the CLI leaves nothing there.

Opening an entry as an archive is work the user started and can stop, so by default it has no size, time or depth limit. A copy stops, with an error that names the temporary folder and the reserve, while the volume of the temporary folder keeps 256 MiB free, or a twentieth of a volume under 5 GiB, the same rule as [extraction](#default-extraction-limits): before writing when the entry's recorded size would not fit, and every 32 MiB while writing. Two protections stay: buffers held in memory at once are capped at 64 MiB, and an entry whose copy has the same length and CRC-32 as an archive it is inside is refused, so no chain of opens can go round forever. A solid RAR decodes the members before the entry; that work counts as decoded bytes and can be canceled at any point. `--max-spool-bytes N` bounds one copy for a script; it is off by default, and nothing in the chain, a retry or a failed attempt resets it. `--max-read-bytes` and `--time-limit-seconds`, when a script gives them, bound the outer open, each copy and each inner open together, and the command's operation gets what they left ([bounded format support](#bounded-format-support)). The copy keeps the enclosing file's download mark where the system has one. If the enclosing file changes while the command runs, the command fails with `source_changed`.

Scripts can also bound the whole nested traversal. These positive integer options require `--inner`.

- `--max-inner-depth N` counts archive levels below the selected file. A value of `1` permits the first inner archive.
- `--max-inner-decoded-bytes N` caps cumulative decoding when copying nested entries from ZIP and 7z. Each enclosing archive in the copy chain must use one of those providers. Bytes decoded to reach a solid 7z member count toward the cap even if they are discarded. Retries share the same budget.
- `--max-inner-temp-bytes N` caps the temporary spool bytes held at once. Enclosing copies still count while their child is open. `--max-spool-bytes` can additionally cap each individual copy.

When a limit stops an inner open, the CLI reports the entry and the enclosing archive. An extraction requested from that inner archive does not create its destination.

An archive after a program, other than a self-extracting RAR, and every `--inner` archive are read-only: an edit command fails with exit code 4 and an `unsupported` error that gives the reason. `info` shows the archives it is inside, how it was opened when that was not by the signature at its start, the evidence and the other interpretations; `info --json` adds `location` (the selected file and one layer per archive, each with its `entry` (`entry_id`, `name`, `parent_snapshot`, `parent_revision`, `parent_provider`), `interpretation`, `format`, `read_only` and `alternatives`), `nesting_path`, and `capabilities.read_only`. Two entries with the same name keep their own IDs in it.

A failure inside an `--inner` archive names the entry and the archives around it, with the exit code of the error; JSON adds `data.inner` with `index`, `entry_id`, `name` and `inside`.

```sh
afc list picture.png
# error: “picture.png” has an archive inside it.
# ...
# Choose one:
#   --open-as zip@700    ZIP end record at byte ... whose central directory and first local header are where its offsets say, ...
afc list picture.png --open-as zip@700
afc info outer.zip --inner 1
# Inside: outer.zip › inner.zip
# ...
# Read-only: yes: This archive is inside “outer.zip”. ...
afc extract outer.zip --inner 1 --inner 0=zip --output out
```

JSON uses `{ "kind": "list|info|preview|extract|extract_preview|delete|rename|move|new_folder|comment|test|hash|hash_check|export_listing", "data": ..., "schema_version": 1 }`; the [command-line contract](automation.md#command-line-contract) gives the envelope, its versioning and what each stream holds. Extraction success data contains `snapshot_id`, `metadata_revision`, and `report`. A failed or cancelled extraction after destination creation includes the complete report in `data.extraction` on stderr, with exit code 4, or 130 or 143 when a signal stopped it; preflight errors have no extraction report. Archive failures produce `{ "kind": "error", "data": { "exit_code": 4, "error": ... }, "schema_version": 1 }` on one line of stderr with empty stdout. Planned operations also return the error envelope when `--json` occurs before `--`, with exit code 3 and a `not_implemented` error containing the command name and message. The CLI rejects the operation before interpreting any input path. Usage errors are text on stderr, and with `--json` before `--` an error of `kind` `usage` with the `message`. `extract --dry-run` returns `extract_preview` with exit code 0, also when outputs are blocked.

| Exit code | Meaning |
| --- | --- |
| 0 | Success |
| 1 | Output failure |
| 2 | Invalid usage |
| 3 | Planned operation |
| 4 | Archive failure or digest mismatch |
| 5 | The file is empty |
| 6 | The file is not an archive |
| 7 | A known archive format that this build does not read, or a layout it recognizes and does not read from where it is: a file of a split ZIP that cannot be read with its set, a RAR recovery volume, or one volume of a RAR set inside another file (`unsupported_layout`) |
| 8 | A ZIP whose end record is missing (incomplete) |
| 9 | A ZIP whose directory cannot be used (damaged), or an archive in another format this build reads whose headers cannot be (`broken_archive`) |
| 10 | `test`, `hash` or `volumes check` found an entry or volume damaged, or a digest that differs; the report is on stdout |
| 11 | `test` or `hash` found nothing damaged but could not check every entry, or `hash` left a path out of its list, or `extract` left out something that was asked for: an entry that is damaged or that ArcForge cannot read, a device, a pipe, a link that it does not create or a path out of the destination. It is also given when the archive could not be read to its end. The report is on stdout |
| 12 | A limit stopped `test` or `hash` first; the report is on stdout |
| 13 | The reader of the format does not work on this computer, such as one whose codec failed its self-check. The message says which and why. |
| 14 | The password is wrong: the archive's check value refused it, or the data it decrypted failed its checksum, which damage would also cause (`data.open_failure.evidence` is `check_value` or `checksum`). |
| 15 | A password is needed and none was given: the archive's headers are encrypted, or the operation reads an encrypted entry. |
| 16 | The file can be read in more than one way, or holds an archive that does not start it; choose with `--open-as`, or with `--inner ID=` for an inner archive (`interpretation_required`). |
| 17 | A file the archive needs beside it, such as its next volume, is missing (`missing_sidecar`). |
| 18 | A file the archive refers to was refused: a path with a folder or `..`, an absolute, drive or device path, a link, a file with more than one name, a folder ArcForge may not read, or a cycle (`sidecar_denied`). |
| 19 | The archive work succeeded, and an action the user asked for after it was not done. The result is on stdout, with each action in `data.post_actions` ([post-actions](post-actions.md)). |
| 130, 143, 129 | A signal stopped the command (`cancelled`): 130 for Ctrl+C, 143 for SIGTERM, 129 for SIGHUP, which the terminal sends when it closes. On Unix the process then ends by the signal, and this is the status a shell reports for it; on Windows Ctrl+C, Ctrl+Break and closing the console window exit with 130. The JSON `exit_code` is the same number. |

Codes 16 to 18 are given by the open of the selected file and of each `--inner` archive. ArcForge resolves the files beside an archive through one resolver that accepts only plain names in the archive's folder, or a file the user chose with Choose File… or `--sidecar NAME=PATH`; RAR volume sets and numbered byte splits (#84) use it, so their missing parts give 17 and refused ones 18. Codes 5 to 9 and 13 are given only when the archive does not open; a file that cannot be read, a file that changed while it was read (`changed`) or a limit keeps 4, and a cancelled open gives 130 or 143. Codes 14 and 15 are also given when `preview`, `extract` or `export entry` stops at an encrypted entry; `test` and `hash` report a wrong password per entry and keep 11. Before these codes, every failure to open gave 4.

### Metadata policy

ZIP and ZIP64 expose metadata rules for the running platform. The JSON
variants in `doctor --json` include `metadata_policies`. A plan or result
returns the applicable `metadata_policy`, and the text dry runs describe
its actions. The native reviews summarize the same rules next to the
planned changes. The rules describe supported behavior, and per-entry rows
report the values and fields the operation actually observed.

| Operation | Metadata policy |
| --- | --- |
| Create | Store eligible modification times and map disk permissions to ZIP attributes. Ownership, ACLs, extended attributes, resource forks, and other timestamps stay on disk. Batch creation reports these rules once for the group. |
| Update and Save | Keep supported fields and raw comment bytes for retained records except where an edit changes them. A symbolic link's record and stored target are kept, also when it is renamed, moved or copied. Disk replacements use the reviewed time and permission mapping. Each replacement row names the old extra fields it removes. Unknown retained extra fields block the rewrite. |
| Convert filenames | Rewrite selected name and comment representations and list their superseded Unicode fields. Keep other supported ZIP fields and unselected raw records. The preview checks the proposed output before staging. |
| Extract | Give files and folders the times and permissions of the archive, less the umask, or explicitly restore supported timestamps and exact permission bits. On Windows the destination supplies permissions. Comments and extended archive metadata stay in the archive. Symbolic links and hard links are created under the [link rules](#links); special files are not. |
| Portable cleanup | The cleanup preview lists verified Finder or AppleDouble artifacts and the metadata each removal would discard. The subsequent Save uses the ordinary rewrite policy. |

These rules cover archive records and extracted entries. Filesystem
attributes on the ZIP file itself follow the Save or Save As publication
rules. [Outer ZIP file metadata](https://github.com/stokaro/arcforge/issues/252)

Use `--dry-run` with `delete`, `rename`, `move`, `copy`, `mkdir`, or
`comment` and the intended `--in-place` or `--output` destination. For
`update`, `names convert`, and `cleanup`, providing a
destination adds a `data.rewrite` object to the existing JSON plan when
there is an applicable rewrite. A plan without a destination keeps its
existing layout. All of these previews leave the filesystem untouched.

The review lists removed optional extra fields by header, changes to
UTF-8 flags, and the destination's publication mode. The archive file's
filesystem attributes appear separately from its ZIP fields. If staging
is needed to test filesystem support, the report marks the effect as
conditional or unverified. A dry run always has `stage_verified: false`.

```sh
afc rename legacy.zip --entry 0 --name Guide.txt --in-place --dry-run --json
afc rename legacy.zip --entry 0 --name Guide.txt --in-place --expect-rewrite REVIEW_ID
afc update legacy.zip Guide.txt --output copy.zip --overwrite --dry-run --json
```

For optional confirmation, pass the plan's `review_id` as
`--expect-rewrite` with the same command and destination. This local
identifier binds the edits and the observed source, inputs, and destination.
An inapplicable or changed review, or a verified metadata loss discovered
while staging, stops publication. The preview omits the approval
identifier if stable file identities or disk input change times are
unavailable. The dry run reads ZIP and filesystem metadata. The Save
transaction verifies payloads when writing and reopening the private stage.
Portable cleanup still requires its separate `--expect-plan` content proof.
[#256](https://github.com/stokaro/arcforge/issues/256)

[Metadata preservation and cleanup](https://github.com/stokaro/arcforge/issues/44)

### Creating an archive

Choose **File > New Archive…**, or press **Command-N** on macOS and
**Ctrl+N** on Windows and Linux. One window asks six questions on six pages.
The list at its side shows the pages with what is chosen on each, and every
page can be opened at any time. The
[decision](decisions/new-archive-assistant.md) has the reasons.

| Page | What is on it |
| --- | --- |
| Files | The chosen files and folders, all their contents, and what is left out with the reason. Files can be dropped on the window. **Leave files out** has the saved filters and what Git ignores. |
| Purpose | What the archive is for, which chooses the format, or the format itself. The presets for new archives are here too. |
| Compression | One slider from Faster to Smaller. **Advanced** has the settings of the format: ZIP64 and the [ZIP write limits](#zip-write-limits), the version and solid mode of a RAR, block size, dictionary, threads and processor of a 7z, the header format of a TAR, and what the format keeps of a file. |
| Protection | No password, a password for the files, or one that hides their names too. |
| Parts | One file or several parts, recovery data and spare parts. |
| Save | Name, folder, one archive for each item, what happens afterward, and a summary of everything. **Save as Preset…** keeps the choices as a [preset](presets.md). |

**Create** works on every page as soon as there are files and a folder. The
folder is that of the first file until another one is chosen. So files that
are dropped on the window can become a ZIP beside them with one click.
Return goes to the next page, and on the last one it creates.
Command-Return or Ctrl+Enter creates on every page, and Escape cancels.

A choice that the format does not have stays on its page, turned off, with
the reason and a button for a format that has it. A change of the format
keeps every choice that the new format has too. The others are named on the
page Purpose and in the summary, and they come back with the format.

The name follows the format, and the format follows the name (#549, #502).
Another format replaces the longest known suffix at the end of the name. A
typed suffix of another format chooses that format: `Notes.rar` typed for a
ZIP is a RAR archive. A two-part suffix counts as a whole, so `Notes.tar.xz`
is a TAR with XZ. A name without a known suffix gets the one of the format:
`Report.txt` becomes `Report.txt.zip`. One exception is the name of the only
file: a gzip file of `Notes.tar` is `Notes.tar.gz`.

ArcForge never replaces a file with a new archive. When the name is taken,
Create asks and offers the next free name, such as `Notes (1).zip`. Parts of
an earlier archive that would be read as parts of the new one are named
before anything is written. On macOS, for a split ZIP, **Use Free Name**
chooses a common name for all parts and checks the set again. If a new
part appeared in the meantime, ArcForge asks again. Cancel returns to
the original name with its text selected. The old files stay in place.
For other multipart formats the question can also offer to move the
earlier parts to the Trash.

On macOS, the Parts and Save pages for a single split ZIP show the
estimated count, example part names and the file to open. Keep all the
parts together. Open the last file (`.zip`) for native ZIP volumes or
the first file (`.zip.001`) for numbered pieces. After the new archive
opens, Edit disables Undo and Redo until there is an edit. Text fields
keep their own undo history. Command-Z with About in front cannot
change the document behind it.

Files that cannot be packed are listed under **Left Out**, and the button
says **Create Anyway** then. The ZIP write limits can refuse the files as a
whole; the page Files says so and offers **Remove Limits**. The other
formats have no such limits.

While the archive is written, the window is closed and the archive window
shows the progress with Stop. The document that was open stays until the new
archive is checked and published. It opens then with a clean edit history.
One archive for each item leaves the open document as it is and lists the
archives it saved.

On macOS, **More Options** makes room for the list of steps. A status
message that cannot fit between buttons appears above them. Canceling a
name conflict returns to the same choices without writing any files.
The report makes room for wrapped paths and scrolls through longer lists.
**Done** closes the list and keeps the original selection. **Show in Finder**
selects all the saved files together, including parts on other pages.
If the batch stops, the report
also names the inputs that still need attention. If ArcForge could no
longer verify the destination folder when it stopped, the report shows
the paths used at the time and offers no Finder action.

After ArcForge publishes a set of volumes, Stop cancels opening it, even
while the Mac prepares the first list of entries. The saved files stay
where they are. ArcForge skips follow-up actions and keeps the inputs.
The Mac report lists every part, including RAR recovery volumes, and
**Show in Finder** selects them together.

On the Mac, Activity shows **Opening the new archive** without a
percentage because each read can start counting from zero. If you
close the window as the last part is saved, the Stop Writing warning
goes away once opening starts. The window waits for the reader to stop.

The format, its settings and the folder are remembered for the next archive.
A password, the name, the parts, the filter and what happens afterward are
not. A default preset comes before what is remembered. For the memory that a
7z needs and how the ZIP levels differ, see
[ZIP and 7z creation settings](verification/creation-settings.md).

On macOS the window is a sheet on the archive window. Compress in the Finder
opens it alone, and the archive window comes when the archive is written. On
Linux ArcForge draws the window, and the password is typed in the prompt of
the desktop.

```sh
afc create project.zip notes.txt project --dry-run --json
afc create project.zip notes.txt project --compression deflate --level 6
afc create --each Archives --format zip notes.txt project
```

The name of the new archive says its format: `project.zip` is a ZIP and
`notes.txt.gz` is one file in gzip. `--format` is needed only for a name
without a known suffix, or for RAR 4. A name whose suffix belongs to another
format is refused, and so is a create without inputs: an empty archive is not
written by mistake.

`create FILE.gz FILE`, and the same with `.zz`, `.bz2`, `.xz`, `.zst`, `.br`
or `.lz`, compresses one file as a single-file stream instead of a ZIP; see
[single-file streams](streams.md#writing). New Archive lists the same formats
under **I choose the format myself**. With `--each DIR` and
`--format` in place of the archive name, each selected file becomes a stream of its own,
and a selected folder is skipped; see
[Separate Outputs](streams.md#separate-outputs).

#### RAR archives

`create FILE.rar PATH...` writes a RAR 5 archive and
`--format rar4` the RAR 2.9 to 4 format, for readers older than RAR 5.
`--level 0` stores the files; levels 1 to 5 are RAR's Fastest, Fast, Normal
(the default), Good and Best. `--solid` compresses the files as one stream,
as `rar -s` does: similar files take less space, and opening or extracting
one file decodes the files before it. New Archive has the level on its page
Compression, and the version and Solid under **Advanced** there. One archive
for each item writes ZIPs or single-file streams, not RAR, 7z or TAR archives.

```sh
afc create project.rar notes.txt project --solid
afc create old-readers.rar project --format rar4 --level 5
```

The inputs are planned and checked as for a ZIP: links and devices are
skipped in the review, and each file is reopened and must keep the planned
identity, size and modification time while rars reads it. Every time rars
opens a file it must have the change time it had the first time, so all the
bytes rars reads come from one unchanged file, including the samples rars takes
from a file of 1 MiB or more to see whether it compresses. A change time that
moves during one read is checked by reading the file again, as for a ZIP, but
the next opening still needs the first change time, so a link removed between
two openings stops the write. A read from start to
end in order gives the file's CRC32; a file read twice must give the same one,
and a file rars read only in parts is read once more after writing. The archive is written into a
stage next to its destination, then decoded completely with rars, which checks
every entry against its stored checksum; each entry must also have the planned
name, kind and size and decode to the CRC32 that was read from disk. Only then
is the stage opened as the new document and published under the chosen name.
The ZIP write limits do not apply, as for a stream: the inputs are planned
without them, and the work has no time or size limit, shows progress and stops
when cancelled. Like a ZIP stage, it keeps the free-space reserve of its
volume (256 MiB, or a twentieth of a volume under 5 GiB) and stops, leaving
nothing, before it would use it. rars writes the archive itself, so it is
asked to stop through the same poll as Cancel, within 10 ms of the volume
reaching its reserve, which covers what rars spools beside the archive too;
each volume of a set is also checked as a ZIP stage is, every 32 MiB. New Archive reads the inputs again when another format
has other limits, names or links than the one before. In the CLI the
`--max-*` and `--time-limit-seconds` options apply when given, as they do to
a ZIP: the entries are checked as the inputs are planned, and the time and
the archive bytes read back to check the stage while the work runs, and once
more just before it publishes.

Each entry keeps its modification time and Unix permission bits, and the
archive records Unix as the system that made it. RAR 5 keeps the time to the
nanosecond; RAR 4 keeps local time in 2-second steps from 1980 to 2107 and
leaves out a time outside that range. Ownership, other times and extended
attributes are not stored. A recovery record and recovery volumes are
offered for RAR only; see [RAR recovery data](#rar-recovery-data). A
password is offered for RAR only; see
[encrypted RAR archives](#encrypted-rar-archives).

<a id="rar-volume-sets"></a>
<a id="archives-in-volumes"></a>
#### Archives in volumes

**Several parts** on the page Parts of New Archive, the **Volume size** of a
creation preset, or `create --volume-size SIZE` writes a new archive in files
of at most that size ([#1125](https://github.com/stokaro/arcforge/issues/1125)).

| Format | Files |
| --- | --- |
| ZIP | `name.z01`, `name.z02` and on, and `name.zip` for the last one. With `--volume-kind numbered`: `name.zip.001` and on |
| 7z, TAR, compressed TAR, CAB, WIM, single-file streams | `name.7z.001`, `name.7z.002` and on |
| RAR | `name.part01.rar` and on, or `name.rar`, `name.r00` and on for RAR 4: [RAR volume sets](#rar-volume-sets-and-byte-splits) |
| Self-extracting 7z | Not possible: a program cannot run in parts |

After `.999` the numbers go on with `.1000`, and after `.z99` with `.z100`. A
size is any number of bytes from 64 KiB on. Volumes of a split ZIP have at most
4,294,967,295 bytes, the limit of the ZIP format, so the size for a DVD or a
Blu-ray disc needs numbered files. The settings of the format stay as they
are: levels, passwords, hidden names in 7z, solid blocks and ZIP64.

A split ZIP follows APPNOTE 8.5. No header, descriptor or end record goes over
the end of a volume, only data does, so a volume can be some bytes shorter than
the size. `zip -s 0` of Info-ZIP 3.0, which joins such a set, loses the rest of
an entry when a volume holds a multiple of 16 KiB of its data, also in sets
that `zip -s` wrote, and all of it when the data starts in the volume after its
header. ArcForge ends such a volume one byte earlier, and puts a header only
where data follows it. An archive that needs one volume is `name.zip`, an
ordinary ZIP. Other programs leave the mark of a split ZIP in front of such a
file, `PK00` or the four bytes of a set (APPNOTE 8.5.3 and 8.5.4). ArcForge opens
and changes these files, and a save leaves the mark out.

Numbered files are the bytes of the archive as one file, cut. 7-Zip opens them
as they are, in every format that it knows. For GNU tar, `cabextract`,
`wimlib-imagex` and others, `cat name.tar.* > name.tar` joins them. A command
can also name the first of them:
`afc create Photos.zip.001 Photos --volume-size 100MB` writes numbered files, and `--volume-kind native` with such a name is refused,
as is the name for a RAR. The last file of a split ZIP keeps the name that was
typed, so `Photos.Zip` has the volumes `Photos.z01` and on.

All volumes go into a private stage beside the destination, are read there as
the archive they are and compared with the files on the disk. Then they get
their names together. If that fails, or after Cancel, none of them stays. A
name that another program took meanwhile, or a volume that it replaced, is left
alone and named.

ZIP, 7z, TAR, compressed TAR, CAB, single-file streams and RAR are written into
their volumes from the start. They need the space of the archive once, and a
FAT32 disk takes an archive of any size. WIM is the exception: its writer goes
back to what it wrote, so the WIM is one file first, and the volumes are taken
off its end, one at a time. That needs the space of the archive and of one more
volume, and a file system that holds the whole archive in one file. ArcForge
refuses a stored WIM before it writes when it surely does not fit, in the free
space or in the 4 GiB of a file on FAT32. Files of one size count once there,
as a WIM stores equal files once. In every other case the writer finds out, and
no file stays.

The stage leaves the [reserve](#creating-an-archive) of 256 MiB free. Stored
files are measured before anything is written. So is the number of volumes:
the records of a split ZIP number at most 65,535 of them without ZIP64, and
4,294,967,295 with it. Compressed files that need more are refused while they
are written.

A file in the folder that has a name of the set, such as `name.7z.004` of an
earlier one, stops the create before it starts and is named. It is not
replaced, and it would be read as the next volume. `create --dry-run` says
about how many volumes there will be, with their names, for each archive of
`--each` too. The JSON of a create lists all of them in `report.volumes`.

When the volumes have their names, the archive is there and Cancel does not take
it back. The app then opens it, and reads the volumes where they are, without a
private copy. A numbered set that was opened this way is read-only until it is
opened again. If it cannot be opened, or after Cancel, the app says that the
archive was created and why it is not open.

`create` checks the volumes before they get their names and opens the set again
only to compare it with the files that `--after-trash-sources` or
`--after-move-sources` takes away, and for the JSON of a split ZIP or a RAR.
`snapshot_id` and `metadata_revision` are `null` in the JSON when it was not
opened. If opening fails, `not_opened` says why and the exit code is 19. After
Ctrl+C it says that this was canceled, and the exit code is 130. The archive and
its report are there in both cases.

Any volume opens the set. A missing one is named (exit code 17). For the last
volume of a numbered 7z, ZIP, CAB or WIM, that is so when the archive goes on
after the volumes that are there. A TAR or a compressed stream opens as far as
it goes, and is reported as cut. A file can have a number at its end for
another reason, such as `app.log.gz.002` of a log rotation: one that is
complete opens alone. ArcForge reads a compressed file to its end to know this,
when the volumes that its name asks for are not there.

#### RAR volume sets and byte splits

A RAR volume set opens from any of its volumes: `name.part1.rar`,
`name.part2.rar` and on with any number of digits, `name.rar` with `name.r00`
and on (and `name.s00` past `.r99`), and sets whose first volume is a
self-extracting program (`name.part1.exe`, `name.exe` with `name.r00`). The
other volumes are found by name in the opened file's folder; nothing else is
searched. Each name is tried with its extension in the opened volume's case,
then in the other, as a set copied between systems can mix them. Of the
names a first volume may have, the one that is the first volume of the same
kind of set is taken, so an unrelated `name.rar` beside `name.exe` and
`name.r00` is passed over. Every volume is checked before any file is decoded: its recorded
number must follow the one before, it must belong to the same kind of set,
a file it continues must be the one the volume before ended with (the same
name, encryption, method, size, time and attributes; a size written before
it was known, as RAR writes a file read from standard input, is left out,
whether RAR 5 flags it or RAR 4 writes all ones), and it must not be cut
short. The volume that fails is named. While the set opens, the status
names the volume being read and how many the set has (“Reading archive
metadata… volume 3 of 6”), with the bytes of that volume read; the count is
the volumes named in order beside the first one, known once the first
volume has been read. Files split across
volumes, encrypted and solid sets preview, test and extract. Info lists the
volumes with their sizes, the size of all of them and the volume that was
opened; a file's Info says which volume or volumes hold it. A set inside
another archive is not opened. A missing or damaged volume can be rebuilt
from the set's recovery volumes (`.rev`); see
[RAR recovery data](#rar-recovery-data). A recovery volume opened on its own
is refused as one (exit code 7): a RAR 5 one by its signature, a RAR 3 one by its trailer
or old-style name `name_V_R_F.rev` when a volume of its set is beside it.
Many other files are named `.rev`, so a RAR 3 recovery volume alone, like
them, is not an archive (exit code 6). At most 32 volumes are held open at once; the
others are opened again when they are read, and each must still be the file
that was checked.

A RAR archive in volumes is a volume set: RAR 5 names it
`name.part01.rar` on, RAR 4 `name.rar`, `name.r00` on. Every volume is
written into a private stage beside the destination, the set is opened from
its first volume with the checks above and every file decoded and compared
with what was read from disk, and only then is each volume given its name,
as a new ZIP is (see below). The number of volumes is known only once
the set is written, so before writing, a file in the folder that any
volume of the set could be named as, in any case, refuses the set
(`name.partNN.rar` with two digits or more for RAR 5, `name.rar` and
`name.r00` on for RAR 4); another file, such as `name.rar` beside a RAR 5
set, stays. A file that is already there is never replaced; if one volume
cannot be published, the volumes already published are removed again, and
cancelling, or a volume down to its free-space reserve, leaves no volume. A volume size too small for a volume's headers
and the header of a file to add stops the set with that reason (exit 2 in the
CLI, as for another option that cannot be used), and leaves nothing. RAR 4
sets are not written encrypted, since rars writes no such set: New Archive
says so as soon as RAR 4, parts and a password are all chosen, keeps Create
off and offers RAR 5, and the CLI refuses
`--format rar4 --volume-size` with a password before asking for it.

<a id="rar-recovery-data"></a>
#### RAR recovery data: recovery records, repair and recovery volumes

A recovery record is extra data inside a RAR archive from which damage of up
to about its size is repaired; recovery volumes are files beside a volume
set, `name.part01.rev` and on (RAR 3 and 4: `name01.rev`, or
`name_V_R_F.rev` from RAR 3.0), each of which rebuilds one missing or
damaged volume. ArcForge writes both, repairs from a record and rebuilds
from recovery volumes, as RAR's `-rr`, `-rv`, `r` and `rc` do.

**Recovery data** on the page Parts of New Archive for a RAR archive, or
`create --recovery-record PERCENT`, adds a recovery record of 1% to 100% of
the archive (the page offers 3%, RAR's default, 5% and 10%). Each volume of
a RAR 5 set gets its own record; a RAR 4 set gets none, as rars writes no
record into one, and the page and the CLI say so. For a RAR 5 volume set
**Spare parts** on the same page adds recovery volumes, and `--recovery-volumes COUNT`
or `--recovery-volumes PERCENT%` gives them: a percent counts the data
volumes, rounded up, as RAR counts it, so 10% of 20 volumes is 2. They are
written from the staged set after it is checked, read back, and published
with it under the same rules: no file is replaced, and a failure or Cancel
leaves no volume and no recovery volume. One file and RAR 4 have no spare
parts: the choice is not used then, and New Archive says why.
ArcForge writes the header flags RAR writes, so RAR 7.23 repairs ArcForge's
archives from their records byte for byte and rebuilds their volumes from
ArcForge's recovery volumes, and ArcForge does the same with RAR's.

**Repair Archive…** in the Archive menu, **Repair…** in the alert for a damaged
RAR archive, or `afc repair RAR --output FILE`, writes a repaired
copy of a RAR 2.0 to 7 archive or volume into a new file the user chooses,
and checks it: repaired again, its record must find nothing left to repair.
An archive whose headers are damaged so that it does not open is repaired
from the RAR 5 record found in its bytes. Damage the record does not cover,
such as the main header of a RAR 2.0 to 4 archive, which RAR cannot repair
either, is refused with the reason, as is an archive without a record. A
password reads an archive whose headers are encrypted (`--ask-password`,
`--password-stdin`). The menu item is available only for an open
archive whose main header says it has a record, and Rebuild Volumes… only
for a volume of a set; an archive with neither does not offer Repair as an
operation, and says why.

On macOS, the save sheet suggests a name ending in “repaired.rar” beside
the original. **Repair Copy** checks the new archive before publishing it.
Use a free name. Even if the system asks about replacing a file, ArcForge
will refuse an occupied destination. Cancel leaves the folder unchanged.
If the open archive changes during the save sheet, reopen it before trying
again. If the set changes during **Rebuild Volumes**, review the updated
list before proceeding. Pressing Return on the revised list cannot start
a rebuild.

**Rebuild Volumes…** in the Archive menu, in the alert for a set with a missing
volume when recovery volumes of the set are beside it, and in the alert for
a recovery volume, first checks the set and shows which volumes are missing
or damaged and how many recovery volumes can be used. `afc volumes
check VOLUME` prints the same check and exits 10 when a volume is
missing or damaged; `afc volumes rebuild VOLUME [--output DIR]`
rebuilds them. A set can be named by any of its volumes or recovery
volumes. Each recovery volume rebuilds one volume, so more missing or
damaged volumes than usable recovery volumes cannot be rebuilt, and the
check says so. Missing volumes are rebuilt into the set's folder under their
names. A damaged volume is still there and no file is replaced, so it is
rebuilt into another folder (`--output DIR`); move it over the damaged one
yourself. Every rebuilt volume is written into a private stage, checked
against what the recovery volumes record of it (in a RAR 5 set its length
and CRC32, in a RAR 3 or 4 set the CRC32 its end block records), and only
then given its name; a failure or Cancel leaves nothing.

Repairing and rebuilding change no file they read. They read and write a
stripe at a time, so neither holds an archive or a volume whole, with two
exceptions in the repair: an archive that does not open, repaired from the
RAR 5 record found in its bytes, and a RAR 5 archive that ends at its
recovery record (its end-of-archive header lost). rars reads those whole
and holds the repaired copy too, so they need about twice the archive's
size in memory. Neither operation has a size or time limit: they show their progress, stop when
cancelled, and stop while the destination's volume still has its
free-space reserve. With `--json`, `volumes check` gives the `check` with
each volume's `condition` (`intact`, `missing` or `damaged`) and each
recovery volume's `usable` and `problem`, `volumes rebuild` the volumes
`written`, and `repair` what it repaired (`data_repaired`,
`recovery_record_rebuilt`, `end_record_rebuilt`), with paths as
`display_path` and `native_path`.

A numbered byte split (`name.zip.001`, `name.7z.001`, `name.001`), as file
splitters and 7-Zip's volumes write it, opens from any part as the archive
its parts make. Backups of one day each and the disks of a set have such names,
too. So a file that is a complete archive opens alone, whatever its number and size
are, and can be saved in place. Info says that there are others. Only a file that is no
archive by itself, or ends too early, opens as a part of the joined file. A file behind
a complete archive is no part of it. The way not taken is offered in Open
As: the joined parts as **Split**, and the file alone as its formats. In the CLI,
`--open-as split` reads the parts joined; the interpretations of
the joined bytes have IDs such as `split:zip@0`, and any other choice reads
the file alone. Its parts are found as volumes are. A part number has three
digits or more: 7-Zip follows `.999` with `.1000`, and some splitters start
at `.0001`, so a number without a leading zero is tried with each width part
1 may have. The names of the program `split` are read as well
([#1119](https://github.com/stokaro/arcforge/issues/1119)): two or more letters
(`name.zip.aa`, `name.zip-ab`, `xaa`) or digits from zero (`name.zip.00`), and the
longer ones that it uses for more than 650 parts (`name.zip.zaaa`). Many other files
have such names, so the first two parts have to be in the folder. When nothing opens, the
answer is the one for the file alone, with a sentence about a part that is missing or was
not opened if the first file starts an archive. For numbers of three digits, the part that
is missing is the answer. The parts of `split -n` can differ in size by a byte.

Where an archive ends decides whether it is complete:

- ZIP, 7z, RAR and TAR show it when they open.
- For other archives, ArcForge reads the entry whose data is stored last, if it has up to
  64 MiB.
- A compressed file is complete when the next file starts one of the same format, or when
  the index at the end of an XZ or lzip file leads to its start. Otherwise ArcForge
  decodes up to 64 MiB to find the end. A larger one is joined with the files behind it,
  with a warning, as such a set is much more common than other data with the next name.
- A TAR, CPIO, LHA or ARC has nothing at its start but the header of its first file, so
  the last part of one can be complete by itself. It is joined when the archive that
  starts in the first file has its files.

Several gzip files in one, as `bgzip` or `cat` make them, can be cut exactly between two of
them. Such a part opens alone. Names with `split -x` or `--additional-suffix`
and numbers that start with another one than 0 or 1 are not read. A split records neither its part count nor its part lengths, so
it ends at the first missing number. With numbers of three digits, a missing part is
named when any later part of the split is in the folder, or when the header of a 7z,
CAB or WIM or the missing end of a ZIP says that the archive goes on. A complete
compressed file that only has such a name, such as `log.gz.002`, opens alone.
ArcForge decodes one of up to 64 MiB to see that. A larger one opens alone, too, with
a warning that names the missing part. When all parts have the same length and the
format does not say where it ends, as gzip, a warning says that parts can be missing
at the end. An installer in parts, or another program with an archive, opens as the
same program in one file does, and is read-only.
Every part but the last must be as
long as the first. A split of more than one part is copied into a private
temporary file before its archive is opened, since the providers read whole
files. The copy is work the user started: it shows its progress as Copying,
stops when cancelled, at an explicit `--max-spool-bytes` or while the
temporary folder's volume keeps its free-space reserve, and an open's
default read and time limits do not hold it. Limits a script sets with
`--max-read-bytes` or `--time-limit-seconds` do, since the command's one
budget covers everything it reads. Either way what the open read counts the
copy, so the operation after it gets what is left. The copy is listed with
the private copies, so an interrupted CLI removes it. A part renamed over
or rewritten while it is copied fails the open as a changed file, and the
copy is removed; `join` does the same with its stage.

An archive joined from several parts can be changed when its format can, and
saves only as a new file: Save As writes the whole archive, and Save, which
would write one file over the first part, is turned off with that reason.

`afc split FILE
--part-size SIZE` and `afc join PART --output FILE` write parts
(`.001` on, with no limit on their count) or a joined file through a stage, checking every length and the SHA-256 before
any output appears. Each part and the joined file keep the free-space
reserve of their volume as a ZIP stage does, and a write that would use it
stops and leaves nothing. Every part is flushed to stable storage before any is
published, once all are written, with one full flush (on macOS the drive's
cache too) for the whole split rather than one per part. Like a save, both
show on a terminal the parts written with their bytes and then those read
back, as `create` does for a new archive or volume set, and Ctrl+C stops
them at the next check, removes the stage and publishes nothing. A joined
file or a new RAR archive is refused a name ArcForge keeps for its
extraction stages, as an extracted entry is; a part's or a volume's number
already rules one out. With `--json` the report lists the files `written` and
`read`, and `create --volume-size --json` the set's `volumes`, each as
`display_path` and `native_path` (`encoding` and `hex`), as the inventory's
`source` is, so a script can pass back a name that is not UTF-8.
Joining is not repair.

<a id="split-zip"></a>
A split ZIP (`name.z01`, `name.z02`, … `name.zip`, #491), as Info-ZIP's
`zip -s` and zip4j write it, is one archive whose files are its disks. It
opens from any of its files. The others are found by name in the opened
file's folder, in other capitals too, or chosen with Choose File… in the
alert or `--sidecar NAME=PATH`: a missing file is asked for as volume N or
as the last volume (exit code 17), and a file chosen for it that does not
fit the set is refused as the choice (exit code 18). The files are read
where they are and never copied: ArcForge reads them as the one disk that
would hold the same archive, every disk's bytes in order up to the central
directory, with each (disk, offset) the set records turned into one
checked offset, and then the directory rewritten with those offsets. A
rewritten directory larger than a few MiB is written to a private file of
the process session, removed with the document, so a directory of any
size opens, as the directory of a ZIP of one file does. On macOS this
also applies to the automatic open immediately after writing a split ZIP.
The new volumes remain in place if opening fails or the user stops it.
The open reports
the bytes of the directory as it rewrites them. ZIP64 sets and a
directory that runs from one file into the next open the same way. Before an entry is listed, the last file's end records
must say how many files the set has and where the directory starts, the
directory must end where they say, every local header must be where the
directory places it, and every entry must end before the next one starts.
A file out of order, a copy of another, of another set or cut short is
named with the problem, and the set is reported as damaged (exit code 9,
`broken_archive`) without Scan for Entries, which does not read one file of
a set. Each file is read through the handle opened for it, and checked to
be the file that was opened, unchanged, when a closed handle is opened
again and wherever a ZIP of one file is checked: before and after the
open, each preview, test and extraction, and around each entry extracted.
A file replaced or changed by then fails the operation as a changed file.
One rewritten in place between two checks is read as it is then, and, as
for a ZIP of one file, the entry's CRC-32 or the check that ends the
operation fails it. Two
files of one length that hold only the middle of one entry's data are not
told apart when swapped: the entry's CRC-32 finds them when it is tested
or extracted. Entries preview, test and extract; Info lists the files,
their total size and the one the set was opened from. Each file's size has
the form of the total, such as `64 KiB (65,536 bytes)`, or `910 bytes`
below one KiB. The desktop Info card shows each file on a line of its own;
`info` joins them with `; ` on one line, and its JSON also gives them one to
an item in the row's `items`. A split ZIP is read only: editing and Save As
are turned off with that reason. Info gives the reason once, with the other
operations that are unavailable. ArcForge writes such a set only as a
[new archive](#archives-in-volumes).

A file of a split ZIP is recognized by the first file's spanning signature
without an end record, the end record or the ZIP64 locator naming another
disk, or a `.zNN` name. A name counts only with another file of the set
beside it: another `.zNN` of the same name, or a `.zip` whose end record
names another disk. A lone `game.z64` or `snapshot.z80`, or one beside a
ZIP of one disk, is not an archive (exit code 6). A split ZIP's file inside
another archive, or one named otherwise than its set names it, so that its
other files cannot be found, is refused as a split ZIP (exit code 7,
`unsupported_layout`), and a set's files joined end to end ask for the
set's files by the joined file's name. A disk number names another disk
when it is neither 0 nor the ZIP64 placeholder 0xFFFF, and a ZIP64 locator
when it counts more than one disk; a count of 0, which some writers store,
is one file. A ZIP64 archive is read as one file, and so is a ZIP of one file
that keeps the mark of a split ZIP before its first entry. Two ZIPs end to end,
damaged disk fields and entry counts on the disk that differ from the total
are refused as damaged (exit code 9), with Scan for Entries offered; none of
them is taken for a split ZIP.

Names are stored in Unicode in both formats. RAR 4 gives a name outside ASCII
the format's Unicode name field, with its UTF-8 bytes as the older name, as
RAR for macOS and Linux does, so 7-Zip and `tar.exe` on Windows show the
same name as ArcForge (#410). A character outside the Basic Multilingual
Plane, such as an emoji, is stored as a UTF-16 surrogate pair, as WinRAR
does; UnRAR 7.23 for Linux cannot create such a file from a RAR 4 archive,
so prefer RAR 5 for those names.

Choosing solid RAR 4 shows a warning, in the dialog, the review and the CLI
output: programs built on libarchive, such as `tar.exe` on Windows, cannot open
solid RAR 4 archives (#404). The text lives in one constant,
`arcforge_core::archive::rar::SOLID_RAR4_WARNING`, and changes when a
libarchive release reads them. It does not block creation.

Save also edits RAR archives: see [Editing RAR archives](#editing-rar-archives).

The first command previews the planned names, directories, skipped inputs,
and the modification time and projected ZIP mode for each file or folder to be written.
Path arguments retain their native representation. The writer uses
[the names of the disk](#names-in-a-new-archive) and includes empty directories. The plan lists conflicts
before writing and returns a typed blocker under `data.blocked` in JSON.
Choose a fresh output filename without a trailing separator or dot path
component. A file that appears at that name before publication keeps its bytes. Problems stop creation unless `--skip-problems` is supplied
and at least one selected input can be added.

Per-input creation uses each input's basename plus `.zip`, or with a stream
`--format` the format's suffix, such as `.gz`. Duplicate or
case-equivalent output names get numbered suffixes, such as `notes.txt (2).zip`.
The plan displays names after any shortening needed for a portable filename.
All target names are checked before writing. Each ZIP is verified and published
without replacement. If cancellation or an error interrupts the batch, its
verified ZIPs remain and the result lists the paths used when they were saved.
The result indicates whether the destination folder could still be verified
when the operation ended. Per-input ZIP creation shares the file count, input
bytes, verification reads, and write deadline across the batch; streams have
none of these limits.

The `--each DIR --dry-run --json` result is a `create-batch-plan`
with a per-input plan and any preflight blocker. A completed batch returns
`create-batch` with the individual archive reports. An interruption after
publication returns `create_batch_incomplete` inside the error envelope on
stderr with exit code 4, including the published reports and the cause.

Use `--compression stored` or `--compression deflate`, which every program
reads. Deflate accepts levels 1 through 9 and defaults to 6. `--compression
bzip2` (levels 1 to 9, default 9) and `--compression lzma` (levels 1 to 9,
default 6) often make a smaller ZIP, but few programs open it: 7-Zip and Python
read both, Info-ZIP reads bzip2, and Windows Explorer and the Finder read neither.
LZMA takes 8 MiB of memory at level 1, 92 MiB at level 6 and 672 MiB at level 9,
and less for a small file.
A level that needs more than `--max-memory-bytes` or the free memory is refused
before anything is written. The app and presets offer Deflate and Store only.
`--size classic` requires a classic ZIP.
The default `--size auto` permits ZIP64 and the report identifies the
format that was written. A data descriptor declares the actual compressed
size, so a file below the classic limit keeps classic size fields when its
compressed data also fits. A ZIP create has no entry, size, read or time
limit by default, like the desktop's No Limits profile; the stage keeps the
free-space reserve of its volume. `--zip-write-limits standard` or
`--zip-write-limits large-archives` chooses one of the other
[ZIP write limits](#zip-write-limits), and `--zip-write-limits no-limits`
names the default. `--max-entry-bytes` and `--max-total-bytes` bound the
inputs, `--max-read-bytes` bounds output verification reads and
`--time-limit-seconds` sets the cooperative write and verification
deadline; each changes one value of the chosen profile.

When creating a ZIP, ArcForge can compress several files at a time. Files
still appear in the same order. Only unencrypted Deflate can use multiple
workers. It uses up to eight, subject to the available CPUs and memory. Set
`ARCFORGE_ZIP_THREADS=1` for one writer with no compression workers. A
higher value sets a ceiling. Large individual files stream through the
writer. Very small jobs also run on one thread.

When creating a TAR, the ordinary text command can move parts of a large
input list to temporary storage. Leave room both there and beside the
destination. The command still reads the new archive back before giving it
the requested name. The [creation design](architecture.md#creating-zip-and-tar-archives)
describes which options require a full plan and how the writer limits memory.

Each file is reopened and checked against the planned identity, size and
modification time. On a network volume, the time of a file that was just
written changes once more, when the client takes over the time of the server.
On an SMB share that happened within a few seconds, and the file then looked
changed. So for a file or folder modified in the last two minutes on a network
volume, the plan asks the server for its time on macOS and Linux. A file that
is written after that is still reported. A ZIP or TAR create opens each
planned folder once, in the folder that holds it and without following a link,
checks that it is the planned folder, and opens the files, links and folders in it through that
folder, not by their paths. A folder moved or replaced while its contents are
read stops the create when the writer leaves it, even when the folder in its
place holds the same files. The new archive is staged next to its destination. ArcForge
opens the staged archive, checks the inventory and metadata, and streams its
entries to verify CRC32 before publishing. Creation stores permission bits and
uses the same [ZIP modification time rules as updates](#staged-editing-save-and-save-as).
A time that is not available leaves zero date and time fields in both ZIP
headers, and some readers display a fallback date then. A time before 1980 or
after 2107 gets the nearest one that the fields have, because some programs, such
as Python scripts, stop at a date of zero. Its exact value is in an extra field.
Devices, pipes, sockets and other unsupported inputs are reported as
[left out](#what-a-new-archive-leaves-out);
symbolic links are stored as [links](#links-in-created-archives). `create --json`
reports the verified format, file and folder counts, skipped inputs and output
size. See the [independent verification](#verify-new-zip-creation).

#### Names a format cannot store

ZIP, TAR and 7z store every name that macOS and Linux can hold. Some formats
cannot:

- RAR and CAB read a backslash as the folder separator. So does ZIP, unless Unix or macOS made the entry (its "version made by" system is 3 or 19). An entry found by Scan for Entries has no such field, and its backslash separates folders too. A backslash and a slash together are one separator: install4j ends the folders of its macOS media with both.
- WIM, and the program of a self-extracting 7z, take only the names that
  Windows allows.

A file with such a name is a problem of the plan, with the reason, for a new
archive and for files added to an open one. The review of added files and
the view **Left Out** of New Archive show it, and nothing is written until it
is left out with `--skip-problems`, or with **Create Anyway** in New Archive.
ArcForge does not change the name.

Some formats have no room for an item although its name is fine. USTAR has
fields of a fixed length for paths, link targets and sizes, and a CAB holds
paths of 255 bytes and no empty folder. Such an item is a problem of the plan
as well, so the other files can be packed without it. A time that the format
does not hold leaves nothing out: the nearest one is stored, in USTAR only with
`--skip-problems`, and in a RAR 4 archive none.

#### What a new archive leaves out

The report of a creation names each item that is not in the archive, with the
reason ([#1153](https://github.com/stokaro/arcforge/issues/1153)):

- links where the format holds none, pipes, sockets and devices;
- with `--skip-problems` or **Create Anyway**, what could not be read and what
  the format cannot hold.

It also names the items that are there in another way than on disk, such as one
with the nearest time that the format holds.

`afc create` writes a line for each and ends with exit code 11, as `extract`
does. With `--json` they are in `report.left_out`, each with its `path` and
`reason`, and in `report.notes`. With `--each`, each archive has its own list,
and `left_out` beside `archives` has the inputs without an archive. The window
names the first problem when the archive is done, and Activity has all of them.

`afc update --skip-problems` names what it could not add in the same way, in
`left_out` beside `report`, and ends with 11.

What an `--exclude` pattern, another filter or a `.gitignore` file leaves out is
the choice of the user. It counts in `report.skipped` and does not change the
exit code.

#### Names in a new archive

A new archive has the names that the disk has
([#1155](https://github.com/stokaro/arcforge/issues/1155)).

- **Accents.** A name with accents has two Unicode forms: composed (NFC, one
  character `é`) and decomposed (NFD, `e` and an accent). Linux and Windows take
  them for two names, so the name is stored as it is. macOS takes them for one
  name, and there every name is stored composed, as other systems expect it.
  `create --dry-run` says how many names change by that, in `summary.composed`
  with `--json`.
- **Upper and lower case.** A folder on Linux can have `xt_MARK.h` and `xt_mark.h`,
  as the source of the Linux kernel does. Both are packed, and a warning says
  that only one of them can exist in a folder on macOS and Windows. An extraction
  there gives the second one [another name](#names-the-destination-cannot-use).
  A self-extracting 7z holds only the first one, because its program refuses such
  a pair; the second one is a problem that `--skip-problems` leaves out.
- **Names that are not UTF-8** exist on Linux
  ([#1156](https://github.com/stokaro/arcforge/issues/1156)). A ZIP and a TAR get
  the bytes as they are. A PAX TAR says so with `hdrcharset=BINARY`. Other formats
  have only text: they get the name read as Windows-1252, with a `_` at the end
  when that name is taken, and the report names each one in `report.notes` with
  the kind `name_readable`. Adding files to an archive still refuses such a name,
  and so does a link with such a target.

Two selected inputs with the same name from different folders are still a
problem.

#### Files that change while they are packed

One file that something still writes to, such as a log, does not cost the
others ([#1154](https://github.com/stokaro/arcforge/issues/1154)). tar, 7-Zip
and RAR write the archive then, too.

- A file that is not as it was in the review is stored as it is when its turn
  comes, with its size, time and permissions then.
- One that grows while it is read is stored up to the length that it had when
  it was opened. One that gets shorter, or that another file replaces, is read
  once more. If it changes again, it is left out.
- One that is gone is left out.
- Formats that need the sizes of all files before the first byte, which are RAR,
  WIM, CAB and a solid 7z, start again when a file changes, at most four times.
  Files up to 256 MiB that changed are copied to a private folder first, so that
  they hold still. The copies are removed after that.

The size, the checksum and the bytes of each file in the archive always belong
together. The report names each file that changed in `report.notes` with the kind
`changed`, and each that is missing in `report.left_out`. `afc create` ends with
11, and the window has the lines in Activity. A
[post-action](post-actions.md) that deletes or moves the packed files leaves a
file that changed where it is.

With one archive per input, both text and JSON also return 11 when a file
changed, even if every archive was written. The total number of skipped items
includes missing files inside folders. If a planned archive could not be
written, follow-up actions stop for the batch so that each action stays with
its intended inputs. Two creations from one plan keep separate reports.

A save into an archive that exists is strict: a file that changed after the
review stops it, and nothing is written. With `afc update --skip-problems` the
save is done again with the files as they are then, under the rules above. A
file that cannot be added is left out, and an entry that it was to replace
stays.

#### Links in created archives

A new ZIP or TAR stores each symbolic link among its inputs as a link, in New
Archive and in `create`, for every TAR variant and compression and for
Separate Outputs that write ZIPs. A TAR gets a symbolic link member (type
`2`) with mode 0777, size 0 and the target in the header: a target over 100
bytes, or one that is not ASCII, goes into a PAX `linkpath` record, a GNU
long-link (`K`) record, or is refused by USTAR when it is longer than 100
bytes. A ZIP gets an entry made on Unix with the link type and mode 0777 in
its external attributes and the target as its stored data, as Info-ZIP's
`zip -y` writes it. 7z, WIM, CAB, RAR and single-file streams leave links
out, and so does adding files to an existing archive: the review lists each
one with "is a link; ArcForge stores links only when it creates a ZIP or TAR
archive". A file with several hard links is stored under each name as an
ordinary file. The creation report counts links apart from files:
`report.links` in `--json`, "3 files, 2 links and 1 folders" in the text,
and "· 2 links" in the status of New Archive.

A ZIP or TAR that holds links can be edited. A ZIP Save, whether it renames,
deletes, adds, copies or changes the password, carries each link entry over
as it is: its record and its stored target are copied, or encrypted again
for a new password, and the read-back checks that the entry is still a link
and that its target matches the source's checksum. A ZIP link can be renamed,
moved and copied; it keeps its target text as it is, so a relative target of
a link moved to another folder may lead elsewhere or out of the archive, and
the link is not changed to follow. A file cannot replace a link entry.

ArcForge never follows a link while it creates an archive:

- The planner finds the link while it reads the folder without following
  links, and reads the link's text relative to that open folder
  (`readlinkat`; on Windows the reparse point is opened itself, without
  following it, and its type, file ID and target all come from that one
  handle). It opens nothing the link points to, so a link to a folder
  is not entered, a loop cannot form and nothing outside the selection is
  read. A selected item that is a link is stored as that link.
- Only the text of the target is stored. Right before the writer stores it,
  it reads the link again the same way and compares the link's identity,
  time and target with the review. A link with a new target is stored with it,
  and one that is no longer a link is left out. The report names both, as for
  [a file that changes](#files-that-change-while-they-are-packed).
- The target is stored with `/` between its parts, on macOS in Unicode NFC, as names
  are; a Windows target's `\` becomes `/`. A target that is not valid
  Unicode, holds a NUL or another control character, or is longer than the
  path limits is a problem, as an unreadable file is. On Windows so is a
  target with a name that Windows does not allow, or with a drive letter as
  in `C:name`, which is an ordinary name elsewhere. The creation stops unless
  `--skip-problems`, or **Create Anyway** in New Archive, leaves it
  out. Where a target leads is decided first: an absolute target, or one
  whose leading `..` leave the archive, skips the checks of its names and
  length and is stored with a warning (below), but a control character is
  refused there too, since other programs print targets as they are.
- On Windows, junctions, mount points and other reparse points that are not
  symbolic links are left out with "is a junction or another reparse point,
  not a symbolic link, and is not added". A symbolic link's target is the
  substitute name of its reparse data, the path the system follows (the
  print name, which is only shown and may differ, is used only when the
  substitute name is empty), and the link's relative flag says how to read
  it. A relative target keeps its text, so a link to `UNC\notes.txt` stays
  `UNC/notes.txt`. An absolute one is written so that it reads as absolute
  and gets the warning: `C:/...` for a drive path, `//server/share/...` for
  a share, and `//?/...` for a device or volume path such as
  `\\?\Volume{...}\...`.

The archive path of a link decides where its target leads: the target is
read from the folder that holds the link in the archive, as extraction reads
it. With several selected items each is at the top of the archive, so a
selected link whose target starts with `..` leads out of it. A link inside a
macOS package is a link in the package's folder like any other.

A link whose target ArcForge's [extraction](#links) refuses is still stored,
as it is, as tar, bsdtar and Info-ZIP store it: an absolute or drive path, a
target that leads out of the archive from the link's folder, and a target
with `..` after a folder name. Such a link does not stop the save and needs
no `--skip-problems`; a warning names it and its target and says why it
matters. A link whose target stays inside the archive but names nothing in
it, because it dangles or its target is left out, is stored with a warning
too. For example:

> "docs/hosts" is a link to the absolute path "/etc/hosts". It is stored as
> it is, as tar stores it, so the archive shows a path of this computer.
> ArcForge's extraction does not create it as a link; other tools may, and
> it then points to that path on their system.

The warnings go where creation warnings go. `create` prints a `Warning:` line
for each in `--dry-run` and after the save, and `--json` lists them in
`warnings` and gives each planned link its `link` target and `warning` kind
(`absolute`, `outside`, `after_name` or `not_in_archive`); a link left out
has the skip kind `link`, a junction `reparse_point`, and a target that
cannot be stored `link_target` with its reason. The review of New
Archive shows each link's target and warning in its row and the first three
warnings in full, and the window says them again after the save. The Rust
library gives them in `CreateSummary::warnings`, the C library through
`arcforge_job_warning_count` and `arcforge_job_warning` after
`arcforge_create`, and the Shortcuts action in its result message.

ArcForge follows tar here because the links belong to what the user chose to
archive: a project, a build output or a system folder often has links that
point outside it, and leaving them out would lose them without a trace. Its
own extraction refuses them for a separate reason. A link created outside
the destination, or through a name an earlier link could redirect, lets a
later entry, or a program that trusts the extracted folder, write or read
outside the destination; that is the usual archive link attack, so the
[link rules](#links) apply to every archive whoever made it. The warning
says this before the archive leaves the computer, and points out a target
that shows a local path.

#### Verify new ZIP creation

Run the independent Python reader against the built CLI. Use a new evidence
directory. `--large-entry` creates sparse inputs of 4 GiB − 2 bytes and
4 GiB + 17 bytes. It checks the ZIP and ZIP64 variants and streams an
independent SHA-256 comparison for each. For the ZIP64 member, Save As with
an explicit per-entry allowance one byte below the member's size must leave
the source unchanged and the destination absent. Save As with the default
settings must preserve the member's bytes. `--entry-count` creates 65,536
empty files and checks ZIP64 creation both at exactly 65,535 records and
above that count, including the parent directory record.

`--large-offset` writes a Stored archive with local records starting at
`0xffffffff` and beyond. It checks the raw offset fields, descriptors and
retained metadata after Save As and in-place Save, and reads all payloads
through Python's ZIP reader. A failed save with a 5 GiB read budget must leave
the original bytes and directory contents intact. Allow at least 9 GiB of
free space before starting. The script removes the generated large input
after creation, checks the original archive after Save As, then removes that
fixture before in-place Save. The resulting archive and evidence remain.

```sh
cargo build --locked -p arcforge-cli
python3 -B scripts/verify_zip_creation.py --cli target/debug/afc \
  --directory target/zip-creation-proof --large-entry --large-offset --entry-count
```

See the [large ZIP64 verification record](zip64-verification.md) for tested
platforms, actual offsets, and source-preservation evidence.

### Integrity and entry hashes

`test` reads every record when invoked without `--entry`. Repeat `--entry ID` for an exact selection, read in directory order. Each entry is read to its end through the provider's stream, which checks its recorded metadata, size, and integrity information. A damaged entry does not stop the test: the stream goes on with the next entry, so an archive with many damaged entries costs about as much to test as an intact one. Each entry gets one result:

| Result | Meaning |
| --- | --- |
| `verified` | Read to the end and passed the format's integrity checks. |
| `damaged` | The data fails an integrity check, disagrees with the declared size, or ends early. |
| `unreadable` | The file could not be read at this entry. |
| `missing_file` | Its data is in another file that is missing or was refused, such as a cabinet beside an installer or the WIM that this one is based on. |
| `encrypted` | Encrypted; ArcForge cannot read encrypted entries yet. |
| `unsupported` | A compression method or entry kind ArcForge does not read, or an entry whose data the format cannot verify. |
| `skipped` | Larger than the limit for one entry. |
| `not_tested` | Not reached, because a limit for the whole test stopped it. |

A symbolic link's target is its data, so a test reads it like a file's, with the same CRC check; extraction reads the target to check it and never writes a link as a file. A hard link or RAR file copy is tested by reading the file it names; when the same test reads that file, the link takes its result. The report's `outcome` is `verified` only when every selected entry was verified; `damaged` when one is damaged or unreadable (the closing line begins with “Unreadable” when the file could not be read at any of them and none is damaged); `incomplete` when a limit stopped the test; and `unverified` otherwise, which includes a listing from `--scan-entries`: no directory confirms that archive, however its entries read. The exit code follows the outcome: 0, 10 damaged, 11 unverified, 12 incomplete. The report goes to stdout for every outcome, as JSON with `--json` and otherwise as one line per entry that did not pass and a closing line. A changed source fails the whole test with exit 4, and Ctrl+C with 130 (143 for SIGTERM).

A read or time limit never discards what was found: the entries not reached are `not_tested`, the outcome is `incomplete` (or `damaged`, if damage was found first), and the file is still checked against the opened archive before the report, with no read or time limit, as for opening the archive. `bytes_verified` counts only entries that verified.

With `--json` every entry has `entry_id`, `name` and `result` from the table. A verified entry adds `bytes`, the bytes checked; `damaged`, `unreadable`, `missing_file`, `unsupported` and `skipped` add a `reason`, and `missing_file` also the name of the `file` and what it is to the archive (`needs`). The text output then says how to give the file with `--sidecar`. A file given for a name that the archive never asked for is named too. These fields replace the earlier `crc32_verified` and `bytes_verified` of each entry, so a script should test `result == "verified"`, or the report's `outcome`.

`hash` reads the regular files (all of them, or the `--entry` selection) the same way and prints SHA-256 of their uncompressed bytes as a `sha256sum` list: the digest, two spaces and the path. A path with a backslash, a line feed or a carriage return is escaped as GNU `sha256sum` escapes it: the line starts with a backslash and those characters become `\\`, `\n` and `\r`. `sha256sum --check` can read the list against an extracted copy. A path two files share is left out, since a line could not say which it means, and so is a path `hash --check` would refuse (absolute, or with an empty, `.` or `..` part), so every line ArcForge writes checks against the archive it came from. An archive without files gives no lines, and `hash --check` refuses a list without lines. With `--json` the paths left out are listed under `left_out`. Files left out, and why, are reported on stderr, so stdout stays a list; the exit code is then 10 or 11. With `--json` the report lists every entry with `entry_id`, `name`, `result` and `sha256`, and names the algorithm (`sha256`) and the byte domain (`uncompressed_entry`). These digests cover entry contents, not the ZIP file; use `sha256sum archive.zip` for that.

`hash --check FILE` reads a `sha256sum` list in UTF-8 and checks each line against the archive's file of that path, reading only those files. The list has no size or line-count limit: it is read three times, a line at a time (once to check it before the archive opens, once to find the files it names, and once to report each line), so memory holds one line, a 16-byte fingerprint of each listed path to find a path listed twice, and the archive's own listing. On an Apple M3 Pro (macOS 27.2, release build) a 144 MB list of 1,000,001 lines checked against a one-file ZIP in 2.8 s with a peak footprint of 74 MB, from a file or a pipe, in text or JSON. Each reading hashes the whole file, and a list that changes between them is refused as "the list changed while it was being checked", with the line where that was seen; lines already reported stay valid, and with `--json` the document on standard output then stops where it was, with the error on standard error. One line may be up to 256 MiB, longer than any path an archive ArcForge opens can hold (a 7z name in its 128 MiB header is at most 192 MiB in UTF-8); a longer line is refused, so a file without line feeds given by mistake is not read into memory whole. A list that is not a regular file, such as a pipe from a shell's `<(…)`, is copied first to a private file of the command's session folder, which keeps the volume's free-space reserve and is removed when the command ends. Ctrl+C stops reading or copying it. A line may use either separator `sha256sum` writes (two spaces, or a space and an asterisk) and the escaped form. The list is refused before the archive is read when it has no checksum line (an empty or cut-off list never passes), or when a path is absolute, starts with a drive letter and a colon, has an empty, `.` or `..` part or a NUL character, or is listed twice. Windows line ends are accepted, and a leading `./`, as `find . -type f -exec sha256sum {} +` writes it, is dropped; the report names each path as it is in the archive. Each line reports `OK`, `FAILED`, `MISSING` (no such file), `AMBIGUOUS` (more than one file has that path) or `NOT READ` with the reason; `--json` gives `hash_check` with the same per-line results and the number of archive files the list does not mention. Exit codes are 10 when a digest differs or a listed file is damaged, 11 when a listed file is missing or could not be read or the archive is a listing from `--scan-entries`, and 12 when a limit stopped the check.

`--expect` compares exactly one entry to a 64-digit hexadecimal digest. A match exits as the test of that entry would (0, or 11 for a listing from `--scan-entries`), and stdout is the entry's line whatever its path; with `--json`, `matches_expected` reports the comparison itself. A mismatch returns exit 4 and a `hash_mismatch` error with the expected and actual digest, and prints no list.

Nothing is written, so a test has no limit on decoded bytes beyond each entry's declared size, which the provider enforces, and none on the bytes it reads. Before [#543](https://github.com/stokaro/arcforge/issues/543) reads were limited to four times the archive's length plus 8 GiB, which a test of many hard links to one large TAR member reached: each link reads the member's data again. A script's `--max-read-bytes` or `--time-limit-seconds` still bounds a test. There is no time limit: the user started the test, progress shows the entries and bytes checked, and Stop ends it. `afc test`, `hash` and `hash --check` rewrite one progress line on standard error ("Testing the archive… 120 of 5000 entries, 812.4 MiB") when standard error is a terminal and the work takes longer than 300 ms, and Ctrl+C stops them. The source is revalidated through a final stream before the report is released. CRC32 detects accidental damage; a SHA-256 digest identifies bytes. Neither says who made the archive.

### CSV listing

`list --csv` streams the full snapshot in central-directory order as UTF-8 records with CRLF record separators. The first record is the header listed below. Sizes are bytes. `path` holds the current interpreted display name, with enclosing quotes and doubled internal quotes. A name can contain line breaks. `name_state` identifies resolved, provisional, conflicting or invalid names. `raw_name_hex` preserves the original filename bytes. Duplicate names occupy separate rows with distinct IDs. Each row includes the same metadata revision for use with an ID in later commands. A header-only listing represents an empty archive; `info --json` supplies its revision.

```text
entry_id,metadata_revision,kind,size,compressed_size,name_state,path,raw_name_hex
```

For spreadsheet imports, set `path`, `raw_name_hex` and `metadata_revision` to text to preserve their exact values.

## Filename evidence and interpretation

On macOS, select one file and expand **Filename and Archive Metadata** in
Information. The saved path uses the source record’s current interpretation,
even when the list shows a staged rename. The Inspector shows the original
filename bytes when the provider supplies them. Single-file streams show
a derived path and omit the bytes generated from the compressed file’s
name. Other provider-supplied names and bytes are labeled as such. A ZIP
with different local and central names shows the local header bytes
separately. Long paths and byte lists scroll independently. With Keyboard
navigation enabled, Tab reveals each button before focusing it. **Filename
Encoding…** and Shift-Command-E open the same review. Inspecting the
record leaves pending edits and the archive unchanged.

The provider retains every original central-directory filename, flag word, extra field and comment, together with the complete fixed local header and its original filename and extra fields. It collects and rechecks the bounded local evidence before returning a listing; extraction does not discover new filename authority after destination creation. Hex values are exact bytes. The JSON fields are `raw_name_hex`, `flags`, `raw_extra_hex`, `raw_comment_hex`, `raw_local_name_hex`, `local_flags` and `raw_local_extra_hex`. Display names, candidates and provenance are separate; interpretation never changes original bytes or marks archive contents modified.

The automatic rules below require matching original local/central name bytes, no invalid EFS declaration, and no candidate overflow. Explicit conflict rows take precedence.

| Evidence | Automatic/fallback behavior |
| --- | --- |
| Valid UTF-8 with EFS / bit 11 in either header | Use declared UTF-8; retain each header-qualified declaration |
| Invalid UTF-8 with EFS in either header | Keep an invalid-name result even if another declaration is valid; require explicit selection of a valid candidate or deliberate raw recovery |
| Valid `0x7075` only in the central header | Use the central Unicode Path after version, central-name CRC and UTF-8 checks |
| Valid `0x7075` only in the local header | Use the local Unicode Path after version, local-name CRC and UTF-8 checks |
| Agreeing valid local/central EFS and Unicode Path declarations | Resolve the common path; retain every declaration with its own stable candidate ID |
| Conflicting valid declarations | Keep the conflict visible; ordinary fallback cannot erase it |
| Repeated agreeing Unicode Path fields | Retain distinct byte-offset IDs and a duplicate diagnostic; resolve only within the candidate bound |
| Repeated conflicting Unicode Path fields | Keep every retained validated alternative; require an explicit choice |
| Unsupported Unicode Path version, wrong original-name CRC, or invalid UTF-8 payload | Diagnose and ignore that field as name authority; retain its original bytes |
| Extended Language Encoding `0x0008` | Retain and diagnose the undefined representation; never infer a filename from it |
| Different original local/central filename bytes | Remain conflicted under automatic, fallback and raw recovery until an explicit header-qualified candidate is chosen. An extraction uses the central name and [reports it](#names-in-an-unknown-encoding); a save and a conversion require the choice |
| No declaration, ASCII bytes | Resolve as ASCII |
| No declaration, non-ASCII bytes that are valid UTF-8 | Read as UTF-8, resolved, with the provenance `undeclared_utf8` ([#1110](https://github.com/stokaro/arcforge/issues/1110)). A name with fewer than four characters outside ASCII from DOS, Windows or OS/2 stays provisional, and is read in CP437 when another name of the archive is not UTF-8 ([why](filename-codecs.md#names-in-utf-8-without-a-mark)) |
| No declaration, other non-ASCII bytes | Show provisional CP437 with provenance |
| Explicit ordinary codec | Decode undeclared original bytes with that fallback |
| Explicit validated representation | Resolve that exact candidate and expose `selected_candidate`; retain alternatives and diagnostics |
| Explicit recovery codec | Decode original central bytes while ignoring declarations; record recovery provenance, with no selected metadata candidate; a raw-header mismatch remains blocked |

Candidate IDs are stable within the entry and its metadata revision: `central-efs`, `local-efs`, `central-unicode:OFFSET`, and `local-unicode:OFFSET`. `OFFSET` is the decimal byte offset of the complete extra-field header within that header's extra-field area. Strict raw-byte candidates use `central-raw:CODEC` or `local-raw:CODEC`; they are offered only when an explicit codec is supplied, including in the candidate token. A name copied from another entry or revision is not a valid substitute for this provenance. Candidate IDs are serialized as the same strings accepted by the CLI.

Each entry exposes at most 64 candidates and 32 diagnostics plus one omission notice. Diagnostic space is reserved for the final resolution decision. Candidate overflow blocks automatic resolution even when the retained prefix agrees; explicit selection can retain a validated requested field beyond that prefix. The parser still checks the entire bounded evidence. Structurally truncated extra-field headers or payloads extending beyond their container reject archive discovery without a successful partial listing. The one exception is zipalign's padding in Android packages (APK, AAR): one to three zero bytes after the last whole field are padding, not a truncated header, and so is a whole field of ID 0 that holds only zeros. A non-zero short tail is still damage. A well-framed Unicode Path field shorter than its version/CRC header is diagnosed and ignored. Duplicate decoded names and raw duplicate records remain separate entries with collision warnings. No Unicode normalization, heuristic UTF-8 guessing, replacement-character decoding, or BOM switching is used.

The format references are [PKWARE APPNOTE 6.3.10](https://pkware.cachefly.net/webdocs/casestudies/APPNOTE.TXT), §§4.4.4 and 4.6.9. EFS declares UTF-8 filenames/comments; Unicode Path supplies a versioned UTF-8 name tied by CRC to the original name bytes. The specification expects consistent storage methods in the local and central headers. ArcForge exposes inconsistent evidence explicitly rather than treating it as conforming input. Appendix D.3–D.4 leaves the `0x0008` field's layout/values undefined. Masked local headers indicated by bit 13 are unsupported, rather than interpreted as ordinary name evidence.

Available choices are UTF-8; the DOS code pages CP437, CP737, CP775, CP850, CP852, CP857, CP862 and CP866; Windows-874 and Windows-1250 to 1258; KOI8-R and KOI8-U; and Shift JIS, GBK, Big5 and EUC-KR. The shared [filename codec registry](filename-codecs.md) defines canonical policy names, selector labels, accepted aliases and exact mapping provenance. The DOS code pages except CP866 use lookup tables; other legacy choices use strict `encoding_rs` mappings. WHATWG differences from historical Windows/KOI8-U tables are explicit. Unsupported labels such as `iso-8859-1`, `cp932`, `cp936`, `cp949` and `cp950` are rejected with available choices. Choosing CP850 never changes the automatic provisional CP437 fallback.

Only decoded `/` characters form folder boundaries. Original byte `0x5c` is never split before a multibyte decoder runs. Control characters and bidi formatting controls are escaped in visible labels/terminal output. Whole-entry text previews require valid UTF-8. Paged text decodes UTF-8 with visible replacement of invalid byte sequences. Filename codecs affect names only.

Listing and reinterpretation use the same retained central/local evidence as preview and extraction. Before destination creation, extraction verifies source identity and retained metadata, checks every selected local structural header, and validates the complete chosen decoded paths for traversal, collisions and file/directory prefix conflicts. An explicit name choice does not bypass structural method, flags, length, CRC or data-descriptor validation. A returned extraction plan is descriptive; extraction rebuilds a fresh plan and repeats the source/preflight checks. Filename decision previews use those same portable path/comparison rules, including collisions with unselected retained entries. The private prepared decision binds its source, policy and staged edits; Apply rechecks metadata and cannot be authorized by changing public report fields. The user starts a review, sees how far it has come and can stop it, so it has no entry, size, read or time limit ([work over an opened archive](#work-over-an-opened-archive)); `FilenameDecisionLimits::default()` keeps the earlier bounds (100,000 entries and path nodes, 64 MiB of accounting, 256 MiB of rereads, 15 seconds) for a caller that wants them. The [acceptance manifest](filename-workflow-verification.md) maps decisions, profiles and write behavior to byte-level, CLI, independent-reader and native checks.

## Preview and source consistency

Preview supports the [methods ArcForge reads](#methods), and encrypted entries once the password is given. It reads a complete small entry, verifies declared/actual output length, the CRC where one is recorded and an AES entry's authentication code at EOF, and returns text only if all bytes are valid UTF-8; hex is always available. CRC is an integrity check, not cryptographic authentication. Large entries, directories, encrypted content without its password, and unsupported methods return explicit errors. Partial prefixes are not presented as verified content.

The desktop automatically reads up to **25 MiB of uncompressed entry data**.
Choose **Load Full Preview** for an entry up to **64 MiB**. ArcForge reads
and verifies the complete payload on a cancellable background job and shares
it between the inspector and the preview window. Text and Hex display only
visible rows, with access to the end of the file. Very long views have page
controls to keep scrolling precise. Syntax highlighting is
bounded separately. Copying all Hex up to 25 MiB runs on a worker.
Raster previews support BMP, block-compressed DDS (BC1–BC3), Farbfeld, GIF,
HDR, ICO, JPEG, OpenEXR, PNG, PNM, QOI, TGA, TIFF, and WebP. The renderer applies EXIF orientation, reads
the first frame of an animated image, and downsizes to **2048 pixels per side**.
If a part of the picture is missing or damaged, the preview shows the rest and
says what is missing. The decoders are those of
[Uturis](https://github.com/stokaro/uturis), with a limit of 96 MiB for the
decoded pixels, and of 24 Mi pixels for a JPEG that is decoded whole. PDF preview rasterizes visible pages on a dedicated worker at up to
**1600 pixels per side** using an embedded Rust renderer. Text whose font is not in
the PDF takes it from the computer if it is installed
([details](reference/pdf-renderer.md#fonts-that-are-not-in-the-pdf)). See the [PDF
renderer inventory](reference/pdf-renderer.md) for its limits.
The verified bytes remain available in Hex if no rendered preview is available.
On macOS, the archive worker prefers Image I/O for single-image JPEG and PNG
payloads up to 16 MiB and 12 Mi pixels. It validates the image type and dimensions,
then produces an orientation-corrected sRGB thumbnail. Larger images, other
formats and failed system decodes use ArcForge's portable renderer. Image I/O
calls a cut or damaged file complete, so ArcForge looks at the end marker of a
JPEG and at the checksums of a PNG first. This takes less than a millisecond for
a photo of 12 megapixels. If something is wrong, the portable renderer reads the
file and says what is missing. Damage in the middle of a JPEG has no such sign,
and the preview on macOS says nothing about it. The original
verified bytes stay available for Hex. Cancellation is checked between native
calls, and canceled work never starts a second decode.

Text previews use syntax highlighting for recognized names and script shebangs. The worker applies color to the first 64 KiB and at most 1,024 lines. Highlighting ends before a line longer than 2 KiB. The remaining text and the Hex representation stay available. The file names and verified bytes remain unchanged.

HTML (`.html`, `.htm`, `.xhtml`) and Markdown (`.md`, `.markdown` and similar) previews open in a **Rendered** view, with **Text (UTF-8)** beside it in the inspector and the preview window, and Hex as before. The worker turns the same verified UTF-8 bytes into headings, paragraphs, lists, quotes, code, tables and links, with the GitHub tables, strikethrough, task lists and footnotes in Markdown. Scripts, styles, event handlers, frames, embedded objects and form fields are dropped, and raw HTML in Markdown follows the same rules, so nothing in the preview runs. Nothing the document refers to is read or fetched: an image is a placeholder and a link is text, and both show their target on hover. CSS is not applied. The view stops after 20,000 blocks or 2 MiB of text and says so; Text shows the whole preview. Select All and Copy in the window copy the rendered text. See the [decision](decisions/formatted-preview.md).

On macOS, Windows, and Linux, press **Space** with one file selected or use the **Open Preview Window** button in its inspector. The resizable window shares the verified preview with the inspector and offers Rendered, Text, Image, PDF, and Hex when available. Use **Command/Ctrl+A** to select all preview text or Hex and **Command/Ctrl+C** to copy it. In the PDF tab, **Page Up** and **Page Down** move to the previous or next page in the continuous view. Press **Escape** or **Space**, or use the window's close control. It closes when the selection or archive changes. An entry above the automatic limit shows its size and offers **Load Full Preview** if it fits the whole-entry budget.

On macOS, the accessibility tree includes the visible text of rendered
HTML and Markdown, including link captions. Switching to Text exposes the
source. In the PDF view, each visible page has its own number and any
error belongs to that page. A binary file without a visual preview still
offers **View in Hex**. The Mac preview reports **Data verified** for a
RAR 5 member only if its data carries a check that the reader validated.
For a hard link or copy, this is the original member’s check.

On macOS with Keyboard navigation enabled, use Tab to reach **Open Preview
Window** in Overview. Return or Space opens the preview. Escape closes
the preview and returns focus to the button. Tab continues through the
workspace without changing the selection.

On macOS, opening the window from the Inspector’s **Hex** tab keeps the
byte view even when a selection read is still finishing. Close the window
and return to Overview to open the original representation. The Inspector
shows eight bytes per row with offsets from the start of the member.
**Copy All Hex** and the separate window use sixteen bytes per row with
an ASCII column. A worker formats the entire nonempty preview up to
25 MiB. Changing the selected file, leaving Hex or detecting a changed
archive discards a pending Inspector copy. Both views check for a newer
pasteboard item before publishing a deferred result. A successful write
from the Inspector shows **Hex copied**.

For a larger plain Stored ZIP entry, the Inspector offers **Open Paged Preview**. The window shows Text and Hex in 4 KiB pages and marks the checksum unchecked. Each UTF-8 character appears on the page on which its first byte falls. The Hex view shows the original byte offsets and bytes. Select All and Copy Page apply to the current page and representation. When the bytes identify JPEG, PNG, or TIFF, the Image tab starts an explicit thumbnail decode. Stop keeps the byte page available. On macOS the Inspector discloses the page size and unchecked checksum before opening the window. Stopping a thumbnail read returns to the current Text or Hex page. Choose Image again to retry.

On macOS, **Settings > General > Use system viewer for previews** is on by
default. For eligible entries from unencrypted ZIP and ZIP64 archives, the
detached ArcForge preview uses embedded Quick Look for images, PDFs, and rich
text documents. Images
use a bounded raster. PDFs use a private, read-only copy of the complete verified
payload. The worker checks that the PDF itself is unencrypted and fits the
existing page limit before displaying it. The PDF, Image, and Hex controls stay
in the same window. **Use Built-In Viewer** switches a whole-entry PDF preview
to ArcForge's renderer. Turn off the setting to use the built-in renderer by
default. The setting applies the next time a preview opens. The File menu
offers **Command+Y** on macOS.

When ArcForge detects that the archive has changed on disk, it closes
the separate Mac preview and clears old thumbnails and checksums from
the Inspector. The selection stays in place. Choose **Reopen** to read
the current archive. If you have edits, you can cancel the reopen.

For `.rtf` files, **Formatted** uses the original verified bytes in a private,
read-only file. The worker checks for an RTF header and a closing group before
offering the formatted representation. The same window offers the original
source as Text when it is UTF-8, and always offers Hex. With the system viewer
off, the detached window shows the available source representations. After a
switch to Text or Hex, refreshing the inspector keeps that choice in the
detached window. Windows and Linux continue to offer the source representations.

For an eligible PDF open in the paged preview, **Open in Quick Look** prepares
the verified original on demand. The window shows progress and **Stop** while
the archive worker streams the copy. The PDF opens beside the Text and Hex
tabs in that window. Switching to Text or Hex gives back the current byte page
and stops unfinished preparation. A finished PDF can be reopened from its tab
using the same verified file. On macOS the system service that draws the page
sometimes never opens the file, and Quick Look keeps spinning. ArcForge then
replaces the viewer after 5 seconds and once more after another 15. If it still
spins, choose **Reload Quick Look** while the PDF tab is active. Each new viewer
opens in the same window and reuses the read-only file.
Returning from Text or Hex keeps the current viewer. Closing the preview
releases the file.

Choose **View > Browse Images in Full Screen** with a single image selected to open ArcForge's image viewer on any desktop. The built-in preview uses **Left Arrow** and **Right Arrow**, or the previous and next buttons, to follow the order of the current list. It skips non-image filenames and entries hidden by search or collapsed folders. A file named as an image still has to pass the same content and integrity checks as any preview. If it cannot be decoded, the window offers the available raw representation and the image navigation remains available. The archive follows the last image you chose. **Zoom In**, **Zoom Out**, **Fit**, and dragging the zoomed image control the bounded raster. Each image starts fitted to the window. **Escape** exits full screen before closing the viewer.

For an eligible compressed or unknown-size entry beyond the whole-entry
budget, open the separate window and choose **Prepare Paged Preview**. ArcForge
copies that entry into its private temporary space with progress and
**Stop**. The page count becomes available when the copy finishes, and the
window shows whether the provider verified its data. Closing the preview
releases the copy. A source change invalidates the view.

An opened snapshot retains a file-identity handle, native path, length/modified observations, directory/footer fingerprint, and immutable provider records. A whole-entry preview opens an independent reader, checks path/file identity and observations before/after reading, and rechecks the directory/footer and all retained local metadata. It additionally validates the selected entry’s structural metadata. Rechecks read only the original bounded local extents; changed length fields do not authorize a larger read or allocation. Replacing, truncating, or changing observed metadata invalidates the snapshot. This does not lock the source or provide an atomic filesystem snapshot: concurrent payload changes are additionally detected by the selected entry's CRC, and unselected payloads are not hashed. Direct paging checks the directory/footer, selected local header and descriptor at setup, then checks the backing source before and after each page. It does not read the rest of the payload to compute the CRC.

## Bounded format support

Opening an archive the user chose has no entry, size, read or time limit: in the desktop, with `afc` and in Midnight Commander the user waits for it, sees its progress and can stop it. Reopening it (Revert to Saved, the final check of a test) is the same, and reading a saved archive back is bound only by the save's own limits. Work the user did not start, and is not waiting for, keeps the short budget in the second column, such as the automatic preview of the selected entry. A ZIP preview rechecks the whole directory and every local header (see above), a preview of a file in a solid RAR decodes every file before it, one of a member of a solid 7z decodes the members before it in its block and reads the header again, and one of a member of a compressed TAR decodes the stream up to it. When that work is over the budget (more entries, more directory or metadata bytes, a larger earlier solid file, a larger 7z header or block prefix, or more decoded TAR data before the member than the second column allows), the desktop does not load the preview when a file is selected: the inspector says that previewing the file reads more of the archive than an automatic preview and offers **Load Preview**, which the user asks for and which has no entry, read or time limit. **Preview selected**, **Open Preview Window** (Space) and the **Load preview** buttons are the user asking too: they load the preview at once, with the same limits as Load Preview. `afc` sets a limit on opening only when a script asks for one: every command that opens an archive accepts `--max-entries`, `--max-read-bytes` and `--time-limit-seconds`. `--max-entries` bounds the open, and the entries an extraction, entry export or save processes. A read or time limit is one budget for the whole command: the open's reads and time are charged to it, with the copy and open of each `--inner` archive, and the operation that follows (extraction, entry export, a save, a test or hash, a preview or an inventory) gets what is left, so a script's cap holds for the command as a whole. `list` and `info` only open within the limits. `export listing`, the filename commands and the `cleanup` review have no limit of their own (see [work over an opened archive](#work-over-an-opened-archive)); a limit a script sets bounds their work in the same way, with the read and time it has left after the open. While an archive opens, `afc` rewrites one progress line on standard error, only when standard error is a terminal and the open takes longer than 300 ms. A RAR 5 archive opened with its password shows “Checking the password… 40%” while the password's key is derived, which an archive can make take a second or more (RAR allows 512 times the iterations WinRAR writes); Stop ends the derivation at once, and one open derives each key once, for every volume of a set whose headers are encrypted and for the reads that follow. The stages below report as they go and check Stop at least as often as they report; measured on a local disk with 200,000 entries, none went more than 112 ms without a report ([decision](decisions/open-progress.md), #563). A slow share stretches each stage in proportion to what it reads. Some stages report nothing yet: the parse of a 7z header after it is decoded, which runs in memory, and the open of a single compressed stream such as a `.gz` file, which reads only the stream's facts. Bytes decoded are shown apart from the bytes of the file and never as a percentage without a total (#564): a compressed TAR's listing shows the TAR it decodes (“Reading archive metadata… 1200 entries · 3.0 MiB of 10.0 MiB · 45.0 MiB decoded”), and the copy of an archive opened with `--inner` shows the members before it in a solid 7z or RAR, or the start of a compressed TAR, as they are decoded (“Copying the archive to a private file… 0.0 MiB of 12.0 MiB · 180.0 MiB decoded to reach it”). The members before an entry of a solid RAR volume set are still decoded without a count. The desktop's list preparation once the archive is read shows one status without a counter (#565). A ZIP reports the bytes of its directory as it copies them, then the same bytes as it hashes the directory again to make sure it did not change (“Verifying archive metadata… 12.0 MiB of 40.0 MiB”), then the entries it reads and the names it checks. A split ZIP reports the bytes of its directory as it reads it across the files. A RAR volume set reports each volume it reads with its number and the number of volumes named beside the first one (“Reading archive metadata… volume 3 of 6 · 1.2 MiB of 4.0 MiB”); opened from a later volume, the count is known once the first volume has been read. A 7z reports the bytes of its header against the header's size, and of the packed header that size names when the header is compressed. A file searched for more than 1 MiB to find where its archive starts, such as a self-extracting RAR with a long program, reports “Looking for the archive… 1.5 MiB of 8.0 MiB”. Scan for Entries reports how far into the file it has read, also inside a long entry, and ends with the entries it found. The ZIP write profiles below still bound a save.

| Bound | Opening an archive the user chose | Automatic preview and other background reads |
| --- | --- | --- |
| Entry count | None | 100,000 |
| Original central directory | None | 32 MiB |
| Original directory, archive comment and all local fixed headers/names/extras (`max_metadata_bytes`) | None | 32 MiB |
| Reads per operation | None | 256 MiB |
| Operation time | None; Stop ends it | 15 seconds, cooperative checks |
| Complete preview output | — | 25 MiB on desktop. CLI defaults to 256 KiB and accepts 1 byte–1 MiB. |
| Compressed input for one preview | — | 26 MiB on desktop. 16 MiB on CLI. |
| ZIP64 extensible sector | 64 KiB | 64 KiB |
| Decoder memory: an XZ, LZMA, lzip or Zstandard window, a 7z dictionary, a decoded 7z header, a RAR 5 or 7 window | What the data needs, while it fits in the memory available, or 256 MiB when that cannot be measured; past it the desktop asks with the amount, once for each document, and `afc` names it with `--max-memory-bytes N` ([decision](decisions/decoder-memory.md)). A RAR window over 4 GiB is asked about even when the memory is there, as RAR's `-md` does; a RAR dictionary over 64 GiB is not read | 256 MiB, 2 MiB for a 7z header |
| Desktop folder view | None; every folder is shown | — |

### Work over an opened archive

Work the user starts over an opened archive has no entry, size, read or time limit either. The desktop shows how far it has come in the status bar, where Stop ends it. `afc` rewrites one progress line on standard error when standard error is a terminal and the work takes longer than 300 ms. Before [#458](https://github.com/stokaro/arcforge/issues/458) each of these had its own budget:

| Work | Before | Now |
| --- | --- | --- |
| Filename review and its Apply | 100,000 entries and path nodes, 64 MiB of accounting, 256 MiB of rereads, 15 seconds | No limit |
| Convert Filenames to UTF-8, review and Apply | The background budget above | No limit |
| Export Listing | 100,000 records, 128 MiB of output, 30 seconds | No limit |
| Portable Cleanup review | The Standard ZIP write limits | No limit; a candidate over 4 MiB is not inspected and stays in the archive |
| Desktop folder view | 10,000 folders or 8 MiB of folder paths; the rest only in list and search | Every folder |
| Staged renames, moves and copies | 32 MiB of staged names | No total; each name at most 4,096 bytes, the extraction path limit |
| Undo history | A step over 64 MiB was refused | Older steps are dropped beyond 64 MiB; a larger step stays as the only one |
| Metadata of a new or rewritten ZIP | 32 MiB | No separate limit; the ZIP write profile applies |
| ZIP create and save | The Standard profile: 100,000 entries, 1 GiB per entry, 4 GiB in total, 8 GiB of reads, five minutes | No Limits by default; Standard and Large Archives remain choices |
| Large Archives write profile | 100,000 entries | Any number of entries |
| New 7z archive | 100,000 entries and a 2 MiB header | Any number of entries; a header up to the 128 MiB an open the user starts accepts |
| Progress of a ZIP or RAR save | The status line and Stop, without a count | The entries checked, written and read back, with the bytes written |

Memory for this work grows with the listing that opening already holds, which the bytes read bound, never with a count the archive claims. The folder view keeps, for each folder, which name holds its path and how long the path is. A name 30,000 folders deep then costs 30,000 small records instead of about 900 MB of copied paths. The review, the UTF-8 check, the export, the cleanup review and a save check for cancellation between entries. A save shows its steps as "Saving the archive… checking 1200 of 100001 entries", "… writing 1200 of 100001 entries, 12.3 MiB" and "… verifying 1200 of 100001 written entries". rars reports the entries of a RAR save as it packs them; it reports the bytes as it writes a RAR 1.5 to 4 archive, and a RAR 5 save shows them once the stage is written. Stop in the desktop, and the first Ctrl+C, SIGTERM or SIGHUP (the terminal closed) in `afc` (on Windows also Ctrl+Break and closing the console window), leave the source and the destination as they were and remove the private stage. The command waits for the operation to stop, however long that takes, reports what it kept, then removes its private copies and its session folder and ends the way the signal would have: on Unix by the signal, which a shell reports as 130 for Ctrl+C, 143 for SIGTERM and 129 for SIGHUP, and on Windows with exit code 130. A second signal makes the handler end the programs the command runs after its work, remove the private copies and the session folder and end the command at once; a person at the terminal is told so when the stop takes more than a second, as one waiting in a blocked system call can. After SIGHUP, or when the console window closes, nobody can send a second signal, so an operation that has not stopped within two seconds is ended the same way. On Unix the handler also removes the export's private listing file and its original staging directory, if the directory still matches and is empty. A listing stage can remain on Windows after forced termination. A save's `.arcforge-save-*` stage can remain on any platform after forced termination. A signal that was ignored when the command started stays ignored, such as SIGINT for a command that a shell without job control runs in the background with `&`, and SIGHUP for one that `nohup` started. A limit flag that a command accepts still bounds it, so `names convert --max-entries 100000` refuses a larger archive, and a script's `--max-read-bytes` or `--time-limit-seconds` is one budget for the open and the work after it.

These limits remain:

- The window or dictionary of a stream decoder, at most 256 MiB. A header asks for it before any data is read, so a few bytes could otherwise reserve gigabytes.
- The memory of a 7z decoder: a payload dictionary of at most 128 MiB, and a header of at most 128 MiB when the user opens the archive and 2 MiB for background work.
- Path depth (64 components) and length (4,096 bytes, 255 per component) for extraction and staged names. No supported file system takes longer paths.
- Free space: extraction, a private copy, the stage of a ZIP, TAR or 7z write, every RAR write (a new archive, a volume set and the stage of an edit) and the parts of a split or the file a join writes keep 256 MiB free, or a twentieth of a volume under 5 GiB.
- Cycle checks in the structures the work walks, such as the B-tree of a Finder `.DS_Store` in the cleanup review: a node seen twice ends the walk instead of repeating it forever.
- Background work the user is not waiting for keeps its short budget: the automatic preview, folder scans in the sidebar and format detection. Nothing shows its progress or offers to stop it.
- A ZIP create or save keeps a write profile the user chose. The default, No Limits, has no entry, size, read or time limit. Standard refuses more than 100,000 entries; Large Archives has no entry count and keeps its byte and time limits. `afc` chooses one with `--zip-write-limits`, and a limit flag changes one value of it.
- Explicit loads in the Inspector and ArcForge's preview window offer **Stop** while reading, with byte counts where the provider reports them. Closing the separate preview window stops a read it started. Automatic previews keep the smaller background budget. Eligible macOS images wait for their verified raster before Quick Look opens.
- Whole-entry previews bound the bytes they hold in memory. Direct paging covers larger plain Stored ZIP entries, and explicit private-file preparation covers eligible sequential entries with large or unknown decoded sizes. [#545](https://github.com/stokaro/arcforge/issues/545) owns the remaining large-file preview paths. Extract, Open in Default App, Open With and `afc export entry` give the whole file without a size limit.

[Size and work limits](reference/limits.md) lists every remaining threshold on the work a user starts, with its source, scope, what the user sees and why it stays. [#544](https://github.com/stokaro/arcforge/issues/544) researches progress and Cancel for the work that still has neither.

The memory of a listing grows with its entries. Measured on an Apple M3 Pro with 36 GB (macOS 27.2, release build) with store-only ZIP64 archives written for the test, one-byte entries named like `d0123/f0123456.txt`; the desktop figures come from the worker's open job and the first frames (the million-entry rows from the open job alone), peak memory is the process's peak footprint, and times vary with other work on the machine:

| Archive | Desktop open | Desktop memory after open | `afc list` | Its peak memory |
| --- | --- | --- | --- | --- |
| 100,000 entries, 6.4 MB directory | 1.1 s | 185 MiB | 1.1–2.9 s | 168 MiB |
| 100,001 entries with 300-byte entry comments, 36.4 MB directory | 1.4 s | 337 MiB | 2.9–6.1 s | 321 MiB |
| 1,000,000 entries, 64 MB directory, copied in memory | 8.7–15.1 s | 1,020–1,049 MiB (1,334 MiB at most while opening) | 9.4–12.1 s | 1,620 MiB |
| 1,000,000 entries with 48-byte entry comments, 112 MB directory, copied to a temporary file | 11.9 s | 1,160 MiB (1,519 MiB at most while opening) | 13.1 s | 1,746 MiB (1,843 MiB in the previous build, which kept the copy in memory) |

The work over an opened archive, measured the same way with `afc` on the million entries; each time includes the open:

| Command | Time | Peak memory |
| --- | --- | --- |
| `export listing` (a 175 MB CSV file) | 30 s | 1,614 MiB |
| `names preview --json` | 24 s | 2,993 MiB |
| `names convert --dry-run --json` | 21 s | 2,381 MiB |
| `cleanup --dry-run` | 18 s | 1,614 MiB |
| `rename --folder` to a new file (measured with `--max-entries 1000000`, before No Limits became the default) | 137 s | 2,883 MiB |

The JSON reviews are written from the report directly; a `serde_json` value tree of the whole report had doubled their peak (6.3 and 5.1 GiB).

The opened snapshot keeps about 1.1 KB of heap for each of these entries (1,059 MiB for the million), and this part stays in memory: only the directory copy goes to a temporary file. About half is the public entry model, which also holds each name and comment in hexadecimal; the rest is the ZIP provider's retained records, which a preview, a test, an extraction and a save recheck. `afc list --json` and `info --json` write the entries as they serialize them, with the same peak as `list`; building the whole document first had held the million entries in about 10 GiB and 6 GiB.

Lengths and offsets remain checked `u64` until bounded allocation. The combined metadata limit covers original directory/comment and local-header input bytes; immutable discovery data, parsed records, hexadecimal representations, strings, and views add overhead in proportion to the entries. There is no whole-file 512 MiB limit in the application provider; sparse ZIP64 beyond 4 GiB is covered by a low-read-budget regression. The development-bundle validator has separate, stricter layout and size limits.

Cancellation/deadline checks run between bounded reads and metadata records; they cannot interrupt an OS-blocked read. The provider preflights EOCD/ZIP64 ranges and allocations, then validates a bounded immutable copy of directory/footer/discovery data before dependency parsing. A copy larger than 64 MiB goes to a file in a private folder of the process's temporary session instead of memory: before and while copying, the open keeps the free-space reserve that extraction keeps (256 MiB, or a twentieth of a volume under 5 GiB), and the file is removed when the open has read the directory, fails or is canceled. Ctrl+C in `afc` removes it too, before the command removes its session folder; on Windows a copy still open keeps its folder until the desktop's next start offers it. Local headers must not share or overlap: a header that runs into the next one is refused before its name or extra field is copied. The dependency cannot reread changed allocation headers from the live file. Comment-embedded end signatures cannot select a different unchecked footer. After the immutable central discovery pass, bounded local fixed headers, names and extras are read from the live source under the remaining combined metadata allowance. Final source checks recheck both central and local evidence on the live file.

The provider reads a ZIP with a contiguous central directory and footer. What is around it can be something else ([#1114](https://github.com/stokaro/arcforge/issues/1114)):

- **Behind it**: bsdtar fills its last block with zeros when it writes to a pipe, and other programs add data of their own. When no end record is at the end of the file, the last one that fits the directory before it is taken, with up to 64 MiB of zeros and 1 MiB of other data behind it. Info counts these bytes under **Data behind the archive**. They are no damage. A list and an extraction also warn of data that is not all zeros.
- **In front of it**: a file that starts with `#!`, such as one of Python's `zipapp`, a Chrome extension (`.crx`) and a module of a JDK (`.jmod`) open directly as the ZIP in them, as the programs that read them do. The offsets can count from the start of the ZIP or, as `zip -A` and `zipapp` write them, from the start of the file. A program for Windows, Linux or macOS keeps its own view, and [Open As](#archives-inside-files) offers the ZIP. Any other start, such as a picture, asks how to read the file. Zeros and other data can be behind such a ZIP as well.

Such a ZIP is read only, because a save writes the archive alone and would lose the data around it. The message says how many bytes that are. A folder `./` in front of each name, as in `bsdtar -a -cf x.zip .`, is left out of the names. The sizes behind the data of an entry can have 8 bytes also when nothing in the headers says so.

Encrypted headers and inconsistent structural metadata are unsupported. Unsupported compression/encryption may remain inspectable in a structurally valid directory; this does not enable preview. Extraction and staged editing have the separate format and resource limits below.

<a id="staged-deletion-and-save-as"></a>
<a id="staged-editing-and-save-as"></a>

## Staged editing, Save and Save As

Select one item and choose **Rename…** from its context menu, Edit on macOS, or Archive on Windows/Linux. **Return** on macOS and **F2** on Windows/Linux start the same inline editor. Enter accepts a basename in the same parent folder. Escape discards the typed name. A click elsewhere in the list keeps the typed name on macOS and Windows, as Finder and Explorer do, and the clicked row is selected once the name is staged; on Linux it discards the name, as GNOME Files does. A right-click on another row while the name is changed only ends the edit, without a menu: the list is busy until the name is staged, and the menu would act on the renamed row. If the archive refuses the name, for example because another item has it, the editor opens again with the typed text and the reason. Switching to another application leaves the editor open. An archive command from the toolbar or menu bar ends the editor the same way and runs once the name is staged. Archive views, lookup, extraction and opening in the default app use staged names.

On macOS a name collision returns focus to the proposed name. The editor
outlines the field and explains the conflict in the status bar and in its
accessibility help. Type a different name and press Return to try again.
Escape keeps the original name without adding an undo step.

**Edit > Undo** and **Edit > Redo** and their shortcuts use the focused Search,
Rename, or Comment field's text history. Return focus to the archive list to
undo or redo staged changes, including a staged comment.

When using an input method, confirm the candidate in the input method first,
then press Return to stage the name. Canceling the candidate restores the text
it replaced. Clicking elsewhere in the archive or invoking a command while
a candidate is pending cancels the rename.

A folder rename updates the complete interpreted subtree, including entries hidden by a search. The planner preserves entry identity and rejects collisions with retained paths using portable case and Unicode normalization rules. The CLI accepts one `--entry ID` or `--folder PATH`, with `--name BASENAME` and a new `--output ZIP`.

With nothing selected, the inspector shows the archive comment in an editable field, as BetterZip's preview sidebar does. Typing creates a draft with **Cancel** and **Save** below it. Save stages the comment as one Undo/Redo step; the archive is written by the next Save or Save As. Saving the archive while a typed comment is not yet staged writes that comment too, and closing or leaving the document with one asks Save, Don't Save or Cancel. Text equal to the original comment clears the staged change. Control and text-direction characters in a comment are shown as stored, with a note below the field. The comment is written as UTF-8 and may hold up to 65,535 bytes in a ZIP, 262,144 bytes (the 256 KB official RAR writes) in RAR 5 and RAR 2.9 to 4, and 65,522 bytes in RAR 1.5 and 2.0, whose comment block has a 16-bit size; a longer draft shows its length and the limit, and Save stays off. A comment that contains a ZIP end-record signature (`PK\x05\x06`, `PK\x06\x06` or `PK\x06\x07`), including one completed by the comment's length field or by the final end-record fields, is refused, because readers that scan backward for the end record could stop inside it. An original comment whose encoding is unknown is shown as unknown and cannot be edited in the inspector; the CLI can still replace or clear it. The CLI `comment` command takes exactly one of `--text`, `--text-file` (UTF-8, read up to 262,144 bytes, then checked against the archive's own limit) or `--clear`, and the same `--output`, `--overwrite` and `--in-place` choices as the other edits. Its report sets `archive_comment_changed`.

To move files and folders into another folder, drag them onto a folder row, onto the archive name at the start of the path bar (the root), or onto the open folder's name in the path bar. In the outline every row takes the drop, as in Finder's list view: a file row moves the items into the folder that holds it, and the empty space below the rows moves them into the open folder. The destination is outlined: a folder row together with its visible rows, or the whole list for the open folder. A folder that already holds every dragged item is not outlined and takes no drop; an item inside a dragged folder moves with it and does not count. A collapsed folder under a held drag opens after 0.7 seconds, and moving off it earlier keeps it closed. A drop released while the opened folder's rows are still being listed is applied once they are. Moving the pointer out of the window immediately after a valid release preserves the drop. Option or Ctrl must be held at the release to make a copy. Holding the drag within 10 points of the top or bottom edge of the list, or over the column header or status bar beyond it, scrolls the list while there is more to show, faster further out; the first and last visible rows still take the drop and open. A drag that starts in that band scrolls only after moving toward the edge. ArcForge sorts rows by column, so it shows the destination folder instead of an insertion line between rows, which would suggest an order that does not exist. A badge next to the pointer counts the items. Dragging a row that is not selected moves only that row. From the keyboard, choose **Cut** (Command-X on macOS, Ctrl+X on Windows and Linux), select the destination folder and choose **Paste**; with no folder selected, Paste moves into the open folder. Cut also puts the archive paths on the clipboard as text. A move is staged like a rename: one Undo/Redo step, the entries keep their identity, and the next Save or Save As writes it. Items already in the destination are left where they are, a folder cannot be moved into itself or its own subfolder, and a move that would collide with a retained path is refused before anything is staged. The CLI takes `--entry ID` and `--folder PATH` (each may be repeated) with `--to FOLDER`, where `/` is the archive root, and `--output ZIP` or `--in-place`. Files dragged in from a file manager are staged as Add (above); Paste takes them from the clipboard the same way (see [Between archive windows and other apps](#between-archive-windows-and-other-apps)).

Drag unmodified archive files or folders by their names or icons into Finder on macOS, File Explorer on Windows, or a file manager on Linux, under X11 or in a native Wayland session. A successful drop copies the selection and leaves the archive unchanged. Escape cancels the held gesture, and a canceled drag leaves nothing in a folder. A copy that an app read while the pointer was over it (see below) is removed again. Finder supplies a destination for each item. When it assigns a different name to avoid a conflict, or ArcForge finds an existing item in the selection before it writes, ArcForge offers **Keep Both** or **Cancel**. Keep Both uses Finder’s available names and preserves the existing items. A dragged regular file whose original name is taken by a regular file also offers **Review Replacement…** if its name identifies just one item in the selection. Each replacement in a selection needs its own confirmation. In the App Store edition ArcForge asks for access to the destination folder when the sandbox requires it, including for Keep Both and drops without conflicts. After a separate confirmation, **Replace** changes only the reviewed file. If that file changes before publication, the drop stops. If an item has already been extracted when a conflict appears, Cancel leaves it in place. Use **Extract** to review policies for folders or selections with conflicting source names. On Windows and Linux the receiving app handles conflicts when copying the delivered files. Explorer can copy one unmarked regular file through a virtual file stream after release. ArcForge delivers folders and multi-item selections as ordinary files so Explorer asks how to handle each file conflict during a folder merge. Archives with a download mark use ordinary files so Windows can keep the mark. Explorer shortcuts and other apps can request ordinary files. Use **Extract** for symbolic links, unsaved archive changes, password prompts, or to set a conflict policy.

After releasing a folder, watch **Extracting dropped items**. To interrupt
the write, choose **Stop** on macOS or Linux, or press **Esc** on Windows.
When Finder supplies a folder, ArcForge writes into it directly. As with
Extract, the folder can keep completed files and the incomplete file named
in the warning. When ArcForge is preparing a folder for Explorer or Nautilus,
it removes the private staging data before reporting **Canceled the drop**.
The file manager receives no part of that folder. Once the file manager
has started its own copy, use its controls to stop it. If you press Esc
on Windows after the receiver gets the files but before it confirms the
copy, ArcForge asks you to check the destination. The source archive
stays unchanged.

Drop onto an app the same way: onto its window, onto its icon in the Dock on macOS, or onto any window on Windows that takes files. The app gets a copy in the recovery folder (see [Temporary copies and recovery](#temporary-copies-and-recovery)), written as Open in Default App writes it and recorded as dragged out, so it stays when the archive closes or ArcForge quits, and a change to it is asked about. A Linux file manager that takes only a file list gets such a copy too, and copies it; the file manager's copy is the user's own file.

A file that you drag out takes the memory that you allowed for the
archive. A drag cannot wait for an answer. If a file needs more memory
than is available, it is not copied, and ArcForge asks once the drag has
ended. Choose **Allow** and drag the file again. If several files of one
drag need more memory, ArcForge asks once.

On macOS, each item offers Finder a file promise. Files can also go to an
app or the Dock if they have known sizes, contain no links and total at most
128 MiB. The work to reach each file in a solid archive or compressed TAR
counts toward that limit. The memory that a file needs does not.

For up to 32 small files, ArcForge starts preparing copies in the background
as you drag inside the window. Selecting rows or browsing with the arrow keys
does no extra extraction. If the copies are ready when the pointer leaves
the window, each file has one item in the drag. Finder can take the promise
and an app can use the copy. A quick drag, an encrypted entry, a solid stream
or a larger selection can still show two items per file. In that case the
second item supplies the file URL on demand. The count includes both offers
even though the app receives only one copy per file.

A receiver can read an on-demand URL during hover. AppKit waits for the
copy at that point and offers no Stop button for the read. Canceling the
drag, moving inside the archive or dropping into Finder removes the unused
app copies. The Dock can also request a promise directly in the system
temporary folder. ArcForge declines that request so the app opens just
one document. For folders and selections outside the app limit, drag into
a Finder folder or use **Extract…** first. Finder extraction has progress
and **Stop**.

On Windows, ArcForge checks the source again when you release the mouse
button. If another program replaced the archive during the drag, reopen
the changed archive and select the files again.

On Windows, a window other than File Explorer that takes files gets the copies when the button is released over it, and ArcForge's own window never takes the drop. The desktop counts as such a window: it copies the delivered copy, and a shortcut on it opens the copy in its app. File Explorer can also open a program or a shortcut inside its window. For a selection of regular files within the same 128 MiB limit, Explorer receives private copies on release with supported archived metadata. When it opens an app with them, ArcForge records and watches them. When Explorer reports a folder copy, ArcForge removes the private copies and leaves the files in their destination. Folders, larger selections, and files that can run as programs use temporary staging for drops into Explorer folders. To open those items in another app, drag directly to its window or extract the items first.

On macOS, use the app window or its Dock icon to open a dragged file. A drop onto an app icon inside a Finder window can extract the entry next to the app. You can also drop the entry into a Finder folder first and then open the extracted file.

On Wayland, some file managers ask for the file list while the pointer is over them. Thunar requires the list before accepting a drop, and Nautilus can prefetch it during hover. Under X11, ArcForge answers with the paths the files will have and writes them before it tells the window of the drop. Wayland delivers the drop to the receiver without waiting for the source, so a file list sent early must name files that already exist. When the selection is one that a macOS drag offers apps (files only, together at most 128 MB, as above), ArcForge writes the copies when a receiver asks during the hold and then sends their paths. The drop hands them over like any other Linux drop, and a canceled drag removes them again. A folder or a larger selection is written only after the drop, so Thunar refuses it; use **Extract…**, or drag to GNOME Files, which can accept a drop without the list arriving during hover.

On Linux, ArcForge sends file paths (`text/uri-list`). A receiver can
accept a list without reading the files. **Sent file paths** reports the
transfer. **Drop not confirmed** means that the receiver did not confirm
the drop after ArcForge sent the paths. Check the destination before
trying again.

If an editor opens an empty document, close it without saving, choose
**Extract…** in ArcForge and pick a folder the editor can read. Open the
extracted file from that folder. A sandboxed app can see a filename while
its copy in the host's temporary folder is out of reach. ArcForge does
not offer the document portal's separate file transfer type. Adding that
type alongside the URI list would still let the recipient request paths
first. See the [desktop replays](../screenshots/drop-receivers/README.md)
for the observed behavior.

Under X11 ArcForge is an XDND source for receivers of protocol versions 3 to 5. The drag leaves ArcForge when the pointer leaves the window with the button held; inside the window the same gesture moves entries. X11 has no drag image, so the pointer shows the cursor theme's copy cursor over a window that takes the files and its no-drop cursor elsewhere. ArcForge's own window never takes the drop. A file manager such as Thunar asks for the file list as soon as the pointer is over it and refuses the drop until it has one, so it gets the paths the files will have. ArcForge writes the files there only after the release over a window that took them, and before it tells that window of the drop. A release anywhere else, or Escape while the button is held, writes nothing. Direct save (XDS) is not offered: Thunar, the main file manager that takes it, chooses the file list when both are offered.

When a promised file would collide with an existing file in Finder, Finder gives the promise an available name, such as `Guide 2.txt`. The existing file keeps its name and bytes. Use **Extract…** to review the conflict and choose whether to replace an existing file.

If an app already received a file and ArcForge cannot record an accepted drop, ArcForge reports the error and keeps the file so any edits remain available in the app.

A file dropped into an editor can also be updated in the archive. When ArcForge detects a save, **Update** stages the approved version, and **Save** writes it. If the archive was closed, ArcForge checks that the original still matches before reopening it. It can also offer an eligible edit for recovery at the next launch.

**New Folder** stages an empty folder inside the selected folder, or in the open folder when no single folder is selected. It is on the toolbar and in the Archive menu, with Shift-Command-N on macOS and Ctrl+Shift+N on Windows and Linux. The new row is selected with its name editor open. The default name is the platform file manager's: "untitled folder" on macOS, "New folder" on Windows and "Untitled Folder" on Linux, numbered when it is taken. Return or Enter applies a typed name; Escape keeps the default. Creating and naming are separate Undo steps. Files can be moved into a new folder, a new folder follows a move or rename of its parent, and deleting the parent removes it in the same step. The name must be portable and must not match an existing file or folder in any case or Unicode form. The next save writes each new folder as an explicit directory record: Stored, empty, a UTF-8 name, Unix mode 0755, the save time in the system time zone in the MS-DOS date fields (which ZIP readers take as local time; UTC when the zone cannot be determined), and the UTC time in an extended timestamp, left out after January 2038 because many readers treat it as a signed 32-bit count. The save checks each folder path again, so a move or rename cannot stage a path that New Folder would refuse. Extraction before the save does not create staged empty folders. The CLI takes `--name NAME`, an optional `--parent FOLDER` (default: the archive root) and `--output ZIP` or `--in-place`.

**Adding files from disk** uses the native picker and review dialog on the
desktop. The review lists the proposed changes and any skips. The archive
outline remains visible underneath. **Stage Changes** makes one undoable edit,
and **Save** commits it to the archive.

When the verified ZIP would lose metadata, **Save** or **Save As** opens a
system review before publication. The review identifies the destination, the
affected ZIP headers and entry comments, and archive file metadata that could
not be carried forward. A replaced file's new modification time takes the
place of an old extended timestamp that held only a modification time, so
saving a file edited again, whose time ArcForge wrote at the last Save, does
not open the review. An old access or creation time in that field is listed.
**Save As** also asks before replacing an existing
file, even if it appeared after the system picker returned. The ordinary
archive outline stays visible. **Cancel** leaves the files and staged edits
intact. If the operation runs out of time while the confirmation is open,
ArcForge closes the dialog, keeps the edits staged, and reports that the
review expired. Choose **Save** again to review a fresh write.
[#252](https://github.com/stokaro/arcforge/issues/252) ·
[#254](https://github.com/stokaro/arcforge/issues/254) ·
[#255](https://github.com/stokaro/arcforge/issues/255)

The CLI `update` command takes the archive, then one or more files and folders, an optional `--to FOLDER` (created if missing; `/` or nothing is the root) and `--mode`. `add`, the default, adds new items and replaces files the archive already has. `update` adds new items but replaces only files whose archive copy is older. `freshen` only replaces older copies and adds nothing. `sync` takes one folder and makes `--to FOLDER` match it: it adds new items, replaces every file whose size or time differs, and deletes items the disk folder does not have, only inside that folder, and only where the folder that would hold them on disk was read. A `--to` folder that does not exist is created only when something goes into it. `--dry-run` prints the plan, one line per item with what will happen and why, and changes nothing. A folder is added with its contents. A folder that already exists is merged, and the items inside it are planned one by one. The input budget also bounds directory enumeration. The scan stops at the first child beyond the remaining budget or when canceled, before returning a plan.

Names come from the disk names, on macOS in Unicode NFC. On macOS and Linux a name that only Windows does not allow, such as `What's new?.txt`, is added as it is, where the archive format can store it (see [Names a format cannot store](#names-a-format-cannot-store)). A disk name that differs from an archive item only in Unicode form matches it and keeps the archive's spelling; one that differs in case is skipped, so adding files never makes two items that differ only in case. [A new archive](#names-in-a-new-archive) has both. Symbolic links are not followed or stored (only a new ZIP or TAR stores them, see [Links in created archives](#links-in-created-archives)), devices, pipes and sockets are skipped, and a macOS package is added as a folder with its contents. Inputs that cannot be added as asked are problems: a missing or unreadable path, a name that is not Unicode or that the archive cannot hold, a file where the archive has a folder or the other way round, two inputs with one archive name, a file above the size limit, and an archive copy that is encrypted, a link, has several entries with that name or a name that needs a reading decision. Problems stop the save before anything is written; `--skip-problems` saves the other changes. Links, special files and Freshen's new files are skipped without stopping it.

The planner reads each child relative to the open directory that supplied its
name, without following links. It checks the directory again after scanning
it and refuses a plan if the directory changed. The path-depth limit bounds
the number of open directories. Sync uses the same scan before it plans
removals. The plan retains the original disk paths for Save and keeps children
in name order. [#249](https://github.com/stokaro/arcforge/issues/249)

The planner checks for cancellation before each directory read and when it
returns, including the final read. If canceled, it discards the collected
children and returns no plan. An operating-system read already in progress
finishes before the planner can observe cancellation.

Update and Freshen compare the disk file's modification time with the archive's. With an extended timestamp the archive's time is in UTC, and the disk copy replaces it when it is more than two seconds newer, the precision of MS-DOS times. An entry with only MS-DOS fields does not record its time zone, so the disk copy replaces it only when it is newer in every zone, and an archive copy that could be newer is kept with the reason "time unknown", as extraction's Keep Newer does. `zip -u` reads those fields in the local zone instead and can replace a newer copy made in another zone. Equal or missing times keep the archive's copy. Sync keeps a file whose size matches and whose time matches, reading MS-DOS fields in the system time zone; a misreading only rewrites an unchanged file.

The plan does not copy the files. Create and Save open each one again without
following a link and compare its identity, size, modification time and
permission evidence before and after reading. On Linux and macOS the inode
change time must also stay the same while the file is read. A changed input
stops a save before publication. Review it again to use the current file and
its permissions, or save with `--skip-problems`. A new archive is
[written nevertheless](#files-that-change-while-they-are-packed). For a disk folder, publication checks its identity and
permissions and writes the reviewed modification time. Staging an archive
inside the selected folder can itself change that folder's live time.
On Windows, ArcForge records the volume serial number and 128-bit file ID
from the handle used during review. Create and Save compare them on the
opened input. Matching dates and file sizes alone are insufficient. The
review also records the read-only attribute. It keeps the identity values
without keeping an open handle for each item. Reparse points are refused,
and inputs whose filesystem cannot supply an ID are reported in the review.
ArcForge never opens a device or pipe as a file input.
[Windows file identity](https://learn.microsoft.com/en-us/windows/win32/api/winbase/ns-winbase-file_id_info) · [#248](https://github.com/stokaro/arcforge/issues/248)

The desktop review and CLI dry run show the ZIP modification time for
each added or replaced input. Creates and updates use the same rules. The
planner captures the time zone for the ZIP date fields, which cover 1980
through 2107 at two-second precision. An extended timestamp (0x5455) records UTC
from 1970 to January 2038, the seconds that every reader takes the same way. For
any other time since 1601 an NTFS field (0x000a) has the UTC value, which
ArcForge and 7-Zip read ([#1153](https://github.com/stokaro/arcforge/issues/1153)).
A time before 1980 becomes 1 January
1980 in the date fields, and one after 2107 the last second of that year, 23:59:58
on 31 December: programs refuse or misread a date of zero. ArcForge takes the
exact value for the list, for **Keep newer** and for restoring
times. The review says `UTC only` for such a time. For a time before 1601 it says
`the nearest one is written`. A time that is not available on
disk leaves all of the fields absent.

The list, the Inspector and the extraction review show a time recorded in UTC
on the user's own clock, as Finder and File Explorer show a file's time, and so
do the Quick Look and Explorer previews. An MS-DOS time shows as recorded,
because the archive does not say in which zone it is
([#744](https://github.com/stokaro/arcforge/issues/744)). `arcforge list` keeps
UTC: an entry with only a UTC time shows it with the mark `UTC`, and JSON has
both fields in `modified_time`.

JSON plan entries report `metadata.modification_time` with an `action` of `utc`,
`unsupported_range` or `unknown`. `metadata.permissions` identifies the
observed POSIX mode or read-only attribute. `metadata.disk_mode` is the
projected mode to store. Creation and additions strip set-user-ID,
set-group-ID and sticky bits. Where the source exposes only a read-only
attribute, ArcForge projects 0644 for a file or 0755 for a folder and
removes the write bits when the flag is set. The preview labels both the
source evidence and the ZIP mode when they differ. Newly created and newly
added entries declare Unix attributes on all platforms so ZIP readers can
apply the mode. They also carry DOS directory and read-only flags for readers
that use those attributes. For an existing ZIP entry,
the replacement review
shows the Unix mode that will be stored or the change to the read-only flag
for a retained legacy creator. It also identifies old fields that will be
discarded in the local and central headers. JSON puts these effects under
`replacement_metadata`. ZIP64 fields carry structural sizes and offsets.
ArcForge generates those fields for the new layout, then reopens the result
and compares both replacement headers with the planned metadata before
publication. A folder created inside the archive with New Folder uses
the save time.

Each file is compressed with Deflate when that makes it smaller and stored otherwise; an empty file is stored. New entries have UTF-8 names and the reviewed modification time and ZIP mode.
They follow the retained entries and new folders. A replaced entry keeps its
place, name bytes and comment. It gets the new data, time and permissions and
retains its Unicode name and comment fields. When its name is not marked
UTF-8 it retains the original ZIP creator. For a retained legacy creator
that does not use Unix modes, only the read-only attribute follows the disk
file. The active [ZIP write limits](#zip-write-limits) apply. Files planned for adding follow a move or rename of their folder, and one can itself be moved or renamed before the save, under the same name rules. The JSON report adds `files_added`, `files_replaced` and `folders_added`.

**Copying inside the archive**: in the desktop, choose **Copy** (Command-C on macOS, Ctrl+C on Windows and Linux) outside a text field, select the destination folder and choose **Paste**; with no folder selected, or with the copied folder itself selected, Paste copies into the open folder. Cut and Copy put the archive paths on the system clipboard as text. Archive Paste stages edits only while the clipboard matches the paths ArcForge put there for the current archive. As long as that text remains on the clipboard, each Paste after Copy can make another copy. On Windows only one process at a time can have the clipboard open, and security tools and the clipboard history open it after every copy, so there Copy, Cut and Paste, in text fields too, wait up to half a second for it. If the clipboard is still busy, the status line says that the Copy, Cut or Paste did nothing and why. While the copies of the last Paste are still the selection, the next Paste goes to the same folder, as in Finder, so pasting a folder twice makes two copies side by side rather than one inside the other. Copy with label text selected, such as part of a preview or an inspector value, copies that text. Dragging with the copy modifier held (Option on macOS, Ctrl on Windows and Linux, as in Finder, Explorer and GNOME Files) copies instead of moving, and the badge next to the pointer says Copy; a copy may be dropped into the folder that holds the items. Each Paste or drop is one Undo/Redo step. The copies become the selection, their destination folder opens, and each copy and new folder carries a green plus at its icon until the save; its tooltip and accessibility text say which item it copies. A staged copy can be renamed (Return, or Rename in its menu), moved, deleted and copied again like any other item. Until the save it has no data of its own: a double-click selects it without opening it, and Extract Selected and Export Listing leave it out and count only the selected items that are in the archive; the extraction sheet says so when copies are selected. The CLI `copy` command takes `--entry ID` and `--folder PATH` (each may be repeated), `--to FOLDER` (`/` is the root) and `--output ZIP` or `--in-place`. Copy and Paste between windows and other apps are described [below](#between-archive-windows-and-other-apps). A folder is copied with its record, its children, staged new folders and staged added files. A copy keeps its name when the destination has no item with it in any case or Unicode form; otherwise, as when copying into the folder that holds the item, it gets the platform file manager's copy name: "report copy.txt", then "report copy 2.txt" on macOS, "report - Copy.txt" and "report - Copy (2).txt" on Windows, "report (copy).txt" and "report (copy 2).txt" on Linux. A folder cannot be copied into itself. Encrypted entries and entries whose name needs a reading decision are refused before anything is staged; a symbolic link is copied as a link with its target text as it is. The save writes each copy after the added files with the entry's compressed data, data descriptor, times, attributes and extra fields unchanged, under a UTF-8 name as a rename writes it, and reads it back to compare its sizes, method and CRC with the original and to verify its data. A copy of an entry that the same save deletes is still written. The JSON report adds `entries_copied` and lists the new paths under `copies`.

### Direct Mode

**File > Direct Mode** saves each change over the archive's file as soon as it is staged: a deletion, a rename or move, a new folder once it has its name, a copy, files added from disk, a comment, a password change, a UTF-8 conversion or a file saved in another application. Each save is the same verified Save as above, with its review, progress, source check and recovery. The archive is written again as Save writes it; nothing is changed in place, and a large archive takes as long as a Save of it. The mode is off when an archive opens and ends when it closes or another one opens in the window, so a mode chosen for one archive never writes to another.

Turning it on shows an alert that says each change is saved at once and Undo is not available, with **Turn On** and **Cancel**. With staged changes the alert asks to **Save** them or **Don't Save** them first, and Cancel keeps the mode and the changes as they were; Direct Mode never writes changes staged before it. While it is on, File > Direct Mode is checked. macOS shows "Direct Mode: each change is saved at once" under the window title, and the Direct Mode segment of the Modes group, which Customize Toolbar adds, is selected; Windows and Linux show the same words in the status bar. Undo and Redo are unavailable. The mode cannot change while an operation runs. After each save the list stays in the folder it showed, with the same folders open, and the changed items stay selected, as a file manager keeps a renamed file selected; a normal Save lists the saved archive from the top.

A save that fails or is stopped leaves the archive file as it was and the change staged, and the status says so: "Direct Mode did not save the change. The archive on disk is unchanged, and the change is still staged". Save tries again, Revert to Saved drops the change, and the next change is saved with it. When another program changed the file, nothing is written; the banner offers Reopen. Turning the mode off with a change still staged asks to save or discard it, or only to discard it when the file changed on disk.

The first save over the [ASAR archive of an app](asar.md#the-app-can-refuse-a-changed-archive) asks, because the app might not open after it. Cancel turns Direct Mode off and keeps the change staged, so that Undo can take it back.

Direct Mode is offered for ZIP, ZIP64, RAR, 7z, uncompressed TAR and ASAR archives that ArcForge saves over their own file. It is not offered, and File > Direct Mode stays unavailable with the reason, for a solid 7z or RAR, where each save would compress again every file after the changed one; a RAR volume set or a split ZIP; a TAR compressed with gzip, bzip2, XZ, Zstandard or another stream, where each save compresses all of it again; an archive inside another or inside a larger file; and an archive whose provider turned editing off. `afc info` prints the same answer as `Direct Mode: available` or `Direct Mode: not available: <reason>`, and `direct_mode` in its JSON. The command line has no mode: `--in-place` saves one command's change over the archive.

### Between archive windows and other apps

Paste in an archive window takes the files on the clipboard as Add does (#55): files copied in Finder, File Explorer or a Linux file manager go into the selected folder, or the open folder, through the same review as **Add Files…**, from the Edit menu, a context menu or the shortcut. In a window with no archive, Paste opens a single archive, as a drop does. A read-only archive refuses the Paste and says why.

Copy and Cut in a saved archive also name the rows for other ArcForge windows and other apps. Nothing is extracted at Copy. The rows are extracted only when ArcForge loses focus, which is how the user reaches another app (focus that moves to a preview window, a file panel, the password prompt or the Add review of the window does not count; Settings and Activity are separate platform windows, so focus there does), or when another ArcForge window pastes them, also while the source window is minimized or covered; the extraction is a queued operation in the Activity window, with progress and Stop. They go into a new folder of the [private session folder](#temporary-copies-and-recovery): the selected items keep their names, what a selected folder holds keeps its paths below it, every path is checked as an extraction checks it, and a selection with two entries of the same path is refused, as Extract refuses it, with the path in the status line. ArcForge then puts the extracted files on the clipboard, but only while the clipboard still holds the text of that Copy, so a later Copy elsewhere is never replaced. A Paste within the same archive copies or moves the entries as before and extracts nothing. Another ArcForge window finds the rows by the clipboard text, or by the files once they are there, waits for them while the source extracts (Stop in its progress cancels the wait), copies them into its own session folder, and stages them as an Add. A later edit to the clipboard files or closing the source window leaves those copies intact. If a file changes during the copy, the disk reserve would be used or the user stops the paste, the target discards the partial transfer and reports no move. The text alone is enough, so this also works where other apps cannot get the files. Destination conflicts in a file manager are the file manager's own: Finder, Explorer and GNOME Files ask or rename as they do for any paste.

A Cut moves rows only between ArcForge windows. The source keeps its rows until the window that pasted them saves. That window then records which of the items its save wrote, and the source stages the removal of exactly those entries, a folder entry only when everything in it moved, as one Undo step that its next Save writes; the status line says so. A failed or canceled save, or an Add that was not staged, removes nothing. Rows of an archive the window no longer shows, or that changed, are not removed, and neither are rows of an archive with edits staged since the Cut, which the removal of a folder could discard; the status line says so. A file manager gets copies after Cut, and the source keeps its rows; the status line says this at Cut.

On Mac, check both windows after saving a pasted Cut. If the clipboard
files changed before Paste or ArcForge cannot verify the transfer, the
originals stay in the source. If the private copy changes after review,
Save stops before publishing the archive. With **Save As**, the source
names the new ZIP. Use **Undo** in the source to keep the originals
without changing the saved copy.

Other apps get all of the copied rows or none: when a device, a pipe or a link that leads out of the copied folder would be missing, nothing is put on the clipboard and the status line names the item. An archive with staged edits keeps Cut and Copy within the archive, because the rows are not on disk yet; the status line asks to save first. Rows that need a password ask for it at Copy, while the user is in that window; without it they stay for Paste within the archive, and another window that asks for them is told to enter the password there, where the prompt opens again; with it the next paste gets them. In an archive whose names are encrypted, or one opened from inside an encrypted archive, the clipboard text says how many items were copied and from which archive, without their names, and by default the rows go only to other ArcForge windows: nothing is extracted when ArcForge loses focus and no file path, which would carry the names, goes on the clipboard. Extract writes them to disk for other apps. Files from an archive that needs a password go on the clipboard marked for clipboard histories and cloud clipboards to leave out: `org.nspasteboard.ConcealedType` on macOS, the Windows clipboard's formats that keep an item out of the clipboard history and the cloud clipboard, and `x-kde-passwordManagerHint` on X11. Prepared files stay until ArcForge quits, because an app may read them after the paste; decrypted ones go when their archive closes or its password is forgotten. Quitting first takes ArcForge's files off the clipboard if they are still there, then removes their folders before the session ends, so the next start does not offer them for deletion as if ArcForge had crashed.

On Linux ArcForge reads and writes the clipboard's files through the X server, Xwayland in a Wayland session, as `text/uri-list`, which file managers that read that list from the clipboard paste. A session without an X server keeps Paste of archive rows between ArcForge windows, through the text, and the status line at Copy and Cut says that other apps cannot get them and why. Where ArcForge reads the clipboard's files, Ctrl+V reaches the archive also when the clipboard holds files and no text, which the window layer would drop; without an X server Ctrl+V pastes the window layer's text, as before.

The Free edition has no Cut of rows, as it has no moving of entries. ArcForge Unpacker, which changes no archive, has neither Copy nor Paste of rows: Extract Selected writes them to disk, and Paste only opens an archive in an empty window ([Unpacker](unpacker.md)).

**Staged changes in the list**: until the save, a row the save changes carries a small marker at its icon, ringed in the row color so it stays visible on a selected row. Each kind has its own shape, so the marker does not depend on color: a green plus for a copy or a new folder, an orange text cursor for a renamed item, an orange arrow for a moved one, and a gray dot on a collapsed folder that holds a change, a deleted item included. A folder counts as moved when every item it held now sits under one new path that did not exist before (not a folder the archive had, a staged new folder or a copy); it is marked once, and an item inside it is marked only if it was renamed or moved again within it. The tooltip and accessibility text name the change: "Renamed from guide.txt", "Moved from Docs/", "Moved from the top level", "Copy of Documents/README.txt, written when you save", "Contains staged changes". **View > Only Staged Changes** shows just the changed rows and the folders above them, opened without changing which folders are expanded; a click on a status bar count of renames, moves, new folders or copies does the same. While it is on, the bar above the list says "Only staged changes" with **Show All** next to it, as Mail says what a mailbox is filtered by. Deleted items have no row to show; the status bar counts them. The filter turns itself off when Undo removes the last change, and Close, Save and a new archive reset it. Undo and Redo update markers and the filter with the list.

On macOS, **View > Show Hidden Files** (Shift-Command-Period) applies to
Files and to all five archive views. It reveals dot files, the folders
inside hidden paths and the top-level `__MACOSX` tree. Hiding them clears
any selection and preview that left the list. If the current folder
disappears, the list returns to its closest visible parent. A request to
show metadata, selected damage or the results of a saved filter can reveal
hidden members in that window without saving a new default. Test Archive
and Extract All keep their whole-archive scope.

Opening a standalone AppleDouble file shows its only record. Its
`._` name describes the file that extraction writes. The same name
inside a ZIP follows Show Hidden Files. Opening the standalone file
leaves this preference unchanged.

Select a folder and open Overview to see a sample of up to four images
near the start of the folder. The sample follows Show Hidden Files and
skips password prompts. A file icon takes the place of an unavailable
thumbnail. The folder size and entry count cover the entire folder.

When files share an exact path, the Mac Inspector shows the number of
matches and the selected record's Index. Turn on **View > Columns > Index**
to distinguish the rows. Changing views or sorting keeps the selected
record. Files with the same destination still need conflict review before
extraction.

On macOS, **Only Staged Changes** keeps the Inspector on the same selected
archive entry as long as it remains visible. Undo and Redo keep the
preview with that entry even when its name changes. A hidden file loses
its selection and preview. **Show All** restores the original list's
scroll position and folder expansion. If the source changes on disk,
the Inspector keeps the staged name and asks you to reopen the archive
before it shows file contents again.

**Delete Selected** stages removal of the selected files or complete folders. Delete or Backspace works in the archive table. Through the CLI, pass explicit entry IDs for deletion, including each descendant of a removed folder. A folder operation uses one Undo/Redo step. Pending rename or move, deletion and new-folder counts appear in the status bar. On Windows and Linux the window title starts with `*` while edits are staged; on macOS the close button shows the edited dot.

Opening another archive, Close Archive, closing the window and Quit all go through one decision when edits are staged. A native alert asks **Save**, **Don't Save** or **Cancel**: an AppKit sheet on the window on macOS, where Don't Save is drawn as AppKit's own close alert draws it, while Discard Changes and Revert are drawn in red as destructive actions (#503); on Windows a task dialog owned by the window, with the question as its main instruction, no icon, and Alt+S and Alt+N for Save and Don't Save; on Linux a libadwaita message dialog attached to the window, with the question as its heading and Cancel, Don't Save (in the destructive style) and Save (the suggested action) from left to right. Return chooses Save on Windows and Linux; in an alert that loses data it chooses Cancel. Save runs the ordinary save first and continues the transition once, after it succeeds; a failed or cancelled save, or a cancelled Save panel, keeps the document and drops the transition. While the alert or its save is pending, repeated close events, Quit and a second Open are ignored rather than asked again. If the archive changed on disk, so that it cannot be saved, the alert offers **Discard Changes** or **Cancel** instead. On Linux the dialog comes from the `arcforge-alert-gtk` helper next to the application; under KDE Plasma on X11 it is a kdialog question in the Plasma style, with Save first and as the default. Without GTK 4 and libadwaita it falls back to a zenity question, which only zenity 3 attaches to the window. When the alert cannot be shown at all (on Linux without the helper's libraries and without `zenity`), ArcForge says so and keeps the document; repeating the action without new edits discards them.

**Revert to Saved** in the File menu reloads the archive from disk. With staged edits it asks Revert or Cancel first. The document, its staged edits and its undo history stay until the reload succeeds; a failed reload keeps all of them and reports the error. The status says whether the file on disk had changed after it was opened.

Choose **Save** (Command-S on macOS, Ctrl+S on Windows and Linux) to replace the opened archive with the edited one. No panel appears. **Save As…** (Shift-Command-S, Ctrl+Shift+S) asks for a name in the system file panel. The system panel asks before it returns an existing name, so a confirmed name is replaced. ArcForge checks whether the name exists when the save starts, not when the panel closes: a file that another process creates at that name in between is replaced too, and one created after the check is refused. After either save the workspace opens the saved archive with a fresh undo history. A failure or cancellation before the commit keeps the staged edits and leaves the source and the chosen file unchanged.

#### Editing RAR archives

**Delete**, **Rename** (of files and folders, and moving them to another
folder) and the archive comment work for RAR 5 archives and for RAR 1.5 to 4
archives, with **Save**, **Save As** and the CLI's `delete`, `rename`, `move`
and `comment`. New Folder, adding files, Copy, UTF-8 name conversion and the
other edits are ZIP only for now, and their commands are unavailable for a RAR
document. [#83](https://github.com/stokaro/arcforge/issues/83)

```sh
afc delete project.rar --entry 3 --output trimmed.rar
afc rename project.rar --folder Journal --name Diary --in-place
afc comment project.rar --text "Second edition" --in-place
```

The rars writer writes the whole archive again. A file of a non-solid archive
keeps its packed data: rars copies it behind a header written again, as RAR
does, so a save reads and writes about the archive's size once and decodes
nothing it keeps ([#448](https://github.com/stokaro/arcforge/issues/448)). The
files of a solid archive depend on the files before them, so they are decoded
from the source in one pass, each checked against its stored CRC32 or
BLAKE2sp, and packed again at the level the source used, with RAR's settings
for that level: the highest level among the source's compressed files, or
stored when every file is stored, so a stored file in a mixed solid archive is
compressed. Packing a solid archive again takes about as long as creating it,
and its packed size can differ from the original's. The new archive keeps the
format (RAR 5, or the RAR 1.5 to 4 version), solid mode, checksum type,
recovery record (RAR 5, RAR 2.9 to 4, or a RAR 2.0 protect header) and
quick-open data, and each entry's times, attributes, host system, file comment
and link. A recovery record the writer cannot write again, such as one in a
RAR 1.5 archive, turns editing off. The archive comment is kept unless the
edit changes it.

A RAR 5 name, and a RAR 1.5 to 4 name with a Unicode field, can become any
valid name. A RAR 1.5 to 4 name without a Unicode field is in the code page of
the computer that made the archive, so it can only be renamed to an ASCII name
([#410](https://github.com/stokaro/arcforge/issues/410)). Folder separators
follow the convention the archive already uses. A comment is UTF-8 in RAR 5
and ASCII in RAR 1.5 to 4, which record no encoding. A new comment may be as
long as official RAR writes, 256 KB (262,144 bytes), in RAR 5 and RAR 2.9 to
4, and 65,522 bytes in a RAR 1.5 or 2.0 archive, whose comment block has a
16-bit size; an existing longer comment is kept as it is. A hard link or file copy
follows its target when the target is renamed. Deleting the target while the
link stays is refused, because the link takes its data from it.

Before publication ArcForge reads the stage with rars. It must list every
retained entry in order with the planned name, kind, size, attributes, host
system, modification time and checksums, keep the archive's version, solid
mode and recovery record, and hold the planned comment. Every file packed
again is then decoded and must give the source's size and CRC32, or match the
source's BLAKE2sp, which rars checks while decoding. A copied file must list
the source's packed size, method and dictionary as well, keep how its data
is coded (RAR 5's compression information, including its solid flag and
algorithm version, or RAR 1.5 to 4's version, method, dictionary and solid
flags), and hold the source's packed bytes, byte for byte; it is not
decoded.

Before writing, a save that copies files checks the source against its
recovery record, if it has one, since the new archive gets a record of its
own that would otherwise protect damaged bytes. When the record finds
damage, every file to be copied is decoded from the source and checked; a
damaged one refuses the save and asks for a repair with the recovery record
first. Without a recovery record the copied files are not checked, as `rar d`
does not check them; the save says how many kept files it copied unchecked,
and Test checks them as it checked the source. The stage is published as a ZIP save is, with the
same replacement guarantees below: an exclusive hard link for a new file, and
one atomic rename over a replaced file, which keeps its permissions, extended
attributes and download mark. The save review and the CLI's `--dry-run` and
`--expect-rewrite` work the same way. The ZIP write limits do not apply: the
work has no time or size limit and stops when canceled, and the save review
waits for an answer without a deadline. The stage keeps the free-space
reserve of its volume as a new RAR archive does, the files rars decodes
into the private save folder included, and a save that would use it is
refused, leaves no stage and keeps the source. The CLI's `--max-*` and
`--time-limit-seconds` options apply when given: the count and sizes of the
entries the save keeps are checked before it writes, and the time and the
archive bytes it reads, from the source and from the stage it reads back,
while it runs and once more just before it publishes. A RAR edit accepts
`--zip-write-limits no-limits`, the default, and refuses `standard` and
`large-archives`, ZIP limits it would not apply. Creation times,
access times, sub-second modification times and file comments are kept by the
writer but not compared in the read-back. rars decodes the archive comment
and each file comment into one buffer and its writer takes them back the same
way, so a save holds them in memory while it writes, and keeps them byte for
byte. An archive comment over 128 MiB is not held: one that size turns editing
off as a damaged comment does. A save decodes every file comment at once, so
it adds up the sizes they record and refuses before it writes when they come
to more than 128 MiB together, or when one that records no size decodes past
it. Before [#543](https://github.com/stokaro/arcforge/issues/543)
that bound was 1 MiB, below what some writers produce. A RAR 1.5 to 4 link whose target is larger than
64 KiB still does, because the writer decodes link targets into memory and RAR
itself writes no such target. Save reports cancellation but not progress yet.

A [self-extracting archive](#self-extracting-rar-archives) is edited like the
archive alone. Save copies the program in front of it byte for byte from the
source and writes the new archive after it. The read-back checks that the
stage starts with the same program and that the archive starts right after
it. Save over the file keeps its permissions; Save As writes a new file with
the permissions of any new file, as every save does, that everybody who can
read it can also run when the source could be run. The self-extractor finds the archive after
its own code, so it still extracts the edited archive: RAR 5 and RAR 4 SFX
archives made by RAR 6.24 with its macOS and Linux modules extracted
themselves after a Delete or a Rename in place, and ones made with
WinRAR 6.24's module passed `unrar t` (they were not run on Windows).

A RAR 5 archive whose headers are encrypted is edited with the password
that opened it ([#402](https://github.com/stokaro/arcforge/issues/402)).
rars writes everything behind the headers again under that password: the
headers, the files it packs again, the comment and the quick-open record,
which it writes anew when the source has one, as RAR does with `-hp -qo+`.
The files a non-solid archive keeps keep their packed data and their keys.
A file packed again gets a key of its own, and its checksums stay plain, as
RAR writes them behind encrypted headers
([#505](https://github.com/stokaro/arcforge/issues/505)); the save compares
them with the source's. Where the source's checksums are MACs, as rars wrote
them before, the save checks the decoded data against them instead.
In a solid archive, a file the source checks by a BLAKE2sp MAC alone turns
editing off, because ArcForge cannot check it once it is packed again.
Behind encrypted headers UnRAR 7.23 takes headers from the quick-open record
only when a file comes right after the main header. rars therefore writes its
producer record after the files there; an archive comment stays in front of
them, where RAR writes it, so UnRAR does not use the record of an archive with
a comment, RAR's own included.

An archive whose files or comment are encrypted behind readable headers, and
a RAR 2.9 to 4 archive with encrypted headers, are saved the same way, with
the session's password
([#507](https://github.com/stokaro/arcforge/issues/507)). Each file keeps
its encryption: an encrypted one is written again with the cipher it has,
from RAR 1.5's to AES-256, and a plain one stays plain; an encrypted comment
stays encrypted. Whether the comment is encrypted comes from the archive, not
from whether it could be read, so an archive whose comment alone is
encrypted also needs the password to be saved, and a comment that was not
shown before the password was given is read with it and kept. When the
session has no password, Save asks for it with the
platform's password prompt, as Extract does, and saves once it has it; Save
in the close alert waits for the answer. Before anything is written the save
checks that the password opens every encrypted file it keeps, by RAR 5's
check value or by decoding a RAR 1.5 to 4 file against its checksum, and
reads an encrypted comment with it. A wrong password is refused and asked for
again, and nothing is written; a file that
the password does not open while others do has another password or is
damaged, and the save names it and refuses, since one password writes the
whole archive. Deleting that file lets the save go on. The CLI takes the
password from `--ask-password`, which asks before the save whenever the
archive needs one, or from `--password-stdin`; it exits 15 without one and
14 with a wrong one.
Editing is off for an archive whose comment is damaged, or larger than the
128 MiB a comment may hold in memory (or the metadata budget of a background
open), which a save would lose, a locked archive, a
RAR 1.3 archive, which records no CRC32 to check the output against, a
solid archive with files packed with RAR 7 compression, which a save would
pack again, an archive with a file packed with a method ArcForge does not
know, and an archive holding something rars cannot write again,
such as an unknown RAR 5 service header or a link whose target is missing.
Volume sets are read only
([#84](https://github.com/stokaro/arcforge/issues/84)): editing and Save As
are turned off for them.

UnRAR 6.24 tests the archives the RAR editing tests write (`unrar t`) when
`ARCFORGE_UNRAR` names it. It reports an error for every file comment in the
RAR 2.02 fixture, before and after an edit, so for that fixture it only has to
agree with its verdict on the source.

#### ZIP write limits

Open **ZIP Write Limits…** from the Archive menu. **New Archive** has the same
choice for a ZIP on its page Compression, under **Advanced**.
The system dialog shows the three profiles, marks
the active one and offers the other two as its buttons (**Remove Limits**,
**Use Standard**, **Use Large Archives**). Cancel keeps your choice. ArcForge
remembers an explicit change for subsequent ZIP writes. Windows writes the
command, the dialog title and its buttons in sentence case, as the rest of its
menus and dialogs: **ZIP write limits…**, **Remove limits**,
**Use standard** and **Use large archives** (#502).

| Profile | Each entry | Total input | Cumulative reads | Time | Entries |
| --- | ---: | ---: | ---: | ---: | ---: |
| No Limits (default) | Any | Any | Any | None | Any number |
| Standard | 1 GiB | 4 GiB | 8 GiB | 5 minutes | 100,000 |
| Large Archives | 16 GiB | 64 GiB | 160 GiB | 30 minutes | Any number |

No Limits is the default since
[#458](https://github.com/stokaro/arcforge/issues/458). The user started the
write, sees its progress in the status bar and can stop it; Stop leaves the
source as it was and removes the private stage. The stage still keeps the
free-space reserve of its volume, 256 MiB or a twentieth of a volume under
5 GiB, so a write that would fill the disk stops first.

Before #458 the default was Standard, and ArcForge saved a profile only when
the user chose one; Reset Settings removes it. A saved Standard is therefore
always the user's own choice and stays after the upgrade, as does a saved
Large Archives. Without a saved profile ArcForge now starts with No Limits. A
value written by a newer version that this one does not know keeps the
Standard limits until you choose again.

New Archive carries the same profile from the input check through the final
write. If you change the profile during New Archive, it reads the files again.
Add and Replace uses the active profile to plan the changes and shows that
profile in the review. **Save** and **Save As** each use the profile active when
the write starts. If a lower limit blocks a save, the staged edits stay
available for another attempt. The ZIP compatibility choice in New Archive
still determines whether the output may use ZIP64.

When the archive's date or file identity changed after it was opened, ArcForge rereads it before giving up. If its metadata revision (length, central and local headers, footer) is unchanged, the staged edits still apply. Save can retry with the remaining read and time budgets, and a successful retry sets `source_revalidated` in the CLI report. Payload bytes are checked by CRC while the new archive is written, so a payload changed behind unchanged headers still stops the save.

When the contents really changed, Save refuses to overwrite them. The status bar says so and offers **Reopen**. Reopen in that state keeps the staged edits when the metadata revision is unchanged; when the file is gone or its headers changed, it asks before it discards them. A file that cannot be read for another reason (permissions, a sharing violation, a limit) is reported as that error, and the edits stay staged. Revert to Saved does the same in that state.

The CLI never replaces a file unless asked. `--output NEW.zip` requires a new name, `--output PATH --overwrite` replaces that file or creates it when it does not exist, and `--in-place` replaces the opened archive. Prefix a destination whose filename looks like a command-line option with `./`. Text output prints each post-commit warning on its own `Warning:` line. The JSON report includes `publication` (`new_file`, `replace_existing` or `replace_source`), the destination, changed and retained counts, byte length, retained CRC status and `post_commit_warnings`. Every save error carries `outcome`: `unchanged` when nothing was published, or `recoverable` when the verified output was kept beside the target after the final rename failed.

The writer accepts single-disk ZIP and ZIP64 with contiguous local records. It preserves existing local ZIP64 sizes and descriptors, and recomputes the central ZIP64 extra fields, offsets, and end records from the written layout. A copy can become ZIP64 as entries are added or return to classic ZIP once it fits. Retained records must be regular files in a method ArcForge reads, or empty directory records, and use supported, position-independent extra fields; an encrypted file is retained once the archive's password opens it (see [encrypted ZIP archives](#encrypted-zip-archives)). Compressed payloads, descriptors, unchanged local records, central metadata and archive comments retain their original bytes outside the fields required by the edit; a staged archive comment replaces only the end record's comment and its length. A renamed record has a UTF-8 name and EFS flag in both headers, with obsolete Unicode Path extras removed. A rewritten record leaves out zipalign's padding, which would align nothing at its new place; an untouched record keeps its bytes. The rename requires entry comments that already have a compatible representation. Legacy comment bytes requiring conversion or a different valid Unicode Comment interpretation cause an explicit error. Central offsets and the archive footer are rebuilt.

ZIP64 extensible data sectors, unfamiliar retained fields, ambiguous record extents, and totals above the streaming budgets report explicit errors. The CLI edit commands, like the desktop, save with No Limits unless `--zip-write-limits standard` (100,000 entries, 1 GiB per output entry, 4 GiB total uncompressed data, 8 GiB of physical archive reads across the source and validation copy, and a five-minute cooperative deadline) or `--zip-write-limits large-archives` chooses another profile. Edit commands accept `--max-entries`, `--max-entry-bytes`, `--max-total-bytes`, `--max-read-bytes`, and `--time-limit-seconds`; each changes one value of the profile. A RAR or TAR edit honors the same options, with no profile under them. It accepts `--zip-write-limits no-limits`, which asks for no limits, so a script that always passes the default still runs, and refuses `standard` and `large-archives`, whose limits it would not apply; so does a create of another format than ZIP. The desktop's ZIP Write Limits do not cover these writes either. Disk-input scans independently count each visited input against the entry limit. The desktop starts with No Limits and offers Standard and Large Archives as described above.

Every save writes and flushes a private staging archive in the target's directory, reopens it, and verifies the length and CRC of every retained payload. It then rechecks the source identity, observed length/mtime and central-directory fingerprint.

- A new file is published with an atomic exclusive hard link. FAT and exFAT have no hard links: there Linux and Windows rename the staged file to its name without replacing a file, which is as atomic, and macOS, which has no such rename on them, creates an empty placeholder exclusively under the name and renames the staged file over it once the name is checked to still be that placeholder. The name is empty until that rename and complete after it, the file needs no room a second time, and a placeholder a failed rename leaves is removed again. The placeholder is also the way on a Linux volume whose files get their inode numbers from libfuse, such as one of `sshfs` ([#1138](https://github.com/stokaro/arcforge/issues/1138)): it has hard links, but each name of a file has a number of its own there, so the new name could not be told from another file's. The server creates the placeholder only if nothing has the name, so a file that was there is never replaced, whichever computer put it there. Between the check of the placeholder and the rename, one call later, a file that another program puts there would be replaced. On `sshfs` that also holds for the check itself when another computer replaces the placeholder: `sshfs` keeps showing the empty file for a while.
- FAT and exFAT weaken two checks. They record a file's times coarsely (FAT's modification time to two seconds, exFAT's to 10 ms) and keep no change time of their own, so on macOS, where the change time such a volume reports is the modification time (as measured on macOS 27 with `touch -m` after a rewrite), a rewrite in place that keeps the length and puts the old modification time back passes the stamp check of a source or a part; the CRC of every entry read still finds changed content, but a header that was rewritten the same way is not noticed until it is read. The read-back that verifies a written file or part may come from the system's cache rather than the disk, there as on any volume, so it proves what the system will return, not what the medium holds.
- A replacement is published with one atomic rename over the target. The target is never deleted first. Before the commit ArcForge refuses a target that is not a regular file, a symbolic link, a file with more than one hard link, a read-only file or a file owned by another user, and a target whose identity, length or modification time changed after planning. The ownership check runs on Linux and macOS. The replacement keeps the target's permission bits and group, and its extended attributes on Linux and macOS (including POSIX ACLs on Linux and the resource fork and Finder information on macOS). Attributes the system manages (`security.*` and `trusted.*` on Linux, `com.apple.provenance` on macOS) are left to the system. On Windows only the Mark of the Web (`Zone.Identifier` stream) is copied. Attributes or a group that cannot be kept are listed in the warnings. The creation date and macOS ACLs are not copied.
- Every save keeps the "downloaded from the internet" mark (the macOS quarantine attribute or the Windows `Zone.Identifier` stream), so Gatekeeper and SmartScreen still check files extracted later. Save in place keeps the opened file's mark. Save As to a new name, or over another file, carries the source's mark; over another file without a source mark, that file's own mark stays. A save that fails to write the mark is refused before the commit. The exception is a destination file system that cannot store it at all (FAT or exFAT on Windows, a share without extended attributes on macOS): as Explorer does, the archive is saved without the mark and the warnings say so.
- Save on a document opened through a symbolic link replaces the file the link names and keeps the link. The saved document then shows the file's own path.
- The staged archive is flushed with `fsync` before the commit (`F_FULLFSYNC` on macOS, `FlushFileBuffers` on Windows). A macOS file system that refuses `F_FULLFSYNC`, as SMB shares do, is flushed with a plain `fsync`, which still reaches the server. After the commit ArcForge flushes the parent directory on Linux and macOS, so the new name survives a power loss once Save reports success. A failure there is reported as a post-commit warning; the save itself succeeded. Windows offers no directory flush; there the rename's durability depends on the file system journal.

A failure before the commit leaves the target unchanged and removes the staging directory. If the final rename fails, the verified archive stays in the hidden `.arcforge-save-*` directory and the error names its path. A late cancel after the commit reports success. Process termination may leave a staging directory. ArcForge does not lock the source, so these checks narrow the race with other applications but do not exclude it. On Windows the rename relies on the platform's replace semantics. ArcForge itself keeps the source open while a document is open; NTFS allows the replacement, but FAT, exFAT and some network shares refuse to replace an open file, so Save there ends with the verified output kept as above. Use Save As to a new name on those volumes. A network file system may report an error for a rename that took effect; ArcForge then checks the name and reports success when it holds the verified archive.

The [interruption tests](verification/interrupted-writes.md) show which files survive a stopped writer, when recovery offers a ZIP and how a retry handles a partial extraction.

Save As is not offered after a real content change: the staged edits refer to bytes that may no longer exist. The headless `create` command writes new ZIP and ZIP64 archives.

The [independent ZIP verifier](../scripts/verify_zip_creation.py) runs a
65,536-entry source through Save As and in-place CLI editing across the
count boundary. It checks payloads and retained comments and timestamp
extras with Python's ZIP reader. Its optional large-entry run writes both
sides of the 4 GiB boundary, then verifies a ZIP64 Save As and an in-place
replacement with a different payload by streaming SHA-256.

### Add and update from disk

Use **Add Files…** (Command-D on macOS, Ctrl+D on Windows and Linux) or
**Add Folder…** to pick native paths. The selected archive folder is the
destination. With no folder selected, the destination is the open folder.
Dropping items into an editable archive targets the open folder. For one
recognized archive, choose **Add to Archive** to review it as a single file.

**Update from Disk** provides the same modes as the CLI. Update adds new
files and replaces older copies. Freshen updates only files already in the
archive. Update Folder and Freshen Folder keep the disk folder's name
inside the selected archive folder. Synchronize takes one disk folder and
compares its contents with the displayed archive scope. A native confirmation
shows the plan, including additions, replacements, retained items, removals,
and skips with their reasons. On macOS the AppKit sheet has a scrollable list.
Windows and Linux use paged system dialogs. The archive list stays visible
behind the dialog.
A single Undo or Redo covers the entire accepted plan.
[Windows, GNOME, and Plasma replays](../screenshots/native-update-from-disk/README.md)

The review has no filesystem write side effects. A replacement with
unsupported ZIP flags is refused during review. Save verifies the selected
files on disk again and publishes only after validating the new archive.
On Windows, Create and Save hold each disk input against concurrent writes
while streaming it. Close any application holding a conflicting write
handle and retry. A conflict leaves existing archives and staged edits intact.
Save to include the new disk payloads in preview or extraction. While a
folder or archive contains pending disk payloads, its Inspector shows
**After Save** for the compressed size. The affected file and folder rows
show dashes in **Packed** and **Ratio** until the save succeeds.

### Portable cleanup

Choose **Portable Cleanup…** in the Archive menu, or in the archive's
background menu on Windows and Linux. The system dialog lists the entries
proposed for removal, the metadata in them, and the reasons for keeping
unverified candidates. **Stage Removals** is one undoable edit. Undo removes
the approved content checks and Redo restores them for the same source
version. Save and Save As check the approved entry bytes again before
publication. A changed source requires another review even when the ZIP
headers still match.

The cleanup checks the contents of `.DS_Store` and AppleDouble `._` entries.
Finder databases need valid allocator and B-tree evidence. AppleDouble needs
a matching retained document or folder and a verified metadata-only record
table. The review identifies resource forks and other AppleDouble fields.
An explicit `__MACOSX` directory record is removed only if a verified removal
leaves it empty. Ambiguous names, overlapping records, malformed metadata,
unpaired sidecars, and candidates over 4 MiB stay in the archive. Filename
interpretation and the raw spelling of retained entries stay independent of
cleanup.

```sh
afc cleanup original.zip --dry-run --json
afc cleanup original.zip --output portable.zip --expect-plan "$plan_id"
afc cleanup original.zip --in-place --expect-plan "$plan_id"
```

Use `data.id` from the reviewed plan. A changed plan requires a new preview.
The ID binds the inspected payloads and the ZIP metadata revision. Save
rechecks the approved payloads before publication. A changed source requires
a new review. Run without `--json` to see the plan and effects as text.

The AppleDouble metadata layout is specified in [RFC 1740](https://www.rfc-editor.org/rfc/rfc1740).
Apple documents the [Finder's matching sidecar convention](https://developer.apple.com/library/archive/documentation/MacOSX/Conceptual/BPFileSystem/Articles/FilesAndFinder.html).
The Finder database checks follow the documented [allocator and B-tree layout](https://metacpan.org/release/WIML/Mac-Finder-DSStore-1.00/view/DSStoreFormat.pod#B-Tree).

### Explicit UTF-8 filename conversion

Choose **Convert Filenames to UTF-8…**, select the whole document or selected entries/folders, and review names, original comment bytes, decoded comments, original/proposed EFS flags and removed Unicode extras. Legacy entry comments need a separate explicit comment encoding; invalid/conflicting comment declarations need explicit raw-comment recovery. Filename fallback never silently supplies the comment codec.

Confirming the preview stages one undoable representation change. A CP850 name may look identical before and after while its ZIP bytes change; that is a real dirty edit. Undo/Redo retains original entry IDs and unrelated edits. Resetting the reading policy does not discard a staged converted name/comment. Save and Save As use the same verified transaction; Save As uses the native system panel. No-op already-consistent UTF-8 selections create no history item; the CLI refuses a save with no changes.

```sh
afc names preview legacy.zip --filename-encoding cp850 --json
afc names convert legacy.zip --filename-encoding cp850 \
  --comment-encoding cp850 --dry-run --json
afc names convert legacy.zip --filename-encoding cp850 \
  --comment-encoding cp850 --metadata-revision REVISION --output utf8-copy.zip --json
afc names convert legacy.zip --filename-encoding cp850 \
  --comment-encoding cp850 --metadata-revision REVISION --in-place --json
afc names convert mixed.zip --entry 3 --entry-encoding 3=cp866 \
  --comment-encoding cp866 --metadata-revision REVISION --output selected-copy.zip --json
```

The dry run returns every affected name/comment/flag/extra effect and creates no output. Selected conversion requires a metadata revision. All commands can explicitly load `--filename-profile FILE`; they never read GUI history implicitly. Unresolved headless placement errors include affected IDs, revision and concrete fallback/recovery/representation options, with no stdin prompt or destination creation.

Preflight requires resolved selected names, strict comment decoding, ZIP byte-length limits and portable collision checks. Conversion sets UTF-8 names and EFS in both local and central headers, writes a consistent UTF-8 entry comment, and removes the now-replaced `0x7075`/`0x6375` fields from both headers. Unicode Comment validation independently checks version 1, original-comment CRC32 and strict UTF-8; conflicting/invalid declarations require explicit recovery. Undefined `0x0008` is not an encoding authority and remains an unsupported write field.

Entries outside the conversion set retain original names, flags, supported extra fields, comments, compressed data and descriptors, including unresolved names. EOCD archive-comment bytes remain independent and unchanged. When a conversion would stage a change, the preview uses the same output metadata checks as Save for retained and copied records, including records outside the selection. It reports unsupported stream capabilities and identifies unverified ZIP fields in each header of the blocking record. A removed entry is only subject to those checks if a staged copy still uses it. Save checks the source layout and verifies payloads before publication. The shared serializer keeps the original name and comment bytes unless an explicit edit requests a new representation. [#250](https://github.com/stokaro/arcforge/issues/250)

A regular file with a staged disk replacement can be converted even when ArcForge cannot decode its original compression method. Save writes and verifies the reviewed file from disk. A staged copy of the original still requires a supported original codec. [#251](https://github.com/stokaro/arcforge/issues/251)

Classic-ZIP, encryption, method, extra-field and size limits are the same as Save As. Unsupported combinations fail explicitly instead of repacking or changing encryption. Preview cancellation, source changes and save failure preserve the source and existing staged edits.



## Extraction

`extract_archive` and `extract_archive_with` are shared by the GUI and CLI. It supports files in the [methods ArcForge reads](#methods), encrypted ones with their password, empty directory records and symbolic links in the currently supported single-disk ZIP/ZIP64 layout. The source remains read-only. All entries are selected by default; repeated CLI `--entry ID` values select explicit ordinals, and a selected directory includes its interpreted descendants. The core deduplicates overlapping selections by ID; duplicate explicit CLI `--entry` options are rejected as usage errors. Archive-relative paths are preserved. The desktop expands synthetic outline folders on the worker, including their real descendant IDs.

When extracting many files to a new folder, ArcForge can start inflating
some ZIP entries on a second thread while it writes earlier files.
[Read-ahead](architecture.md#zip-extraction-read-ahead) preserves the
order of conflict decisions and the same checks on each file. It does
not apply to encrypted entries or to extraction into an existing folder.

### Preflight and destination

In the desktop, Extract All/Selected opens a native folder panel to choose a folder. The extraction sheet then shows the scope, the chosen folder and where the items go: **Directly in** that folder, or **In a new folder** inside it. The sheet proposes Directly in when everything to extract is inside one top-level item, as Archive Utility does, and a new folder when there are several. With **Leave out the archive's folders**, a single folder's files would land loose, so only a single file is proposed Directly in. Changing the scope, the selection or that option proposes again until the user picks a placement; choosing another folder keeps the user's choice. Changing the folder preserves an unchanged default name; a new folder name accepts exactly one child component. Cancelling either panel starts no extraction.

For Directly in, the sheet offers **If a file exists** (Ask, Replace, Replace if newer, Keep both, Skip) and **If a folder exists** (Merge, Ask, Keep both, Skip). Ask is the core's Stop: when the extraction stops at existing items, the sheet checks the folder again and lists every item that needs a choice, with what is there now, a choice per row and Apply to all buttons. A row offers only choices that can resolve it: a folder in the way of a file, a file in the way of a folder, and the source archive can only be skipped or kept with a new name. An item whose name the folder cannot hold is in the same list, with its new name as the choice that is set, so Extract writes it under that name unless the user picks Skip ([names](#names-the-destination-cannot-use)). This list also opens for a new folder. Extract stays unavailable until every row has a choice, and nothing is written before that. If another item appears in the meantime, the extraction stops again and the list shows only the new items; the earlier choices are kept. Back returns to the options and drops the choices, because changed options can change the outputs. Cancel, Escape and the close button end the list without writing. Extract in the list waits while another task of the window runs, such as a save, and never cancels it; if an edit, Undo or another filename interpretation changed the archive meanwhile, the sheet returns to the options. **Leave out the archive's folders** and **Leave out empty folders** set the layout options. In a new folder, the flat layout adds **If names repeat** (Ask, Keep both, Skip the later file) for two files with the same name. The sheet remembers these options while ArcForge runs, except Replace and Replace if newer: they apply to the extraction they were chosen for, and the next one starts at Ask, so a later extraction into another folder never replaces files without a list.

On macOS, **Settings → Extracting → Open Extract with all options**
expands the next extraction sheet. The default is the short sheet.
Changing this preference leaves a sheet already in use as it is, including
when you return from choosing another destination.

The short sheet on macOS shows **Scope** when the archive has a
selection. A named extraction preset starts with the entire archive.
Switch to **Selected** to limit this run to the highlighted items.
ArcForge suggests the placement again unless the preset or the user
has chosen one. Editing the suggested folder name counts as choosing
**In a New Folder**. An invalid name continues to block extraction
after a scope change. The short sheet shows the effective file policy for
direct placement and any actions after extraction. Canceling keeps
the selection and leaves the preset unchanged.

On macOS, if the layout would leave out every selected folder and
there are no files, the sheet explains which option to change and
disables extraction and path review. A file with zero bytes still counts.
When the sheet cannot tell from its summary, the worker checks the final
plan after resolving metadata and before creating the destination folder.

In the extraction options, **If a file exists**, **If a folder exists**, and
**If names repeat** open system menus on macOS and Windows. The menu marks the
current choice, and keyboard focus returns to its control after a selection or
Escape. The menu changes the extraction options before any files are written.
The macOS and Windows conflict lists show **Choose an action** in each
unresolved row and in its action menu. Choosing an action updates both labels
and the count, for example **1 of 2 chosen**. On Linux, **Choose…** opens a
workspace popup because the current Linux window lacks a system menu presenter.

While ArcForge writes an extraction, **Continue in Background** closes the
progress sheet so you can use the window again. Activity shows the same job's
progress, **Stop**, and its final report. If another file needs a choice,
select the waiting job in Activity and choose **Review…**. ArcForge uses the
original archive and destination even if the window shows a different archive.
On the Mac, the progress sheet shows a measured speed after one second
of writing. An estimate needs a known total and five seconds of steady
progress outside a solid stream. If the archive hides its filenames,
progress still shows counts and bytes. For a nested archive opened through
an encrypted entry, Activity identifies the enclosing file and the sheet
hides the proposed folder name. Otherwise a waiting extraction in Activity
shows its destination so you can distinguish jobs with similar names.
**Back** returns the question to Activity. If the extraction needs a password
before it writes, open its question the same way. Cancel leaves it waiting.
A correct password resumes the same operation. The password stays in the
original archive session. Some formats check a password during decoding. If
7z asks for a password here, ArcForge checks a member or compression block
before it resumes writing. That check needs a recorded checksum.
On Mac, Review can try the Keychain password for the original 7z file.
If that password fails, enter another one or cancel to keep the job
waiting. Remember starts unchecked in Activity. Only checking it and
verifying the new password can replace the saved one. A locked Keychain
still allows one-time entry. Nested archives, sets of volumes and formats
that cannot verify the password at this stage use session passwords only.
If an extraction has already created output, its report lists what was retained.
Closing the workspace or quitting stops its running jobs and waits for them
to finish.

With `--output`, select a **new directory under an existing parent**. The output itself must not exist: an existing file, directory, symlink, or other object causes failure rather than merge, rename, overwrite, or reuse. The CLI retains native OS bytes for both archive and `--output` paths. Display text is never reopened as a filesystem path.

Before creating output, validate the complete selected set. A name in an encoding that the archive does not say [does not stop the extraction](#names-in-an-unknown-encoding). The fallback, explicit representation, raw-recovery and optional metadata-revision rules apply. Source and selected local structural preflight complete before creating the output root. Reject directory records with data. An entry that ArcForge does not create, such as a device, or a type that is not known, is [left out](#entries-that-are-left-out) and does not stop the others.

Nothing is written outside of the output. A path is brought below it as GNU tar does ([#1115](https://github.com/stokaro/arcforge/issues/1115)):

- A leading `/`, a drive with a slash (`C:/`) and the start of a UNC path are left out: `/etc/hosts` is written as `etc/hosts`, and `C:/Users/a.txt` as `Users/a.txt`. `a:b.txt` is an ordinary name on Linux and macOS, and `a_b.txt` on Windows.
- Doubled slashes and `.` components are left out: `d//a.txt` and `d/./a.txt` are `d/a.txt`.
- `..` takes away the folder before it: `d/../a.txt` is `a.txt`. The names alone decide, and no link is followed.

The report counts these paths in `relative_paths`, the text output has a line with the count, and the desktop shows it in the result. A second entry with the same path gets a number, as below.

A path with a `..` that leads out of the output is refused for itself. The entry is in `skipped` with the reason `unsafe_path`, a warning names it, the others are extracted, and `afc extract` ends with exit code 11. The same goes for a path that is longer or deeper than the [limits](#default-extraction-limits), and for a file without a name. No option accepts such a path.

The folder that an archive was made in, `./`, is the output itself and no entry of its own.

#### Names the destination cannot use

A path that stays inside the output can still have a name that the destination cannot hold, or one that another entry has already. Which names those are depends on the destination, not only on the system (#990). A component has at most 255 bytes on Linux and 255 UTF-16 units on macOS and Windows; HFS+ counts the units of the decomposed name, and a volume that macOS mounts from a network gets the limit in bytes, because the server may have it. Names that differ only in case or in the composition of accents count as one name, unless the disk is known to keep them apart: on a case-sensitive APFS or HFS+ disk only the composition is ignored, and on ext4, Btrfs, XFS, F2FS, bcachefs, tmpfs and overlayfs only equal names are one, except in a folder marked for case folding. When the output is an existing folder, a folder in it can be on another volume or marked for case folding. The strictest of those rules then apply to the whole extraction, so that two entries never meet in one file. Windows also rejects backslashes, controls, alternate-stream syntax, reserved characters and device names, and trailing dots/spaces. macOS and Linux can hold such names, so there `What's new?.txt`, `aux.c` or `Icon` with a carriage return is written as it is (#988). Creating an archive and adding files follow the same rule for names on disk, and so do moving, copying, dragging out and the archive folders of the file manager. A name typed in ArcForge must fit every system. Linux cannot write `What's new?.txt` to a FAT or exFAT volume and drops the last period of `end.` there. On such a volume an extraction gives these entries new names, as Windows does. macOS maps such names on these volumes.

Such a name does not stop the extraction, and nothing is asked. The entry gets another name (#1059):

- Each character that the destination does not allow becomes `_`: `What's new?.txt` is `What's new_.txt` on Windows. A zero byte becomes `_` on every system. So does the first character of a name that ArcForge keeps for the folders in which it prepares files (`.arcforge-extract-`, `.arcforge-folder-`, `.arcforge-link-` or `.arcforge-spool-` and 32 lowercase hexadecimal digits, also with `.part`), because a later run removes such a folder as one that a crash left. The name `._.` becomes `.__`, because macOS keeps a folder's own metadata there. There a dot or a space at the end of a name becomes `_` too, and a device name gets one before its extension, `aux_.c`. APFS refuses a character that the system's version of Unicode does not have. ArcForge asks the temporary folder about a rare character, with an empty folder of that name, so that a dry run gives the same answer and writes nothing in the destination.
- A name that is too long is shortened before its extension.
- When a name is taken, the entry gets ` (1)`, ` (2)` and so on before the extension, on every system, until the name is free. Taken means that another entry has the name or that something with it is on the disk, also when it appears during the extraction. The number goes on from one that the name has: `a_ (1).txt` becomes `a_ (2).txt`.
- FAT and NTFS can find an item by a second, short name: `LongFileName.txt` is also `LONGFI~1.TXT`. An entry named `LONGFI~1.TXT` gets a number when that is the short name of another item, whether the item was there or this extraction made it. A folder is not merged into the other one either.
- Two folders that are one folder for the disk become one. Their files are numbered only where they meet.
- A `._` file that is kept as a file follows the new name of the file it describes.

An entry whose own name fits keeps it, wherever it is in the archive. One case is different: a whole TAR that goes into a new folder is written while it is read ([TAR](tar.md#extract-all-into-a-new-folder)), and what comes later in it is not known. There the names are given in the order of the archive. The first entry that wants a name gets it, and a later one gets a number, also when the name is its own. `--dry-run` uses the same rule for the same extraction, so its names are the names on the disk, except where the disk changes in between. It cannot know the short names that a FAT or NTFS disk gives to the new files, so an entry that has one of them gets its number only in the extraction, and the report has it.

An entry under a new name never replaces an item and is never merged into one. `--if-exists replace` and `--folders merge` are choices about the archive's own names, so a new name that exists gets the next number. `--if-exists skip` leaves a file out instead, and `--folders skip` a folder with all that is in it. `--choice` takes the new path, as `--dry-run` lists it, and `skip` leaves that entry out. Where the first number is taken on the disk, the path with that number is accepted too.

`changed_names` in the report and in `--dry-run` lists each new name with the path in the archive, the new path and the reason (`not_allowed`, `too_long`, `taken`, `same_folder` or `goes_with`). The text output has a line for each. In the desktop the result says how many names are new, and [Activity](#activity) lists them. A link in the archive that led to a renamed file, or into a renamed folder, is written with the target it has in the archive, and a warning names both.

`--names stop` (`NameChoice::Stop` in the core) is for scripts that need the names of the archive or nothing. The extraction then fails with `unsafe_entry_path`, `path_collision` or `filename_encoding_required` before it writes anything, also for a path that would have to be brought below the output. A TAR is therefore read once for its names first. Only a name that the disk takes during the extraction stops it later, with `output_conflicts`, and the report lists what is there.

Every other way out of an archive uses the same rule: dragging out, Open, Open With, Export as EML and the names that save panels propose. The [archive folders](automation.md#read-an-archive-as-a-folder-on-windows) of the file managers show the same `_` names, but there two folders that differ only in case are two folders, the second one with a number. A name that goes only into another archive stays as it is if the new format can store it. Conversion therefore keeps every name, and only the second of two equal paths gets a number. Copy and Move to another window go over the disk. ArcForge remembers the names it changed on the way and stores the original ones in the other archive.

One product decision (#494, #553) concerns the AppleDouble files that macOS writes into archives: `._name` beside `name`, `__MACOSX/folder/._name` for `folder/name`, and `._.` for the folder it is in. In every format, those that hold only macOS metadata and describe exactly one item follow a setting, **Archive > macOS Metadata in Archives…** in the desktop and `extract --apple-double apply|keep|skip` in the CLI ([macOS metadata in archives](apple-double.md)). **Apply to Files** (`apply`, macOS only and the default there) sets them as the extended attributes, Finder info and resource fork of the file or folder the extraction writes; **Leave Out** (`skip`, the default on Windows and Linux) neither applies nor writes them. With either, they are not outputs, and the trailing dot of `._.` is therefore not refused; its folder part still passes this policy, and a `__MACOSX` folder that held only such files is not created. **Keep as ._ Files** (`keep`, every system) makes each member an ordinary output written with its exact bytes, under this policy, the conflict choices and the placement like any other file; `._.` is then refused on every system, because macOS keeps a folder's own metadata there, and is reported as not written (`trailing_dot`) instead of stopping the extraction. With **Ask**, the desktop asks for one of these [once for each extraction](apple-double.md#ask). Each choice keeps the rule above, because the review and the report name every member and what happened to it: applied, kept as a file or left out, with the reason. Any other name follows the rules above. A member counts as metadata only when it passes the test [portable cleanup](#portable-cleanup) uses, with no data fork, unknown record, overlap or unclaimed bytes; anything else named `._…`, and any member that is ambiguous, has no item or cannot be read, is an ordinary file whatever the setting, so a `._.` that holds more than metadata is written as `.__`.

### Existing folders and conflicts

On Mac, use **Choose Another Folder…** if the selected folder disappears,
cannot be opened or has too little space before writing begins. You can
also return to the panel if ArcForge cannot create the requested folder
because the parent became read-only. Canceling the panel returns to the
draft. The selected items, folder name, layout and form choices stay in
place. Review conflicts again for the new destination. If writing has
already started, inspect the report for the files that remain.

On macOS, editions with Automation offer **More Options > Filters…**
for a single extraction.
Use a saved filter or enter name patterns in Include and Exclude.
For example, include `*.png` and exclude `First light.png`. The preview
uses only the chosen scope. Selecting a folder and one of its members
includes the member once. Apply keeps the matching records for this
extraction. Cancel returns to the previous rules. Neither changes a
saved filter, a preset or the selection in the archive window.

The short form also reports the number of matches. **Edit Filters…**
and **Remove Filter** remain available there. When nothing matches,
extraction and path review stay disabled. Removing the filter returns to the same
scope. Changing scope checks the rules again before either action is
available. A folder that matches includes its descendants. When a rule
needs a value the archive lacks, both the preview and the final report
give the number of records left out for that reason.

Choose **After Extraction…** under More Options to show the results in
Finder or request a notification. Apply keeps the choices in the short
form. A selection or filter keeps the original archive in place. Review
[actions after extraction](post-actions.md#in-the-window) for preset
programs, Finder selection limits and retries.

On macOS, **Show All…** in either extraction form checks the selected
destination without writing the files. **Review Extraction Paths** lists
the root, each relative path, the proposed action and the archive entry
number where there is one. It includes implicit folders, names under a
renamed folder, skipped entries and macOS metadata. Long lists have 128
rows per page. **Review Conflicts…** opens the undecided items. After
choosing their actions, use **Review Outputs…** to see the revised names
before extracting. When flattening folders or renaming files changes
the requested path, the review shows the original archive path beside
the proposed output. A later collision can bring this review back.

For large selections, the Mac sheet shows how many entries it has
checked so far. Cancel Extraction during this check returns to the
draft without writing files. During extraction a percentage appears
only when the app knows the total number of bytes to write.

For an existing file the Mac review shows the size and date on disk and
the incoming details when available. If another app changes a file after
you chose **Replace**, the next review asks about that file again. The
other choices remain in place. A proposed **Create** or **Skip** cannot
silently become a replacement. If the change is detected while writing
a temporary copy, extraction stops before replacing the changed file.

**Back** returns to the destination form and discards the preview. In a
review opened from Activity, **Back** leaves the job waiting there and
**Cancel** stops it. The extractor checks the destination again when it
writes. A proposed name does not reserve a place in the folder.

`extract --into DIR` writes into an existing folder (`Placement::ExistingDirectory` in the core). The folder must exist; a link to it is accepted because the user chose it, but nothing below it is followed. `--output` keeps the new-directory contract above.

Each output path that already exists gets one action. Files take `--if-exists`: `stop` (the default), `skip`, `replace`, `keep-both` or `keep-newer`. Folders take `--folders`: `merge` (the default), `skip`, `keep-both` or `stop`. `--choice PATH=ACTION` sets the action for one output path, as `--dry-run` lists it, and overrides both; a path that is not an output of this extraction, or an action that does not fit a file or folder, is an error. Before writing anything, the extraction checks every output against the folder. If any output is blocked, it stops with `output_conflicts`, which names the first ten paths, and writes nothing. `--dry-run` (`preview_extraction` in the core) shows the same check without writing: each existing path, what is there and the action it gets, the number of new files and folders, and the blocked count. A blocked path names its reason: `exists` when the choice is Stop and the item could be merged or replaced, `folder_in_the_way` for a folder where a file goes, `not_a_folder` for a file, link or special file where a folder goes, and `source_archive` for the archive being extracted. The reason is the same whether the choice was Stop or one that cannot resolve the item.

- **Merge** writes into an existing folder and keeps everything else in it. A link, junction or file where a folder should be is blocked; it is never entered.
- **Replace** writes and flushes a complete CRC-checked copy on the same filesystem, then renames it over the old name. On Unix the copy is inside an owner-only `.arcforge-extract-*` directory, or on a [volume that keeps no owners](#volumes-without-owners-and-permissions) in a hidden `.arcforge-extract-*.part` file beside the old one. macOS clears inherited ACL grants on that staging directory. On Windows ArcForge opens the temporary file with exclusive write and delete access and renames it by its handle. A pre-publication failure or cancellation retains the old destination; the report marks the entry as `replacing` and names any temporary output whose cleanup could not be confirmed. When the volume keeps owners and no protected folder for the stage exists on the destination's mount, review blocks the item with `stage_unavailable` until it gets Skip or Keep Both, and extraction does not start while it is blocked ([staging](#restoring-extraction-metadata)). If the folder changes after review so that no stage can be made, extraction stops there with that reason and the old item stays. A link is replaced itself, never followed, so its target is not touched. A folder is never replaced by a file, and the archive being extracted is never replaced: an existing file that is the source archive, under its own name or another hard link, is blocked with the reason `source_archive`. The same is true of the other volumes of its set, of files beside it that it needs, and of the archives that it is inside. The new file uses the normal output mode or the selected metadata restoration policy. The replaced file's ownership, extended attributes and other hard links stay with the old file.
- **Keep both** writes under the next free name in the platform file manager's style: `report 2.txt` on macOS, `report (2).txt` elsewhere. For a folder, everything inside it goes into the renamed folder. The name is taken with an exclusive create, so a name that appears in the meantime is skipped.
- **Keep newer** replaces a file only when the archive's modification time is later than the file's. An NTFS or extended-timestamp field gives UTC; an extended timestamp with the high bit set is not used, because writers disagree on whether it is signed. Times are compared with two seconds of tolerance, since MS-DOS times have that precision. With only an MS-DOS time, the archive's time zone is unknown, so the archive copy counts as newer only when it is newer in every zone from UTC-12 to UTC+14 and as older only when it is older in every zone. Anything in between, a missing time or a link is skipped with `time_unknown`, never replaced.
- **Skip** leaves the existing item alone; a skipped folder skips everything inside it.

The extraction decides again for every path while it writes, because the folder can change after the check. A path that appears in the meantime gets its action; with `stop` the extraction fails with `output_conflicts` and the racing file is left as it is. A replacement is decided once more after its copy is complete and just before the rename, so a file that became newer during the copy is kept under `keep-newer` and the unused copy is removed. ArcForge checks the temporary name against the open, verified copy before renaming it and checks the result again before reporting success. A change detected before renaming stops publication. If it cannot confirm the result after a successful rename, the report leaves that output unconfirmed. On Unix, ArcForge removes a staging directory by name, so it keeps one only in a parent that is owned by the current user, or by root with the sticky bit, and whose access policy excludes other users from changing its entries. Cleanup uses local filesystem permission evidence. The report names a staging folder, by its absolute path, only when its removal fails or cannot be confirmed. Removal by name relies on that access policy and does not lock the namespace against another process running under the same account.

On Windows the download mark is written through the file's path, which passes existing folders when extracting into one. The path is checked to name the file just created before the mark is written, and a mismatch fails with `destination_changed`. A concurrent junction swap between that check and the stream write remains outside the check. Replacement publication itself uses the held file and parent directory handles.

`--flat` writes every file directly into the destination without the archive's folders. The second of two files with one name gets a [new name](#names-the-destination-cannot-use), such as `a (1).txt`. With `--if-exists skip` only the first is written. `--skip-empty-folders` leaves out folders that would contain no file. Entries the layout leaves out are listed in `skipped` with the reason `layout` or `duplicate`. A plan also reports `single_top_level`, the only top-level output when there is one, so a host can extract an archive with one top-level folder without wrapping it in another.

### Links

A symbolic link is created as a link when its target stays inside the destination. The target is taken as the archive records it, with `\` read as `/` for a link made on Windows, and resolved from the folder that holds the link; in a `--flat` extraction that is the destination itself. It may begin with `..` up to the link's depth and then name folders and files; a `..` after a name is refused, because an earlier link of the same extraction could make the name lead elsewhere. An absolute target, a drive or UNC path, or one that leads out of the destination is never created, followed or written as a file: the entry is listed in `skipped` with `link_target_outside` and a warning names the link and its target. An absolute target is different where the top folder of the archive is the top of a file system: in a DEB, an RPM, a CPIO with an `init`, and in SquashFS, CramFS, ext2, ext3, ext4, XFS and NTFS volumes ([#1117](https://github.com/stokaro/arcforge/issues/1117)). There a link in `usr/sbin` to `/usr/lib/a` is written as `../lib/a`, which leads to the same place below the destination, whether or not it is there. The rules above are checked on the new target. A `..` in it, a network path of Windows and a drive are refused as before. The same goes for a target in a folder that the layout leaves out. The report has the number of these links in `relative_links`, the text output has a line for it, and the desktop shows it in the result. A target that is not text, has a control character, or exceeds the path limits is skipped, and on Windows so is one that starts with a drive letter as in `C:name` or has a name that Windows does not allow; it is listed with `link_target_unsupported`. A RAR or ZIP link whose target is stored as its data has that target read and checked against the entry's CRC first; the bytes are not counted as written.

Links, and the hard links and file copies of files the extraction writes, are made after every other file and folder has been written, or, with `--preserve-metadata`, after the other files of the folder that holds them and just before that folder's time is set. Nothing is written through a link: the plan refuses any entry whose path runs below a link, in any case or Unicode form, every folder is opened without following links, and every output is created under a new name or renamed over the old one, never opened through an existing name. An existing item at a link's path gets the file choices: Replace renames the new link over the old name (never following an old link), Keep both creates it under the next free name, Skip leaves the old item.

On Windows a symbolic link needs Developer Mode or the Create symbolic links privilege. When the system refuses one, the entry is listed in `skipped` with `link_not_created` and a warning gives the reason; nothing is written in its place. A link becomes a folder link when its target is a folder of the extraction or, failing that, of the archive, or a folder above the link (`..`); when the target is in neither, the link's recorded kind decides, and a file link is the default. Windows does not rename a folder link over a file, or anything over a folder link, so Replace there leaves the old item and reports the link as not created. A junction becomes a folder link on every system, under the same rules, so a junction to an absolute path is refused.

A hard link or a RAR file copy whose file is written by the same extraction is made after that file. A hard link becomes a hard link to it when the file system allows, and otherwise a copy of the file's verified bytes, with a warning. A file copy is always a separate file with the file's bytes. When the file it names is not part of the extraction, the first entry that names it is decoded from the archive under its own name and the others are made from that file, so its data is decoded once. That entry is read where the file is in the archive, so a solid archive or a compressed TAR is still read in one pass; a hard link written from the archive says so in a warning. An entry with nothing to create is listed in `skipped`: a device, FIFO or socket with `special_file`, an entry of a type with no file, such as a TAR member type ArcForge does not read, with `unknown_type`, and a hard link that names no file in the archive with `link_unresolved`. In an archive whose later entries replace earlier ones, as `tar -r` appends them, an earlier entry with the same path as a later selected one is skipped with `superseded`. Hard links and copies count in `files_written` when written as files and in `links_created` when linked; symbolic links count in `links_created`.

### Streaming and placement

Open the explicitly chosen parent as a capability. Create the output root exclusively, then traverse/create individual directories through `cap-std`/`cap-fs-ext` directory handles with no-follow opens. Create regular files exclusively; never truncate an existing leaf or follow a pre-existing hardlink to replace its data.
#### Names in an unknown encoding

Old ZIP and TAR archives do not say how their names are encoded. An extraction
never stops because of that and asks nothing
([#1156](https://github.com/stokaro/arcforge/issues/1156)):

- Files get the names that the list shows. The report says how many names were
  guessed and which encoding ArcForge used. The CLI lists the first ten names,
  and `guessed_names` in JSON has them all. Activity lists up to 500 names
  unless the archive hides its filenames. To change the encoding, use **Choose Encoding…** in the
  result or **Filename Encoding…**, or extract again with `--filename-encoding`.
- A name with bytes that no guess fits is taken as the list shows it, for example
  `caf\xe9.txt`.
- A ZIP has the name of an entry twice. When the two differ, files get the one of
  the central directory, which the list shows and unzip and 7-Zip use as well. The
  report counts such entries apart, with `two_names` in JSON, because an archive
  can be made to show different names to different programs. The checksum of the
  central directory has to fit the data. **Filename Encoding…** and `--entry-name`
  choose the other name.
- On Linux a file name is bytes. There a TAR, and a ZIP that was made on Unix,
  give back the bytes that they have when no encoding was chosen, as tar and unzip
  do. Nothing is guessed then. In the report such a byte appears as a character
  from U+EF80 to U+EFFF.
- 7-Zip and RAR have their own ways to store such bytes in a 7z, a WIM and a RAR:
  `E9` as U+EFE9, or as U+E0E9 after U+FFFE. On Linux ArcForge gives the bytes
  back, too.

With `--names stop` an extraction stops at such a name, with exit code 4, before
it writes anything. Convert, editing and Open With still ask for the encoding,
because a new archive would have the guess as a fact.

#### Times and permissions of what is extracted

An extraction gives files and folders what tar, unzip, 7-Zip, bsdtar, RAR and the Finder give them ([#1159](https://github.com/stokaro/arcforge/issues/1159)). This is so for the app, its services, `afc` and files that are dragged out of the window.

- **Permissions on macOS and Linux** are those of the archive, less the umask, so scripts and programs can be run. Set-user-ID, set-group-ID and sticky bits are never set. Where the archive has no permissions, as one from Windows, and for folders that it only names in paths, they are those of any new file or folder: usually 0644 and 0755.
- **A folder without the right to write**, such as 0555, gets its permissions after everything in it.
- **Times** are the modification times of the archive in whole seconds, for files and, on macOS and Linux, for folders the extraction makes. [Restoring times](#restoring-times) has the rules. Every program that ArcForge was compared with does this without being asked, and a file with the time of the extraction looks newer than it is to backups, `make` and Keep Newer. It is done quietly: a time that the disk cannot store stops nothing and is not reported.
- **A new archive**, a copy by Save As, a conversion, the parts of a set and an exported file or list have the permissions of any new file, also when they are encrypted. Until it is complete such a file is in a folder that only its owner can open. Save in place keeps the permissions that the archive has.
- **On Windows** the folder gives the permissions, and folders keep the time of the extraction.
- **What exists** keeps its permissions and its time if it is merged into. A file that replaces another gets those of the archive, as a new one does.

Nobody can read a file, while it is written, who cannot read it afterwards. It is made with the permissions of the archive from the start, or in a private folder that only its owner can open, and gets its access with its name.

`--private` gives only you access: files get 0600 and folders 0700, whatever the archive and the umask say. That was the rule before. `umask 077` has the same effect for the app and `afc` and leaves the right to run a script.

`--preserve-metadata`, or **Extract with Metadata** in the app, goes further: it sets the exact permission bits, whatever the umask is, reads times and permissions back, counts them, and names what the disk did not store.

The core rejects `preserve_metadata` with `OutputAccess::Private` or
`new_times` before it writes anything. On macOS, a new folder that inherits
an ACL keeps its permissions private until ArcForge installs that ACL.
If installation fails, extraction stops before writing any children.

A copy for another app or for the preview stays private, with 0600, in the [private folder of the session](#open-a-file-with-another-application).

#### Restoring extraction metadata

In the desktop extraction options, **Continue…** opens a system dialog with **Extract** and **Review Metadata…**. Extract gives files and folders their [usual times and permissions](#times-and-permissions-of-what-is-extracted). Review Metadata checks the destination and shows the planned modification time and permission actions by output path. Resolve any conflicts first. The review shows the new path for Keep Both and leaves merged or skipped entries out of the metadata list. Choose **Extract with Metadata** to start, or **Cancel** to return to the options. The archive list remains visible under both system dialogs. The AppKit sheet scrolls through the plan, and Windows and Linux dialogs paginate larger plans. The extraction result counts restored times and permission settings.

The CLI's `--preserve-metadata` option restores file modification times with an explicit UTC value (whole seconds from an extended or NTFS timestamp). macOS, Windows, and Linux also restore such times for explicit directories. A ZIP entry with only an MS-DOS date, as Java, Python and PHP write it, does not say whose local time that is: see [Restoring times](#restoring-times). On Unix the option restores the exact permission bits from ZIP entries authored by Unix or Darwin, whatever the umask is, and on macOS and Linux those permissions also apply to explicit directories. It strips the set-user-ID, set-group-ID and sticky bits. Windows keeps inherited permissions and directory creation times. ZIP extraction leaves ownership, ACLs, resource forks, extended attributes, archive comments and other timestamps in the archive. Special files are left out, as without the option. A link or hard link is made before the time of the folder that holds it is set, so the folder keeps its restored time. A folder whose hard link or copy waits for a file that is written later, in path order, keeps an open handle until then; past 32 such folders the hard link is written from the archive as a copy, with a warning.

Use `--dry-run --preserve-metadata` to see the time and permission actions for each output it plans to write, including modes that would change and unavailable values. A merged folder keeps its metadata apart from normal filesystem changes as children are added. The destination wrapper and implicit folders have no archive entry to restore. Files receive attributes through their open output handles after CRC verification. TAR restores those attributes after a complete member read with rechecked headers. TAR has no member CRC to report. On macOS and Linux, ArcForge opens a metadata-bearing directory in a private stage and publishes it with an exclusive rename, which requires filesystem support. On Windows, exclusive directory creation returns the handle with permission to set its modification time. Extraction uses the held directory handle for the descendants and verifies the directory's identity again before applying metadata. In this mode the extraction writes each folder's contents together, right after the folder, and holds a bounded stack of directory handles. Within a folder, entries keep archive order, so a solid RAR archive is read in one pass where its layout allows. On interruption an unfinished subtree may keep its creation metadata. The final report counts applied times and modes and warns when a destination cannot store them. The desktop shows the result in an owned system dialog and lets the user copy the destination or close the report. When the system presenter cannot show the report, the extraction window keeps it available. The source's download mark is handled independently.

When extracting into a new tree, ArcForge can reuse one private staging folder for new directories. It checks the wrapper before publishing each directory and checks the destination's current inheritance rules. On Linux this includes the mount, device, group, set-group-ID flag, project inheritance, encryption flag and default ACL. If it cannot establish compatibility, it uses the existing staging rules for that parent. An existing output tree never uses this optimization. Metadata restoration borrows the opened file and checks the resulting mode and time separately from the same observation. A folder gets its final time after its children.

#### Restoring times

Every format restores the modification time that the list shows ([#1130](https://github.com/stokaro/arcforge/issues/1130)). These rules hold for all of them:

- A time without a time zone is taken for the local time of this computer, with the clock change that was in force on that day, as other programs do. This is so for the DOS time of a ZIP, and for ACE, ARC, ARJ from DOS and Windows, CAB, InstallShield, LHA, the setup programs, FAT and HFS volumes, MacBinary and StuffIt. The plan has the action `restore_local` for them. On a computer in another time zone the same file gets another moment, and the same time of day.
- A time stops nothing. One that no clock showed, because the clock was set forward over it, is taken as if the clock had gone on, so the file gets the time an hour later. Of two moments with one time, when the clock is set back, the first counts. With `--preserve-metadata` a time that the destination cannot hold is named in the report, and the file is written. FAT keeps steps of two seconds.
- With `--preserve-metadata` the report has the number of files for which the archive has no time, or one that no calendar has, such as day 0. They keep the time of the extraction.
- A symbolic link does not get its time.

On macOS the private stage stays inaccessible while ArcForge verifies the output. It applies the destination's inherited ACL to a replacement file before publication. If Darwin's ACL denies renaming the staged file, the previous file stays in place. A staged directory is published empty with an exclusive rename, then receives its inherited ACL through its open handle before extraction adds descendants. That sequence allows an inherited rule that denies deleting the directory. If applying the ACL fails, extraction stops and reports the newly created empty directory. It neither writes descendants nor restores the directory mode. This inheritance comes from the destination filesystem, independently of the archive metadata policy.

On Unix a private stage needs a volume that enforces staging permissions. macOS accepts local APFS and HFS+ with ownership enabled. Linux accepts ext2/3/4, Btrfs, XFS, F2FS, tmpfs, ramfs, and kernel OverlayFS. Preview and extraction both check the destination volume for planned staged operations. ArcForge checks again before creating a stage and verifies the opened stage before writing. Ordinary exclusive creation continues to use the destination's own permissions.

On other volumes, such as FAT, exFAT and network volumes, ArcForge does without a private stage where it can: see [volumes without owners](#volumes-without-owners-and-permissions).

ArcForge creates and prepares the private stage under an opened parent that protects its directory entries. For a shared destination, such as one other accounts can write to or one owned by another user, the stage goes in a protected folder on the same mount, and only the finished output is renamed into the destination. Nothing is left behind in the shared folder. ArcForge tries these folders in order and uses the first one that protects its entries and is on the destination's mount:

1. a private folder of this process's temporary session, which ArcForge removes with the operation, and which Ctrl+C or SIGTERM in `afc` removes, with its private copies, before the command removes its session folder;
2. the system temporary folder, when the session folder cannot be made;
3. `/var/tmp`;
4. an owner-only `ArcForge` folder in the user's cache folder: `$XDG_CACHE_HOME` or `~/.cache` on Linux, `~/Library/Caches` on macOS;
5. the nearest folder above the destination, after its links are resolved, among the current account's folders up to the root of the destination's mount. The search ends at the first folder another account owns, and does not start when another account owns the destination, such as root extracting into a user's folder, because the folders above it then belong to others, who could at least see a stage's name there.

So a folder made under umask 002, `/tmp` on a tmpfs, or a destination on a separate volume or bind mount still gets a stage in most setups. Any group-writable folder counts as shared, also one whose group is the user's own private group: whether another account belongs to that group cannot be established reliably, because members can come from LDAP, SSSD or systemd-userdb sources that a process cannot list, and a group password in `/etc/gshadow` (unreadable without root) lets anyone who knows it join. On Linux the folder must also match the destination's fscrypt encryption, and an encrypted destination only accepts a folder above it, because only those are known to share its encryption policy. A destination that passes on a project quota ID (`PROJINHERIT` on ext4, XFS or F2FS) likewise accepts only a folder above it that passes one on too, the only folders likely to have passed on the same ID. ArcForge reads that flag but cannot compare the IDs themselves without unsafe code: when the IDs differ, the final rename fails with a cross-device error, the extraction stops with that error, and the old item stays in place.

When the volume keeps owners and no folder qualifies, ArcForge holds back only what needs a stage. A replacement is blocked with `stage_unavailable`: review lists it as blocked, and the extraction does not start until it gets Skip or Keep Both, so a requested replacement is never silently left undone. A folder with metadata is created in place and gets what a folder gets without metadata, the file system's time and mode 0700 less the umask, so review leaves it out of the metadata list. One warning per destination folder names the folder, says why each candidate was refused, and says what happens to both kinds of item. The desktop shows these warnings in its review: under the list of items that need a choice, which offers only Keep Both and Skip for a blocked replacement, and in the native metadata review. An entry export into such a folder fails with `unsupported` and the same reason, and says to save the file to a folder that only you can change. Linux carries the destination's group policy and default ACL through staging. macOS carries the destination group and applies the destination's inherited ACL to the output. A macOS parent that grants mutation through ACL inheritance requires the same protection as a shared folder. If execution cannot preserve the destination's group or ACL, it stops before writing that staged entry. [#320](https://github.com/stokaro/arcforge/issues/320)

Every stage holds a `lock` file that its process keeps locked while the stage exists. After a crash or a forced quit a stage can remain, with a partial `payload.part`, a staged `link`, an empty `output` folder, or the numbered `.part` files that a read of `._` members decoded on its way ([solid archives](apple-double.md#solid-archives)), in one of these places: the session folder, which the next process that stages in a session folder removes, or else the desktop's next start offers to delete ([recovery](#temporary-copies-and-recovery)); the system temporary folder; `/var/tmp`; the cache's `ArcForge` folder; a folder of the account above the destination; or the destination folder itself, when it protects its entries. When ArcForge next makes a stage in such a folder, it first removes the stages there whose lock is free, when they belong to the current account, are owner-only, and hold nothing but those entries. No run removes a stage without a lock it can test, because its owner may still be using it: one an older version made without a lock, one on a file system that offers no locks (it keeps `lock.pending`), and one whose run ended after creating it and before taking the lock. Such a stage stays until it is deleted by hand. Its name starts with `.arcforge-extract-`, `.arcforge-link-`, `.arcforge-folder-` or `.arcforge-spool-` and ends with 32 hexadecimal digits, and it is owner-only. On Windows the stage of a read of `._` members (`.arcforge-spool-` and 32 hexadecimal digits) is a hidden folder in the folder the extraction writes in, with that folder's access, and has no lock: its run holds the folder open so that no other program can rename or delete it, and holds each file in it open for exclusive writing. The next run that stages in the same folder removes such a stage when it and its files belong to the current account, it holds nothing but numbered `.part` files, and neither it nor any of its files is open.

Use a fresh source cursor for the operation. Validate source identity, the full retained directory/footer and all original local evidence at start and finish; check identity/stamps and local metadata for each entry. Verify output length and CRC for each stream. Write with a 16 KiB buffer and count bytes actually accepted by the sink, including short writes before failure. Any copy error poisons the session so later calls cannot report success. Extraction never clears that state. A test may clear it after damage in one entry's own data, to go on with the next entry; a limit, a cancellation, a changed source or a failed read or write cannot be cleared. A file that replaces an existing one is flushed before it is renamed over it, so a crash cannot leave an empty file in its place. On a local disk a new file is not flushed, as UnRAR, 7-Zip and bsdtar do not flush: a flush per file is a full drive-cache flush on macOS and made 2,841 files take 11 s instead of under 1 s, and extraction makes no crash-durability promise for a new tree.

A network file system can report a write error, such as a full quota or a lost connection, only when the file is flushed or closed, and an error from closing a file is lost. Extraction therefore asks once, through the opened destination folder, whether the destination is on a network volume. There it flushes every file it writes, new, kept-both or replacing, with a plain `fsync` (`FlushFileBuffers` on Windows) after the CRC check and before restoring the file's times. The plain `fsync` reaches the server without the drive-cache flush (`F_FULLFSYNC`) that made local extraction slow on macOS. A failed flush stops the extraction like a failed write: the report names the file as incomplete, does not count it as completed and does not report its CRC as verified. A network volume is:

- on macOS, a volume without `MNT_LOCAL` in its `fstatfs` flags: SMB, NFS, AFP, WebDAV, and macFUSE mounted without `local`;
- on Linux, a file system of type NFS, SMB, CIFS, SMB2/SMB3, 9P, Ceph, Coda, AFS, NCP, OrangeFS, Lustre or GPFS, a VirtualBox or Parallels shared folder, or any FUSE file system, whose server is unknown;
- on Windows, a UNC path, or a volume whose device has the remote flag (`FileFsDeviceInformation`), which also covers mapped drive letters and links into a share.

A destination whose volume the system cannot describe counts as network, since a needless flush costs time and a missed one can lose a file. A different volume mounted inside the destination is judged by the destination's own volume. The cost on a share, one round trip to the server per file, has not been measured yet. [#424](https://github.com/stokaro/arcforge/issues/424)

Directory-relative handles and no-follow opens constrain placement, with parent/root identity checks before entries and final success. They do not lock the namespace or provide exclusive ownership against another process with the same filesystem permissions. In particular, creating then opening a directory is not an atomic proof that no same-user process replaced it; an already opened directory or file can be renamed while work continues. Report detected replacement as failure, retain handles during work, and never claim immunity to arbitrary concurrent modification. Source checks likewise are not an atomic whole-file snapshot, and CRC is not cryptographic authentication.

#### Volumes without owners and permissions

On a Unix volume that is not one of those with a [private stage](#restoring-extraction-metadata), ArcForge cannot establish that a folder is private: FAT, exFAT and NTFS disks, network volumes, FUSE mounts, ZFS and other file systems of Linux, and a macOS volume with Ignore Ownership enabled. There an export of one entry, a replaced file and a replaced link wait under a hidden name beside the output (`.arcforge-extract-*.part` or `.arcforge-link-*`), as they do on Windows ([#1058](https://github.com/stokaro/arcforge/issues/1058)). The name is random and created exclusively, so a file or link that has it is never opened. Whoever can change the hidden file on such a volume can change the finished one too, so a private folder would protect nothing there. ArcForge checks that the hidden name still leads to the file it wrote before it renames it, and checks the result. The old file stays until then. After an error or a cancellation the hidden file is removed. After a crash or a forced quit it can stay, and you can delete it.

A folder that gets the archive's time or permissions still needs a private stage. On such a volume it is made without them, and a warning says so.

### Downloaded-from-the-internet mark

An archive downloaded with a browser carries a mark that makes the system check programs and documents from it before they run: the `com.apple.quarantine` attribute on macOS, read by Gatekeeper, and the `Zone.Identifier` stream (Mark of the Web) on Windows, read by SmartScreen and Office. Extraction reads the mark from the open source after preflight and sets the same value on everything it creates, before a file receives any bytes. On macOS that is every file and folder, including the new destination folder, as Archive Utility does. On Windows it is every file, as Explorer does; folders are not marked. An archive without the mark produces files without it. Linux has no such mark, so nothing is set there.

macOS and Windows accept download marks of up to 64 KiB. An oversized or
unreadable mark stops the read-only review and extraction before creating
output. Both ordinary ZIPs and recovered listings use this check. [#253](https://github.com/stokaro/arcforge/issues/253) · [#317](https://github.com/stokaro/arcforge/issues/317) · [#318](https://github.com/stokaro/arcforge/issues/318)

A destination that cannot store the mark (FAT or exFAT, or a share without extended attributes or streams) does not stop the extraction. The report then has `download_mark: "not_stored"` and a warning, the CLI prints it on a `Warning:` line, and the desktop shows it in the extraction report and the status bar. Otherwise `download_mark` is `kept` for a marked source and `absent` for an unmarked one. On macOS any other failure to set the attribute fails the extraction, with the output written so far retained as for other failures.

Opening an entry in the default app uses the same extraction, so the temporary copy of a marked archive's file is marked too. If the temporary directory cannot store the mark, ArcForge does not hand the file over and asks you to extract it instead. An archive in the archive still opens in the window.

On macOS, a completed extraction with `not_stored` opens a warning.
When ArcForge has kept a record of the individual outputs, **Show in
Finder** checks those files again before revealing them. If a file
has been replaced, the action stops without revealing the replacement.

For archives you trust, **Settings > Extracting > Leave out the download
mark** sets a preference. A preset can choose its own value. The CLI
option `afc extract --leave-out-download-mark` applies to one extraction.

On macOS, **More Options > Keep the download mark** starts with the
effective preference. Change it for this extraction only. Both the
expanded and compact sheets warn when you leave it off. Choosing
another destination or reviewing the final paths keeps this choice.
Canceling or finishing the extraction discards it. Even with the option
off, the Mac must read the source mark before writing. This also applies
to the CLI, including streaming TAR extraction.

If a known mark was omitted, the report records `download_mark: "left_out"`.
The Mac report also warns about files left without the mark after a
cancellation or failure, including a partial new file. Copies opened
in another application always require the original mark when present.

### Outcomes and cancellation

An error returned **before destination creation** means this invocation created no destination. Once creation succeeds, return an `ExtractionReport` for every normal outcome: `completed`, `failed`, or `cancelled`. It records the destination, planned/completed entry IDs, written files/directories/bytes, merged folders, replaced, kept-both and skipped outputs, the error, any incomplete file's entry/path/actual accepted bytes, the download mark outcome and warnings. `incomplete` describes only a new file actually created by this job; a racing existing leaf is not claimed as our partial file. For a replacement it has `replacing: true`: the existing file is unchanged, and the partial copy was removed unless a warning says it could not be.

Completed and partial output remains in the destination after cancellation, an I/O error, or a detected source/destination change. A [damaged file](#damaged-files) is left out and does not stop the extraction. Files replaced before the failure stay replaced; the file being replaced keeps its old content. An export of messages from an Outlook file is the exception: it removes the one new file that it did not finish, because a part of a message is of no use ([Outlook files](outlook.md#save-messages-as-eml)). No automatic recursive cleanup or whole-tree rollback is performed. A retry with `--output` needs another new directory; with `--into`, the outputs written so far are existing paths for the next run. The report is an observation of the job's work, not a guarantee that another process cannot subsequently alter the files. Abrupt process termination or power failure may prevent a report and requires inspection of the destination; whole-tree crash durability is not promised. On a local disk new files are left to the operating system to write back, as other archivers do; only a file that replaces an existing one is flushed before the rename, so a crash cannot leave an empty file in place of the original. On a network volume every file is flushed before it counts, so a write error the server reports late fails that entry.

The desktop offers cooperative Cancel, shows actual progress, and retains the exclusive extraction ticket until the final result. A late cancel preserves the completed outcome. The core checks cancellation during reads and writes and between entries. In `afc` the first Ctrl+C, SIGTERM or SIGHUP (on Windows also Ctrl+Break and closing the console window) stops a standalone archive command the same way: nothing is published, the stage is removed, and the command reports `cancelled`. It then ends the way the signal would have: on Unix by the signal, which a shell reports as 130 for Ctrl+C, 143 for SIGTERM and 129 for SIGHUP, and on Windows with exit code 130. The command waits for that report however long the operation takes to stop. A second signal, or after SIGHUP or the console closing a command that has not stopped within two seconds, makes the handler remove the private copies and the session folder and end the process at once; the stage the operation was writing can then stay beside the destination, and no terminal JSON report is written ([work over an opened archive](#work-over-an-opened-archive), [command-line contract](automation.md#stopping-a-command)). The [Midnight Commander F2 action](reference/midnight-commander-f2.md) supports cooperative Ctrl+C and saves its own batch report. OS-blocked filesystem calls can delay cooperative cancellation.

### Entries that are left out

An extraction that lacks something that was asked for says so in its last line,
and `afc extract` ends with exit code 11
([#1109](https://github.com/stokaro/arcforge/issues/1109)). The line before it for
each entry has the reason, and JSON has the entry in `skipped`. This holds for
entries that cannot be read, for links that are not created (`link_target_outside`,
`link_target_unsupported`, `link_not_created`, `link_unresolved`), for devices,
pipes and sockets (`special_file`), for types that have no file (`unknown_type`)
and for paths that lead out of the destination (`unsafe_path`). The desktop shows
the alert **Some files were not extracted** with the number of items, and
[Activity](#activity) lists them. What you choose to leave out does not count: a
file that exists with `--if-exists skip`, macOS metadata, and entries that a filter
or a selection does not take.

`zip` and `7z` that read from a pipe (`mysqldump | zip dump.zip -`,
`7z a -si dump.7z`) store the type of the pipe with the data. In ZIP, 7z and CPIO an
entry with data is therefore a file, whatever its type says. A real pipe has none.
`7z a -si` without a name stores an empty one. Such a file gets the name of the
archive without its extension, as in 7-Zip.

### Damaged files

One damaged file does not stop an extraction
([#1062](https://github.com/stokaro/arcforge/issues/1062)). A file whose checksum
or size is wrong, or whose data does not decode, is left out, and the others are
extracted. Its unfinished copy is removed, and a file that it was to replace
stays as it was. A hard link to a damaged file is left out too. A folder whose
own record is damaged is created. This also holds for a file that is split between
the volumes of a RAR set.

A ZIP file has a header in front of each entry that repeats what the directory
says of it. When the two disagree about the method, the time, the CRC-32, the sizes
or the encryption, the entry is damaged and left out. When they disagree about the
name, or when the data of two entries overlap, nothing is extracted, because it
is not known which file belongs where.

In a solid RAR or ACE archive and in a solid 7z block, the files after a damaged
one are decoded with what is there, and the checksum of each says whether it is
right ([#1067](https://github.com/stokaro/arcforge/issues/1067)). When the data
of a 7z block or a CAB folder does not decode any more, the files after that
place cannot be read, so they are left out too, and other blocks are extracted.
So is a file that has no checksum of its own, when it is in a damaged 7z block or
comes after damage in a solid RAR archive. The preview of a single file does the
same ([#1068](https://github.com/stokaro/arcforge/issues/1068)): it goes on past
the damaged files before it, and shows the file only when its checksum is right.
When everything after the damage is lost, as in a compressed TAR, a warning says
that the archive could not be read to the end.

A file in a method that ArcForge does not read is left out in the same way, with
the reason `not_read` ([#1070](https://github.com/stokaro/arcforge/issues/1070)).
ArcForge knows most of them from the list, and `afc extract --dry-run` names them
too. In an MPQ archive the method is in the data, so the extraction finds it on
its way.

The report is `completed`, and each damaged entry is in `skipped` with the reason
`damaged`. The text counts the entries that are complete, such as `1 of 2`. In
JSON, `completed_entries` has every planned entry that is done, also one that was
skipped or left out. The warnings give the reasons, each once with the first file that has
it. The desktop shows the alert that it has for files that could not be read, and
`afc extract` ends with exit code 11. A post-action does not move or delete an
archive after that.

**An archive that was not read to its end (#1066).** A download that stopped, or
a damaged header in the middle, can leave entries that the list does not have.
The entries before that place are extracted, and the report names the place in
`archive_damage` and in a warning. The alert is **Some files may be missing**,
and `afc extract` ends with exit code 11. This holds for all of an archive, a
folder and a filter such as `--exclude`; entries that you chose one by one are
all there. `afc test` reports the archive as damaged (exit code 10). `afc list`
and `afc info` show what can be read, with the warning, and end with exit code 0.
A TAR without the two empty blocks at its end is complete, as `tar` reads it.

**A checksum of the whole.** The checksum of a compressed stream covers all of its
data, so when that of a `.tar.gz` or `.tar.zst` is wrong, any file in it can have
wrong bytes. The files are extracted, also one that you chose by itself, and the
report says that their contents can be wrong, with `contents_in_doubt` in JSON. The
alert is **Some files may be damaged**.

**Padding at the end (#1071).** Some programs and media fill the end of a file
with `00` or `1A` bytes. Such bytes behind a complete archive or stream are no
damage. Other bytes behind a compressed stream are left out with a warning, and
its data is extracted. A ZIP archive with [anything behind it](#archives-inside-files) opens as well.

A wrong or missing password, a missing volume, an error of the disk, a full
disk, a limit and Cancel still stop the extraction. 7z, RAR 4 and ZipCrypto
cannot tell a wrong password from damage, so an encrypted file that fails there
stops the extraction with the password error. For 7z, `afc` and the application
on Windows, macOS and Linux check the first encrypted block they need
[before the first output](sevenz.md). The Windows Inspector keeps the
destination and options while you correct a stale password. Review the
updated plan and choose Extract again. Canceling a background job’s
password prompt leaves the job waiting in Activity. With ZipCrypto and 7z this ends when
the password has opened another file. The blocks of a 7z archive can have
different passwords, so for damage in another block the message says that too. An
AES file in a ZIP has a value that checks the password. When that value is wrong,
the file can have a password of its own, so the extraction stops even if other
files could be read.

An extraction of one file for another purpose, such as opening it in its default
application or copying it to another archive, fails when that file is damaged.
Dragging or copying rows to another application fails too when one of the files
cannot be read, and the message names it, because the rest would look like all of
them. A folder of an archive that was not read to its end is not passed on either;
use Extract for it. A file that you chose by itself is.

### What follows an extraction or a save

`create`, `extract` and the commands that save an archive can run a program, move the sources to the Trash or a folder, show the result and show a notification afterward. Nothing is on by default, and a partial extraction never moves the archive. [Post-actions](post-actions.md) has the options, the conditions and the report.

### Default extraction limits

On macOS open **More Options** and select **Limits** (or **Show
Extraction Limits**) to check available space and the reserve for the
chosen folder. Change the destination or reopen Limits for a fresh
reading. If the volume cannot answer, the sheet says so. The recorded
size describes the current scope before resolving conflicts or
applying metadata. It may be unknown, including for large selections.
It does not guarantee that the output will fit.

Extraction is started and watched by the user, who can stop it, so it has no size, read or time limit. What keeps a decompression bomb from filling the disk is free space: extraction stops while 256 MiB are still free on the destination volume, or a twentieth of the volume when it is smaller than 5 GiB, so a small USB stick can still be filled almost to the end. When the recorded sizes of the files to write would leave less than that, nothing is written and the error says how much is needed (a whole TAR that `afc extract --output` writes as it reads it has no such estimate, see [TAR](tar.md#extract-all-into-a-new-folder)); otherwise the volume is asked every 32 MiB written and at the start of each file, and the file being written is reported as incomplete when the reserve is reached. The query uses the output file's own handle (`fstatvfs` on macOS and Linux, `NtQueryVolumeInformationFile` on Windows), so a mount point inside the destination is measured correctly. Where the system does not report free space, or reports a volume of size zero as ramfs and many FUSE file systems do, the write goes on until the system refuses it. The Midnight Commander copy-out writes the file twice in MC's temporary folder, a stage and then MC's own file, so it needs twice the recorded size up front and checks both writes.

| Bound | Default |
| --- | --- |
| Selected entries and output paths | No limit beyond the opened listing |
| Output per entry, total output, source reads, time | No limit; Stop or Ctrl+C ends it |
| Free space kept on the destination | 256 MiB, or 5% of a volume under 5 GiB |
| Path depth | 64 components |
| Resolved path / component length | 4096 / 255 UTF-8 bytes |

The plan is built from the opened listing, so its memory grows with the listing that opening already holds (opening has no entry limit; see [bounded format support](#bounded-format-support)). The path depth and length limits refuse names that no file system takes. The shared extraction operation accepts explicit limits: `afc extract` and `export entry` take `--max-entries`, `--max-entry-bytes`, `--max-total-bytes`, `--max-read-bytes` and `--time-limit-seconds` for a script that processes files it does not trust. A recorded size over such a limit is refused before the destination is created. The desktop and Midnight Commander use the defaults. The CLI supports the opt-in restoration described above. Encrypted payloads, other compression methods, and independent queued jobs remain planned.

## Verification

Core fixtures independently encode central-only/local-only Unicode declarations, agreeing/conflicting/repeated evidence, invalid metadata, explicit candidates versus recovery, multibyte names containing `0x5c`, candidate/diagnostic limits, changed local metadata, extraction-before-output preflight, raw/Unicode duplicate names, ZIP64 bounds, data descriptors, unsupported methods, CRC/truncation, source replacement, cancellation, and resource budgets. A separate archive from Python's `zipfile` writer exercises CLI listing and Stored/Deflate preview and extraction. Its [generator](../scripts/generate_zip_fixture.py) is optional maintenance tooling; normal Rust checks consume [committed hexadecimal bytes](../tests/fixtures/python-zipfile.hex).

UI tests cover headless rendering and worker/state behavior, including stale results, cancellation, close, and changing search during reinterpretation. These tests do not establish native window interaction, drag/drop integration, accessibility, or visual parity. Each native CI target also unpacks its delivered bundle and runs list/Deflate-preview/extract against the independent fixture; see [release evidence](release.md).

## Provider and source provenance

The dependency remains pinned to `zip = 9.10.1`. The adapter isolates `zip::unstable::read::ZipIterable` behind core. The usual `ZipArchive` name index merges duplicate effective names, while parsed Unicode fields can replace original name bytes. Sequential iteration plus bounded reads of original central records preserves separate ordinals and original evidence. ArcForge checks the original sizes, CRC-32 and offsets against the metadata that zip-rs decodes. It retains the decoded date alongside the original central and local records and releases the iterator's copy of each entry. Both editions use `EntryData` for unencrypted Stored and Deflate streams. It reads from the checked local data offset, limits input to the compressed extent, uses `flate2` for Deflate, enforces the declared output bound and checks the CRC-32 on reaching EOF. A partial read does not prove a payload's integrity. The unstable entry point must be re-audited on dependency upgrades.

The CP437 table in `crates/core/src/archive/names.rs` is adapted from [`src/cp437.rs`](https://github.com/zip-rs/zip2/blob/37a9a8156893c7bce8ac3bf5c3c7cf264f7242ba/src/cp437.rs), zip-rs/zip2 commit `37a9a8156893c7bce8ac3bf5c3c7cf264f7242ba`, recorded in the published 9.8.2 crate. High-byte match arms become a 128-character lookup table; ASCII bytes retain direct values. Copyright (c) 2014 Mathijs van de Nes, MIT. The complete unchanged notice is in [licenses/zip-rs-MIT.txt](../licenses/zip-rs-MIT.txt). No BetterZip/OpenZip application source or artwork is imported.
# Metadata properties and listing export

On macOS, in **Archive → Export Listing**, press Left in the format menu
to return to the list of scopes. Escape closes the entire menu and returns
to the document with the current selection and staged edits intact.

`info` now exposes the shared current-document/selection property projection,
including actual provider capabilities and explicit unknown fields. The desktop
inspector and **Archive → Export Listing…** use the same model. The CLI
`export listing ZIP --output FILE --format csv|text [--entry ID]` publishes a
new listing without reading payloads or changing the source. The [listing
contract](archive-listings.md) defines scope/order, duplicate IDs, unresolved
names, comment decoding, escaping, limits and atomic no-clobber publication.
