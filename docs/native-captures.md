# Native GUI captures

`cargo xtask gui-capture` starts the real ArcForge desktop on its native host,
opens the original UI fixture through the ordinary archive worker, records two
finished previews, stages a deletion, saves a verified ZIP copy, exports its
listing, checks CP850 filename selection, and exercises a local/central filename
conflict and explicit choice before closing the archive. The capture requires a
real listing Save-dialog window on macOS, Windows and Linux; macOS also requires
its Open and ZIP Save As panels. This is maintainer tooling behind
the `native-capture` feature. Normal development release packages do not enable
that feature and do not expose its launch argument.

## Run and inspect

Use a clean Git worktree at a committed revision, a native desktop session, and
the repository's pinned toolchain. The command
also needs Python 3 to generate the fixture; normal builds and package verification
do not acquire that requirement.

```sh
cargo xtask gui-capture --directory target/native-gui/local-review
```

The output directory must be new. `--target` is optional; if supplied it must
exactly match the native Rust host. The helper builds `arcforge` in the debug
profile with `native-capture`, using the production renderer, native window
options, typography selection, UI layout, and archive worker. It
does not capture the separately packaged release binary.

The local default directory is `target/native-gui/<target>`. CI writes to a fresh
`RUNNER_TEMP/arcforge-native-gui-<run_id>-<run_attempt>/<target>` directory, with a
`macos-26-` target prefix for the additional macOS job. This keeps evidence outside
the Rust cache: even an empty restored directory would correctly fail the helper's
create-new check. The artifact upload reads the same per-run location.

The background extraction replay holds the running ZIP extraction after its
first write and captures scene `127-extract-writing-progress`. It activates the
identified AppKit or Win32 control on macOS and Windows. On Linux the X11
observer verifies the transient GTK window, the ArcForge owner, and the
helper PID. It captures the actual dialog and activates the GTK mnemonic for
**Continue in Background**. Scene `120-two-operations`
requires the same job in the operation list, a newly started Test Archive job,
and an available Open command. The observer also compares the source ZIP to its
original bytes. The next scene cancels the held jobs through the queue.

On Linux, use the session wrapper to start Xvfb, a real Openbox window manager,
an isolated session D-Bus and the GTK XDG FileChooser portal. It requests Mesa
software OpenGL and selects GTK through a temporary `portals.conf`; it does not
replace services or settings in the host login session. CI installs `xvfb`,
`xauth`, `dbus-x11`, `openbox`, `xdg-desktop-portal`, `xdg-desktop-portal-gtk`,
`libglib2.0-bin`, `desktop-file-utils`, `shared-mime-info`, `python3-xlib`,
`python3-pil`, `xdotool`, `python3-gi`, `gir1.2-gtk-4.0`, and `fonts-noto-cjk`.
The session retains its service logs, portal configuration, observed
FileChooser version and installed package versions under `linux-session/`
in the evidence directory.

In this session scenes 01, 159, 61, 62, 63 and 41 also have a
`-native-window.png` showing the Openbox title bar and frame. The X11
observer requires the same top-level window throughout, checks its PID,
title, focus and visibility, then reads the unobscured frame. The frame
must contain exactly the reported client area plus the observed window
manager borders on all four sides. The regular client PNGs remain
available separately. A run outside this isolated desktop cannot supply
this check.

In the isolated X11 session, the Linux ZIP association check starts the actual
ArcForge executable through the shipped desktop entry and `gio open`. It sets
ArcForge as the ZIP handler in a temporary XDG profile with a competing default,
observes the archive title in the launched process's window, and checks the
literal native path and original ZIP bytes. The profile restores its original
default afterward. The run records `linux-zip-association.json` and the launch log.

