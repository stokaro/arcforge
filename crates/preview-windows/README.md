# Explorer preview handler

License: [PolyForm Strict 1.0.0](LICENSE), unlike the rest of ArcForge
([licensing](../../docs/decisions/licensing.md)).

`arcforge-preview-windows` builds `arcforge_preview.dll`, a COM preview
handler that shows an archive's folder hierarchy in File Explorer's preview
pane on Windows x64 and ARM64. It reads the archive through the shared
core (`load_preview` on a lent `IStream`) and draws the outline with native
Win32 controls. It never extracts, writes archive content or launches
anything. The [native preview hosts decision](../../docs/decisions/native-preview-hosts.md)
records the boundaries, and the [shared preview model](../../docs/native-preview-model.md)
the data it shows.

## Layout

Portable code, tested on every OS:

- `outline.rs`: which rows show, expansion, sorting, keyboard moves and
  type-ahead, over the core's `ArchivePreviewModel`.
- `text.rs`: the summary line, cell text and the state messages.
- `columns.rs`: the optional columns.
- `read_ahead.rs`: reads 64 KiB ahead of a small read of the host's stream,
  because each read crosses into Explorer's process.
- `registration.rs`: the registry values a registration writes and the
  extensions it covers, as data.

`src/windows.rs` and its submodules are the crate's only Win32 FFI
boundary. `unsafe_code` is denied crate-wide and allowed only on that
module, and every unsafe block states what makes its call sound:

- `server`: the exported `DllGetClassObject`, `DllCanUnloadNow`,
  `DllRegisterServer` and `DllUnregisterServer`, and the class factory.
- `handler`: the object Explorer's preview host calls, with
  `IPreviewHandler`, `IInitializeWithStream`, `IObjectWithSite`,
  `IOleWindow` and `IPreviewHandlerVisuals`.
- `stream`: the worker that reads the host's stream.
- `temporary`: where the core puts a private copy of a stream.
- `view`, `theme`, `shell`: the child window, its controls, colors and
  glyphs, and the user's locale and Shell icons.
- `register`: the per-user registration.

Every exported function and COM method catches panics and returns
`E_UNEXPECTED`, and the window procedures and the worker catch them too,
so a panic never unwinds into the host. The DLL records the panic message
through its own panic hook and the view replaces its content with "The
preview stopped on an internal error." and that message. Nothing is
written to a log.

## Lifecycle

`Initialize` keeps the stream; a second call is refused. `DoPreview`
creates the child window, starts a request (`PreviewRequests::begin`) and
reads on a worker thread. The worker joins the multithreaded apartment,
resolves its own proxy of the stream through an agile reference and calls
`load_preview`. The result travels through a mailbox and a posted message,
and the window applies it only while the request's ticket is still current.
`Unload` closes the request, destroys the window and releases the stream,
without waiting for the worker. The site stays until the host replaces it
through `SetSite`, because a handler the host reuses still needs its frame. The DLL pins itself on the first
`DoPreview`, because a worker can outlive `Unload`.

The worker reads ArcForge's installed **Not Archives** setting on each
request for which Explorer gives the stream a filename. It checks the
extension before reading the archive or making a temporary copy. For an
excluded type, the pane shows that archive preview is off for that type.
Explorer owns handler selection, and the setting leaves the file's
registration alone. A stream without a filename follows ordinary archive
detection. [Native Explorer replay and screenshots](../../screenshots/native-preview-exclusions/README.md).

The handler and its class factory are declared with `Agile = false`.
windows-rs otherwise answers `IAgileObject` and aggregates the free-threaded
marshaler for every object it implements. Inside `prevhost.exe` that let
COM call the handler on RPC worker threads, so the window was created on a
thread without a message loop and the pane stayed blank. Without those
interfaces, COM calls the handler on the preview host's apartment thread,
which owns the window and runs its message loop. A Windows test checks that
neither object answers `IMarshal` or `IAgileObject`.

ZIP and ZIP64 are read in place, through the read-ahead: a 50,000-entry
ZIP asked for 150,116 small reads, and now reaches the stream 199 times. Every other format the core lists by path
is read from a private copy of at most 256 MiB
(`PreviewLimits::lent_copy_bytes`), which the core removes before the load
returns. Explorer's preview host runs at low integrity and cannot write to
the user's temporary folder, so the first load moves the process's private
folders to `%USERPROFILE%\AppData\LocalLow\ArcForge\preview-sessions` and
starts one background pass that removes what a crashed preview host left
there. A larger stream shows "This archive is too large to preview." with
its size and the limit.