The same X11 session replays inbound file drops (#62) with an independent GTK
drag source and XTEST pointer events. ArcForge opens the dropped ZIP in the
running workspace. A second drop passes through the native Add and Replace
review and stages the file without writing the ZIP. Ctrl+S writes the staged
change, then Python's ZIP reader checks the exact two member names and payloads.
The review image and replay report are under `linux-native-file-drop/`.

The integrated ZIP workflow in [run 48985710056](https://github.com/stokaro/arcforge/actions/runs/48985710056)
completed on the clean checkout `4f871424` in the [macOS 26 ARM64](https://github.com/stokaro/arcforge/actions/runs/48985710056/artifacts/16621408599),
[Windows x64](https://github.com/stokaro/arcforge/actions/runs/48985710056/artifacts/16623750288),
and [Linux x64 X11](https://github.com/stokaro/arcforge/actions/runs/48985710056/artifacts/16623475253)
captures. Each saved ZIP was read independently and matched its extracted
files. Undo restored `Documents/Old.txt`, the edited `Documents/Guide.txt`
and renamed `Index.txt` matched their expected payloads, and both ZIP hashes
stayed fixed during extraction. The completion dialogs report four files,
one directory, and five restored modification times. The POSIX runs
also restored five permission settings. The [Windows ARM64](https://github.com/stokaro/arcforge/actions/runs/48985710056/artifacts/16623980037)
and [macOS x64](https://github.com/stokaro/arcforge/actions/runs/48985710056/artifacts/16625445104)
captures verified the same payloads, timestamps, and ZIP hashes at
`4f871424`. The macOS x64 capture ran on an `x86_64-apple-darwin` host
and restored all five permission settings.
The [Linux ARM64 capture](https://github.com/stokaro/arcforge/actions/runs/48989638459/artifacts/16624238241)
passed at `de5a4708` after the Icons view test kept its frame clock
across an archive change. Both Linux artifacts include the native inbound
drag and ZIP association checks.

After the acceptance workflow was integrated with the Free edition changes,
the [macOS 26 ARM64 capture](https://github.com/stokaro/arcforge/actions/runs/49062343444/artifacts/16655110621)
passed on `8baf9ddae`. The renumbered metadata review and completed report
appear in scenes 125 and 126. The report records four files, one directory,
five restored modification times, and five restored permission settings.
The independent ZIP and filesystem checks passed, and both archive hashes
stayed fixed during extraction. The capture driver simulates the edit by
writing to the temporary copy after the native handoff.

The [Linux x64 X11](https://github.com/stokaro/arcforge/actions/runs/49062343444/artifacts/16655284757)
and [Linux ARM64 X11](https://github.com/stokaro/arcforge/actions/runs/49062343444/artifacts/16655680642)
captures also passed at `8baf9ddae`. They recorded the same extraction counts
and independently verified both ZIPs and the extracted files. The archive
association, native inbound drop, and external-source-change checks passed.

The [Windows x64 capture](https://github.com/stokaro/arcforge/actions/runs/49062343444/artifacts/16655663952)
at `8baf9ddae` also completed the integrated workflow. Its Win32 extraction
report records four files, one directory, and five restored modification
times. The independent ZIP and filesystem checks passed with the
driver-written edit, and both ZIPs stayed unchanged during extraction.

The first Windows ARM64 capture of this checkout stopped at the damaged ZIP
scene while Test Archive was still running. After the capture began waiting
for the queued test, the [Windows ARM64 follow-up](https://github.com/stokaro/arcforge/actions/runs/49067498346/artifacts/16656363550)
captured the native alert in scene 46 at `5eaed4f9`. That run later stopped
when the Shell rejected the separate Notepad handoff, before any editor save.

The [isolated Windows ARM64 replay](https://github.com/stokaro/arcforge/actions/runs/49075783018)
also passed at `34d323f3` on the merged #831 tree plus the queue wait.
The [capture artifact](https://github.com/stokaro/arcforge/actions/runs/49075783018/artifacts/16660770841)
records 117 scenes. Scene 46 shows the real damage alert after the
fixture reports one damaged entry and 13 intact. The held-operation
regression also passed on that runner.

The [next Windows ARM64 job](https://github.com/stokaro/arcforge/actions/runs/49068286676/job/150935664020)
passed on the clean checkout `ecdc0cf2` after using the system's default text
application. It matched the unique guide in Notepad before sending Ctrl+S.
Notepad saved 71 bytes to the expected working copy and kept its file identity.
The independent ZIP and filesystem checks verified the saved bytes and the
editor's timestamp. Both ZIPs stayed unchanged during extraction.
[Capture manifest and native frames](https://github.com/stokaro/arcforge/actions/runs/49068286676/artifacts/16656897878).

The macOS 26 hosted job now selects TextEdit for scene 109. To replay this
mode on a macOS desktop with Accessibility and Quartz input access, set
`ARCFORGE_CAPTURE_TEXTEDIT=1` for `cargo xtask gui-capture`. The observer
identifies the temporary document by its accessibility URL and verifies its
original text and keyboard focus before it enters the edit and presses
Command-S. It requires the saved bytes and replacement file identity before
closing the fixture document. The extraction verifier uses the timestamp
of the native save and checks it against the ZIP and extracted file.
`editor_edit` in the capture manifest identifies the observed method.
The standard macOS 15 matrix uses its driver-written editor fixture.

The [native TextEdit replay](https://github.com/stokaro/arcforge/actions/runs/49064694693/artifacts/16655417831)
passed at `1690897d`, which adds only the hosted probe workflow to
`f16b67e4`. TextEdit saved the matched temporary document with a new file
identity. The independent ZIP and filesystem checks verified the edited
bytes and save time, and both ZIPs stayed unchanged during extraction.

The [standard macOS 26 replay](https://github.com/stokaro/arcforge/actions/runs/49072157752/artifacts/16659176320)
repeated this on `7dccece4`: TextEdit replaced the matched working copy
with 46 bytes, and the independent extractor verified the new bytes and
timestamp while both ZIPs stayed unchanged. The pointer replay opened the
dropped ZIP in the same workspace, presented the native Add review for a
dropped text file, and verified the saved payload and untouched input with
Python's `zipfile`.

The isolated GitHub-hosted Windows jobs require Notepad for scene 109
with `ARCFORGE_CAPTURE_NOTEPAD=1`. ArcForge uses the system's default app
for the text file. The observer requires a Notepad window displaying the
guide's unique marker before it sends Ctrl+S. It closes the saved document
and verifies the expected bytes at the temporary path. The manifest records
whether the editor changed the file identity and uses the actual save time
for the ZIP and extraction checks. Windows captures without this setting
keep the driver-written edit.

The [Windows x64 job](https://github.com/stokaro/arcforge/actions/runs/49069220087/job/150938636967)
passed at `25f4319c` using the focused classic Notepad Edit control. It
matched the edited document and verified 71 saved bytes at the original
working-copy path. Notepad kept the file identity, and the independent
ZIP and filesystem checks verified the same timestamp and payload, with
both ZIPs unchanged during extraction.
[Capture manifest and native frames](https://github.com/stokaro/arcforge/actions/runs/49069220087/artifacts/16657368706).

Set `ARCFORGE_CAPTURE_MOUSEPAD=1` with `scripts/run_linux_gui_capture.sh`
to require a real Mousepad save in the private X11 capture session. This
mode needs Mousepad, `python3-pyatspi` and `at-spi2-core`. It matches the
guide's unique text in the focused editor before sending Ctrl+S and checks
the exact bytes, file identity, and save time used in the ZIP replay.

The capture passed on hosted Linux [x64](https://github.com/stokaro/arcforge/actions/runs/49074622379/artifacts/16659474508)
and [ARM64](https://github.com/stokaro/arcforge/actions/runs/49074622379/artifacts/16659589505)
at `aac22687`. Mousepad saved 71 bytes. The independent ZIP and filesystem
check matched the saved text and modification time after extraction and
confirmed that the source and saved ZIPs stayed unchanged during extraction.
The standard Linux capture now requires the real editor.

The standard Linux capture also sets `ARCFORGE_CAPTURE_ACCESSIBILITY=1`.
In the private X11 session, scene `63-restored-workspace` reads the real
AT-SPI2 tree for the captured process and window. The report must expose
one tree table named Archive contents and the same selected, focusable
Guide.txt row. It records this under `workspace_accessibility` without
sending input to the window.

Both [Linux x64](https://github.com/stokaro/arcforge/actions/runs/49096163455/artifacts/16669607512)
and [Linux ARM64](https://github.com/stokaro/arcforge/actions/runs/49096163455/artifacts/16670450632)
passed at `615d1fd68`. Each manifest matches the PID and title of the
restored window and records Guide.txt as selected, focusable, focused, and
showing in the real AT-SPI2 tree. The captured Outline rectangle also
matched the corresponding pixels before the resize and zoom sequence.

The X11 runtime also needs `libxkbcommon-x11-0` on Ubuntu. The general
`libxkbcommon-dev` build dependency does not supply that dynamically loaded X11
library; a successful headless build or `--version` check cannot detect its absence.

```sh
bash scripts/run_linux_gui_capture.sh \
  --target x86_64-unknown-linux-gnu --directory target/native-gui/linux-review
```

The wrapper waits for Openbox's actual EWMH ownership and the portal's D-Bus
FileChooser interface before launching the capture. This is an actual X11 client
rendered by the shipping backend in a 1600 × 1000 virtual display, with Openbox
frames and a GTK system dialog. It does not establish behavior on a physical
monitor, a particular GPU, Wayland, GNOME or KDE. Windows and macOS CI launch
directly in their hosted native sessions; the runtime log and the resulting pixels
establish success. The Windows listing-dialog observer is restricted to the
Windows GitHub Actions desktop; the example helper invocation below documents
that CI step.

On Windows, CI explicitly prepares the pinned Mesa software OpenGL driver
described below. The window and production Glow/WGL backend remain native;
software OpenGL is recorded as part of the runtime evidence.

On the GitHub-hosted Windows ARM64 runner, native GUI capture, marquee and
archive-open scrolling each execute inside a temporary Win32 input desktop.
The archive row menu replay uses that desktop on both Windows architectures.
This keeps system onboarding windows from taking foreground focus during a check.
The launcher verifies the active desktop, waits for the check to exit, and
restores the original desktop before the next CI step. A blocked pointer test
fails the ARM64 job and retains the reason in its report. The standard artifacts
contain the native frames, check output, and desktop logs.

The Windows input check records `find-a-command-windows.png` and the
`find_command` section of `marquee.json`. It opens **Help > Find a
command…** through the native menu, checks that the archive window owns the
dialog and waits for it, and that the search field has the focus. Typing
narrows the list, the first Escape brings every command back, and the second
returns to the archive. Ctrl+Shift+P then opens the dialog again, Enter runs
**Select all**, and the status bar shows every entry selected.

On Windows, scenes 00, 01, 02, 03, 41, 61, 65, 70, 71, 95 and 113 also attempt a full
foreground window capture. The observer verifies the process, title, stable
DWM bounds, and whether the caption is integrated or has the attached fallback
menu. It records the display DPI and caption button hit codes. Review the title row
and command strip in the composed image. An unavailable observer records its
reason alongside the client capture.

Every completed capture contains these client scenes and the native listing
Save dialog on all three OSes. The harness sets the light appearance whatever
the runner's system uses. Scenes 41–43 switch to dark, and each scene's
metadata records the theme it was drawn in. A dark scene's client image, its
native menu and, on macOS and Linux, its alert must have a mean luma below 100
of 255, which a light capture cannot meet; the run records each value. The
Windows task dialog has no dark style, so scene 42 records it as light. The Open and ZIP Save As panel scenes remain
macOS-specific.

| Scene | Actual selected entry | Required worker result |
| --- | --- | --- |
| `client/00-fresh-start.png` (all OSes) | None | The window of the new process before anything is opened: Files with its places scanned, the drop target, Open Archive… and New Archive… enabled (AppKit buttons on macOS), and the empty Inspector. No archive was opened in the process. Scene 01 then opens `workspace-demo.zip` from this window; only the separate macOS outline scroll launch starts with its archive open |
| `client/01-text-preview.png` | `Documents/Guide.txt` | Complete UTF-8 text preview with verified CRC32 |
| `client/159-filtered-workspace.png` | `Documents/Guide.txt` | In the same window, dispatch the archive search command with `guide`, wait for the filtered rows to paint and select the guide again. Check the applied query, only visible file, verified preview, process, snapshot, selected ID, size and pane widths. The client also reports a comparable native window ID on macOS. Clear the query before scene 61. This is a command replay. The packaged keyboard tests exercise the actual search field separately. |
| `01-text-preview-native-window.png`, `159-filtered-workspace-native-window.png`, `02-image-preview-native-window.png`, and `41-dark-staged-changes-native-window.png` (Windows) | Synthetic text, image, and staged entries | The observer verifies the foreground window, its owning process, the Win32 menu bar, and the Common Controls toolbar before recording the composited window. Client PNGs remain available for the rendered Inspector. |
| `61-compact-toolbar-native-window.png` (macOS) | `Documents/Guide.txt` | The same AppKit window and archive at 900 points wide. The controller checks that the content spans the full width below the toolbar in this and the 1280-point text scene. |
| `62-zoomed-workspace-native-window.png` (macOS) | `Documents/Guide.txt` | The 900-point window at 2x ArcForge UI zoom, with both panes still visible and the archive viewport at least 280 UI points wide (within one point for rounding). The controller restores the original zoom, window width, and pane widths before opening the row menu. |
| `63-pane-motion-native-window.png` (macOS) | `Documents/Guide.txt` | The visible Sidebar toolbar item closes and reopens Files twice. The installed View menu starts closing Files, and the AppKit Command-B equivalent reverses it in motion. The visible Inspector toolbar item closes and reopens the inspector. Client metadata records pane fractions, timestamps, reserved layout space, the AppKit motion preference, the original text selection, and the restored sizes. With Reduce Motion off, each full transition must retain at least eight intermediate rendered frames and last 0.18–0.40 seconds around the 0.25-second target. With Reduce Motion on, intermediate frames fail. The full window frame shows the settled state. |
| `61-compact-toolbar.png`, `62-zoomed-workspace.png`, and `63-restored-workspace.png` (Windows and Linux) | `Documents/Guide.txt` | With both panes open, resize the native window to 900 points, raise app zoom to 2×, then restore the starting zoom and window size. The observer checks the reserved archive width at 2× and the same archive, entry, and pane widths after restoration. These frames record the client area. |
| `client/11-entry-context-menu.png` | `Documents/Guide.txt` | Secondary-button input opens the selected row's menu: drawn in the client image on Linux; on macOS and Windows the platform's own menu, captured as `11-entry-context-menu-native-menu.png` |
| `client/12-rename-editor.png` | `Documents/Guide.txt` | The focused inline editor presents the original basename |
| `client/13-staged-rename.png` | `Documents/Handbook.txt` | The renamed item retains its identity and the workspace reports one pending rename |
| `client/10-open-in-default-app.png` | `Documents/Handbook.txt` | The file opens under its staged name with the original CRC-verified payload |
| `client/02-image-preview.png` | `Photos/Color-study.png` | Complete verified preview and decoded 960 × 640 PNG texture |
| `client/39-background-context-menu.png` | None | Secondary-button input below the rows clears the selection and opens the folder menu: drawn on Linux; on macOS and Windows captured as `39-background-context-menu-native-menu.png` |
| `client/40-unselected-row-menu.png` | None | One file selected, secondary-button input on another file: macOS keeps the selection and rings the clicked row; Windows and Linux select it. The menu acts on the clicked row; on macOS and Windows captured as `40-unselected-row-menu-native-menu.png` |
| `client/41-dark-staged-changes.png` | `Documents/README.txt` | Scene 38's staged changes in the dark appearance, chosen as View > Appearance does but not saved, with the moved README selected and its CRC-checked text preview shown |
| `42-dark-discard-prompt-native-window.png` (all OSes) | None | Close Archive with those changes presents the native unsaved-changes alert in the dark appearance; the harness answers Cancel |
| `client/43-dark-row-menu.png` | `Documents/README.txt` | Secondary-button input on the selected README opens its row menu in the dark appearance: the AppKit and Win32 menus captured as `43-dark-row-menu-native-menu.png`, the drawn menu inside the client image on Linux |
| `client/03-empty-window.png` | None | Closed document, cleared selection/preview, no pending picker, back in the light appearance |
| `82-open-as-alert-native-window.png` (all OSes) | None | From the empty window, opening `Cover.png`, which the harness writes as a PNG signature and zeros up to byte 1,024 followed by the demo archive, presents the native alert “Cover.png” has an archive inside it. with Open as ZIP first (Open in Default App follows where the platform lists an image application), the ZIP at byte 1,024 named in its text, the interpretation `zip@1024` in its details (on macOS behind a closed Details disclosure, #504) and no error bar behind it. It asks a question, so Windows shows it without the error icon. Nothing opens until the ZIP is chosen (#53); the harness captures the alert and answers Cancel, which leaves the window empty for scene 169 |
| `169-pdf-alert-native-window.png` (all OSes) | None | From the empty window, opening `Report.pdf`, a copy of [files.pdf](../tests/fixtures/pdf/files.pdf), presents the native alert “Report.pdf” is not an archive, but ArcForge can look inside. It offers Look Inside (Look inside on Windows) first, which lists the files in the document (#1072), and then the application for documents, if the platform lists one. It asks a question, so Windows shows it without the error icon. The harness captures the alert and answers Cancel, which leaves the window empty for scene 86 |
| `86-missing-volume-alert-native-window.png` (all OSes) | None | From the empty window, opening `Volume sets/Holiday.part1.rar`, the first volume of a three-volume RAR set whose second volume the harness leaves out (copies of rars's `rar50/multivol.part1.rar` and `part3`), presents the native alert “Holiday.part1.rar” needs its volume 2, which is missing. Its text names `Holiday.part2.rar` and the folder that was searched, and it offers Choose File… first (Choose file… on Windows), which opens the platform's open panel for that volume, then the file manager's Show action; the technical reason is attached (#84). Nothing opens and nothing beside the set is read. The harness captures the alert and answers Cancel, which leaves the window empty for scene 45, and checks that the volume files are unchanged and that `Holiday.part2.rar` did not appear |
| `96-split-zip-missing-native-window.png` (all OSes) | None | Opening `Missing ZIP volume/Field.z01` from the empty window names missing volume 2, `Field.z02`, and offers Choose File… and the system file manager action. The observer cancels. |
| `97-split-zip-damaged-native-window.png` (all OSes) | None | Opening `Damaged split ZIP/Field.z01` from the empty window refuses the set because volumes 1 and 2 are out of order. The alert offers the system file manager action and Cancel. The observer cancels. |
| `107-memory-open-alert-native-window.png` (all OSes) | None | From the empty window, opening `Storage scene fixtures/Long Window.zst` (#579), which the harness writes as one Zstandard frame with a 512 MiB window, no content size and one raw block of text, as a program writing from a pipe leaves it. The capture build says 64 MiB is available through a capture-only source in the core (`arcforge_core::archive::memory::capture_memory`, compiled only with the `native-capture` feature), so the alert asks whatever the runner has. The open stops before decoding with “Long Window.zst” needs 514 MiB of memory to open., the amounts in the detail and the technical reason under Details, and offers Open Anyway (Open anyway on Windows) and the system file manager action. The readiness record requires exactly those actions, the question on the status line and no error bar. The observer activates Open Anyway. |
| `128-memory-opened.png` | None | The fixture opens as a single-entry archive with the memory allowance it asked for. ArcForge then closes it so scene 45 starts with an empty window. |
| `45-open-failure-alert-native-window.png` (all OSes) | None | From the empty window, opening `Download.zip`, which the harness cuts from the demo archive before its central directory, presents the native alert “Download.zip” is incomplete. with Scan for Entries first and the technical reason under Details (closed on macOS, #504). The readiness record requires an empty error bar, since the alert shows the reason itself. The harness captures it and answers Cancel |
| `client/65-scanned-archive-info.png` | None | After scene 45's alert is canceled, the harness runs the scan that the alert's Scan for Entries runs on the same `Download.zip` and chooses the inspector's Info tab. The readiness record requires the `zip-scan` provider, the `zip-recovered` format, the Implementation row "Native Rust, bundled" and a reason that says saving is not supported, all read from the format support records. It also checks the count and read-only notice in the status row, the separate damage warning and an explicit null workspace error. |
| `108-memory-alert-native-window.png` (all OSes) | None | The same file opens in place of scene 65's archive while the capture source says 64 GiB is available, so the open passes on any runner; then the source says 64 MiB and the capture chooses Test Archive. The test stops before decoding, and the memory alert asks Allow ArcForge to use 514 MiB of memory? with Continue and Cancel; the detail names the amounts and says nothing has been written. The readiness record requires the open file, the question, the amounts, Continue as the only action before Cancel, the warning kind and the refusal on the error bar behind the alert. The observer activates Continue. |
| `129-memory-test-completed-native-window.png` (macOS), `129-memory-test-completed.png` (Windows and Linux) | None | Test Archive finishes on the same snapshot with the agreed allowance and verifies every fixture byte. On macOS, the harness captures the AppKit success sheet and presses Return on its **OK** button. It verifies the original stream bytes after both approved operations. |
| `156-memory-extract-cancel-native-window.png` (all OSes) | None | Open a second copy of the checksummed frame in `Storage scene fixtures/Memory replay` with 64 GiB available. Extract into that folder with 64 MiB available. The capture chooses the ordinary extraction without metadata, checks the folder contains only the source and dismisses the memory question through Cancel. |
| `157-memory-extract-alert-native-window.png` (all OSes) | None | Repeat on the same document. The workspace must ask again. Verify the untouched destination and source, then activate **Continue** in the native alert. |
| `158-memory-extracted-native-window.png` (all OSes) | None | Require the approved amount and a completed report on the same document. Independently compare every byte of the only output, `Long Window`, with the expected line. Dismiss the report with **Done**, restore the platform’s memory measurement and verify both source copies and the output again at the end of the run. |
| `46-test-damaged-alert-native-window.png` (all OSes) | None | Opening `Damaged.zip`, which the harness derives from the demo archive by inverting one byte in the middle of `Documents/Guide.txt`'s data, and choosing Test Archive presents the native alert “Damaged.zip” has a damaged entry. with Select Damaged Entries and OK; the readiness record names the entry in the details, the error kind (the icon the Windows task dialog shows) and OK as the last button, and the harness captures the alert and answers OK |
| `client/47-before-add.png` | None | The original light archive outline before the review |
| `64-write-limits-native-window.png` (all OSes) | None | The system ZIP Write Limits dialog shows No Limits as active, every Standard and Large Archives budget, and the two native actions that select them. Windows writes the title and buttons in sentence case (ZIP write limits, Use standard, Use large archives), as New Archive does, and its observer checks them with `-WriteLimits` (#502). The original archive outline remains open behind the dialog, and the harness answers Cancel. |
| `48-add-review-native-window.png` (all OSes) | None | The native Add and Replace dialog shows the root scope, a synthetic Agenda.txt, and No Limits still active after the preceding ZIP Write Limits dialog was canceled. The harness passes the file to the production drop handler, waits for the disk scan, and cancels the verified owned dialog. On macOS, `48-add-workspace-native-window.png` captures the visible parent window with the AppKit sheet open. |
| `client/49-add-cancelled.png` | None | Cancel returns to the same outline and reports that the archive is unchanged. All three readiness records show the same original rows, and the harness verifies the ZIP bytes throughout. |
| `50-save-review-native-window.png` (all OSes) | None | Save As to an existing synthetic ZIP asks the native Replace File question after the worker verifies the candidate. Cancel is the default button, so Return keeps the existing file; on macOS the readiness record names the AppKit sheet's default button and must name Cancel. The fixture caps the review wait at 18 seconds. The observer captures the owned dialog and lets it expire. |
| `client/51-save-review-expired.png` | None | The dialog is gone and the rename remains staged. The driver verifies the source and target ZIP bytes and checks that the private stage was removed. Windows observes the exact native owner becoming enabled and verifies foreground restoration for a foreground dialog. When the same unrelated window retains foreground ownership, the runner records the archive recovery separately. |
| `52-add-picker-native-window.png` (Windows and Linux) | None | ArcForge asks the owned Add Files picker. The observer verifies the native picker and selects the fixture Agenda.txt through the Windows File name field or the GTK location entry. |
| `53-add-picked-review-native-window.png` (Windows and Linux) | None | The real disk-input worker presents the owned native review with Archive root, Agenda.txt, and Stage Changes. The observer invokes the verified Windows button or GTK mnemonic. |
| `client/54-add-staged.png` (Windows and Linux) | None | The native answer stages Agenda.txt and enables Save. The source archive and disk input retain their original bytes. |
| `55-new-archive-review-native-window.png` (all OSes) | None | The New Archive worker plans the synthetic Agenda.txt. The owned dialog shows its proposed entry and default ZIP settings, with three actions besides Cancel (#502): Choose Destination, Add More Inputs and Options. The readiness record lists the settings behind Options: Compression, One ZIP per Input and ZIP Write Limits. The observer chooses Choose Destination. |
| `56-new-archive-format-native-window.png` (all OSes) | None | Choose Destination opens the platform save panel, titled Create Archive (Create archive on Windows) and named Agenda.txt.zip. Its Format control lists ZIP, 7z, RAR, CAB, TAR, TAR with each of seven compressions and, because the plan is one file, the seven single-file formats, with ZIP selected: an accessory pop-up on macOS, the file types on Windows and the portal filters on Linux (#502). The readiness record lists the types; on macOS the driver also reads the pop-up items from the sheet. The panel is canceled, which returns to the review. |
| `57-new-archive-method-native-window.png` (all OSes) | None | The capture chooses Options and then Compression in that review before it is shown again. The native dialog Compression Method offers the ZIP methods Deflate and Store, and Cancel; another type is chosen in the save panel. The observer selects Store, and the capture answers ZIP Compatibility with Automatic. |
| `58-new-archive-destination-native-window.png` and `59-new-archive-error-native-window.png` (all OSes) | None | The review shows Store and ZIP64 when needed. After the observer chooses a destination, the capture supplies a fixture path that already exists. The ZIP worker refuses it, and the same review offers retry with the original document and staged edits intact. |
| `client/60-new-archive-created.png` (all OSes) | None | The retry supplies a fresh path. ArcForge opens the verified Meeting Pack.zip with Agenda.txt and no unsaved changes. The driver checks the prior ZIP, input, and occupied name throughout. Python zipfile verifies the new ZIP and a CLI archive using the same options. |
| `66-new-stream-default-level-native-window.png` and `67-new-stream-level-native-window.png` (all OSes) | None | New Archive plans the same Agenda.txt from the clean Meeting Pack.zip. The capture answers the review with Choose Destination and the save panel with XZ file and Agenda.txt.xz before the panel is shown, through the ordinary panel result; scene 56 already shows the panel. The XZ levels follow with the default first and at most three buttons besides Cancel: Level 6 and Other Levels, then Level 0, Level 1 and Other Levels. The observer selects Other Levels, then Level 0. |
| `68-new-stream-review-native-window.png` (all OSes) | None | The review is titled Review New Compressed File and shows XZ level 0 and One file, without a ZIP, with the stream's metadata policy. The row names Agenda.txt without ZIP time or permissions, and the actions are Choose Destination, Add More Inputs, Options and Cancel; Options opens the level at once, the stream's one setting. The observer chooses a destination, and the capture supplies Agenda.txt.xz. |
| `client/69-new-stream-created.png` (all OSes) | None | ArcForge opens the verified Agenda.txt.xz as one Agenda.txt row with the lzma2 method, and the Info tab lists the stream's CRC-64 check. The driver checks that Agenda.txt is unchanged and that no stream exists before this scene. The stream must equal the CLI's `create --format xz --level 0` output byte for byte, test as verified and decode with Python's lzma module. |
| `94-separate-streams-review-native-window.png` (all OSes) | None | Captured between scenes 69 and 155 (#379). From the clean Agenda.txt.xz, New Archive plans Agenda.txt and the Station Log folder. Before either review is shown the capture chooses Options, One ZIP per Input, then Options, Format, gzip Files and Level 6, through the ordinary choice handler. The native warning dialog Review New Compressed Files (Review new compressed files on Windows) shows gzip level 6 · Each file on its own, without a ZIP, 1 item will be skipped., the note that each gzip file is verified and saved separately, and the note that a selected folder is skipped because each gzip file holds one file. The rows name Agenda.txt.gz and list Station Log/ as skipped with the reason. The actions are Use Eligible Items, Add More Inputs, Options and Cancel; the readiness record lists Format, Compression and Combine in One ZIP behind Options. The observer cancels. The driver checks that Agenda.txt and the Station Log files are unchanged, that no Agenda.txt.gz exists, and that scene 69's stream is still the open document; scenes 155 and 70 check again that nothing was written. |
| `155-created-links-review-native-window.png` (all OSes) | None | Captured between scenes 94 and 70 (#867). The harness writes the folder Linked Notes with `readme.txt`, a symbolic link `latest` to it and a link `hosts` to `/etc/hosts`, or to `C:\Windows\win.ini` on Windows; a link it cannot make stops the run. From the clean Agenda.txt.xz, New Archive plans the folder with the default ZIP settings. The native warning dialog Review New ZIP Archive (Review new ZIP archive on Windows) lists `Linked Notes/latest · Link to readme.txt` without a warning and `Linked Notes/hosts · Link to /etc/hosts · absolute target` (`C:/Windows/win.ini` on Windows), and says in full that the absolute link is stored as tar stores it, so the archive shows a path of this computer, and that ArcForge's extraction does not create it. The actions are Choose Destination, Add More Inputs, Options and Cancel, with Compression, Password, One ZIP per Input and ZIP Write Limits behind Options. The observer cancels; on Windows and Linux the driver requires the Cancel button or the window's close request, never an action. The driver checks that scene 69's stream is still the open document, that no `Linked Notes.zip` exists and that the folder keeps its file and links, and then removes the folder, so that no link stays in the capture folder and Files in scene 79 lists that folder as before. Scene 70 checks again that nothing was written. |
| `client/70-rar-entry-details.png` (all OSes) | None | ArcForge opens `Field Notes.rar` in place of the clean Agenda.txt.xz. The harness decodes it from `tests/fixtures/rar-field-notes.hex`, the archive RAR 6.24 made with a recovery record, solid compression and a comment, and checks its SHA-256 before the run. The capture expands Field Notes/Data, selects readings.csv and shows the File tab. The readiness record requires the `rars` provider, the `rar5` codec, the recorded CRC32 e9e84636, the 1629-byte CRC-checked text preview, and the RAR rows Method Normal, Dictionary 1 MiB, Solid No and Host OS Unix. Where the inspector has tabs it also records the File tab's layout: the preview height and floor, the property row height and whether the closed Filename and archive metadata header is in view. Windows and Linux must record it, and on Windows the preview must be at least 100 points with the header in view (#435), unless the preview is at its floor and the compact rows still do not fit, when the tab scrolls. |
| `client/71-rar-archive-info.png` (all OSes) | None | The same snapshot with the selection cleared and the Info tab chosen. It lists Version RAR 5, Solid Yes, Recovery record Yes, Content encryption No, Header encryption No and Dictionary 1 MiB, the Implementation row "Native Rust, bundled" and no unavailable operation, because Save edits RAR. The archive comment is not part of this scene: the Info tab does not draw it, and the File tab shows it only with no selection. |
| `72-new-rar-solid-native-window.png` (all OSes) | None | New Archive plans the Station Log folder, which the harness writes, from the clean Field Notes.rar. The capture answers the review with Choose Destination, the save panel with RAR archive, then RAR 4 and Normal before any of those dialogs is shown, through the ordinary choice handler; scene 56 shows the panel. The native warning dialog Solid Compression explains solid compression and says that programs built on libarchive cannot open solid RAR 4 archives. The observer selects Solid. |
| `93-new-rar-options-native-window.png` (all OSes) | None | Captured between scenes 72 and 73. Once the observer chose Solid, the capture chooses Options in the planned RAR review before it is shown (#502). The native dialog RAR Options (RAR options on Windows) states RAR 4 · Normal · Solid · RAR archive and No password., and offers Compression, Password, More Options and Cancel; More Options holds Volumes and Recovery. The observer cancels, which goes back to the review that scene 73 shows. |
| `73-new-rar-review-native-window.png` (all OSes) | None | The review is titled Review New RAR Archive, uses the warning icon, and shows 3 entries, RAR 4 · Normal · Solid · RAR archive, No password., the RAR metadata policy, the same libarchive warning and the Station Log rows. The actions are Choose Destination, Add More Inputs, Options and Cancel (#502); the readiness record lists the settings behind Options as Compression, Password, Volumes (#84) and Recovery (#83), without One ZIP per Input. The observer cancels, so no RAR is written. |
| `74-encrypted-open-alert-native-window.png` (all OSes) | None | ArcForge opens `locked.rar`, a copy of rars's `rar50/header_encrypted.rar`, in place of the clean RAR. Its list of entries is encrypted, so instead of a failure alert the platform's password prompt (#49) asks: the AppKit sheet with a secure text field on macOS, ArcForge's Win32 password dialog captioned ArcForge on Windows, and the GTK alert helper with a password entry, also captioned ArcForge, on Linux. The heading is Enter the password for “locked.rar”., the detail Its list of files is encrypted. ArcForge keeps the password only while the archive is open., with one Password field, no confirmation field, and OK and Cancel. The readiness record holds the request as the shell received it and requires the window's status to repeat the heading and no document to be open. The macOS harness ends the sheet with Cancel; on Windows and Linux the observer verifies the single secure field and OK and Cancel, captures the dialog and cancels it without typing. Scene 81 starts only once Cancel has left no document open and the status says “locked.rar” was not opened without its password. |
| `81-wrong-password-retry-native-window.png` (all OSes) | None | Captured right after scene 74. The capture opens `locked.rar` through the ordinary worker with a wrong password that it holds only in memory. The archive's password check value refuses it, and the failed open asks again: the same prompt, now with the detail The password is not correct. Try again. The request is marked as a retry: the macOS sheet uses the warning style and the GTK alert marks the field, while the Windows dialog shows the detail alone. The observer cancels it as in scene 74, and scene 75 starts only once Cancel has left the file closed with the same status. The driver fails the scene if its record contains the wrong password anywhere. After each of scenes 70 to 74 and 81 the driver checks that both RAR fixtures, the Station Log files and scene 76's review target are unchanged and that the directory holds no other RAR. |
| `client/75-rar-staged-edit.png` (all OSes) | `Field Notes/About.txt` | After scene 81's password prompt is canceled, ArcForge opens `Field Notes.rar` again. The capture expands every folder, deletes Journal/2026-11-28.txt with the ordinary Delete command, renames README.txt to About.txt and selects About.txt in the File tab. The readiness record requires one pending deletion and one pending rename, the expanded rows with each folder once and the rename marker on About.txt alone, About.txt's 368-byte CRC-checked text preview and the archive comment, and the File tab's layout under the same rule as scene 70; scene 78 waits for it too. |
| `76-rar-save-review-native-window.png` (all OSes) | `Field Notes/About.txt` | Save As of those edits to `Field Notes copy.rar`, a copy of rars's `rar50/multifile.rar` that the harness writes, presents the native review once the worker has written and verified the RAR stage. For an existing file the question is Replace this file? with Replace File and Cancel and the warning icon; the detail names the target and says the save replaces it, and the status line names the format: Review the RAR metadata before saving. Cancel is the default button, and on macOS the readiness record must name Cancel as the AppKit sheet's default button. The driver checks that the private stage exists while the review is open. The observer cancels it, so no review expiry is waited for: on macOS the capture presses Escape in the sheet, which has to choose Cancel. |
| `client/77-rar-save-canceled.png` (all OSes) | `Field Notes/About.txt` | The review is gone, the status says Save canceled. Your changes are still staged., and both edits stay staged on scene 75's snapshot. The driver checks that `Field Notes.rar` and `Field Notes copy.rar` keep their bytes and that the private stage was removed. |
| `client/78-rar-saved-copy.png` (all OSes) | `Field Notes/About.txt` | Save As to the new name `Field Notes edited.rar` writes the edits and opens the saved copy: six entries, no staged changes, the same expanded rows without markers, About.txt with its CRC-checked preview, and the comment. The readiness record keeps the status the save reported, Saved Field Notes edited.rar · 1 renamed or moved · 1 removed, before the folders were expanded. A review here fails the scene. After the run, `afc list --container` must show the source's entries less the deleted file and with About.txt in place of README.txt, in the same order and with the same kinds, sizes, CRC32s and times; `test` must report it verified; and `info` must read back the comment, RAR 5, Solid Yes and Recovery record Yes. The driver also checks that the source, the review target and the other RAR fixtures are unchanged and that no stage is left. |
| `client/79-files-sidebar-archives.png` (all OSes) | None | Files lists RAR archives and compressed single files next to ZIP archives (#433). With scene 78's saved copy still open, the capture runs the Files row menu's Pin Folder to Sidebar and Expand Folder actions on the capture folder, so the pinned place carries that folder's name. The scene waits until the place is Available and its scan has finished complete, then scrolls Files so that the four RAR files, `Agenda.txt.xz` and the nearest ZIP row are fully in view: with the pinned folder's row at the top when they fit below it, otherwise centered, as on the 960×671 Windows window. The readiness record holds the folder's rows (folders end in `/`) and the rows fully in view. The driver requires the four RAR files, `Agenda.txt.xz` and a ZIP among the rows in view, the `Station Log/` folder among the rows, an archive count equal to the file rows, and no row for `Agenda.txt`, an image, a log or a JSON record. Every row must name a folder or file in the capture folder, and every folder and every ZIP, RAR, XZ and gzip file there must have a row. Scene 87's `Field Notes.tar.gz` is in the folder from the start, so Files lists it between the RAR files. It also checks that scene 78's snapshot is still open, that the RAR fixtures, the review target, the saved copy and `Agenda.txt` are unchanged, and that no stage is left. |
| `client/105-archive-search-status.png` (all OSes) | None | The status line while an open looks for an archive after a program (#563). Before the run the harness writes `Field Notes Setup.exe`: the stub of scene 80, the first bytes of a Windows program, then zeros to 3 MiB, followed by the bytes of `Field Notes.rar`. The search for the archive reads more than 1 MiB, so it reports what it has read. The capture opens the file in place of scene 79's saved copy and holds the open's worker after the first report of the search with some bytes read: the open keeps running, Stop stays available, and the status line reads Looking for the archive… followed by the bytes read of the bytes it will read, for example 64.0 KiB of 3.0 MiB. The hold exists only in capture builds; it paces the real open, whose own report the window shows. The readiness record requires no open document, the open still running, no error, a scan total over 1 MiB and at least the program's length, bytes read between none and all, and the status text the held report gives. The next scene releases the hold, the open finishes, and scene 80 opens the short self-extractor in its place. The driver records the file's SHA-256 and checks after this scene, after scene 80 and after the run that it is unchanged and that no stage is left. Files does not list `.exe` files, so scene 79's rows stay the same. |
| `client/80-sfx-archive-info.png` (all OSes) | None | ArcForge opens a self-extracting RAR (#423) in place of scene 105's self-extractor, which replaced scene 79's saved copy. Before the run the harness writes `Field Notes SFX.exe`: a synthetic 4,096-byte program stub, the first bytes of a Windows program and then zeros, followed by the bytes of `Field Notes.rar`. No RAR self-extractor module is used. The file has this name on every OS: the stub imitates a Windows program, and Files does not list `.exe` files, so scene 79's rows stay the same. With nothing selected, the Info tab lists Version RAR 5, Self-extracting Yes, Archive starts at byte 4,096, Solid Yes, Recovery record Yes, Content encryption No, Header encryption No and Dictionary 1 MiB, the Implementation row "Native Rust, bundled" and no unavailable operation, because Save keeps the program in front of the edited archive. The readiness record requires the `rars` provider, the `rar` format, 7 entries, no selection, the Info tab, and an archive start equal to the stub's length. The driver records the file's SHA-256 before the run and checks after the scene and after the run that it is unchanged, that the RAR fixtures are unchanged and that no stage is left. It also checks that the scene no longer shows scene 79's snapshot. |
| `83-changed-copy-question-native-window.png` (all OSes) | None | Quitting with a temporary copy changed in another app (#39). The window still holds the two copies of Handbook.txt that scene 10 handed to the default app; closing the archives did not release them. The capture appends a line to the second copy, as an editor saving it would, and asks to quit the way closing the window does. The unchanged copy is removed at once, and the native alert asks Do you want to keep the changes made to “Handbook.txt”?, with the detail It was opened from “workspace-demo.zip” and changed in another app. ArcForge deletes its temporary copies when it quits., the warning icon, and Keep…, Delete (the destructive action) and Cancel. The readiness record requires one copy asked about, quitting in progress and no other copy held; the driver checks that the recovery root holds only the changed copy and that it ends with the appended line. The observer cancels, which cancels quitting with the status Quitting was canceled. The temporary copies are kept. The capture then restores the copy's bytes and modification time, so it is unchanged again and is removed when the capture quits. |
| `84-recovery-alert-native-window.png` (all OSes) | None | The startup offer of work a crashed session left (#39). With scene 80's `Field Notes SFX.exe` still open, the capture starts a second session in the same recovery root, copies Field Notes/Data/readings.csv into it, appends a line to the copy and ends the session without a decision: its lock is released and its folder stays, as a process that crashed leaves them. It then runs the scan the desktop runs when it starts. The native alert asks Do you want to recover 1 file from a session that ended unexpectedly?, names “readings.csv” from “Field Notes SFX.exe”, uses the warning icon, and offers Recover…, Discard (the destructive action) and Cancel. The readiness record names the ended session's folder, and the driver checks that it holds the changed copy next to scene 83's copy, which is unchanged again. The observer cancels, and the status says the files are kept and offered again at the next start. The capture then deletes the session through the same discard that Discard runs. Scene 85 starts only after the window has handled the observer's answer and the session is gone; an answer other than Cancel or Discard, or a session that cannot be deleted, fails the run. |
| `client/85-volume-set-info.png` (all OSes) | None | ArcForge opens a RAR volume set from its last volume (#84) in place of scene 80's archive, which scenes 83 and 84 keep open. Before the run the harness copies the six volumes RAR 7 wrote as rars's `rar50/solid_multivol.part01.rar` to `part06` into the capture folder's `Volume sets` folder as `Survey.part01.rar` to `Survey.part06.rar`, so Files in scene 79 shows one folder row for them, and opens `Survey.part06.rar`. With nothing selected, the Info tab shows Volumes 6, Volume names, Volume files with each volume's name and size, Size of all volumes, Opened from volume 6 (Survey.part06.rar), Solid Yes and Dictionary 1 MiB, and saving is unavailable because a volume set is read only. The readiness record requires the `rars` provider, the `rar` format, 2 entries, no selection, the Info tab, the six volumes in order and the opened volume. The driver records every volume's SHA-256 before the run and checks after scenes 85 and 86, after scenes 89 to 92 with the recovery fixtures beside them, and after the run that none changed and that no stage is left beside them |
| `client/87-compressed-tar-entry.png` (all OSes) | None | ArcForge opens a TAR in gzip in one step (#79), in place of scene 85's volume set. Before the run the harness writes `Field Notes.tar.gz` with the `tar` 0.4 crate and flate2, not with ArcForge: two folders, then `Field Notes/About.txt` and `Field Notes/Data/readings.csv` with USTAR headers, each after PAX records for its time (2025-11-30 00:00:00.25 UTC) and the extended attribute `user.origin`, owners 0 and unnamed, and a gzip header that names `Field Notes.tar`. The capture expands Field Notes/Data, selects readings.csv and shows the File tab: Member type File, Header USTAR, Name stored in Header, Mode 0644, Owner 0, Group 0, Modified (exact) to the quarter second, the extended attribute, and the header offset 3072, with the 31-byte text preview. A TAR records no checksum of a file, so the CRC row says Not recorded and the preview is not reported as CRC-checked. The readiness record requires the `tar-rs` provider, the `tar-pax` format, 4 entries and the deflate codec of the gzip around the TAR. The driver records the file's SHA-256 before the run and checks after the scene and after the run that it is unchanged and that no stage is left, and that the scene no longer shows scene 85's snapshot. |
| `client/88-compressed-tar-info.png` (all OSes) | None | The same snapshot with the selection cleared and the Info tab chosen. It lists TAR format PAX, Compression gzip stream, Check CRC-32 and size of each gzip member, Stored name Field Notes.tar, Decoded size 6 KiB (6,144 bytes) and End of archive Two zero blocks, without the Volumes and encryption rows a TAR cannot have, the Implementation row "Native Rust, bundled" and no unavailable operation, because Save edits the TAR and writes it in gzip again. The driver checks that the snapshot is scene 87's and that the TAR and the folder are unchanged. |
| `100-macos-metadata-choice-native-window.png` (all OSes) | None | Archive > macOS Metadata in Archives… (macOS metadata in archives… on Windows), the setting for every format that was macOS Metadata in TAR… (#494, #553), in front of scene 88's TAR, which stays open. The native alert says that an archive made on a Mac can hold the metadata of its files and folders in `._` files (AppleDouble), beside each item or in a `__MACOSX` folder, states the active choice, describes each one and says that it applies to Extract. On macOS it offers Apply to Files (active and the default), Ask, Keep as ._ Files, Leave Out and Cancel; on Windows and Linux, which cannot apply the metadata, Leave Out (active and the default), Ask, Keep as ._ Files and Cancel, in sentence case on Windows (Leave out, Keep as ._ files), which the Windows helper checks with `-MacMetadata`. The readiness record `mac_metadata` lists the question, text, actions and default button. The observer cancels, so the choice stays. The driver checks that the scene still shows scene 88's snapshot, that the TAR keeps its bytes and that no stage is left. [Gallery](../screenshots/tar-macos-metadata/README.md): pending CI capture. |
| `89-new-rar-recovery-record-native-window.png` (all OSes) | None | New Archive plans the Station Log folder in front of scene 88's TAR, which stays open. The capture answers the review with Choose Destination, the save panel with RAR archive, then RAR 5, Normal and Not Solid, and the planned RAR review with Options, Volumes, 100 MB, Options and Recovery…, each behind More Options, before any of those dialogs is shown, through the ordinary choice handler (#83). The native dialog Recovery Record says that a recovery record repairs damage of up to about its size with Archive > Repair Archive and that each volume of a set gets its own, and offers No Recovery Record (the default), 3%, Other Percentages and Cancel. The observer cancels, which goes back to the review. The driver checks that the scene still shows scene 88's snapshot, that the TAR and the Station Log folder keep their bytes, and that no RAR was written. |
| `90-new-rar-recovery-volumes-native-window.png` (all OSes) | None | The capture chooses Options, Recovery… and 3% in the review, and the next step, Recovery Volumes, explains the `Archive.part01.rev` files written beside a RAR 5 set and Archive > Rebuild Volumes, and offers No Recovery Volumes (the default), 10% of the Volumes, Other Percentages and Cancel. The observer cancels, and the capture ends New Archive before the review is shown again, so no RAR is written; the driver repeats scene 89's checks. |
| `91-rebuild-volumes-check-native-window.png` (all OSes) | None | The capture closes the TAR and, from the empty window, checks the set in `Volume sets` whose first volume is `rev5.part1.rar`, as Rebuild Volumes… in the alert about its missing volume does (#83). Before the run the harness decodes the RAR 5 set of four volumes and two recovery volumes that RAR 6.24 wrote, from `tests/fixtures/rar-recovery-volumes.hex`, into that folder without its second volume, keeping the names RAR gave them. The check runs on the worker and the native alert asks Rebuild the missing volume of “rev5.part1.rar”?. Its text starts Missing: “rev5.part2.rar”., repeats the check's summary, which is also the status line, and says that Rebuild writes the volume into “Volume sets”, beside the set, and changes no file of the set; the volumes and their condition are attached. It offers Rebuild (the default), Rebuild into Folder… (Rebuild into folder… on Windows) and Cancel. The observer cancels. The driver checks that every file in the folder keeps its bytes, that `rev5.part2.rar` did not appear and that the folder holds no other file. |
| `92-repair-result-native-window.png` (all OSes) | None | ArcForge opens `Volume sets/Notes.rar` in the empty window and the capture chooses Archive > Repair Archive…. Before the run the harness writes that file from rars's `rar15_40/rar300/with_recovery_rar300.rar`, a RAR 3.00 archive with a recovery record, with byte 5000, in its packed data, XORed with 0x55. The capture gives the name the save panel suggests, `Notes repaired.rar` beside it, without showing the panel; the repair runs on the worker and the native alert reports Repaired “Notes.rar”.: it repaired damaged data, the copy checks out against its recovery record, and “Notes.rar” was not changed. The copy's path is attached, and the alert offers Open Repaired Archive (Open repaired archive on Windows), the file manager's Show action and OK, the default, which the observer chooses. The driver checks that the copy has the bytes of the archive before it was damaged, that `Notes.rar` and the other files in the folder keep theirs, and that the copy is the only file the folder gained. After the run it checks the folder again. |
| `client/132-compound-stream.png` (all OSes) | None | Open the [CFB v3 fixture](../tests/fixtures/compound/storage-v3.cfb) as `Notebook.cfb`. Expand First, select its `plain` stream, and verify that the preview reads `first` and a newline. |
| `client/133-installer-file.png` (all OSes) | None | Open the [embedded installer](../tests/fixtures/compound/embedded.msi) as `Field Notes.msi`. Select `Files/Field Notes/Docs/Guide.txt` and verify the preview bytes from its embedded cabinet. |
| `client/134-installer-media.png` (all OSes) | None | Open the [external installer](../tests/fixtures/compound/external.msi) as `Separate media.msi` without `notes.cab`. The same selection shows the missing name in the File inspector. The preview from the previous installer must be gone and the file picker must stay closed. |
| `client/135-resource-bitmap.png` (all OSes) | None | Open [Gallery.dll](../tests/fixtures/object-views/bitmap.bin) and select `Converted/BITMAP/103/1033.bmp`. Preview the reconstructed 16 × 16 bitmap. The matching resource remains under Resources. |
| `client/136-nsis-file.png` (all OSes) | None | Open [Paper Setup.exe](../tests/fixtures/nsis/solid-lzma.bin) and select `Read me.txt`. Show the text from the solid LZMA installer without running it. |
| `client/137-inno-file.png` (all OSes) | None | Open [Journal Setup.exe](../tests/fixtures/inno/solid-zip.bin) and select `Notes.txt`. Show the notes from the solid zlib installer. |
| `client/138-apple-archive-file.png` (all OSes) | None | Open [Swatches.aar](../tests/fixtures/apple-archive/linked.aar) and select `Documents/Notes.txt`. Preview a file inside a standalone Apple Archive. |
| `client/139-apple-package-file.png` (all OSes) | None | Open [Swatches.pkg](../tests/fixtures/apple-archive/example.pkg) and select `Example/Documents/Notes.txt`. Open the same file under the component of a macOS package. |
| `client/140-uefi-section.png` (all OSes) | None | Open [Records.fv](../tests/fixtures/firmware/nested.fv) and select `Files/001/Sections/001/Decoded/001/Data.bin`. Show the first section body with its complete original section still listed. |
| `client/141-hex-address-range.png` (all OSes) | None | Open [Addresses.hex](../tests/fixtures/firmware/sparse.ihex) and select `Data/0xFFFFFE00.bin`. Preview the second populated range without filling the gap. |
| `client/142-gpt-partition.png` (all OSes) | None | Open [Field disk.img](../tests/fixtures/disk/gpt-4096.img). Select `Partition 2 - Files.img`. Show Info for the second partition on a GPT disk with 4 KiB sectors. |
| `client/143-qcow-inside.png` (all OSes) | None | Unpack the gzip fixture as [Station.qcow2](../tests/fixtures/disk/qcow2-v3.img.gz) and open it and use Open as Archive on `Logical disk.img`, then `Partition 1.img`. Select `Documents/Field notes.txt`. Preview the FAT12 file. |
| `client/144-dmg-inside.png` (all OSes) | None | Open [Field Notes.dmg](../tests/fixtures/disk/udzo.dmg) and use Open as Archive on `Logical disk.img`, then `Partition 1.img`. Select `Documents/Field notes.txt`. Preview the FAT12 file inside a zlib DMG. |
| `client/145-exfat-file.png` (all OSes) | None | Unpack the gzip fixture as [Cards.exfat](../tests/fixtures/disk/exfat.img.gz) and open it. Select `Cards/Card.txt`. Preview the card on exFAT. |
| `client/146-ntfs-file.png` (all OSes) | None | Unpack the gzip fixture as [Field notes.ntfs](../tests/fixtures/disk/ntfs.img.gz) and open it. Select `Field notes.txt`. Preview a resident NTFS file next to a nonresident one. |
| `client/147-ext4-file.png` (all OSes) | None | Unpack the gzip fixture as [Archive.ext4](../tests/fixtures/disk/ext4-1024.img.gz) and open it. Select `Cards/Field notes.txt`. Show the text on a clean ext4 volume. |
| `client/148-squash-file.png` (all OSes) | None | Open [Samples.sqfs](../tests/fixtures/disk/fragment.sqfs). Select `Notes/Blue.txt`. Preview the selected file from a shared SquashFS fragment. |
| `client/149-cram-file.png` (all OSes) | None | Open [Guides.cramfs](../tests/fixtures/disk/big.cramfs). Select `Guide.txt`. Read a page of a big-endian CramFS volume. |
| `client/150-wim-image.png` (all OSes) | None | Unpack the gzip fixture as [Workstations.wim](../tests/fixtures/wim/dism-lzx.wim.gz) and open it. Select `Image 2 - Drafts/Draft.txt` and choose **Info**. Each image is a top-level folder, and Info lists both images and the compression. |
| `client/160-apfs-snapshots.png` (all OSes) | None | Open [Field Kit.dmg](../tests/fixtures/disk/apfs-snapshots.dmg) and use Open as Archive on `Logical disk.img`. In the menu of the **Info** card choose **APFS snapshots**. Select `com.apple.TimeMachine.2026-12-23-160933.local.img`. The list takes the place of the current files, one level inside the DMG. |
| `162-extract-new-names-native-window.png` (all OSes) | None | Open [New names.zip](../tests/fixtures/extraction-names.zip) and extract all of it in the background into a new folder, which cannot have all its names. Then open **Activity** at that extraction. The result says how many names are new, and the report below the list, which the scene scrolls to its end, has each with the name in the archive: one on Linux, three on macOS and four on Windows. The harness checks the window, the lines of the report, and every file on the disk with its content. The next scene closes the window. |
| `client/161-mac-binhex.png` (all OSes) | None | Open [Resume.hqx](../tests/fixtures/mac-files/binhex.hqx). Select `Résumé 1.txt` and choose **Info**. The file in the envelope has its stored name, and its metadata is the `._` item beside it. |
| `163-extract-unread-report-native-window.png` (all OSes) | None | Open `Storage scene fixtures/Missing VPK file/Field kit_dir.vpk`, a copy of [v1_dir.vpk](../research/game-archives/fixtures/v1_dir.vpk) whose second numbered file the harness leaves out, and extract all of it into a new folder. The report has the heading **Some files were not extracted** and, on Windows, a warning icon. It counts the two files that could not be read and names `Field kit_001.vpk`. The harness checks that only the two other files are on disk, and dismisses the report with **Done**. |
| `168-extract-damaged-report-native-window.png` (all OSes) | None | Open `Storage scene fixtures/Damaged archive/Field notes.arj`, a copy of [method1.arj](../tests/fixtures/arj/method1.arj) with one wrong byte in its second file and without its last 45 bytes, and extract all of it into a new folder. The report has the heading and the icon of scene 163. It says that `noise.bin` is damaged and was left out, and where the archive ends too early. The harness checks that only `text.txt` is on disk, and dismisses the report with **Done**. |
| `164-app-archive-change-native-window.png` (all OSes) | None | Open `Storage scene fixtures/Archive of an app/app.asar`, a copy of [app.asar](../tests/fixtures/asar/app.asar), which belongs to no app. Delete `main.js` and choose Save (#1039). The native warning **The app might not open after this change** offers Save, Save As and Cancel, and Cancel is the default. The harness checks the whole text, and that the folder has only the archive with its original bytes. The observer chooses Cancel. Scene 165 requires the status “Save canceled. Your changes are still staged.”, takes the deletion back with Undo, and the harness checks the folder and the bytes again. |
| `165-message-export-report-native-window.png` (all OSes) | None | Open `Storage scene fixtures/Field mail.pst`, a copy of [export.pst](../tests/fixtures/outlook/export.pst) in which the harness inverts one byte of a picture, and use **Export as EML…** for the folder Inbox. The alert has a warning icon, says that 10 of 10 messages were exported without what could not be read, and names the message and `image2.png`. The harness checks that all ten files say that they were rebuilt, and that only `0003 Page.eml` has a list of what is not in it. It dismisses the alert with **OK**. |
| `client/95-split-zip-info.png` (all OSes) | None | Open the complete three-volume Info-ZIP fixture from `Field.z01` and set the Inspector to 300 logical points using the divider's normal sizing path. The Info tab shows Volume files with each file on its own line and its size in the same form as Size of all volumes. It also shows Opened from volume 1 and gives the read-only reason once. The driver checks the rendered Inspector width within one point, 28 entries, and all fixture volume bytes. The next scene restores the previous Inspector width. |
| `98-appledouble-review-native-window.png` (all OSes) | None | Open `Notes from macOS.tar.gz` and review extraction metadata for the fixture's empty destination. The native review shows four AppleDouble members to apply and one to leave out on macOS, or five to leave out on Windows and Linux. The driver verifies no files have been written before the observer selects Extract with Metadata. |
| `99-appledouble-report-native-window.png` (all OSes) | None | The owned system report shows **Copy Destination** and **Done**, with **Done** as the default. The completed extraction reports three files, four restored modification times, and the platform's AppleDouble summary. It reports four restored permission settings on macOS and Linux, and zero on Windows. The driver verifies the three original file contents, the absence of AppleDouble output files, and the source TAR's unchanged bytes. |
| `client/101-macos-metadata-item.png` (all OSes) | None | The capture closes scene 99's report and opens `Notes from Finder.zip` in place of the TAR (#554). Before the run the harness writes it from `tests/fixtures/ditto-macos-appledouble-sequestered.zip.hex`, the ZIP `ditto -c -k --sequesterRsrc` wrote on macOS as Finder's Compress does, copying every entry as stored with the `zip` crate and adding a stored copy of `__MACOSX/Notes/._a.txt` as `__MACOSX/Notes/._lonely.txt`; nothing is compressed again. The capture expands Notes, selects a.txt and shows the File tab: under the property card, whose Kind is Plain text, the macOS Metadata section says it is stored in the archive in `__MACOSX/Notes/._a.txt`, offers Show AppleDouble File and summarizes Finder info · 2 attributes, then the Finder info fields. The readiness record `macos_metadata_view` names the member, its `entry` target, the attributes `com.apple.provenance` and `com.example.note`, and requires the heading and the summary to be entirely in view at the capture's window size. The driver checks after the run that the ZIP keeps its bytes. |
| `client/102-macos-metadata-narrow-dark.png` (all OSes) | None | The same ZIP in the dark appearance, chosen as View > Appearance does, with the inspector at its narrowest width (280 points), set as a drag of the divider would, and Notes/Sub/d.txt selected: the section summarizes 3 attributes and the Finder info says Nothing set; the tags and the download source read as words (Tags: Red (Red), Work; Where from: …), and the attribute names wrap. The readiness record requires the width, the heading and summary in view, and the three attribute names; the harness checks that the client image is dark. |
| `client/103-appledouble-file.png` (all OSes) | None | Back in the light appearance and the width before, `__MACOSX/Notes/._a.txt` is selected. Its Kind is AppleDouble file, as for its siblings, and its File tab shows Metadata for “a.txt” with Show “a.txt” and the same groups in place of a preview; the Hex tab keeps the file's bytes. The readiness record requires the `entry` target and the heading and summary in view. |
| `client/104-appledouble-orphan.png` (all OSes) | None | `__MACOSX/Notes/._lonely.txt`, which describes `Notes/lonely.txt`, an item the archive does not hold: Metadata for “lonely.txt”, then No matching item and that extraction treats the file as an ordinary file, then what the file holds. The readiness record requires the `missing` target and the No matching item line in view. |
| `client/106-list-preparation.png` (all OSes) | None | The status line during a real open of `Large listing.zip`. After scene 104 the harness writes 40,000 stored entries with the shared test generator. A capture-only hold waits at a partial entry count so the window can paint the indexed names and status with Stop available. The readiness check requires a running open, matching count and percentage, the first generated filename in the visible partial list, and an unopened workspace with no error. Advancing cancels the worker and releases the hold. The driver verifies the fixture SHA-256 after exit. |
| `client/118-decoded-open-status.png` (all OSes) | None | The status line during the open of a long `.tar.gz` (#564). After scene 104 the harness writes `Station Readings.tar.gz`: four CSV files of 5.8 MB each, in a TAR in gzip. The capture opens it in place of scene 106's canceled open and holds the worker after the first report with bytes decoded. The status line shows the bytes read of the file with their share, then the bytes decoded, which have no total and no share. The readiness check requires a running open, no document, no error, a share that matches the byte counts, and a decoded count without a percentage. The driver verifies the fixture SHA-256 after exit. |
| `client/121-editor-created.png` (all OSes) | `Documents/Guide.txt` | New Archive plans the synthetic `Documents` folder and `README.txt` and publishes `workspace-editor-source.zip`. The driver supplies source and destination paths through the picker callbacks. The ordinary creation worker verifies the ZIP before opening it, and ArcForge renders a CRC-checked preview. Python independently checks the exact input hierarchy, bytes, UTC times, and POSIX modes where available. |
| `client/109-editor-handoff.png` (all OSes) | `Documents/Guide.txt` | ArcForge keeps the ZIP created in scene 121 open and hands a CRC-verified copy to the system's default application (#37). On Linux the capture's registered handler records the bytes it received. The driver checks the handoff and appends a known line to the owned temporary copy from outside the application process. |
| `110-editor-update-native-window.png` (all OSes) | None | The ordinary file watcher finds the settled edit and opens the platform's update question. The observer presses Update on the owned native dialog. The driver requires the same archive snapshot as the handoff and an unchanged source ZIP. |
| `122-editor-add-review-native-window.png` (all OSes) | None | The same document keeps the editor's staged replacement. The driver prepares `Agenda.txt` at the archive root and the native observer presses Stage Changes in the owned Add and Replace alert. |
| `client/123-editor-edits.png` (all OSes) | None | ArcForge stages `README.txt` as `Index.txt` and marks `Documents/Old.txt` for deletion on the same document. |
| `client/124-editor-undo.png` (all OSes) | None | The workspace Undo command restores `Documents/Old.txt` and leaves the rename, addition, and editor replacement staged. The source ZIP still has its original digest. |
| `client/111-editor-saved-copy.png` (all OSes) | `Documents/Guide.txt` | Save As writes the staged changes to `workspace-editor-saved.zip` and the inspector previews the changed file. If the worker asks for a metadata review, the capture controller approves this destination through the same review handler. Python's ZIP reader checks the added file, renamed entry, restored deletion, CRCs, comments, entry attributes, and all entry bytes. It also checks that timestamps and extra fields remain intact for entries whose contents did not change. The driver also verifies that the source ZIP keeps its original bytes. ArcForge stops the watch on the synthetic copy and restores it for the normal shutdown cleanup check. |
| `125-editor-extract-review-native-window.png` (all OSes) | None | With scene 111's saved ZIP open, the capture submits the normal extraction request for the entire archive and asks to restore metadata. The platform observer checks the owned preview and presses Extract with Metadata. The output folder must be absent while the preview is open. |
| `126-editor-extract-report-native-window.png` (all OSes) | None | The platform observer checks the completed report and presses Done. An independent verifier compares the extracted hierarchy and every payload with the saved ZIP, checks the fixed editor, source and added-file UTC times against both the ZIP records and the extracted files, checks safe POSIX modes, and checks that both ZIPs have the same hashes as before extraction. It records the result in `capture-run.json`. |
| `client/115-nested-open-progress.png` (all OSes) | `Releases/Field Notes 1.0.zip` | An archive inside another (#54). After scene 111 the harness writes `Project files.zip` with the `zip` crate: README.txt, Documents/Plan.txt and, in Releases, `Field Notes 1.0.zip` and `Field Notes 1.1.zip`, every entry stored with fixed times. The first inner ZIP holds About.txt, Notes/Readings.csv, Notes/Station log.txt and a 6 MiB Data/samples.bin. ArcForge opens the file in place of scene 111's clean copy, shows Releases, selects the first inner ZIP with its File tab and chooses Go > Open. A capture-only hold pauses the open after the copy's first report with some bytes copied, so the parent stays on screen while the status line reads Copying the archive to a private file… with the bytes copied of the entry's length, and Stop is available. The readiness record requires the parent at depth 0, the copy's length equal to the entry's, bytes between none and all, the path bar Project files.zip › Releases › Field Notes 1.0.zip and no error. |
| `client/116-nested-archive.png` (all OSes) and `116-nested-archive-native-window.png` (macOS and Windows) | None | The next scene releases the hold, and the child opens in the same window. The capture shows its Notes folder with nothing selected and the Info tab. The macOS title is Field Notes 1.0.zip with the subtitle in Project files.zip › Releases; Windows composes Field Notes 1.0.zip - Project files.zip - ArcForge in the captured window, and Linux records the title with em dashes. The path bar reads Project files.zip › Releases › Field Notes 1.0.zip › Notes, Info's Inside row Project files.zip › Releases/Field Notes 1.0.zip. The readiness record requires depth 1, a snapshot other than scene 115's, the two Notes rows, Back available, Forward unavailable, and editing available for this ZIP child. |
| `client/117-nested-archive-return.png` (all OSes) | `Releases/Field Notes 1.0.zip` | Back shows the child's root, and Back again returns to the parent: scene 115's own snapshot, in Releases, with the inner ZIP selected, in view and its File tab chosen again, as it was before the child opened. Forward would open the child again. The readiness record requires depth 0, the same snapshot ID as scene 115, Forward available and no running job. The driver checks the fixture's SHA-256 in scenes 115 to 117 and after the run. |
| `client/130-nested-child-staged.png` and `130-nested-child-staged-native-window.png` (where supported) | None | The child is reopened, Station log.txt is renamed to Survey log.txt, and the normal Save command requests a new file. The harness supplies Field Notes edited.zip. The parent shows a staged replacement. The verifier checks the original file's hash and reads the renamed entry from the independent child copy. |
| `client/131-nested-parent-saved.png` and `131-nested-parent-saved-native-window.png` (where supported) | None | A separate Save As writes Project files edited.zip. The verifier compares its replaced child with the saved child copy, checks the other nested ZIP, and confirms that the original file stayed unchanged. |
| `04-open-panel-native-window.png` (macOS) | None | Actual owned `NSOpenPanel`, active native picker and verified window identity |
| `client/05-staged-delete.png` | None | Original document with a staged rename and image deletion |
| `06-discard-prompt-native-window.png` (all OSes) | None | Close Archive with staged edits presents the native unsaved-changes alert. The harness captures the owned AppKit sheet, Windows TaskDialog or the GTK alert helper's dialog and answers Cancel; the next scene requires both edits to remain staged |
| `07-save-panel-native-window.png` (macOS) | None | Actual owned `NSSavePanel` opened for the edited ZIP |
| `client/08-save-collision.png` | None | Save to the original path rejected with both edits still staged |
| `client/09-saved-copy.png` | None | Clean copy open with Handbook.txt in place of Guide.txt and the selected image removed |
| `14-listing-save-panel-native-window.png` (all OSes) | None | Actual native Save dialog, verified owner and OS window pixels after preparation of all 13 archive records as CSV |
| `client/15-listing-exported.png` | None | Completed CSV export to a controller-supplied destination matches its report and expected header |
| `client/16-cp850-fallback.png` | `Søren.txt` | Settings selects CP850, the legacy filename resolves and the original payload passes CRC32 |
| `client/17-filename-conflict.png` | First entry of `filename-evidence.zip` | Different valid central/local Unicode Path declarations are visible, unresolved, with the local candidate radio visible |
| `client/18-filename-selected.png` | `Local name.txt` | Actual pointer input selects `local-unicode:0`; identity and original fixture remain unchanged, with no staged edits |

The save review names the format in its question only for a new file: Save this RAR copy?. Scene 76 replaces an existing file, so it asks Replace this file?, and the format appears in the status line behind the review. Save As to a new name asks no review unless the source file carries metadata the copy cannot keep, such as extended attributes on macOS or Linux; the fixture carries none, and Windows does not report them, so scene 78 asks none and the new-file question has no scene on any platform.

The file-open scene uses the same controller action as a double-click. On macOS and Windows the developer harness uses the machine's current text-file association. On Linux it supplies a process-local XDG text handler that copies the file it receives into the evidence directory. The gate compares that copy independently against the fixture with Python's `zipfile`. The capture records the ArcForge workspace after the handoff.

The capture parent gives the ArcForge child a dedicated temporary directory and observes two separate copies of the staged Handbook.txt, each a `copy-*` folder in the session folder of ArcForge's recovery root inside that directory (see [Temporary copies and recovery](zip-browser.md#temporary-copies-and-recovery)). Both copies must still exist after Close Archive. Scenes 83 and 84 change what the root holds while their alerts are open, as their rows describe. The parent then waits for the real desktop process to exit normally and fails the run if any copy folder of any session remains or a neighboring sentinel directory was modified. The `temporary_open_cleanup` fields in `capture-run.json` record the observations.

The harness cancels the inspected Save As panel and submits the collision and
success destinations through the workspace's save controller. It verifies the
new ZIP with Python's independent `zipfile` reader and checks the input SHA-256.
For Save As and Save in place, the reader compares each retained entry's bytes,
modification time, attributes, and comment. It also compares extra fields for
entries whose names did not change.

Listing export uses the normal command with an explicit archive scope and CSV
format. There is no custom options dialog. After the worker prepares the listing,
scene 14 observes and captures the actual native Save dialog, then cancels that
verified dialog. Cancellation clears the prepared export, so scene 15 prepares
the listing again. On Windows and Linux, the app's readiness record is only a
`native-panel-request`: its pending rfd request and expected Unicode title do not
prove that an OS window exists. A separate observer must supply the matching
native window, ownership, screenshot and completed cancellation evidence.

For scene 15 on every OS, the capture controller supplies its deterministic
destination before the native chooser opens. This scene checks the completed
report, all 13 records, the output length and CSV header; its metadata identifies
`listing_destination_source: capture-controller`. It establishes export behavior,
not accepting a destination through the system dialog. Scene 14 is the separate,
mandatory evidence for native Save-dialog appearance and ownership.

The retained [archive usability gallery](../screenshots/archive-usability/README.md)
contains the actual listing Save dialogs, completed export and CP850 scenes on
macOS 26 ARM64, Windows x64 and Linux x64. Its three source jobs in
[run 46170908951](https://github.com/stokaro/arcforge/actions/runs/46170908951)
completed the native captures. The gallery records each artifact, source/helper
hash and environment; it does not claim that every job in that run succeeded.

The CP850 scene opens a separate fixture from
[`python-cp850.hex`](../tests/fixtures/python-cp850.hex). The driver clicks the
existing archive filename picker and the actual CP850 option, using their
rendered response coordinates. The option's label comes from the current codec
registry. It waits for the reinterpreted `Søren.txt` entry and CRC-verified
preview; `café.txt` must retain its declared UTF-8 interpretation and no edit may
be staged. Evidence retains the selected encoding and label, original byte name,
payload size, generator hash and fixture SHA-256. The fixture hash is checked
again after capture. This scene follows the listing scenes without replacing
them; it does not reuse screenshots from earlier PRs.

The fixture is generated with `scripts/generate_ui_fixture.py --images`. Its
text and image are original repository content. The driver invokes normal
Outline filtering, selection, and preview commands. It never inserts a fake
snapshot, preview result, archive status, or rendered workspace.

The filename scenes use a separate original fixture generated by
[`scripts/generate_name_evidence_fixture.py`](../scripts/generate_name_evidence_fixture.py).
Its [committed hexadecimal bytes](../tests/fixtures/zip-name-evidence.hex) are also
used by CLI/UI regressions. The driver opens that archive through the ordinary
worker, expands the inspector's metadata disclosure, scrolls the actual inspector,
and selects the local representation with pointer input through the ordinary UI
handler. The driver drains queued input and waits for egui's scroll action to
finish before another wheel event, the click, or screenshot readiness. Readiness
requires the complete candidate control inside the visible inspector area, the
expected finished worker result, and no pending rename/deletion. It never
substitutes a preselected policy for the radio interaction.

Each scene records `snapshot_id`, `metadata_revision`, `selected_entry_id`,
`filename_state`, `filename_candidate_count`, `filename_selected_candidate` and
`filename_control_visible`. Scene 18 must retain scene 17's snapshot, metadata
revision and entry ID. Missing or changed identities fail the paired-scene gate.
Both scenes independently verify the original fixture SHA-256 and record
`fixture_sha256`; the run's `filename_fixture` section also records the generator
and original SHA-256, with a final unchanged-source check. Selection must resolve
the local name without staging archive edits. The capture gate records
`filename_selection_identity_preserved` only after these identity checks pass.
The [filename evidence gallery](../screenshots/zip-name-evidence/README.md)
records successful capture and visual inspection of both scenes across seven
OS/architecture variants in [run 46168077422](https://github.com/stokaro/arcforge/actions/runs/46168077422),
attempt 1. All 14 images and their artifact/source/fixture/identity records were
checked. macOS images include actual native window chrome; Windows/Linux images
are native application client-area captures. The recorded clean source is
`d23e61408a033ad28688d7e5b435f13062d4ff62`; the gallery and final acceptance record
were added in a later evidence-only documentation update. See the
[verification record](verification/zip-filename-evidence.md#native-acceptance) for
the source-tree equivalence, runtime coverage and remaining evidence limits.

Scene 32 drags `README.txt` onto the collapsed `Documents` folder and holds it
there. The scene is ready only after the folder has opened under the held drag
(spring-loading) and the outline holds the folder row and its rows; the record
lists those rows as `drop_group`. Scene 33 releases the button over the folder.
On macOS its native-window image shows "Edited" under the document name.

Readiness depends on the selected entry, snapshot identity, finished worker,
matching preview, CRC verification, and a prepared image texture where relevant.
The capture feature parks the pointer over blank workspace padding.
The harness then waits for two actual renderer screenshot callbacks with the
same ready state; it discards the first frame and saves the second. A UI layout
pass alone does not count as a painted frame. There is no guessed loading sleep.
PNG encoding and acknowledgement waits run on a separate writer thread. The
[session budget](../tests/support/native_capture_time.rs) allows five
seconds on average per scene in the platform's list. The process watchdog
starts before the application initializes and allows another 60 seconds.
It also stops after 120 seconds without an acknowledgement, naming the
next scene or shutdown even if the application's event loop has stopped.
Individual scenes still have a 60-second limit and each acknowledgement
has a 45-second limit.

The [Intel AppKit replay](https://github.com/stokaro/arcforge/actions/runs/49716025433/artifacts/16966017419)
took 414 seconds from the first ready marker to acknowledgement 108.
The last three captures took four seconds each. The 435-second watchdog
stopped it two seconds after the last acknowledgement. An [earlier replay](https://github.com/stokaro/arcforge/actions/runs/48092677336/artifacts/16183032562)
had reached 101 scenes in 337 seconds. Both runs were still advancing.

A macOS 26 replay reached the final
editor-save scene at the previous 285-second deadline. Its output ZIP
contained the expected edit, but the deadline expired before the observer
recorded the reopened window. The Intel macOS runner
needed more than 120 seconds once scene 34 was added, and the Windows ARM64
runner needed about 200 seconds to reach scene 69 before the RAR scenes 70 to
78 were added. A later run with scenes up to 78 took about 194 seconds. Scene
79 opens no dialog and waits for one folder scan. Scene 105 opens a 3 MiB
file whose open waits, held, until the next scene; its search reads a few
megabytes. Scene 80 opens one small file and asks no question. Windows takes
no full-window capture of these.
Scenes 107 and 108 open a 61-byte file; the open in scene 108 reserves the
frame's 512 MiB window without touching most of it, and neither scene decodes
past its header. Scenes 74 and 81 each open one small file and wait for one
password prompt.
Scenes 83 and 84 open no file: each writes one small copy and waits for one
alert.

Scenes 35 and 36 continue from New Folder. The capture creates
`extract-into/Projects/` next to the fixtures with older copies of
`Documents/README.txt` and `Documents/Release-notes.md`, selects `Documents` and
opens the extraction sheet for that folder without the folder panel. Scene 35
shows the proposed Directly in placement with its conflict choices. On macOS,
the capture first shows and closes two forms with other folder names and
requires each name in the sheet, which keeps one panel for all forms. The
observer then checks the AppKit sheet and its parent, requires its Folder name
field to show the workspace's name, and captures their window composite
without other applications' windows. Scene 36 activates
Continue in that sheet and accepts the native Extract confirmation on the same
archive window. It selects the README in the native conflict table and invokes
its Keep both action through the AppKit popup. On Windows, the observer
verifies the owned native options, changes placement, and checks that an
invalid folder name disables Continue. It restores the original placement,
captures and accepts the dialog, then confirms Extract in the owned
TaskDialog. It chooses Keep both through the Windows conflict review's
native combo box, confirms Extract stays disabled, and captures that dialog.
Scene 36 matches the HWND and archive owner to the review observed by Windows.
Linux advances the workspace form through the shared command. The extractor
stops at the two existing files, and the capture chooses Keep both for the
README. The validators require exactly those rows and choice, with the
destination folder untouched.

Scenes 112 and 113 run between the conflict list and scene 37. Scene 112
dismisses the list and submits a real destination check of the same fixture.
In the capture build, its job waits at the first Checking progress event
until the workspace's cancellation token is set. macOS captures the owned
AppKit progress sheet and invokes its Cancel button after the snapshot.
Windows checks the owned HWND, progress-bar class, and disabled archive owner,
then captures the window and invokes its Cancel extraction button. Linux
captures the owned GTK progress window and sends the window close request to Cancel.
Scene 113 requires the same archive and extraction stage, confirmation from
the worker that it received cancellation, and an untouched destination and
ZIP. The workspace closes the returned options before taking the second
image.

Scenes 127 and 120 run after scene 113 (#46, #834). The ZIP extraction
writes its first file into a new folder under `operations` beside the
fixture. The capture then holds it at that progress sample. The observer
activates **Continue in Background**, and the replay starts Test Archive.
Scene 120 requires **2 Operations…**, the same running extraction and its
progress, a separate running test, and an available Open command. The source
ZIP must remain byte-identical. Scene 37 stops both jobs and waits for them
to end before it starts.

Scene 37 selects the moved `Documents/README.txt`, chooses Copy, selects
`Documents` and chooses Paste. `Documents` already holds
the README, so the copy takes the platform's copy name ("README copy.txt" on
macOS, "README - Copy.txt" on Windows, "README (copy).txt" on Linux). The
validator requires that one staged copy, selected and drawn in the list with
the added-item marker.

## List of formats and the question before an open

Scene **166** follows scene 131 on every system and opens Settings > Formats
in front of its archive (#1055). The harness gives the workspace the events
that this window reports: the text `image` in Search Formats, the first
column sorted from the last name to the first, and the first row selected,
which shows its details. The readiness record holds the title of the window,
the text, the order and the names in the order of the rows. It waits until
the system has said which application opens each of them. The validator
requires at least six names with that word, in falling order.
`166-sorted-formats-native-window.png` is the Settings window, not the
archive window. macOS captures the AppKit window by the number that the
application reports. On Windows the workspace observer gets the handle of
the dialog and requires that handle, its process, class and title in the
foreground. On Linux the X11 observer finds the window by its process and
title, on the isolated desktop only. The scene sends no key or mouse input.
The tests of the native windows press the column titles and type in the
field.

Scene **167** closes Settings and opens `Phone backup.zip`, which the
harness writes after scene 111. The ZIP has a text file and `Weather.xapk`,
a ZIP as Android stores make them. Go > Open on that file asks how to open
it (#1057). The runners have no application for `.xapk` files, so this
scene supplies one named App Player in place of the system's list, and the
record says so. That stand-in opens nothing. The observer captures the
platform's alert and answers Cancel. The validator requires the names of the
file and of the application, what each button does, Open as Archive as the
default, and an unchanged ZIP. Scene 119, which comes next, has the system's
own list of applications again and opens the demo ZIP.

## Ask about macOS metadata

Scene **170** follows scene 167 on every system and opens Settings >
Extracting (#1108). The harness chooses **Ask** for macOS metadata in archives,
with the event that this window reports. The readiness record
`metadata_setting` holds the title of the window, the label, the choices and
the one that is chosen. `170-macos-metadata-setting-native-window.png` is the
Settings window, captured as in scene 166.

Scene **171** closes Settings, opens scene 101's `Notes from Finder.zip` and
extracts all of it into `Extracted Notes`. The workspace chooses Extract in
the review that comes first. The job reads the `._` files and the platform's
alert says that the archive has 5 files with macOS metadata. The sixth
`._` file of the ZIP describes nothing and is not counted. The validator
requires the count, the choices of the system in its case and its default
first. The observer answers Cancel. The capture then closes the options and
gives the setting its default again. `Extracted Notes` must hold only what
scene 99 wrote, and the ZIP must be unchanged.

## Previews of damaged files

Scenes **188** and **189** follow scene 171 on every system (#1122, #1129).
They open `Ferry trip.zip`, which the harness writes after scene 111 from two
files in `tests/fixtures/previews`.
[`scripts/generate_preview_fixtures.py`](../scripts/generate_preview_fixtures.py)
draws both. The scenes select an entry as a click on its row does and show the
Preview part of the Inspector, where a person sees a file first on each system.

Scene **188** selects `Harbor.jpg`, a picture of 480 × 320 pixels. The file ends
after two thirds of the rows. The Inspector shows the rows that are there, a
gray area for the rest, and the line "The file ends too early: N rows are
missing." above the picture. The validator requires the size of the picture and
90 to 120 missing rows, because the last blocks may count or not.

Scene **189** selects `Boarding passes.pdf`. It has three pages, and the object
of the second one is not in the file. The pages are low like tickets, so the
Inspector has room for two of them, and in a high window for all three. The
readiness record `damaged_preview` holds the number of pages, and in `pages` an
entry for each page that is on the screen: `null` if it is drawn, or the reason
that stands in its place. The validator requires three pages, the first one
drawn and the reason for the second. If the third is on the screen, it must be
drawn. Both scenes send no key or mouse input, and the ZIP must be unchanged.

## Archive conversion review

Scene **119** opens the commented `workspace-demo.zip` and dispatches
**Archive > Convert Archive…**. The capture supplies a new PAX TAR path to
the regular Save panel completion handler. The real platform dialog
shows the source, destination, comment loss, and Cancel as the default.
The observer dismisses it through the system. The run verifies that the
ZIP is unchanged and that no conversion output was written. It captures
the review and cancellation only. The save panel, password and memory
prompts, and confirmed output have separate workspace tests.

## Rendered preview, Direct Mode and Collect Mode (Windows and Linux)

Scenes **150–154** follow scene 119 on Windows and Linux. The macOS frames
of the same features come from runs of the packaged app, recorded in their
screenshot topics.

- **150** selects `Documents/Release-notes.md` in the still open demo
  archive. The readiness record requires the rendered view of the Markdown
  entry (#330) and the fixture's 108 bytes.
- **151** opens `workspace-direct.zip`, a copy of the demo archive that the
  harness writes before the run, and chooses File > Direct Mode (#102). The
  observer captures the platform's alert and chooses Turn On. Windows
  normally exposes command 100 and Cancel as ID 2. If UI Automation omits
  either ID, the observer requires the visible question naming
  `workspace-direct.zip`, the same process and owner, and both enabled
  buttons in order. It invokes the actual Turn On element and records the
  missing IDs. Any contradictory ID fails the check. GTK uses the alert's
  mnemonic. The harness verifies that the file still matches the demo ZIP
  before the answer.
- **152** selects the Markdown file and renames it through the inline
  editor, into which the shell types `Changes` and Return. Direct Mode
  saves at once. The readiness record requires the mode on, its line in the
  status bar, no staged change, and `Documents/Changes.md` selected and
  rendered. Python's `zipfile` then reads the copy on disk: the same
  entries, payloads, times and attributes, with the one rename, and no save
  stage left.
- **153** closes the copy and turns on File > Collect Copied Files in the
  empty window (#103). The capture window has no file clipboard, so the
  earlier scenes never read or change the runner's clipboard; scenes 153
  and 154, the last of the run, get the platform's, as a desktop window
  does. The capture puts `Agenda.txt` and `Collect inputs/Itinerary.txt`
  on the system clipboard through it, as a file manager's Copy does; the
  readiness record says so. The mode's own look at the clipboard collects
  them.
- **154** chooses File > New Archive from Collection… The observer
  captures the New Archive alert with "2 items selected" and cancels it, so
  nothing is written.

A drop of files on a Drop Bar tile needs a drag from the platform's file
manager, which the harness does not make; unit tests cover the drop
positions and their actions.

## Filename review, persistence and conversion scenes

Scenes **19–28** extend the same bounded native process with the original generated mixed-codec fixture from `scripts/generate_filename_workflow_fixture.py`. They cover group preview, Escape Cancel, Apply with Remember, Reset, reopen, UTF-8 conversion preview, staged conversion with native-menu Undo/Redo on macOS and keyboard Undo/Redo on Windows/Linux, actual native conversion Save As, saved-copy validation and a blocked case-collision preview. The [filename acceptance manifest](filename-workflow-verification.md#native-interaction-evidence) defines each interaction and its scope. On macOS, the filename scenarios use the AppKit popup and button actions, and scenes 19, 24, and 28 also capture the attached review sheet by its window ID. Windows and Linux use the workspace controls, including Ctrl+Enter in scenes 16 and 18.

The new readiness records contain `filename_paths` (ID, interpreted path, state, raw bytes and flags), `filename_proposed_paths`, selected IDs/folders, review state, eligibility/collision counts, remembered state, pending conversion count and dirty state. `conversion_undo_redo_verified` is set only after the ordinary history commands restore the expected states. `conversion_undo_redo_input` records the tested input path: Windows and Linux receive normal egui keyboard events; macOS selects the installed native Edit-menu item through `performActionForItemAtIndex`. The native target-action and editor responder chain remain in control, and the expected workspace command must actually be queued. A foreign menu, open sheet, unavailable action or missing dispatch fails with native-state diagnostics. This establishes macOS native-menu coverage, not physical keyboard delivery. The preference store is explicit and isolated in the output directory; captures never read or alter the user's normal remembered history.

Scene 26 is a real **Save As** panel identified and captured by the existing OS-specific native-dialog observer, with the same ownership, crop, pixel and Cancel requirements as listing export. It cannot be satisfied by an egui frame. Scene 27 uses the same Save As worker to publish a fresh copy; the original fixture hash must remain unchanged. The run records independent Python `zipfile` version/output and validates converted UTF-8 names/comments/flags, unchanged outside entries, compression and payload hashes. A failed comparison fails the capture job. The `filename_workflow_fixture` and `filename_conversion` records connect generator, source hash, output hash and reader evidence.

## What the pixels include

The workspace renderer images have `capture_kind: native-client-area` and
`native_window_chrome: false`. The public
[`egui::Context::request_screenshot` callback](https://github.com/emilk/egui/blob/7c0b40402271e8d40cda69f87cf3c2617c2e4382/crates/egui/src/context.rs)
receives the pixels of a real rendered native viewport.
The pinned [Glow integration](https://github.com/emilk/egui/blob/7c0b40402271e8d40cda69f87cf3c2617c2e4382/crates/eframe/src/native/glow_integration.rs)
reads its framebuffer after painting. The native macOS Metal integration reads
the rendered texture for the same callback. These are client-area pixels, so
the separate native capture is needed for titlebar controls, rounded window
clipping, desktop, and window-server shadows. PNG encoding converts egui's premultiplied
colors to PNG's straight-alpha representation without compositing a background.

On macOS the native AppKit shell must attach successfully. The driver additionally
attempts a native window capture for each client scene. It compiles the
repository's small Swift helper, verifies the actual AppKit window number against
on-screen CoreGraphics windows belonging to the launched ArcForge PID, and
calls `/usr/sbin/screencapture -x -o -l <actual-window-id>`. It does not treat an
eframe or winit identifier as a CoreGraphics window number. The application holds
the same scene until this bounded attempt finishes.

Successful workspace files include `01-text-preview-native-window.png`,
`159-filtered-workspace-native-window.png`,
`02-image-preview-native-window.png`, and `03-empty-window-native-window.png`,
beside `capture-run.json`. Their metadata
says `capture_kind: native-window`, includes native chrome, and records that the
window shadow was excluded. A failed attempt is recorded as `unavailable` with
its reason; it is never replaced with a drawn titlebar, a different OS frame, or
a client-area image labelled as a full native window.

On Windows CI, a separate observer copies composed desktop pixels after matching
ArcForge’s foreground PID and title and verifying the DWM caption bounds. It
records the actual Win32 hit codes across the three caption buttons alongside
the PNG, and whether the window has the integrated band or an attached native
menu. Screenshot inspection establishes whether the system buttons are visible.
The hit codes cover targeting. Snap Layouts, dragging, and maximize behavior
require separate interaction checks.

The helper also accepts an explicit CoreGraphics window ID supplied by the
application for a native dialog. It still requires the requested window to be
on-screen and owned by the launched application's PID. An identified sheet can
be smaller than the minimum document window size, as with the compact Save As
panel on macOS 15. The same ownership, opacity and stable-bounds checks apply.
On macOS 26, a window-ID capture of the Add review sheet returned the
entire parent. Scenes for the Add review ask `screencapture -R` for two
visible regions with verified window IDs and stable bounds. One region
covers the review itself and the other covers its parent while the sheet
is open. Review these display-region images for overlap as well as layout.
Every New Archive alert, scenes 94 and 155 included, is captured the same
way, as the region at the sheet's bounds: a window-ID capture of scene 94's
sheet returned the whole parent window, and the driver refused it as a
window rather than a sheet.
Without an explicit ID,
the ordinary workspace capture continues to require one unambiguous ordinary
window. A native panel must be captured as an OS window; a client framebuffer
cannot establish its appearance. Each file-panel scene saves a readiness record
without an egui PNG, waits for the actual panel capture, and cancels the owned
panel before advancing. A missing native panel image fails the macOS
capture run. No native dialog image is inferred from a renderer frame.

The helper checks existing screen-recording permission with
[`CGPreflightScreenCaptureAccess`](https://developer.apple.com/documentation/coregraphics/cgpreflightscreencaptureaccess()).
It neither requests permission nor edits TCC, picker approvals, runner policy,
or other access controls. GitHub's
[runner-image provisioning source](https://github.com/actions/runner-images/blob/1ede08b87c78b9a8871f4761a20f9b5fd94796c4/images/macos/scripts/build/configure-tccdb-macos.sh)
describes preconfigured capture access, but the deployed image and actual result
remain authoritative. Missing permission, WindowServer visibility, or capture
failure does not invalidate separately successful client-area pixels; the
limitation stays explicit in the artifact.

### Physical macOS motion replays

A local motion observer needs three successful preflight results:
`CGPreflightScreenCaptureAccess()` for the composed frames,
`AXIsProcessTrusted()` to verify the target window and control, and
`CGPreflightPostEventAccess()` to send Quartz input. Check these from the
terminal used to start the replay. Use **Privacy & Security → Screen & System
Audio Recording** for capture and **Privacy & Security → Device Control and
Data Access** for automation on macOS 27.0–27.2. The automation entry is named
**Accessibility** on macOS 26. The terminal must be the app to which macOS
assigns the permissions. [Apple permission guidance](https://support.apple.com/guide/mac-help/mh43185/mac) ·
[Apple's macOS 27 permission changes](https://developer.apple.com/news/?id=oqng0zjk)

Set **Reduce Motion** in **Accessibility → Display** before each run. Record
its effective value, the active display backing scale and reported refresh
rate, and the package source. Stop at preflight if any required permission
is unavailable. Record composed drag and button timing against the [pane
motion evidence](../screenshots/desktop-pane-motion/README.md).

### Native context menu observers

Scenes 11, 39, 40 and 43 open a context menu. If the native helper reports
that the menu is unavailable, the run stops with the scene name and the
helper's reason. A successful report still requires a valid PNG from that
scene.

Linux draws the menu in the window, so the
client image shows it. On macOS and Windows the menu is the platform's own
window, which the client image does not contain. The application writes the
ready record in the frame that hands the menu to the shell, and the shell
opens the menu once that frame ends. `xtask` then captures the menu window:

- macOS: `capture_macos_window.swift PID PNG --menu` selects the process's one
  on-screen window at the pop-up menu level (`kCGPopUpMenuWindowLevel`, 101)
  and waits for stable bounds. On macOS 26, `screencapture -l` with that
  window's number returns the document window's image, so the helper captures
  the menu's own screen region with `screencapture -R`; the menu is the
  topmost window there. `xtask` requires the image to match those bounds at a
  whole-number scale.
- Windows: `capture_windows_menu.ps1 -AppProcessId PID -Output PNG` waits for
  the process's one visible `#32768` menu window with stable bounds and reads
  its items through UI Automation. It copies the menu from the desktop when
  nine sampled points show the menu itself. When another window covers it, as
  a system surface does on the hosted ARM64 runner, it renders the menu's own
  content with `PrintWindow(PW_RENDERFULLCONTENT)` and records the covering
  window's class in `occlusion_check`. `xtask` requires the same item titles, in order, as the
  application's ready record.

The row and folder commands each scene requires are written in title case
for macOS and Linux. On Windows `xtask` expects them in sentence case, as
Windows menus write them: Open in default app, Extract selected…, New
folder, Delete selected, Extract all…, Select all, as outline (#502).

For Windows scene 11, the observer hovers over Open with when ArcForge owns
the foreground and the menu is unobstructed. It matches the new popup to the
parent item's native submenu handle. The `open_with` record names the Shell
application items with native bitmaps and the popup's DPI. ArcForge reads
the attached GDI bitmap dimensions and the document window's DPI before the
popup opens. `xtask` matches the process, both Win32 menu handles, and item
positions to the desktop observer's report. At 96 DPI it expects 16 × 16
pixels, and at 192 DPI it expects 32 × 32 pixels. The record includes the
separate `11-entry-context-menu-open-with.png` image and reports any foreground
or occlusion blocker. Scene 10 verifies opening a synthetic text entry in
the default application.

The application still closes each menu after the scene's `.continue` file
arrives, using `cancelTracking` on macOS or `EndMenu` on Windows.

### Windows rectangle selection and pane motion

The Windows CI job launches ArcForge normally with a private portable
settings directory and the synthetic 320-entry `--long-outline` fixture.
`scripts/check_windows_marquee.ps1` verifies the foreground window's process
and geometry before moving the OS pointer and using Win32 `SendInput` for the
button. Each drag starts within a populated Outline row and continues
outside the window. UI Automation supplies the selected count and first
visible row. The downward drag selects at least five viewports to leave
room for the upward drag to cover at least two. The pointer stays outside
through mouse-up. The driver checks that further rows remain scrollable at
release and that selection and scrolling settle. If the rows change while UI
Automation enumerates them, the driver waits for a readable Outline within the
observation deadline. The source ZIP must retain its original hash.

The `native-marquee-<target>` artifact has one composed desktop copy for each
in-list drag, held pointer outside the window, and state after release.
`marquee.json` records the software revision, dimensions, DPI, and selection
observations. A desktop that cannot place and activate the ArcForge
window with room for pointer travel records a blocked result.

On the same isolated desktop the script reads the original client-area
animation preference, then sets it off, on, and off again through
`SystemParametersInfoW`. It clicks the Files and Inspector toolbar toggles
with the OS mouse, sampling both rendered dividers. Each enabled transition
must show intermediate widths, and each disabled transition must show only
its two endpoints. The other pane must stay in place. A read taken while a
software-rendered frame is still reaching the screen can mix two frames, and
the ARM64 runner once read an opening Inspector as 19 pixels, then closed.
So the script reads the strip again at once after a changed reading. While
the panes move, the second read often shows the next frame already: both
runners did so in the first run of this rule, with whole frames of their own.
A reading the second read does not repeat is therefore skipped only when it
is a mix: each row of its strip is the row at the same height of the read
before it or of the second read, and it is neither of them. Any other
reading, a frame the window shows for a moment included, is checked as
usual. The trace records how many readings were skipped as mixed, and the
artifact keeps the first such strip as `<transition>-torn-read.png`. The script restores the
original session preference in `finally`. The artifact includes the width
traces, a frame during the live Inspector transition, and a frame with Files
closed after each disabled phase.

At 96 DPI, the ARM64 run from
`81c1fb039b30a335d2b93e9a5d581f4ad379a98f` first observed Files reaching
its 162-pixel endpoint after 189 ms, with a 94 ms maximum interval between
samples. The unchanged replay observed the same endpoint after 159 ms
and 153 ms with animations disabled, both within the 175 ms limit and
with no intermediate width. All 12 transitions passed on the replay,
and the original animation preference was restored. The timing checks
were unchanged.
[First report](https://github.com/stokaro/arcforge/actions/runs/48102630267/artifacts/16189023160)
· [Same-source replay](https://github.com/stokaro/arcforge/actions/runs/48102630267/artifacts/16196598526)

### New Archive

Scenes 55–60 supply a synthetic input at the file picker callback and two
synthetic destination paths after the regular ZIP settings check. These scenes
exercise the native review and settings actions and the ordinary ZIP worker.
On Windows the observer invokes verified TaskDialog buttons by ID. On Linux
it checks the GTK helper's exact heading, response and focus before sending
each mnemonic on the isolated display. On macOS it completes the verified
AppKit sheet with its native button response. Scene 56 captures the save
panel that Choose Destination opens, the only place where the type is chosen
(#502); on macOS the application cancels the sheet after the capture, and on
Windows and Linux the observer cancels it. Windows writes the New Archive
titles and buttons in sentence case, such as Choose destination…, and the
driver and the Windows observer expect those labels; macOS and GNOME keep
title case. The destination callback waits until the driver has acknowledged
the preceding review. Scene 60 also captures the native application window
on macOS. Scenes 66–69 repeat the flow for a single-file XZ stream from the
same input and supply `Agenda.txt.xz` with the XZ file type as the
destination. Scenes 72, 93 and 73 plan a folder as a solid RAR 4 archive:
the observer chooses Solid in the warning dialog, cancels the review's
options and then the review, so they need no destination. Scene 94 makes
Agenda.txt and the Station Log folder separate gzip files with Format… behind
the review's Options… (#379); the observer cancels the review, which lists
the folder as skipped, so it needs no destination either. Scene 155 plans a
folder with two symbolic links as a ZIP (#867) and is canceled the same
way. No alert of the
flow has more than three buttons besides Cancel (#502): each review offers
Choose Destination (Use Eligible Items when an input is skipped), Add More
Inputs and Options, and the type's settings are behind Options, three to a
page.

### Windows and Linux native dialog observers

`xtask` invokes the platform helper with the launched ArcForge PID, the exact
`native_picker_title` from the ready record and a new absolute PNG path. For
example, with the actual process and title substituted:

```powershell
pwsh -NoProfile -NonInteractive -File scripts/capture_windows_dialog.ps1 `
  -AppProcessId 1234 -Title 'Export example.zip — full archive (CSV)' `
  -Output 'C:\capture\14-listing-save-panel-native-window.png'
```

```sh
/usr/bin/python3 scripts/capture_linux_dialog.py \
  --app-pid 1234 --title 'Export example.zip — full archive (CSV)' \
  --output /tmp/capture/14-listing-save-panel-native-window.png
```

The Windows helper requires a visible `#32770` window in the application's
process, the exact title and a bounded `GW_OWNER` chain belonging to that same
process. It inspects the real Common Item Dialog children, including DirectUI,
filename editing and native Save/Cancel controls. It requests normal foreground
activation and waits for stable bounds and a stable capture mode. When the
window is foreground and its sampled screen points are unobscured,
`System.Drawing.Graphics.CopyFromScreen` copies the actual desktop pixels inside
DWM's extended frame bounds, including the Windows frame.

An unrelated foreground window on a hosted desktop can prevent activation. In
that case, the helper uses the documented
[`PrintWindow`](https://learn.microsoft.com/en-us/windows/win32/api/winuser/nf-winuser-printwindow)
API with flags `0` for the same verified Save HWND. The owning application
renders its actual native window into the supplied bitmap. This mode uses the
full [`GetWindowRect`](https://learn.microsoft.com/en-us/windows/win32/api/winuser/nf-winuser-getwindowrect)
bounds, which can include invisible resize borders. Both modes use a
per-monitor-v2 DPI context and preserve the returned pixels without cropping or
redrawing. `capture_mode`, `capture_api`, `bounds_api` and `pixel_source` distinguish
desktop pixels from native window rendering; foreground and occlusion checks are
marked inapplicable for `window-render`, which does not establish an unobscured
on-screen window. The helper does not attach to another process's input queue.

After capture, the helper revalidates the handles, title, process and controls,
sends `WM_COMMAND` with `IDCANCEL` for that Cancel button, and observes the
dialog's destruction while its owner application remains open. Stage records on
stderr identify compilation, readiness, pixel capture and cancellation; the
parent's helper deadline also bounds a synchronous `PrintWindow` call.

On Linux, the portal owns the chooser in a separate process. The helper matches
its exact title and `_NET_WM_PID` to the GTK portal's D-Bus owner and observed
`/proc` process identity. `WM_TRANSIENT_FOR` must directly identify a window
owned by the launched ArcForge PID. The helper checks viewability, input focus,
occlusion, the real Openbox frame and stable physical bounds, then reads the
X server's root pixels with `XGetImage`. Encoding those pixels as PNG does not
add a frame or compose another image. After revalidating the same process and
ownership, the helper sends `WM_DELETE_WINDOW` only to that chooser and waits
for unmapping or destruction.

Both helpers refuse existing output files and report JSON on stdout. Discovery
and readiness have a 20-second bound; cancellation has a separate five-second
bound. The parent enforces a 35-second helper deadline. Before acknowledging the
scene, it requires `capture_kind: native-window`, native chrome, the expected
title, nonzero numeric window/parent IDs, matching application ownership and
`cancellation.window_closed: true`. Windows additionally requires the dialog's
own PID to match ArcForge and `native_controls_verified: true`. Linux requires
the verified GTK backend process and `transient_for_verified: true`. The parent
checks actual PNG dimensions against the reported bounds, records the helper's
path/SHA-256 and PNG SHA-256, and keeps helper stdout/stderr logs. A request record,
a client framebuffer, a helper error or an uncancelled dialog cannot satisfy the
native listing-panel scene.

For scene 06, `xtask` passes `-Kind message-box` on Windows or
`--kind message-box` on Linux and the exact caption the application reports:
`ArcForge` on Windows and for the GTK alert helper on Linux. Without the
helper the question ("Do you want to save the changes you made to
“workspace-demo.zip”?") would be the caption, as zenity 4 uses it as heading
and window title, but the Linux capture then fails: the evidence has to show
the helper's dialog, not the zenity fallback. These modes
reuse the same pixel, bounds and cancellation checks but verify alert ownership
separately from a file chooser:

- Windows requires the application's `#32770` and its same-process owner chain.
  TaskDialog draws its buttons inside `DirectUIHWND`, so they are not `Button`
  child windows. The helper reads them through UI Automation and requires
  exactly **Save**, **Don't Save** and **Cancel**, left to right, whose
  automation IDs carry the control IDs 100, 101 and 2: the custom buttons of
  `arcforge-platform-windows`, with Cancel last under the `IDCANCEL` ID. The
  dialog must have a `DirectUIHWND` child, the buttons must belong to the
  ArcForge process, and each automation ID must be `CommandButton_` followed
  by the control ID. A failed check lists every button UI Automation
  reported. The helper records labels, automation IDs and control IDs, and
  sends `TDM_CLICK_BUTTON` for the verified Cancel control (ID 2) only.
  Extraction reports (99 and 126) require the native **Extraction complete**
  heading and the owned **Copy destination** and **Done** buttons. If UI Automation omits a button ID, the observer records
  it as missing, invokes the verified **Done** element through UI Automation,
  and waits for that dialog to close. Any supplied ID must still match.
  The Save expiry scene reads the buttons before drawing. After drawing it
  checks the same HWND, owner and bounds through Win32, then observes the
  dialog closing and its owner recovering. An expiring UI Automation server
  can disconnect while those Win32 checks are still available.
  Standard Save dialogs retain their existing checks.
- Linux requires an `arcforge-alert-gtk` process installed in the same
  directory as the launched ArcForge executable, whose `/proc` parent is that
  process and whose command line carries a `--heading=` argument, with the
  exact title. Its window must name an ArcForge window in `WM_TRANSIENT_FOR`
  and carry the dialog window type; `xtask` then requires
  `dialog_backend: arcforge-alert-gtk` and `transient_for_verified: true`. The
  script still recognizes the zenity fallback (a `zenity --question` child,
  found through the single visible ArcForge window because zenity sets no
  transient parent, and accepted with the normal window type GTK 4 gives it),
  but `xtask` rejects a capture of it. It retains process start times to
  detect reused PIDs. libadwaita and zenity 4 draw their own decorations and
  ask the window manager for none, so Openbox publishes zero frame extents;
  for an alert the script accepts zero extents once they are published and
  records `decorations: client-side`. Cancellation uses `WM_DELETE_WINDOW` on
  that verified dialog only. Discovery, drawing, and input require a modal
  GTK alert. While awaiting unmap or destruction, the script verifies the
  same dialog and owner as its modal flag clears. The script confirms
  ArcForge remains running afterwards. Capture qualification covers X11.
  On Wayland, ArcForge exports its window through `xdg-foreign`.
- On both systems an alert PNG may be as small as 240 by 100 pixels, against
  320 by 240 for windows and file panels; the Windows TaskDialog is 446 by
  148 at 96 DPI.

The Windows app and UI-test executables embed a Common Controls v6 dependency;
both supported Windows targets use MSVC. The GTK capture session builds
`arcforge-alert-gtk` next to the capture binary and installs `zenity` in
addition to the FileChooser portal. This harness does not establish
Windows 10 or 11 runtime coverage until the corresponding native runner has
executed it; each capture record remains authoritative for the tested OS build.

Primary contracts: [rfd 0.18.0 TaskDialog implementation](https://github.com/PolyMeilex/rfd/blob/1668843402402c0b0942e900f6a1720b7b73e845/src/backend/win_cid/message_dialog.rs),
[rfd zenity question](https://github.com/PolyMeilex/rfd/blob/1668843402402c0b0942e900f6a1720b7b73e845/src/backend/linux/zenity.rs),
[libadwaita `AdwMessageDialog`](https://gnome.pages.gitlab.gnome.org/libadwaita/doc/1.2/class.MessageDialog.html),
and [Windows `TDM_CLICK_BUTTON`](https://learn.microsoft.com/en-us/windows/win32/controls/tdm-click-button).

### macOS CI display size

The first native run exposed a 1024 × 768 macOS runner desktop, which constrained
the actual application window. The helper now queries the main display's
supported modes through
[`CGDisplayCopyAllDisplayModes`](https://developer.apple.com/documentation/coregraphics/quartz-display-services)
and, **only inside GitHub Actions**, requests a larger desktop-usable mode through
`CGBeginDisplayConfiguration`, `CGConfigureDisplayWithDisplayMode`, and
`CGCompleteDisplayConfiguration` with
[`forSession`](https://developer.apple.com/documentation/coregraphics/cgconfigureoption/forsession).
This scope survives the helper process and lasts only for the ephemeral runner's
login session; it does not save permanent display preferences. It prefers at least 1600 × 1000, with a 1440 × 900
minimum, leaving room for the 1280 × 800 application scene and real system UI.
It selects only an advertised mode; it does not create a virtual display, enlarge
a screenshot, or change screen-recording permissions. Local `gui-capture` leaves
the desktop mode alone.

The earlier `CGDisplaySetDisplayMode` attempt reported a larger mode while its
helper was running, but the app still opened at the old size. Apple's
[API contract](https://developer.apple.com/documentation/coregraphics/cgdisplaysetdisplaymode(_:_:_:))
explains why: that change reverts when the calling program exits.

`display_configuration` records the available modes, original mode/bounds,
requested scope/mode, CoreGraphics result, and observed final mode/bounds. The
transition has a two-second bound. Before starting ArcForge, xtask launches a
separate read-only `--describe-desktop` process after the setter has exited and
records `after_helper_exit` plus `persists_after_helper_exit`. A reverted mode or
smaller bounds cannot remain labelled as a successful configuration. If the host exposes no suitable mode or declines
the change, that outcome remains explicit and the actual smaller capture remains
labelled with its true dimensions. The scene PNG and viewport metadata remain the
evidence for the window size actually rendered.

### Windows CI software OpenGL

The first Windows x64 and ARM64 runs both failed native startup with
`egui_glow requires opengl 2.0+`. The headless tests and package verification had
passed because they do not create an OpenGL context. CI now prepares a software
driver for this hosted-machine limitation, without replacing Glow or using an
offscreen UI renderer.

[`prepare_windows_capture_driver.ps1`](../scripts/prepare_windows_capture_driver.ps1)
uses the producer's
[`mmozeiko/build-mesa` source revision](https://github.com/mmozeiko/build-mesa/tree/73f7cfb6d2ec725d1c036c33eba62f420f87818e)
and [Mesa 26.3.1 release](https://github.com/mmozeiko/build-mesa/releases/tag/26.3.1),
which builds llvmpipe with LLVM 23.1.5. The producer documents static WGL DLLs for
both native architectures. The driver archives are pinned by SHA-256:

| Architecture | Release asset | SHA-256 |
| --- | --- | --- |
| x64 | `mesa-llvmpipe-x64-26.3.1.7z` | `08145a3717e0c1be0d97b74b53070f14eb39cb2f7de22f84fe20d1a581299c12` |
| ARM64 | `mesa-llvmpipe-arm64-26.3.1.7z` | `c74c960c0416f3fa7f55dd877c34bbb1408f097cdf20a5638cd10ac1c90ae3c5` |

The script verifies the package digest and the DLL's PE architecture, then places
only `opengl32.dll` beside the debug capture executable. This follows Mesa's
[documented per-application WGL deployment](https://docs.mesa3d.org/drivers/llvmpipe.html#windows).
It changes no system library, driver registration, or permission. Package
verification and upload happen first. Downloaded archives stay in `RUNNER_TEMP`,
the deployed DLL is removed before the Rust cache is saved, and no Mesa binary is
included in `dist/`, release bundles, or screenshot artifacts.

Runtime metadata explicitly records the software driver, upstream source commit,
archive SHA-256, and deployed library path/SHA-256. The recorded library identity
describes the prepared runtime; successful native pixels still require the actual
window/context to start. This evidence does not establish hardware GPU behavior.

The external runtime has its own licenses. Mesa's
[license overview](https://docs.mesa3d.org/license.html) identifies its core as MIT
and directs readers to component SPDX identifiers and the source `licenses/`
directory; it does not describe every component as identically licensed. LLVM's
[23.1.5 license](https://github.com/llvm/llvm-project/blob/llvmorg-23.1.5/llvm/LICENSE.TXT)
is Apache 2.0 with LLVM exceptions and retains its additional component notices.
These terms apply to the CI toolchain runtime, independently of ArcForge's MIT
license. A future decision to distribute that runtime with the product requires
its own complete source/notice inventory.

## Native macOS outline scrolling

The macOS 26 hosted capture also opens a separate synthetic archive with
100 numbered rows. The driver confirms that Quartz event posting is
available and that the expected window is the top window owned by the
launched ArcForge process at the outline position. Where a gesture begins, a
desktop accessibility hit test also confirms that ArcForge owns the point and
is the active app. One helper process posts the whole sequence of precise
touch and momentum phases through the HID event tap and reports when it posted
each one. The application checks focus and pointer position, then records the
phase and delta received by its normal input path and the laid-out row origin
over the next four frames. The check requires a hard stop during outward
trackpad motion and momentum at both ends, and movement on the first update
after a reverse gesture.

egui ends a trackpad gesture when no event arrives for a second and then
smooths the next move over several frames (#706). An event that comes more
than 0.9 seconds after the previous one of its gesture therefore tests the
runner, not ArcForge. The driver finishes that gesture without judging it,
returns the outline to the edge the gesture started from and repeats it, up
to three attempts. The window captures at the top and bottom are taken
between gestures for the same reason.

The run report records the two boundary frames, the scroll trace, and each
discarded attempt with its gaps. An unavailable event-posting permission or a
window that no longer owns the target point is recorded as blocked. The
runner reports an error if it posts a phase that does not reach the
application, if the observed list drifts outside its range, if every attempt
of a gesture had a late event, or if the ZIP changes. The test only posts
input on the disposable GitHub-hosted desktop.

## Type comparison with the native list

`cargo xtask type-capture [--target TARGET] [--directory NEW_DIR]` checks that
list text has the platform's size and is as crisp as the platform's own list
at the same scale (#167). ArcForge opens the type fixture with
`--capture-type`, shows the contents list in the light and then the dark
appearance and reports where the name "Documents" is drawn, in the
screenshot's pixels. A helper draws the same name in the platform's list:

| Platform | Reference list | Pixels |
| --- | --- | --- |
| macOS | `scripts/native_list_macos.swift`: `NSTableView`, 13 pt system font, 24 pt rows | Window capture with existing authorization, or AppKit content-view render at the window's backing scale |
| Windows | `scripts/native_list_windows.ps1`: `SysListView32` in report view with the Explorer theme (`DarkMode_Explorer` when dark), message font, focus cues hidden as Explorer hides them until the keyboard is used | `CopyFromScreen` of the list; `PrintWindow` with `PW_RENDERFULLCONTENT` when another process's window covers it, with that window's class recorded |
| Linux | `scripts/native_list_gtk.py`: GTK 4 `ColumnView`, the widget GNOME Files uses, with ArcForge's face and pixel size | `XGetImage` of its window |

Both images are measured alike on the first glyph, the "D", inside the
reported rectangle: the background is the median luma, the ink the luma
furthest from it. The cap height is the sum of the glyph's rows, each counted
by its strongest coverage relative to the strongest of all. The edge width is
the number of pixels between 10% and 90% of the stem's peak coverage on the
way into the stem, averaged over the middle half of its rows; the stem
strength is that peak coverage. ArcForge matches when its cap height is within
one pixel (or 8% of the native height, if larger), its edge at most one pixel
wider, its stem within 0.15 of the native one, weaker or heavier, and the full
word's ink extent within one pixel. The word-width check keeps a fractional
glyph origin from turning one threshold-crossing edge pixel into a false
failure while still rejecting tracking or coverage changes repeated across
the label. GDI gives each letter a whole-pixel advance in the Win32 list, so
the Windows helper also reports the word's width with GDI's advances and with
the font's own, and the comparison takes that difference off the native width
first. The first glyph ends at the lightest column between 0.6 and 1.4 cap
heights from its left edge, because at 1x the "D" and the "o" share
anti-aliased pixels. Any other result fails the command; each run keeps
both images, `compare-light.png` and `compare-dark.png` (the two words side by
side, enlarged without smoothing) and `comparison.json`.

Linux runs twice, at `WINIT_X11_SCALE_FACTOR`/`GDK_SCALE` 1 and 2, so the
comparison includes 2x. On macOS CI the helper first asks CoreGraphics for a
HiDPI mode, listed with `kCGDisplayShowDuplicateLowResolutionModes`, and
records whether the runner offered one; Windows runs at the desktop's DPI.
The `Windows list text at 200%` workflow runs it by hand at 192 DPI:
`scripts/run_scaled_windows_session.ps1` logs on over Remote Desktop to a
session of that scale, because a hosted runner's own desktop stops at 125%.
CI runs the comparison after the scene captures in every native job that
captures and keeps it in the same artifact under `type-capture/`.

## Provenance and validation

`capture-run.json` records the native target, source commit and dirty state,
build command/profile/feature, executable hash before and after capture, fixture
and generator hashes, actual OS version, selected runner environment fields,
scene hashes, and native-window outcomes. Scene JSON uses schema version 2.
Preview records include process ID, observed entry and snapshot identity, metadata
revision, CRC status and decoded image dimensions. Empty records explicitly have
no document, selection or pending picker. Edit records identify the archive,
the pending deletion count, an open prompt or picker, and the observed error.
Native file-panel evidence identifies the OS window class, dialog and parent
window IDs, process ownership and actual pixels. Windows/Linux readiness records
remain explicitly separate from the OS observer's result; that result also
records targeted cancellation, bounds, capture API and helper source hash.
Client records include actual pixel dimensions, scale, theme, viewport state and
font paths/names/weights/variation coordinates.

Source archives are hashed again after capture. The driver rejects changed
fixtures or executables, wrong process/OS/architecture metadata, missing scene
state, invalid PNG dimensions, and incomplete runs. A uniform renderer image is
rejected before publication. These checks do not replace visual inspection:
review every actual PNG for clipping, legibility, font selection, geometry and
preview content. A dirty or uncommitted source checkout is rejected before the
capture build; a changed revision or dirty state after capture also fails the run.

`app.stdout.log` and `app.stderr.log` are retained even when native startup fails.
Native window helpers have separate stdout/stderr logs; the macOS helper also
retains its build log. Read `capture-run.json` before
using any image from a failed run. Small `.ready` and `.continue` files are the
driver's scene handshake, not application data.

## CI coverage and limits

The existing six native CI jobs capture both architectures of Linux, Windows and
macOS after their unchanged release package checks. A separate capture-only
`macos-26` ARM64 job supplies current macOS appearance without changing the six
targets or exact release asset inventory. Pushes to main, runs started by hand
and tags always capture; a pull request captures only with the `ci-screenshots`
label ([rules](development.md#ci-captures-and-the-ci-screenshots-label)). Runner labels are defined by the
[GitHub-hosted runner reference](https://docs.github.com/en/actions/reference/runners/github-hosted-runners);
the artifact records the OS/image version actually used.

Artifacts are named `native-gui-<target>` and
`native-gui-macos-26-aarch64-apple-darwin`. They are kept outside `dist/` and outside
the `arcforge-*` artifact pattern used to assemble release bundles. CI uploads
available diagnostics on failure, but a missing mandatory scene fails its job.
Unit tests and `--version` do not establish a native GUI capture.

The workspace tests in `cargo xtask check` exercise an alert helper process
that prints the Discard response and then terminates by signal. The GTK adapter
must report failure even when stdout contains a valid action. The case covers
ordinary and withdrawable alerts on Unix.

The separate [scheduled ZIP64 stress run](zip64-verification.md#scheduled-stress)
exercises materialized offsets and exact entry counts under a fixed runner
budget. The ordinary native matrix retains its bounded package verification.

### ZIP editing acceptance gates

The bounded `cargo xtask check` suite covers rejected ZIP passwords and volume
selections, incomplete extraction, and interrupted saves. For example,
`an_interrupted_zip_save_leaves_the_original_or_its_checked_output` exercises
interrupted publication and recovery, while `a_failed_extraction_reports_retained_files_and_preserves_a_failed_replacement`
checks the exact output left by a failed CLI extraction. The capture
validator also rejects mismatched archive revisions and a changed viewport
or selection after returning from the compact workspace. Scenes 01 and 63
record the rendered outline bounds from the first visible row through the
selected guide. The capture waits for file type lookups in those rows to
finish, including lookups that keep the fallback icon. The validator
requires the same bounds, scale, and exact pixels in that rectangle in both
client images. The manifest records the checked pixel rectangle. Later rows
can still be receiving file type icons, and the inspector and native window
chrome have separate checks.

At source `615d1fd68`, the following native GUI jobs independently verified the
created ZIP, the saved copy, and the extracted tree. All five extracted entries
matched their expected modification times. macOS and Linux also matched all
five POSIX permission settings. The input and saved ZIPs both stayed
byte-identical during extraction. The outline's comparison rectangle matched
exactly in each job.

| Desktop | External save recorded by the replay | Capture manifest and frames |
| --- | --- | --- |
| macOS 26 ARM64 | TextEdit wrote 46 bytes and replaced the working copy | [Hosted artifact](https://github.com/stokaro/arcforge/actions/runs/49096163455/artifacts/16668304815) |
| macOS 15 ARM64 and Intel | The capture driver wrote the fixture edit | [ARM64](https://github.com/stokaro/arcforge/actions/runs/49096163455/artifacts/16671480119) · [Intel](https://github.com/stokaro/arcforge/actions/runs/49096163455/artifacts/16672096646) |
| Windows x64 and ARM64 | Notepad wrote 71 bytes in place | [x64](https://github.com/stokaro/arcforge/actions/runs/49096163455/artifacts/16670019687) · [ARM64](https://github.com/stokaro/arcforge/actions/runs/49096163455/artifacts/16670633553) |
| Linux x64 and ARM64 | Mousepad wrote 71 bytes and replaced the working copy | [x64](https://github.com/stokaro/arcforge/actions/runs/49096163455/artifacts/16669607512) · [ARM64](https://github.com/stokaro/arcforge/actions/runs/49096163455/artifacts/16670450632) |

The native ZIP replay generates its input from
[its Python fixture and independent verifier](../xtask/src/gui_capture/verify_editor_extraction.py).
The fixture uses original synthetic text. The replay compares the saved ZIP
and extracted files against known bytes, names and times. On macOS and Linux
it checks non-default directory and file permissions in both the ZIP and the
extracted tree. The verifier's own tests reject changed contents, unexpected
paths and times, and POSIX metadata silently replaced with default values.

Finder, File Explorer and Nautilus have separate weekly workflows. They run
on `main` each Monday and support a manual replay. The linked jobs give the
maintainers the commands, evidence and runner budgets for each desktop.

| Desktop | Schedule (UTC) | Last measured job time | Budget per job |
| --- | --- | --- | --- |
| [Finder](../.github/workflows/probe-p1-outbound-finder.yml), macOS 15 and 26 ARM64 | 04:13 | 5:47 to 5:55 | 35 min |
| [File Explorer](../.github/workflows/probe-p1-outbound-explorer.yml), Windows x64 and ARM64 | 04:36 | 4:29 to 7:27 | 50 min |
| [Nautilus](../.github/workflows/probe-arcforge-wayland-workspace.yml), Linux x64 Sway Wayland | 04:52 | 6:55 | 30 min |

The outbound replays passed on `7cf880d61`. Finder received the exact selected
files and folder, including its empty directory, and the ZIP stayed unchanged.
[macOS 15](https://github.com/stokaro/arcforge/actions/runs/49088634270/artifacts/16665587506)
and [macOS 26](https://github.com/stokaro/arcforge/actions/runs/49088634270/artifacts/16666310250).
File Explorer verified the empty folder, the exact download mark, and staging
cleanup on both accepted drops. Cancellation left no staging or destination
output. [Windows x64](https://github.com/stokaro/arcforge/actions/runs/49088634272/artifacts/16665627741)
and [Windows ARM64](https://github.com/stokaro/arcforge/actions/runs/49088634272/artifacts/16665412673).
Nautilus verified exact payloads, cancellation, and recovery of a later
Mousepad save after ArcForge was relaunched.
[Sway Wayland x64](https://github.com/stokaro/arcforge/actions/runs/49088634278/artifacts/16665023927).

The shared-device change passed the [Sway replay](https://github.com/stokaro/arcforge/actions/runs/49095337426/artifacts/16668965808)
and the [GNOME round trip](https://github.com/stokaro/arcforge/actions/runs/49095337426/artifacts/16668242519)
at `26689a283`. In GNOME, Files dropped a file into ArcForge, received a
copy from ArcForge, and dropped a second file into the same window. The
observer verified one Wayland data device throughout, rejected a drop of
ArcForge's own outbound copy back onto its window, and checked that making
the copy left the source ZIP unchanged.

After #836 merged, the outgoing-drop replays also passed at `4c67be3b8`.
Finder received the exact selection on [macOS 15](https://github.com/stokaro/arcforge/actions/runs/49116567641/artifacts/16677591588)
and [macOS 26](https://github.com/stokaro/arcforge/actions/runs/49116567641/artifacts/16676439778).
File Explorer checked the selected files, empty directory, download mark, and staging cleanup on
[Windows x64](https://github.com/stokaro/arcforge/actions/runs/49116567269/artifacts/16677696192)
and [ARM64](https://github.com/stokaro/arcforge/actions/runs/49116567269/artifacts/16677760669).
The [GNOME Wayland replay](https://github.com/stokaro/arcforge/actions/runs/49116564000/artifacts/16677551002)
passed the drag-in, drag-out, and drag-in-again sequence on the same connection.
[Nautilus on Sway](https://github.com/stokaro/arcforge/actions/runs/49116564000/artifacts/16677671813)
passed file and directory drops, cancellation, and recovery of a later Mousepad save.

The ordinary six-target CI verifies the packaged programs. These separate
desktop drag replays exercise the native capture build.
[#540](https://github.com/stokaro/arcforge/issues/540) tracks X11 outbound
drag and broader receiving-app coverage.

The workflow retains the production renderer on each OS. Native macOS
captures verify the Metal backend, and Windows and Linux captures use Glow.
Runtime failures remain visible. Rendering evidence comes from an observed
window and the retained captures. Do not describe a
platform as visually verified until its actual artifacts have been downloaded
and inspected.

After review, keep selected original images and their provenance under the
[repository screenshot convention](../screenshots/README.md). Capture metadata
supports comparison; it does not assert BetterZip fidelity by itself.

## Reviewed filename workflow delivery

The [filename workflow gallery](../screenshots/zip-filename-workflow/README.md) contains 30 reviewed original PNGs published by [PR #132](https://github.com/stokaro/arcforge/pull/132), covering scenes 19–28 on macOS 26 ARM64, Windows x64 and Linux x64. All seven native variants retain their original capture manifest and ten scene JSON files. These are the PR #131 captures from CI run `46199105830`, source `6e69982159b884d4f5245df5a0e4ab033018809a`; they do not validate later application revisions. The [delivery verification record](verification/zip-filename-workflow.md) pins the source, successful CI jobs, independent-reader report and limitations.

Scene 26 captures and cancels the real native Save As panel. Scene 27 separately publishes a deterministic destination through the ordinary Save As worker and independently verifies the reopened ZIP; it does not establish an automated native Save-button click. macOS Undo/Redo uses the installed native Edit-menu action; Windows/Linux use application keyboard events. These records do not claim physical macOS keyboard delivery or tooltip hover. The gallery distinguishes client-area pixels, native window chrome, visually inspected platforms and metadata-only variants.

## Native archive context menu and row drag

CI exercises the row menu and a staged archive move using the OS pointer on
the hosted macOS 26 ARM64 and Windows x64 and ARM64 desktops. The app builds
from the CI checkout and opens a ZIP from `scripts/generate_archive_pointer_fixture.py`
with a native file drop into an empty window. The macOS report accompanies
the native-capture debug binary's build record, including its source revision
and SHA-256. The macOS observer sends Core Graphics HID events, checks the
AppKit popup and row outline, and chooses Preview on secondary button release.
The Windows observer uses `SetCursorPos` and `SendInput` on an isolated Win32
desktop and waits for the popup after button release.

Each observer checks detached Preview focus, a fresh primary selection after
Escape, and the staged `Docs/Alpha.txt` move. The original ZIP must remain
byte-identical. CI rejects mismatched application state. If the desktop
refuses event posting, the observer records a blocked replay and the check
fails. `archive-pointer/replay.json` and the composited PNGs are kept in the
macOS native GUI and Windows native marquee artifacts. The replay needs a
hosted interactive CI desktop with access to native input and screen capture.

The file source runs in a separate process. On macOS an AppKit dragging
session offers a file URL. On Windows WinForms offers the shell file list.
Both observers require the source to report Copy and the original workspace
to open the ZIP. The macOS observer checks which process is in the foreground
after the AppKit source exits. If ArcForge is already active after the ZIP drop,
the CI replay activates Finder before exercising the return to ArcForge. It
clicks the workspace's status-bar background after checking that the visible
window belongs to ArcForge and that the point is clear of an accessibility
press action. The [macOS 26 inactive-workspace replay](https://github.com/stokaro/arcforge/actions/runs/49525764569/artifacts/16869994426)
records the click and the successful return to the original workspace. Each
observer undoes the staged row move, then
drops a text file with a Unicode name and verifies the owned Add and Replace
review. The ZIP stays byte-identical while changes are staged. After explicit
Save, the shared Python verifier checks the full list of ZIP members and their
exact payloads. The dropped text file stays byte-identical.

Both [Windows native replays](https://github.com/stokaro/arcforge/actions/runs/49004116690)
passed at probe revision `0a6b1f75`, which adds a test workflow to the
implementation at `7d97fb33`. The [Windows Server 2025 x64 artifact](https://github.com/stokaro/arcforge/actions/runs/49004116690/artifacts/16629950638)
and [Windows 11 ARM64 artifact](https://github.com/stokaro/arcforge/actions/runs/49004116690/artifacts/16628978785)
each record a 96-DPI light desktop, an owned 385 × 284 Add and Replace
dialog, Copy for both drops, and the independent ZIP payload comparison.
The Windows probe used the same checks inline before those checks moved to
the shared Python verifier.

The [macOS native replay](https://github.com/stokaro/arcforge/actions/runs/49008763801)
passed at probe revision `34ed11d69`. Its [macOS 26.7.3 ARM64 artifact](https://github.com/stokaro/arcforge/actions/runs/49008763801/artifacts/16631806647)
records a 1× light desktop, an attached Add and Replace sheet, native Copy
callbacks, the workspace's successful save status and the independent ZIP
payload comparison.

## Windows ZIP association

The installed MSI replay launches the Unicode ZIP through the Windows Shell
with ArcForge's registered ZIP ProgID. It waits for the installed ArcForge
process and an archive window with the exact fixture name, then checks that
File Explorer is still the default ZIP handler. The replay includes the
separate Open with dialog and checks that ArcForge is offered there.

All 30 MSI lifecycle checks passed on
[Windows Server 2025 x64](https://github.com/stokaro/arcforge/actions/runs/49008384652/artifacts/16633495897)
and
[Windows 11 ARM64](https://github.com/stokaro/arcforge/actions/runs/49008384652/artifacts/16633805422).
The [native run](https://github.com/stokaro/arcforge/actions/runs/49008384652)
built source `68afca856b430416539846dc353db8f9c93ca848`. Its MSI check
script matches the acceptance branch. Each artifact has the reported launch
method in `msi-lifecycle.json` and the opened archive in
`05-open-archive.png`.

## Outbound Finder drops from ArcForge

The [combined-source replay](https://github.com/stokaro/arcforge/actions/runs/49084024979)
passed at `e3918e89f` on macOS 15 and 26. The artifact records both
successful drops and the canceled gesture in between.

The [native replay](https://github.com/stokaro/arcforge/actions/runs/49021525521)
used the debug ArcForge executable at `5dca73c32d0a76b2637e3a7a4df5a681b1104dd3`
on ARM64 macOS 15.8.3 and 26.7.3. In one window it copied to Finder, pressed
Escape while holding the next drag, and made another successful Copy. The destination stayed empty before release and after Escape. Finder
received the exact selection, including nested files and an empty directory.
The original ZIP matched byte for byte. See the
[whole-display captures, fixture, and replay](../screenshots/macos-finder-archive-drop/README.md).
Walking a held drag out of the window transfers event ownership to AppKit.
ArcForge releases the egui gesture at that handoff so the source can start
another drag after the native session ends.

## Outbound File Explorer drops from ArcForge

The [combined-source replay](https://github.com/stokaro/arcforge/actions/runs/49084024942)
passed at `e3918e89f` on Windows x64 and ARM64. It checked the folder's
contents, the download mark, and cancellation between copies.

The [native replay](https://github.com/stokaro/arcforge/actions/runs/49032889114)
used the debug ArcForge executable at `3d38def1` on Windows Server 2025
x64 build 26100 and Windows 11 ARM64 build 26200. File Explorer accepted
both copies in the same window and received the selected folder, nested
bytes, empty directory, and exact `Zone.Identifier`. Escape and the held
gestures left the destination and private staging empty. The source ZIP
and its download mark were unchanged. On the ARM64 hosted desktop the
observer waited for ArcForge and File Explorer to remain exposed after
the first-run overlays before it sent the gesture.

An earlier [x64 trace](https://github.com/stokaro/arcforge/actions/runs/49030773033/artifacts/16640194874)
showed a successful OLE Copy response with an empty destination, including
with the staging directory kept alive for eight seconds. Passing the drive
or UNC spelling of the same checked staging path restored actual copying.
The adapter verifies both spellings on the worker before offering the paths
to the Shell. See the [native screenshot and replay](../screenshots/windows-explorer-archive-drop/README.md).

## Outbound Wayland drops and editor updates

The [combined-source replay](https://github.com/stokaro/arcforge/actions/runs/49084025024)
passed at `e3918e89f` on Ubuntu 24.04 x64 with Sway 1.9 and Nautilus 46.4.
The job built ArcForge with the Winit revision in `Cargo.lock` and checked
file, folder and mixed selections with a canceled drag between copies. It
also checked a real Mousepad save, recovery after quitting, and approving
an edit after closing the archive. Python read the resulting ZIP and
matched the edited file and unchanged sibling. See the
[Wayland captures and fixture details](../screenshots/wayland-archive-drop/README.md).