### A file that changes while it is read

In Explorer the handler never reads a file while it changes. Explorer's
stream keeps other writers out and gives way to them. A program that opens
the file for writing while the preview copies it first gets a sharing
violation. Explorer then closes its stream and unloads the handler, which
cancels the read, and the core removes the partial copy. In the check the
writer's next attempt, 20 ms later, succeeded. When the write is done,
Explorer previews the file again and the pane lists the new contents. If
no write follows, Explorer shows its own "This file can't be previewed
because it is in use." instead; the check saw it for the 30 s it waited. A
file that another program already holds open for writing is not previewed:
Explorer shows "This file can't be previewed." and does not call the
handler.

A host whose stream lets writers in can change the file under the handler.
The handler stamps the stream with `IStream::Stat`, its length and last
write time. The core compares the stamp when the copy is done, and a read
that ends before the length counts as a change too. NTFS moves the last
write time with the first write, before the writer closes the file (the
check saw it move after the first MiB), so a write that has started by the
time the copy ends is seen then. The pane shows "The file changed while it
was being read" with "Select it again to see its current contents.", the
copy is removed, and the next preview reads the file as it is then, so the
outline does not mix two versions of the file. The exceptions are under
Limitations.

## What it shows

A virtual report-view list in the Explorer visual style, with the system
message font at the window's DPI:

- the columns Name, Date modified and Size. Type, Packed size and Ratio are
  in the header's context menu, which also offers "Size all columns to
  fit". A click on a header sorts by it; folders stay first. The columns
  fit the pane and the rows that show: each column but Name is as wide as
  its widest text in those rows, or its header, measured in the list's
  font with the cell's padding. Name takes the rest, but not less than
  96 px at 100%. In a narrower pane Date modified gives up width. It keeps
  the date and time while they draw whole, then shows the short date
  alone in every row, "1/2/2024" rather than "1/2/2024 3:04 …", in the
  user's short date format as Explorer formats it. Only when the date
  alone does not fit either do the dates end in an ellipsis, down to
  72 px, and past that the list scrolls sideways. The form is chosen for
  the whole column from its widest value. The fit is measured again when
  the pane is resized, the DPI changes, a scroll bar comes or goes,
  folders expand or collapse and hidden items show or hide, until the
  user sizes a column. A column the user sizes still drops the time when
  it gets too narrow for it, and a double-click on Date modified's
  divider sizes it for the date and time.
- rows as tall as Explorer's details view beside the pane on Windows 11
  and Server 2025 without Compact view: 28 px at 100% and 37 px at 125%.
  Explorer does not scale its row in proportion; both measured heights are
  the message font's height (15 and 20 px) plus 6 and 7 px, each scaled
  and rounded, and the handler uses that rule. A report-view list takes
  its row height from its font and images, so the Shell's small icons are
  copied into a private image list whose cells have the row's height,
  each icon centered, and the expand glyphs use the same height.
- indentation by depth, the tree's own expand glyphs, and the Shell's small
  icon for each name.
- a status line under the list: the summary on the left ("7 items, 26 bytes,
  4 hidden") and the "Show hidden items" check box on the right. When they
  do not fit on one line together, the check box moves under the summary,
  which wraps rather than being cut.
- a centered message instead of the list while reading (after 250 ms), and
  for an empty, damaged, unsupported, password-protected or too large
  archive: a title in the semibold face of the message font, as Explorer's
  own empty states, and a plain body. A limit is said in plain words; when
  the 256 MiB copy limit stopped a format read from a copy, the body names
  the limit and the archive's size, such as "Explorer previews RAR, 7z and
  TAR archives up to 256 MB. This one is 256 MB (268,435,457 bytes)." The
  core's diagnostic is shown only for a damaged, unsupported or unreadable
  file.

The list's context menu has Expand or Collapse, Sort by, Expand all,
Collapse all and Show hidden items. Every menu is a native popup menu.

Keys, as in Explorer's navigation tree: Right expands a folder or moves to
its first child, Left collapses or moves to the parent, Enter and Space
toggle, numeric keypad `*` expands everything below, `+` expands and `-`
collapses. Typing a name selects the next matching row. Tab and Shift+Tab
move between the list and the check box and then back to Explorer.

The colors follow the host's background and text colors when Explorer
supplies its own, Explorer's dark list colors in dark app mode, and the
system colors in high contrast. Explorer on Windows 11 and Server 2025
passes the light system window color even in dark mode, so that color
counts as no choice while apps are dark.

## Registration

`regsvr32 arcforge_preview.dll` registers the handler for the current user
only, and `regsvr32 /u arcforge_preview.dll` removes it. Registration writes:

- `HKCU\Software\Classes\CLSID\{204aa67f-c8c6-40db-b501-418ea1aa8498}`,
  with `InprocServer32` naming the DLL, `ThreadingModel` Apartment, and the
  preview host's `AppID` `{6d2b5079-2f0b-48dd-ab7f-97cec514d30b}`;
- its value under `HKCU\Software\Microsoft\Windows\CurrentVersion\PreviewHandlers`;
- `HKCU\Software\Classes\SystemFileAssociations\.<ext>\shellex\{8895b1c6-b41f-4c1c-a562-0d564250836f}`
  naming the class, for every extension of a format the build lists as
  readable (`arcforge-cli formats`). An extension whose key already names
  another handler, the user's or the machine's, is left to it.

The [Windows installer](../../docs/decisions/windows-installer.md) writes the
same values itself, for the user or for the machine, as the feature
`ExplorerPreview`, and follows the same rule for other handlers. Run
`regsvr32` only for a copy from the ZIP.

It changes no ProgID and no default program. Removal walks every extension
under the user's `SystemFileAssociations`, deletes an association only while
it still names ArcForge's class, prunes the keys it emptied, and removes
the class and the handler list value. Both directions succeed when there is
nothing to do, so they can run any number of times. Registration records
the DLL's path: unregister before moving or deleting it.

A preview handler under the extension's own ProgID, or under the extension
key, comes before `SystemFileAssociations` in Explorer's lookup and wins.

## Limitations

- UI Automation sees the rows and their names through the list's own
  provider, but not whether a folder row is expanded; the glyph is drawn as
  a state image.
- Column, sort and hidden-item choices last while the preview host process
  runs and are not saved.
- The Shell's small icons come from the system image list at the preview
  host's system DPI and are copied at that size. At 100% and 125% on the
  runners they were the same size as the icons in Explorer's own list; on
  a second monitor with another scale they would keep the system size,
  which was not tested.
- A child window gets no `WM_SETTINGCHANGE`, so a theme or high contrast
  change applies to the next preview, not the one on screen.
- Explorer's row height was measured at 100% and 125% only, the scales a
  1024 × 768 runner display offers; the rule above is not checked at 150%
  and more. With Compact view and on Windows 10 the list keeps Common
  Controls' row height, which was not compared with Explorer there.
- No "Open in ArcForge" button: Explorer opens the file with a double-click
  or Enter, and the preview pane has no command area.
- In dark mode the check box label is drawn by the view, because Common
  Controls 6 draws it in black on any background.
- A change that keeps both the length and the last write time is not
  seen: a writer that puts the old time back before the copy ends, or a
  stream whose `Stat` reports no time. Explorer's own stream keeps
  writers out, so this applies to other hosts.
- A private copy that runs out of the preview's time shows "This archive
  is too large to preview" with "It has more entries or data than a
  preview reads", because the core reports the copy's time limit as a
  source limit rather than a time limit.

## Verification

Portable tests: `cargo test -p arcforge-preview-windows`. On Windows the
same command also runs the registry tests in a private key under
`HKCU\Software\ArcForgeTest-<pid>-<name>`.

[`scripts/check_windows_preview_handler.ps1`](../../scripts/check_windows_preview_handler.ps1)
exercises the DLL in File Explorer on a disposable GitHub-hosted runner:
it registers the DLL, selects each fixture of
[`generate_preview_handler_fixtures.py`](../../scripts/generate_preview_handler_fixtures.py)
in the preview pane, checks that `prevhost.exe` loaded the DLL, drives the
outline with the keyboard, toggles hidden items, resizes the pane, selects
files in quick succession and unregisters. Then it compares the preview of
each archive of the [shared corpus](../../docs/native-preview-model.md#one-corpus-for-both-hosts)
with what the corpus says. It also overwrites a 120 MiB
TAR while the preview copies it, both in Explorer and with the handler
hosted in the check's own process on a stream that lets writers in. The captures are in
[`screenshots/native-archive-preview/windows`](../../screenshots/native-archive-preview/windows/README.md).
