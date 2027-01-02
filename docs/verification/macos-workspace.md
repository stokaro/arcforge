# Mac workspace verification

[Issue #1203](https://github.com/stokaro/arcforge/issues/1203) starts from
[the merged desktop](https://github.com/stokaro/arcforge/commit/1106d2c4791f419b27187d34ae30fa0b817fdcfe).
This is a routing index for the 300 proposed states. Each link opens the
gesture and outcome in the pinned design. The checks and captures in the
last two columns cover related behavior, often just part of a route. Read
their platform and revision notes before using any as evidence.

- **Existing** identifies an implementation to exercise again.
- **Review** flags a layout, timing or interaction that needs direct comparison.
- **Missing** identifies a gap observed at the baseline. See the regression
  cases below for changes since that snapshot.
- **Package** requires a particular edition, environment or system service.
- **Deferred** keeps C28 outside acceptance as specified in #885.

None of these classifications records a pass. Report the physical record,
owning document and job, terminal result, package, revision and measured
display conditions with each replay. Follow the [capture conventions](../../screenshots/README.md).
Keep account information and private paths out of shared artifacts.

[Mac archive windows](../../screenshots/macos-workspace/README.md)
records the first captured results for A09, B02, G04, G07, H02 and M05
and the limits of the keyboard run.

## Commands

The [design matrix](https://github.com/stokaro/arcforge/blob/6ef218692b7fbdc76ba3c79b0839641ad0313cf7/docs/design/macos-workspace/Commands.md)
and [Mac inventory](../commands.md#macos-1) match in order on all 149
(menu, title, shortcut) rows at `49ac94700`. This includes variants.
Run `cargo test --locked -p arcforge-platform-macos --test form_window commands_document`
to compare [AppKit menu definitions](../../crates/platform-macos/tests/form_window/menus.rs)
with the inventory. Test dispatch separately with the intended responder,
document, level and selection. Compare shared file outcomes with
[#1200](https://github.com/stokaro/arcforge/issues/1200).

## Reproduce the first route

Run from the repository root on a disposable Mac. Use a fresh directory
for each variant. The [fixture generator](../../scripts/macos_workspace.py)
refuses to reuse a directory. It only needs Python 3 and the repository.

```sh
run="$(mktemp -d)/workspace"
python3 -B scripts/macos_workspace.py prepare "$run"
python3 -B scripts/macos_workspace.py before "$run"
```

1. Open `Field notes.zip` from Finder. Disclose Illustrations in Outline,
   select Alpine lake.png, then press Command-1, Command-3, Command-4,
   Command-5 and Command-2. Check the preview and the last component of the
   path. Browse the three images in full screen and return to the same row.
2. Select through First light.png. Use Shift-Command-R, choose Projects
   directly and preserve the directory hierarchy. Choose Show All and
   verify that First light.png is new, the two existing images need a
   decision and Illustrations will merge. Open Review Conflicts. Choose Keep Both for
   Alpine lake.png and Replace if Newer for Blue hour.png. After review,
   run `mkdir "$run/Projects/Illustrations/First light.png"`. Only this new
   conflict should need a decision. Cancel and run
   `python3 -B scripts/macos_workspace.py canceled "$run"`.
3. Repeat with a fresh directory. This time choose Keep Both on the late
   conflict. Continue in the background, open Delivery.zip and check the
   first job in Activity. After completion run
   `python3 -B scripts/macos_workspace.py completed "$run"`. It compares
   the complete Projects tree, including the empty late directory, both
   numbered names, the existing drawing and the source ZIP.

   For a separate conflict check, approve two replacements, then edit
   one destination or swap it for a file with the same length and date.
   The revised list must ask only about that file. Skip it and confirm
   that the other replacement goes through. Repeat with an automatic
   policy and a file that appears where the review promised Create.
   Neither that file nor a newer file listed as Skip may be overwritten
   without a new decision.
4. Stage Alpine lake.png as Braies.png. Show only staged changes. Undo,
   redo, then have an independent writer append a member to the original.

   ```sh
   python3 - "$run" <<'PY'
   from pathlib import Path
   import sys, zipfile
   with zipfile.ZipFile(Path(sys.argv[1]) / "Field notes.zip", "a") as source:
       source.writestr("Concurrent.txt", b"Keep my work.\n")
   PY
   ```

   Check the refusal to replace the modified source. Reopen asks before
   discarding the rename. Cancel and keep the new revision. ArcForge
   cannot write a copy from an invalidated source. For this fixture only,
   keep the newer archive under a second name and restore the exact
   original bytes from a second fresh fixture. Reopen must now preserve
   the rename. Review Save As to Revised.zip, test that copy, and restore
   the other editor's revision to its original path. Run
   `python3 -B scripts/macos_workspace.py saved "$run"` to check both
   versions with an independent reader.

Run the [document and job tests](../../crates/ui-egui/src/tests/extraction_sheet/macos_workspace.rs)
with `cargo test --locked -p arcforge-ui-egui --lib macos_field_notes`.
The tests take the queued write before it begins and introduce the late
directory, then release the same job. While it waits for input they open
Delivery.zip and select its record zero, which must stay selected after
both cancel and resume. The save test performs the backup exchange inside
its temporary directory. These tests exercise the workspace commands
and workers. They do not operate Finder, file panels or VoiceOver.

The test images are synthetic and have distinct pixels. The ZIP also
includes a PDF, long list, hidden entry, empty folder and Unicode names.
Delivery.zip wraps the original. Duplicates.zip uses two physical records
with different data. Large.zip has 10,000 files. Partial.zip ends before
the central directory. Damaged.zip has one bad checksum and one intact
record. Protected.7z uses the [existing protected header fixture](../../crates/core/src/archive/provider_tests/sevenz_codecs.rs).
Field.z01, Field.z02 and Field.zip reproduce the [Info-ZIP set](../../scripts/generate_split_zip_fixture.py).
Read nested.eml, mailbox.mbox and broken.eml with the
[mail manifest](../../tests/fixtures/mail/manifest.txt). MIME lacks
per-entry checksums, so successful listing alone cannot verify payloads.

## Repeat on a packaged Intel or Apple silicon Mac

The [Mac workflow](../../.github/workflows/probe-p1-outbound-finder.yml)
has a manual `workspace` input. It runs both architectures on native
hardware and leaves the scheduled Finder check unchanged. To test a
branch from the repository root, run

```sh
gh workflow run probe-p1-outbound-finder.yml --ref "$(git branch --show-current)" -f workspace=true
```

Check the branch commit in each package report before comparing frames.
The full direct package stays on its hosted Mac. The two
`macos-workspace-*` artifacts contain only synthetic frames and reports.
For the separate sandboxed Finder route, also set `app_store=true`.
The [direct replay](../../scripts/check_macos_full_integration.sh) checks
the native windows, motion preference and keyboard in both appearances.

- N04–N06 use `--workspace-records`. Generate Versions.zip with
  `python3 -B scripts/macos_workspace.py prepare-records` and the fixture
  directory. Shift-Command-Period reveals .Private.txt. Check its
  accessibility label and Information page. Hiding it must remove its
  selection and checksum. Expand Reports and distinguish both Notes.txt
  rows by Index. Select 41 and check its duplicate count and verified
  CRC32 `cb106bbb`. Stage Revised.txt for index 41, start another rename
  and type Draft. Switch to Dark, System and Light through View >
  Appearance. The draft must keep keyboard focus each time. Escape
  returns to Revised.txt and Undo restores the two original names.
  Compare the original ZIP bytes after all three steps.
  The [view tests](../../crates/ui-egui/src/tests/views.rs) also exercise
  a different sort, all five views, actual extracted bytes and a staged
  rename that leaves index 15 alone. The [appearance test](../../crates/ui-egui/src/tests/appearance.rs)
  keeps an unfinished rename through N04. The [operation tests](../../crates/ui-egui/src/tests/operations.rs)
  deliver a completed extraction after two close requests in N07 and
  finish another window's independent extraction.
- For the other N07 outcome, use `--workspace-progress-close` with
  the Survey.zip recipe below. Read the report from the surviving window.
  The [Activity tests](../../crates/ui-egui/src/tests/activity/macos_history.rs)
  also exercise Copy and Clear across two windows, an unreadable settings
  file and a late reset after choosing to keep history only until quit.
- J01, J12, J13 and J18 use `--workspace-settings`. Select Alpine lake.png
  and open Settings twice, raising the archive in between. Check for one
  modeless window with the preview preference. Verify the default operation
  limit and retention. From Advanced, search for `quarantine`. Down previews
  Extracting with the query intact. Check focus in Search, the selected
  sidebar row and both controls on Extracting. Escape returns to Advanced. Repeat
  with Return and require keyboard focus on the still-off download mark
  switch. Command-W must restore the same document and selection. Check
  the four frames. Reopen Advanced and capture the reset confirmation
  attached to Settings. Return must keep the original light preference.
  Explicitly confirm a second reset, check the portable file and reopen
  General. Verify the System choice, the selection and the original bytes
  of the archive. This route inspects the concurrency and retention controls
  without changing them.

  The [reset tests](../../crates/ui-egui/src/tests.rs) replace the file
  with incomplete JSON, a newer schema and a compact document too large
  to save. Check the original file and live controls after each failure.
  Check closing an unchanged window, changing a shared preference while a
  report waits and restoring purchases during confirmation. The
  [preset tests](../../crates/ui-egui/src/tests/presets.rs) use a memory
  store. The [J21 test](../../crates/ui-egui/src/tests/help.rs) records
  the Finder request and verifies that activity stays in memory. The hosted
  replay quits and relaunches with truncated portable settings. Verify the
  disabled retention and reset controls. Check the selection of settings.json
  in Finder and compare the preferences and history after exit.

- A01, A14, A20, M13 and N02–N03 use `--workspace-documents`. Open a
  second, compact window and verify both native actions. Open a different
  Field notes.zip there. Check that Archive enables Test Archive, close
  the menu and select its only entry with one Down press. Switch by the
  Window menu and by Open Recent. A [keyboard test](../../crates/ui-egui/src/tests/keyboard.rs)
  checks the one-time focus request after opening an archive in an empty
  window. Canceling the picker must leave focus alone. The list takes
  the modifiers on the arrow press even if AppKit sent a Command release
  to the panel. Keep Shift for ranges and ignore Control and Option
  navigation reserved for other commands. The hosted replay
  checks that the actual key press reaches the list.
  Check each selection, keyboard focus and the checkmark. Command-W must
  leave the second window empty. Close it with the title bar button and
  verify the first window's selection. Hide the toolbar and find with Command-F. Move
  the second file, cancel Locate, cancel the question, then remove
  that path. Verify the single remaining path in the saved preferences
  and both original files. The [workspace tests](../../crates/ui-egui/src/tests.rs)
  also exercise an unfinished preview, a filter, a superseded request
  and a canceled picker. The [name editor test](../../crates/ui-egui/src/tests/inline_rename.rs)
  checks the typed name before and after cancellation.
- For A02–A03 run the [Drop Bar tests](../../crates/ui-egui/src/tests/drop_bar.rs)
  and repeat the [Finder drop](../../screenshots/drop-bar-collect/README.md).
  Count one test per distinct path and one report per batch. Check the
  original bytes, Activity entries, a drop away from the tiles and the
  one-archive restriction on extraction presets. The older Finder
  captures show individual drops. The mixed batch uses scripted input.
  For [three real Finder items](../../screenshots/macos-workspace/README.md#finder-drops-on-macos-27)
  run `--workspace-drop-test` on a fresh wide Mac guest. Keep the mouse
  down while moving off Test and back. Compare the three held frames.
  Check one result with one OK button, three completed Test records
  with distinct paths, Copy All and the entire folder after the test.
- A04, A05, A15 and A18 use `--workspace-collection` in a disposable
  Mac session. [Select README.txt and cancel Open](../../screenshots/macos-workspace/README.md#collecting-and-opening-files-on-macos-27).
  Open Sample.dat by path, dismiss the unknown format notice and check
  the selection. This fixture has no alternate interpretation. Paste a
  path with consecutive spaces and literal double quotes. Escape must
  restore the same selection. Repeat with Return and identify the inner
  ZIP in the new listing. Compare all three inputs. Close the document.
  Copy Before.txt in Finder, turn on Collect Copied Files and wait past
  the first clipboard check. Copy three more files from Prints and Plans.
  Delete Sketch.txt from the collection. Inspect both inputs in the
  creation draft and cancel. Stop, restart and verify an empty collection
  with all four original files intact.
- For A06 the [replacement tests](../../crates/ui-egui/src/tests/system_open.rs)
  hold a successful read through Cancel Operation. Check the original
  document identity, selection, preview and Recents after the late reply.
  The [large archive tests](../../crates/ui-egui/src/tests/large_open.rs)
  also stop after progress arrives and open a small archive immediately.
- For A07 the [disk drop tests](../../crates/ui-egui/src/tests/disk_drop.rs)
  cancel a replacement, ask about unsaved edits before switching and
  add a whole dropped archive as one file. An ordinary document goes
  directly to review. These tests inject a drop into the workspace.
  For the [Finder replay](../../screenshots/macos-workspace/README.md#finder-drops-on-macos-27)
  run `--workspace-drop-open` with Postcards.7z. Confirm the selected
  row, the single staged archive and the unsaved changes sheet. Cancel
  Open, verify the original selection and staged row, and check that
  the status bar has stopped asking how to handle the drop. Undo once
  and drop again. Open must now show just Postcard.txt. Compare the
  two original files at every step.
- For A16 and A18 use the [sandbox replays](../../screenshots/macos-workspace/README.md#opening-files-in-the-app-sandbox).
  Run the split-zip and path scenes of
  [the packaged app checks](../../scripts/capture_macos_settings_activity.swift).
  Cancel folder access, reopen and allow. Restart, test all 28 entries,
  replace the folder and verify that access is requested again.
  Compare the original and replacement sets. For Open by Path cancel
  access to one file and try again. Confirm the same window and bytes.
- A08–A09, A11 and A17 use `--workspace-opening`. Select Alpine lake.png,
  open Protected.7z and enter an incorrect password. Check the focused
  secure field and the unchecked Keychain option on both attempts. Cancel
  and check the owner and selected row. Open Partial.zip twice, first
  canceling and then scanning for entries. Compare all three source files
  byte for byte. The [replacement tests](../../crates/ui-egui/src/tests/system_open.rs)
  also hold replies through Stop and Close, check for a downgrade, and
  change the incoming file during recovery. The [input tests](../../crates/ui-egui/src/tests/open_failure.rs)
  cover A10, A12 and A13 with a wrong RAR part, an embedded ZIP and a
  deferred WIM base. The [rebuild test](../../crates/ui-egui/src/tests/recovery.rs)
  verifies the rebuilt part from another folder with Test Archive.
  For A19, a test runs in a child process limited to 96 file descriptors,
  exhausts the available slots, checks the advice to close windows and
  retries the same path after freeing them. The original edits remain
  available for Save until the replacement succeeds.
- A10, A12 and A13 use a [separate disposable Mac](../development.md#macos-test-vms)
  with Preview as the default PNG viewer. Run
  `python3 -B scripts/macos_workspace.py prepare-sidecars "$work/Archive fixtures"`
  with a new parent directory. Copy this folder, the Full direct app
  and the [keyboard driver](../../scripts/check_macos_keyboard_workflow.swift)
  to the guest. Build the driver with
  `xcrun swiftc -warnings-as-errors check_macos_keyboard_workflow.swift -o keyboard`.
  Close Preview before starting. Set `REPLAY_FIXTURES` to the absolute
  fixture directory and `REPLAY_SOURCE` to the application's commit.
  Run `ARCFORGE_DISPOSABLE_MAC=1 ./keyboard "$program" --workspace-sidecars "$out"`
  with the path to the executable and a fresh output directory.
  [The opening captures](../../screenshots/macos-workspace/README.md#choosing-an-archive-reader-and-missing-files)
  show the prompts and the resulting documents. Check the same window,
  the expected rows and the bytes of all eight inputs after each decision.
  - **A10** keeps the second RAR volume in Elsewhere. Offer the third
    instead, require a diagnosis of the mismatch and cancel. Later pick
    the correct file. Test Archive must verify the entry without copying
    the volume alongside the first one.
  - **A12** exercises all three choices for Cover.png. Check the focused
    Preview document by its file URL. In ArcForge, check the caption,
    disabled editing and absence of another archive reader. For File >
    Open As use Albums.bin. It contains inert padding with the same
    signature as the [multi-format test](../../crates/ui-egui/src/tests/open_failure.rs),
    followed by the RAR and ZIP. Only ArcForge reads it. Compare the
    one ZIP row with the three RAR rows after switching.
  - **A13** declines the initial request for Base.wim. Read new.txt
    without that base. Select kept.txt and choose the base from the
    Inspector. Verify the selected text, byte count and Test Archive
    result for all four entries.
- C10–C11 compare the document frame before and after Space, after
  leaving full screen with the first Escape and again after closing the
  preview. A [native window test](../../crates/platform-macos/tests/form_window/quick_look.rs)
  also posts AppKit notifications to two different windows. Only the
  preview can restore its owner, and a user resize cancels restoration.
  The test also applies the launch frame after the exit notification and
  repeats it with a live resize. With the inactive owner at its launch
  origin and still at its chosen size, replay both move and resize
  notifications. Only a return to the exact launch frame should revert.
  The one-step Space close also simulates a second automatic resize after
  the viewer has been released, including the intermediate return to
  the launch origin at the chosen size. A deliberate resize to that same frame
  after closing must persist.
  A different size chosen at the same origin must stick.
  Inspect the owner frame before, during and immediately after full
  screen in the keyboard report. When the window is absent from the
  accessibility tree in another Space, compare the `Preview frame`
  measurements on standard error in the hosted keyboard job. These use
  AppKit's bottom-left origin. The driver logs no path or window title
  with these coordinates.
- F12 and F22 have separate cancellation points. In the
  [writer tests](../../crates/core/src/archive/provider_tests/archives_in_parts.rs),
  stop at Writing, Verifying and Publishing before the set has been
  committed. Check that the entire output directory is empty. Insert
  an unrelated file at the second path as publication begins and
  require only that file with its original bytes. For F13, stop at
  Opening in the [Mac ZIP test](../../crates/ui-egui/src/new_archive/tests/macos_results.rs).
  Both files must now exist. Check the Finder request and both original
  inputs. The [preset tests](../../crates/ui-egui/src/tests/preset_use.rs)
  also remove the first piece when Opening starts and distinguish the
  creation report from the failure to move the inputs. These tests use
  the worker callbacks. The [window closing tests](../../crates/ui-egui/src/new_archive/tests/closing.rs)
  pause a split ZIP worker at its first read of the published files.
  Close the window then, or request Close while writing and let the
  job reach Opening with its warning still visible. Check withdrawal
  of the warning, both files and exactly one successful creation in
  Activity.
- For the [large ZIP replays](../../screenshots/macos-workspace/README.md#f13-f22-and-f23-on-macos-27),
  start each run with fresh Field notes.zip fixtures in a disposable Mac.
  Give New Archive 110 folders of 1,000 files each, in a folder named
  Print. The driver creates all 110,000 files, so leave space for them,
  the two ZIP parts and a copy of the output. A 32 MiB part size and the
  long names exercise a central directory larger than the in-memory limit.
  The new ZIP may use a private file for that directory while its member
  data stays in the original parts.
  - `--workspace-split-open-stop` checks the document title, original rows,
    three-item Inspector and indeterminate progress after publication.
    Send Command-Period at Opening and verify both selections in Finder.
  - `--workspace-split-open-done` dismisses the same report with Done.
    Both paths must restore the three selected images in the original ZIP.
  - `--workspace-split-large` lets the new ZIP open. Expect 110,111 entries
    with no selection. In all three runs require a single completed creation
    in Activity, the proposed opening path and intact inputs and neighbors.
  - Run `python3 -B scripts/macos_workspace.py split OUTPUT_DIR` on each
    returned directory with `7zz` on PATH. It tests the volumes, lists the
    members and compares the extracted stream against the expected bytes
    for each name. Require a two-volume ZIP with both physical sizes
    accounted for. An unrelated first part beside an ordinary ZIP,
    duplicate path, lost directory, extra byte or failed reader must
    fail the check.
- Run the optional `--workspace-split-stop` with Field notes.zip in a
  new fixture directory. Allow space for a 600,000,000-byte input and
  the temporary archive. Select three images, add Print.raw to New
  Archive, request 16 MiB parts and choose Use Free Name. The driver
  waits for Writing or Verifying, sends Command-Period and checks the
  finished Activity record. The original selection, the input digest
  and both occupied files must match. The directory must contain no
  additional entries. See the [Full captures](../../screenshots/macos-workspace/README.md#f12-on-macos-27).
- F13 and F20–F24 exercise the [creation report](../../crates/ui-egui/src/new_archive/tests/macos_results.rs).
  Check both parts of a split ZIP after canceling the open, every
  numbered file in a batch and the outstanding inputs of a stopped
  batch. Paging must never change the request to Finder. The packaged
  [batch replay](../../scripts/check_macos_full_integration.sh) uses
  `--workspace-batch` with four inputs and two occupied names. Rain.txt
  and Route.csv start in Field exports. Lake.tsv and Wind.log start in
  Field readings so their names stay distinct from their ZIPs when
  Finder hides extensions. Select those two together with Command-A in
  the isolated folder. Check the accepted input count after each Add.
  Use Escape to cancel only the front collision
  alert. Both sheets can expose a Cancel button. Compare all
  files with the original contents of both folders.
  The Save page must retain the separate outputs switch. Try again with
  Use Free Names. Check that the report and Finder selection contain
  exactly Lake.tsv.zip, Rain.txt (1).zip, Route.csv (1).zip and Wind.log.zip.
  The original document must retain all three selected rows on return.
  The [assistant tests](../../crates/platform-macos/tests/form_window/assistant.rs)
  open More Options from both compact sizes. The status needs a separate
  line when it does not fit between buttons. The [sheet tests](../../crates/platform-macos/tests/form_window/alerts.rs)
  measure the wrapped paths and check that Return chooses Done without
  opening Finder. Longer lists must scroll.
  Python verifies the original bytes, ZIP members, checksums and output set.
- F01–F10 and F14–F19 use the [creation replay](../../scripts/check_macos_keyboard_workflow.swift).
  In a disposable session, prepare Field notes.zip with
  `scripts/macos_workspace.py prepare` in a fresh Archive fixtures folder.
  Point `REPLAY_FIXTURES` there and set `REPLAY_SOURCE` to the app revision.
  Run the compiled keyboard driver with the app executable,
  `--workspace-creation` and an empty output directory. The driver
  converts three PNGs into four TIFFs in a new Projects folder.
  Leave the source ZIP and these four files intact.
  - Start empty. Require disabled Create, the input controls and Start
    Empty. Add all four files, check the selected name and collapse the list.
    Type different passwords, then correct only the second. Reject a
    format change prompt when ZIP can use the corrected password.
  - Check each of the six pages. Expand ZIP compression options, verify
    the separate write limits and leave password storage off. Set
    25 MiB parts. Scroll to the actual summary before naming the preset.
  - Cancel the question three ways, then save Print Delivery with
    Return. Require a single preset on disk with ZIP, 26,214,400 bytes
    per part, no destination or live inputs and an instruction to ask for
    a password. No archive may appear during these four attempts.
    The [offscreen tests](../../crates/ui-egui/src/new_archive/tests/macos_results.rs)
    also cover read-only settings, opting into a folder, a delayed
    confirmation and retaining the name-hiding choice on a compatible format.
  - Collapse the draft and follow Show to Parts. Move through Purpose
    to TAR with Zstandard. Require disabled Create until Use ZIP
    restores the protected draft. Change to a repairable backup and
    check RAR 5, recovery data and optional spare volumes separately.
    The saved ZIP confirmation must disappear after the change.
  - In a new draft in Prints, include one more TIFF without read
    permission. Inspect Left Out and use Create Anyway. Compare all
    four included members with their source bytes and the excluded
    file with its original. The [late failure test](../../crates/ui-egui/src/new_archive/tests/choices.rs)
    removes permission after the initial review.
  See the [Full captures](../../screenshots/macos-workspace/README.md#mac-archive-assistant-on-macos-27).
- For F17 and L14, repeat in a fresh disposable session with the Free
  GitHub package. Copy `tests/fixtures/rars/rar50/multifile.rar` to
  `Field Data.rar` next to Field notes.zip. Use `--workspace-create-free`.
  The driver seeds Travel ZIP and Without logs. Check for four pages
  and no paid controls, then choose As small as possible. Cancel
  Projects.tar.xz without writing it. Check the File, Edit and Archive
  menus, then open Field Data.rar and dismiss About ArcForge Pro with
  Escape. Inspect both settings after the app updates recent files.
  The [Free captures](../../screenshots/macos-workspace/README.md#free-creation-and-rar-on-macos-27)
  show the sheet and alert. The comparison link goes through
  [the level decision](../../crates/ui-egui/src/levels.rs) and
  [Help](../../crates/ui-egui/src/help.rs) to [the level table](../levels.md).
  The replay leaves browser navigation unverified.
- F07, F08, F11 and F23 use `--workspace-split` with Field notes.zip. Give
  the [driver](../../scripts/check_macos_keyboard_workflow.swift) a
  fresh fixture parent for Projects. Add the generated Print.raw. Wait
  for the file panel to close, the field to stop moving and a hit at its
  center to identify the intended field. Verify focus by name before
  typing Alpine prints.zip or the custom part size of 64 KiB.
  In the [macOS 26 replay](https://github.com/stokaro/arcforge/actions/runs/52797738805/job/163427060059)
  the Name field still had keyboard focus below the visible part of
  the sheet after adding Print.raw. The [compact assistant test](../../crates/platform-macos/tests/form_window/assistant.rs)
  inserts the file rows above a focused name at minimum size. Require
  the entire field in the viewport and preserve the selected substring.
  Leave the opening file and the first numbered companion name occupied.
  Command-Return must propose (2). Escape must select the entire
  original name. Try again, add the (2) companion while the question
  is open and accept Use Free Name. Require a second question for
  (3) and compare the directory before answering. Check all originals
  and both new names, the 65,536-byte first part, empty selection,
  disabled Undo and Redo in Edit and both volume names in Information.
  Paste Print into the toolbar search field. Command-Z must clear it
  and Shift-Command-Z must restore the query without changing the set.
  The [assistant tests](../../crates/ui-egui/src/new_archive/tests/macos_results.rs)
  also switch from a native ZIP to numbered pieces, change the name,
  invalidate the size, fit the data into one piece and turn splitting off.
  See the [Full captures](../../screenshots/macos-workspace/README.md#f07-f11-and-f23-on-macos-27).
- The packaged [VoiceOver check](../../scripts/check_macos_voiceover_row.swift)
  opens File › New Archive once with AXPress. The report records the
  response, window and sheet counts and whether ArcForge was frontmost.
  Wait for one More Options button at the same bounds on successive
  observations before moving the pointer. Require the reader to say the
  name and role. The keyboard replay independently opens the short form
  with Command-N.
- G02 uses the [App Store synchronization replay](../../scripts/capture_macos_settings_activity.swift)
  at the archive root. Cancel synchronization and compare all files.
  Stage one addition, one removal and one replacement. Cancel Save and
  verify the pending changes before saving. [The captures](../../screenshots/macos-workspace/README.md#g02-on-macos-15)
  show the group warning separately from the ZIP contents. In the
  [subtree test](../../crates/ui-egui/src/tests/add_inputs.rs), run
  `a_reviewed_sync_is_one_undo_step_and_saves_verified_payloads` to
  check the Docs boundary, Undo, Redo and a separate output.
- G03–G07, G15, G25 and H01 use a separate temporary directory. Replace
  the selected stem with Blue hour. Check the extension, rejected name
  and explanation in the focused field's AXHelp. Escape must restore
  Alpine lake.png. Retry and type Braies.png over the rejected name.
  Confirm, then open About and press Command-Z. Close About with
  Command-W. Braies.png must still be selected. With the document
  active, the same undo shortcut must restore Alpine lake.png.
  The [editor tests](../../crates/ui-egui/src/tests/inline_rename.rs)
  also require clean undo history after Escape and preserve unrelated
  warnings. Check the row, Inspector title
  and preview after filtering, Undo and Redo. The [filter tests](../../crates/ui-egui/src/tests/staged_changes.rs)
  also check the scroll offset on Show All and remove a hidden preview.
  The packaged app must reject the concurrent change, retire the stale
  image, keep the staged title, preserve the staged rename on
  Cancel and reopen a reviewed replacement. Test Archive must verify
  all 89 entries. Python checks the revised ZIP and the other writer's
  original independently.
- For G10 the [hosted TextEdit check](../../screenshots/macos-workspace/README.md#external-editor-on-macos-15)
  opens a private working copy, writes new text in TextEdit and
  accepts Update. Compare both entries after Save. This covers the
  native save notification and ZIP update with text.
- For the [G10 image check](../../screenshots/macos-workspace/README.md#g10-in-preview-on-macos-27),
  use a fresh disposable guest with Preview as the default PNG editor
  and the usual Archive fixtures directory. Set `ARCFORGE_DISPOSABLE_MAC=1`,
  `REPLAY_SOURCE` to the app revision, `REPLAY_FIXTURES` to that directory
  and `TMPDIR="$(mktemp -d /private/tmp/recovery.XXXXXX)/"` for this
  invocation. Run the keyboard driver with the app executable,
  `--workspace-photo` and an empty output directory. In Field notes.zip,
  compare the copy given to Preview with Illustrations/Blue hour.png.
  Rotate, save and close in Preview. Require the editor question and
  the pending replacement announcement after Update. Confirm both
  steps preserve the original ZIP. Save and compare all 89 entries
  with Python, including the exact rotated PNG. Reselect the image and
  check the white mark below center in the Inspector.
- For G10, G11, G26 and G27 run
  `cargo test --locked -p arcforge-ui-egui --lib -- tests::temporary_copies::`
  on macOS. These use a test opener, panel and alert replies with real
  files. Check the original entry after a folder rename, Not Now, Stop
  Watching and the next save. Change the source archive and keep the
  checked edit elsewhere. After Save As, cancel Keep and require the
  same original archive in the question. A newer settled edit during
  the panel must be the one offered next. Compare the working copy
  and both archives. Cover Update, Don’t Update and Cancel at Close.
  Opt in per copy and require a completed save before automatic staging.
- G23 and H19 also run in the packaged app with `--workspace-movement`.
  [Hold Notes.txt over Illustrations](../../screenshots/macos-workspace/README.md#moving-and-copying-on-macos-27)
  until the collapsed folder opens. Release to move. Repeat with
  Option only at release to copy. Use Cut and Paste for a third edit.
  Undo each edit once and check the row order and bytes. Drag two
  images to Photos with Alpine lake.png already there. Start the
  drag on Blue hour.png, which would fit on its own. Dismiss the
  native warning and verify the original order, both selected names
  and the original archive bytes.
- G23 and H19 use the [drag target tests](../../crates/ui-egui/src/tests/drag_targets.rs).
  Hold the listing of a folder that opened under the pointer. Press
  Escape before or after release, both with and without Option held.
  Neither route may queue an edit,
  even after the listing arrives. Repeat without Escape and expect one
  move. For H19, move Notes.txt first, then drag two images into Photos
  where one name is occupied. Inspect the alert and dismiss it with OK.
  Keep both source IDs selected and all three image names intact.
  The next Undo must reverse only the move of Notes.txt. Report an
  extraction failure under the sheet and check that the reply leaves
  the newer error and status in place. These tests use a scripted
  presenter.
- G22 uses `--workspace-inside`. Put Field notes.zip in a new
  Delivery.zip with an encrypted entry. Verify the encryption flag
  and inner bytes independently. Unlock without remembering a password.
  Inspect 12 commands with README.txt selected, then deselect all.
  Check the [read-only explanation and return link](../../screenshots/macos-workspace/README.md#protected-child-on-macos-27).
  Return to Delivery.zip, use Forward and click the link. Verify
  the parent selection after each return and compare the original ZIP.
  The [nested tests](../../crates/ui-egui/src/tests/nested_archives.rs)
  also calculate SHA-256 inside an encrypted entry and check that
  Forward opens a distinct source snapshot.
- G01 uses `--workspace-additions`. Select README.txt and press Command-D.
  Choose both files in the Open panel. Cancel the review and check the
  selection, repeat and stage both. Check the names and count, then
  remove both additions with one Undo. The [captures](../../screenshots/macos-workspace/README.md#adding-files-and-editing-comments-on-macos-27)
  show the plus signs and empty ratios. This run covers the Open panel.
- G17 uses `--workspace-comment`. Deselect all and edit the comment.
  Check the edited document, text Undo, staging, Cancel and archive Undo.
  Start with a two-byte character and verify Save at 65,535 and 65,536
  UTF-8 bytes. Cancel the oversized draft. Press Command-S in a new draft,
  then independently read the ZIP comment and compare all 89 members.
  The [workspace tests](../../crates/ui-egui/src/tests.rs) also exercise
  legacy bytes that cannot be decoded.
- G18–G20 use `--workspace-members` with Field notes.zip. Copy
  Alpine lake.png into Illustrations twice, check both generated
  names and remove each copy with its own Undo. Create a folder twice.
  Escape leaves the first generated name. For the second, enter a name
  already taken by a file. Require the editor to keep the draft and
  expose the reason to VoiceOver. Correct the name, undo the rename
  and then undo the creation.
  Delete the middle image and restore it with Command-Z. Check focus,
  the selection, the deletion count and the Inspector. Compare the
  [three pictures](../../screenshots/macos-workspace/README.md#member-edits-on-macos-27)
  using `check_macos_workspace_pixels.swift` with `--members`. Verify
  the original ZIP bytes after each edit and Undo. The [staged edit
  tests](../../crates/ui-egui/src/tests/staged_changes.rs) exercise
  reverse physical order, the final row and a folder with a hidden
  child. The [temporary copy tests](../../crates/ui-egui/src/tests/temporary_copies.rs)
  restore an editor replacement along with the selection.
- G06 uses `--workspace-close` and a private copy of Field notes.zip in
  Projects, with an empty second window. Rename Alpine lake.png to
  Braies.png. Request a close with the red button and with Command-W,
  and answer both with Escape. The row, Undo and the archive bytes must
  stay. Make the folder read-only and choose Save. The window must stay
  open with the rename and [say that nothing was saved](../../screenshots/macos-workspace/README.md#g06-on-macos-27).
  Don't Save clears the document and writes nothing. Open the archive
  again, repeat the rename and choose Save from the red button. Only
  that window may close, and the ZIP must already have its final bytes.
  Compare all 89 members with Python's ZIP reader. Then stage a rename
  in two archives and quit. Each question names one archive. Save the
  first and cancel at the second, which must stay open. Quit again must
  ask only about that one, and Don't Save ends ArcForge without writing it.
- G08, G16 and G21 use `--workspace-direct` and a private copy of
  Field notes.zip in Projects. Rename Alpine lake.png to Braies.png.
  Cancel enabling Direct Mode, then cancel Revert. Require the new
  name, enabled Undo and identical archive bytes after both attempts.
  Confirm Revert and check that Undo and Redo are unavailable. Cancel
  the clean document warning once before turning the mode on.
  Repeat the rename. Check the [document and alerts](../../screenshots/macos-workspace/README.md#direct-mode-on-macos-27),
  the selected row in sorted order, the File checkmark, both Edit
  commands and the full subtitle through accessibility. Compare every
  name and payload with the original using Python's ZIP reader.
  Switch to a new window and back. Close the saved document and reopen
  it in the same window without quitting. Expand Illustrations and
  verify the new name and the absence of the old one before checking
  that Direct Mode is off.
- G09 uses a controlled ZIP writer in the [Direct Mode tests](../../crates/ui-egui/src/tests/direct_mode.rs).
  Run `cargo test --locked -p arcforge-ui-egui --lib -- tests::direct_mode::`
  on macOS. Pause when writing begins and again in a separate run
  when checking the written files. Dispatch the cancel command while
  the document is still edited. Check the original bytes and the
  pending edit. Another frame must not repeat the write. Cancel the
  prompt to turn the mode off, then test Save, Revert and a second edit
  independently. The last case must publish both changes together.
  This controls the worker timing and does not send Command-Period.
  The [Revert tests](../../crates/ui-egui/src/tests.rs) check a failed
  reload with the previous history still usable.
- G12–G13 use `--workspace-nested`. Open Field notes.zip inside
  Delivery.zip with Command-Down. Rename README.txt to Revised.txt.
  Cancel Save As and confirm the edit remains. Use Command-S to
  save a separate copy in Projects, then Undo and Redo the staged
  replacement in Delivery.zip. Only the next Command-S may update
  that file. Check all 89 entries, the nested ZIP's exact bytes and
  the untouched namesake outside Projects. A [scroll regression](../../crates/ui-egui/src/tests/nested_archives.rs)
  records the first visible row and the selected member's screen
  coordinate before entering a child and after staging its replacement.
- G14 and N09 use the [hosted app drop](../../scripts/probe_macos_archive_app_drop.swift)
  with `finder_app_icon=true`. Leave a writer open on the copy actually
  handed to TextEdit. Cancel quitting, try again after closing the writer
  and stage the edit. After Save, make another edit and choose Quit Anyway.
  Keep the writer open through relaunch and append its final bytes after
  the recovery question appears. Cancel, quit and launch again. Both
  launches must offer the same archive and member. Compare the copy after
  each exit and verify both ZIP members independently. The same run
  checks the separate application icon inside a Finder window. A refusal
  there still fails the job after the recovery checks have run.
  The [recovery tests](../../crates/core/src/archive/temporary/tests.rs)
  also attempt Discard and Recover with a live writer and test a stale
  decision after its last write or a new file from Save As. Direct builds
  check up to 32 files at a time before accepting a group, requesting just
  process and descriptor numbers. Every descriptor must be accounted for.
  Hold one of 33 files open, then close it and recover the full set.
  Also offer one changed file alongside a retained, unchanged copy.
  On direct macOS builds a separate reader must prevent disposal.
  After it exits, require both original payloads on every fresh offer
  until the decision succeeds. Only the explicit busy-file response
  allows a new offer in this test, for up to five seconds.
  The application never retries the discard by itself.
  Recovery verifies each independent copy and checks ownership again
  before removing each working name, with a separate deadline per file.
  After the first move, create a sibling, replace an offered one or have
  another process open it and append later without locking. Require the
  latest bytes in the next offer and the reviewed bytes in the output.
  Recovery may remove only empty payload folders. Change a visible output
  during readback and require both versions to survive. The
  [window tests](../../crates/ui-egui/src/tests/temporary_copies.rs)
  cover N08 with a real decrypted member, a canceled Save panel and
  another chance to decide without showing the private name in an alert.
  These tests use scripted alert responses and do not measure app focus.
- For the [N08 desktop replay](../../screenshots/macos-workspace/README.md#n08-on-macos-27),
  copy [the public protected RAR](../../tests/fixtures/rars/rar50/password_aes.rar)
  to Private.rar inside the usual Archive fixtures directory. Set
  `TMPDIR="$(mktemp -d /private/tmp/recovery.XXXXXX)/"` for this one
  command in a fresh disposable Mac with TextEdit as the default text
  editor. Use `--workspace-private-quit`. Require Open Copy consent,
  enter the public test password and check the file URL and original
  bytes before editing. Save and close in TextEdit. Choose Not Now
  after the change, then Command-Q. Neither question may show the
  member name or offer an in-place update. Choose Keep, cancel Save
  and cancel Quit. Compare the private copy and check that Kept.txt
  does not exist. Quit again and save Kept.txt. Require the exact edit,
  removal of the temporary copy and the original RAR bytes.
- G24 uses `--workspace-transfer`. In two windows of the same packaged
  app, cut Instructions.txt from Delivery.zip. Switch with the Window
  menu and paste into Documents in Field notes.zip. Check that the source
  still lists both items and both files remain unchanged. After the first
  Save, compare the 90 destination members with Python's ZIP reader.
  Undo and redo the pending source removal. Only the second Save may
  change Delivery.zip. Check the remaining nested ZIP byte for byte.
  The [transfer tests](../../crates/core/src/archive/temporary/transfer_tests.rs)
  also substitute the clipboard folder, edit a file while preserving its
  size and modification time, mix two pastes and replay an unrelated
  receipt. The [window tests](../../crates/ui-egui/src/tests/file_transfer.rs)
  check Save As, one-step Undo and a changed private copy.
  An [AppKit test](../../crates/platform-macos/tests/form_window/menus.rs)
  sets both document titles before attaching the shells. Each title must
  appear once across menu changes and disappear when its shell closes.
  The replay accepts AppKit's “(Edited)” and “– Edited” suffixes for a staged document
  and verifies the identity of the focused window after each switch.
- G28 uses `--workspace-recovery` on an isolated hosted Mac. Interrupt
  the test app at Replace File after verifying its journal and all 89 ZIP
  payloads. On relaunch the recovery sheet must belong to Field notes.zip,
  the only document window. Cancel must keep the original and the checked copy.
  Recover must skip two occupied names. Interrupt a second save and
  Discard it. Compare both originals, the first alternate name and the
  earlier recovered ZIP. The [core tests](../../crates/core/src/archive/provider_tests/interrupted_saves.rs)
  also disconnect a drive and return a missing volume after the offer.
  The [file grant test](../../crates/core/src/archive/provider_tests/interrupted_saves/file_grants.rs)
  limits access to individual files in the original folder. For both
  Save and Save As it requires a recovered ZIP and complete removal of
  the old session after interrupted verification. The
  [offer test](../../crates/core/src/archive/temporary/save/offer.rs)
  checks the separate file identity, permissions, contents and download
  mark when the system provided a replacement directory. An incomplete
  copy, a short write and a change of bytes at the same length must all
  fail verification before the original stage can be removed.
- C21–C26 run the [document replay](../../scripts/check_macos_workspace_documents.sh).
  Compare the red PDF page, formatted Note.rtf and a Stored PDF with a
  120 MiB middle page. Each original is separate from the ZIP. Inspect
  the read-only verified copy, the three Hex round trips, resize, release
  and focus on return. On the large PDF, check Reload Quick Look with the
  same preview window, private file identity, permissions and bytes.
  Before requesting the private copy, switch to Hex and copy the second
  4 KiB page. Check its offsets and contents, the absence of Preview.pdf
  in the isolated temporary directory and the absence of a viewer attach
  event. Require the same window after preparation.
  For [C25](../../screenshots/macos-workspace/README.md#c24-and-c25-on-macos-27),
  run the large fixture separately with `--large-stop` in a fresh guest.
  Wait for Stop, click it and compare all 256 rows again. Start another
  preparation, select Hex while Stop is still present and repeat the
  comparison. Neither attempt may attach the viewer or leave a copy.
  Complete a third preparation and the normal C26 checks. This extra
  run fails if the worker finishes before the controls can be reached.
  The packaged replay uses `--large` for the close and resize checks.
  A fresh process runs [C26 with a changed ZIP](../../screenshots/macos-workspace/README.md#c26-after-a-source-change)
  using `--large-change`. It opens an isolated copy of Pages.zip, checks
  the second Hex page after two PDF round trips and replaces only that
  copy with the Note.zip fixture. Click Next to request another page.
  Require the preview to close, the private PDF to disappear and the
  original archive window to offer Reopen. Confirm that Reopen shows
  Note.rtf and drops Pages.pdf. Compare both inputs and the replacement
  byte for byte. This checks the next read, without assuming a file watcher.
  If the initial page has not appeared after 60 seconds, keep the last frame
  and try Reload. A successful manual recovery still fails the first-page
  check. On each of three visits to Hex, copy page two and compare
  all 4096 bytes and offsets. For the small PDF, also switch to the
  built-in viewer without leaving the preview or changing preferences.
  Both PDF sizes have the same 60-second first-page deadline. The RTF
  limit remains 30 seconds. Record time to first paint for the initial
  view and its replacement separately. On either timeout, retain the
  viewer's attach and detach events without the private log. If Reload
  stalls on the large PDF, check the same file identity, permissions and
  contents. Verify the second Hex page and close the preview. Require
  cleanup, archive focus and an unchanged ZIP. The timeout still fails
  the replay. A first-page failure on the small PDF also means the run
  never reached the Settings step needed for the next-launch comparison.
  See the [Full captures](../../screenshots/macos-workspace/README.md#c21-to-c23-and-c26-on-macos-27).
  Only the next-launch test reuses preferences.
  Confirm the built-in renderer in that process without a temporary
  document. Each directory has a separate exit code.
  ArcForge may replace a viewer that keeps its spinner. The driver prints
  how often, and leaves that pair of events out of the ones it requires.
  A run of its own with `--large-stall` checks the replacement itself. The
  driver suspends the Quick Look service of the application before Reload,
  requires a new viewer without a click and resumes the service. The build
  before this change fails there. See
  [what was measured](#a-quick-look-view-that-never-loads).
- M08 and M16 run [VoiceOver](../../scripts/check_macos_voiceover_row.swift)
  on the same package in a fresh process. Expand Illustrations, extend
  the selection through First light.png and start VoiceOver. If the reader
  has yet to announce the workspace after four seconds, use VO-Shift-F4
  once with the same window, outline focus and range. If the reader is
  still silent after eight seconds, ask for the [current window summary](https://support.apple.com/guide/voiceover/orientation-commands-cpvokys03/mac)
  with VO-Fn-F2 under the same conditions. Allow a second request after
  six more seconds of silence about the workspace. Fail if the reader
  has not announced it within 22 seconds. Require speech about
  the archive before discarding startup phrases and moving the VoiceOver
  cursor to Blue hour.png. Read the current bounds of the row and
  outline after startup, intersect them and only target the visible
  area. Check the original focus and range again before VO-Shift-F5.
  VoiceOver can speak the name before it speaks the selection. Record
  the elapsed time for each phrase after that single command. Allow up
  to 15 seconds for both and reject “not selected” or “deselected”.
  Require the name and selection in speech, all three accessible
  identities and keyboard focus in Archive contents afterward. Keep the
  reader on and press Shift-Command-R. Read the Cancel button in the
  attached system panel, press Escape and require the original window,
  outline focus and all three selected images. Keep only the speech
  verdict from the file panel to avoid retaining recent paths. This
  checks the return from a canceled destination, without placing files.
- For every other control run the [VoiceOver walk](../../scripts/check_macos_voiceover_walk.swift)
  with the Full app and Field notes.zip. It moves the VoiceOver cursor
  through each window, goes into every group and writes down what the
  reader calls each stop. Its scenes are `workspace`, `views`, `settings`,
  `creation` and `activity`. Without names it runs all five. It fails when
  a stop has a role and no name, when a divider is called collapsed beside
  an open pane or read twice, and when a control of the accessibility tree
  was never a stop. In Columns and Icons it requires “Documents selected,
  folder”. It opens the forms and cancels them.
  The cursor selects the rows that it reads, as it does in Finder, so the
  walk reads one row of a list of pages and six rows of an archive.
  In a guest of `scripts/macos_test_vm.py` allow AppleScript control of
  VoiceOver first, as `npx @guidepup/setup@0.30.0 setup --ci` does on a
  hosted Mac. The setup stops at Do Not Disturb on macOS 27, after it has
  changed the setting. Allow the question of macOS about control of
  VoiceOver once. Then run:

  ```sh
  swiftc -warnings-as-errors scripts/check_macos_voiceover_walk.swift -o voiceover-walk
  ARCFORGE_DISPOSABLE_MAC=1 ./voiceover-walk ArcForge.app/Contents/MacOS/arcforge \
    "Field notes.zip" walk.json
  ```

  The walk does not cover the system's file panels, alerts from a running
  job, Preview windows, the store windows and Unpacker.
- For M09, the same hosted reader starts with Keyboard navigation off.
  Verify the preference before launch and after dismissing the panel.
  If a recognized mode changed, reapply the off setting once and verify
  the readback. The workflow restores the original value on exit.
  After canceling, use Up to select a single image. Move the VoiceOver
  cursor to Open Preview Window with VO-Shift-F5. Require its spoken
  name and role, use VO-Space and verify the selected image in a new
  Preview window. Escape must close it, returning to the same document
  with that image still selected and the same keyboard target as before
  VO-Space. Record the outcome without retaining speech from other
  windows.
  After Preview, move the reader to the Travel plans pin and require
  its spoken name with the folder still closed. Use VO-Backslash to
  open it. Read Postcards.zip without activating it. Check the window
  set, archive selection and accessible Files rows across each move.
  Before either move require a stable hit target and Files rows for
  one second, with the original archive still focused and the expected
  disclosure state. The [Intel run](https://github.com/stokaro/arcforge/actions/runs/52831506179/job/163542141274)
  failed the combined document check after moving the pointer to the
  folder, before asking VoiceOver to read it. Record the foreground
  app, focused owner, sheet, window set, archive selection and Files
  comparison as individual booleans. Keep the first failure after
  pointer movement. Never save the sidebar contents or other window
  titles.
  The [Files tests](../../crates/ui-egui/src/tests/keyboard.rs) also
  compare the painted selection and the target folder for commands.
- For C07 the VoiceOver run uses a separate copy of Field notes.zip.
  After the Files check, record whether the keyboard is in the Files
  outline. Press Option-Command-F and verify focus in Search Files.
  Press Option-Command-Right to enter the archive list. Require the
  same window and image selection at both stops. Check the selection
  after each arrow key until README.md is the only selected row.
  Move the reader to the rendered heading with VO-Shift-F5.
  Require a single heading in the
  Inspector and the words “Morning ferry” without the Markdown marker,
  URL or hidden script. Confirm the file is still selected and compare
  the ZIP with the copy from before launch. The heading can be the
  static text value or its name when no value is exposed. The report
  distinguishes document focus, row selection, number of Inspectors,
  presence of Load preview, heading count and containment. It records
  no unrelated labels or speech from the desktop.
- The manual workflow also repeats the late collision, cancellation and
  Save As runs with VoiceOver active in a dark 900 × 580 point window.
  Look for `workspace-voiceover-cancel`, `workspace-voiceover-extract`
  and `workspace-voiceover-save`. The [same assertions](../../scripts/check_macos_workspace_operation.jq)
  and independent byte checks apply to both passes. The driver requires
  the same reader process at the beginning and end of each run. It measures
  the initial document and checks the selected View > Appearance menu item.
  Repeat both checks in the new process for Field damage.zip. These runs exercise
  keyboard and AppKit actions with the reader on. Only the separate
  speech report establishes which names and controls were spoken.
- In `workspace-voiceover-moved` and `workspace-voiceover-denied`, first
  resolve the two collisions in Projects. After D08, either move the
  fixture directory or remove its permissions. The test only changes
  Projects inside its own private `/private/tmp/ArcForge.XXXXXX` tree.
  Foundation can resolve the system prefix to `/tmp`. Resolve the
  prefix on both sides and reject links inside the tree. Require an alert with
  Choose Another Folder and Cancel before restoring the fixture. Cancel
  the picker and check that all three selected images return in the draft
  and then in the document. Compare the original ZIP and all existing
  outputs. A recreated destination, an extra file or a changed byte fails
  the check.
- Keep the input, accessibility and display changes on the disposable
  desktop. Record missing permissions, skipped steps and missing phrases
  separately from a successful capture.

## Regression cases

- A20 and N02 use two copies of Field notes.zip with different entries.
  The [window test](../../apps/arcforge/src/document_windows.rs) checks
  that adding parent names leaves staged edits with the right document.
  The [packaged replay](../../scripts/check_macos_minimized_windows.py)
  opens one copy while another is minimized, switches through Window,
  closes one copy and relaunches. Check the main window's actual row after
  opening from Recents and forgetting one path.
  In Full, quit twice with One.zip minimized after adding a folder.
  On each attempt the visible document must own one save sheet. System
  Events can briefly omit the window while the question is already
  accessible. The replay checks up to five times and fails immediately
  if the asking window is still in the Dock. Ignore an unknown
  minimization state. The [accessibility driver](../../scripts/use_macos_app.swift)
  checks the exact title again and requires the question naming One.zip
  and a single enabled response button of the requested name on that
  same sheet. A different window or filename must leave the question
  open. Send each response only once. Cancel must preserve the
  edit and dismiss the sheet. Check the ZIP bytes after Cancel and
  again after quitting without saving.
- B02 uses a native static label alongside the path. On a narrow surface
  the size yields to the count and the count yields to navigation. For
  unknown sizes and ranges over 512 rows, the label shows just the count
  to bound layout work. The size of one directory includes all descendants.
  When an edit adds a status line, only the path bar gives the count.
  Without the native path bar the status line retains that information.
- B05 lost the selected record after a disclosure followed by List and
  Columns. The Mac now opens the containing lane. Selection, Inspector tab
  and preview stay with the same record even if another has the same path.
  The [view tests](../../crates/ui-egui/src/tests/views.rs) interrupt an
  automatic read, hide a selected child and cancel a change of lane with a
  different folder waiting in Forward history.
- B20 and M09 use the [Inspector replay](../development.md#macos-keyboard-check).
  Select Guide.txt. Hide the Inspector and use View → Inspector →
  Information to reveal it. Command-I twice must restore Information.
  Return to Overview. Option-Command-Right must reach the Inspector group.
  Tab passes through the selected page to Open Preview Window. Press
  Space and check the title of the new window. Escape must return to the
  button in the same document with Guide.txt still selected. Compare the
  ZIP bytes. Repeat in the 900 × 580 point window after relaunching with
  Keyboard navigation off. Tab must skip the page and preview button,
  returning to the list. Use AXPress to check that the skipped button
  still opens Guide.txt. This action alone cannot verify VoiceOver speech.
  The separate `loading_a_large_preview_from_the_keyboard_keeps_the_focus_in_the_inspector`
  test covers the case where the focused control disappears.
- I16 uses the [packaged Finder Services test](../../scripts/check_macos_finder_services.swift)
  on a fresh hosted desktop. Select the [one-entry ZIP in Finder](../../screenshots/macos-workspace/README.md#finder-services-and-drops-on-macos-15)
  with ArcForge closed. Test must verify the selected source. Dismiss
  the result, invoke Extract on the same selection and cancel destination
  selection. Select two text files. Check that only Compress applies
  and that one draft contains both files. Cancel, verify Desktop Setup
  and compare the ZIP and its default handler with the initial state.
- I17 and I19 use fresh disposable Apple silicon Mac guests. Install
  the direct package at `/Applications/ArcForge.app`. Compile
  `scripts/check_macos_finder_services.swift` with `xcrun swiftc -warnings-as-errors`
  and `-o services` in the guest. The two desktop modes require
  `ARCFORGE_DISPOSABLE_MAC=1`, a virtual Mac, Accessibility, input
  and screen capture access. Keep the default hosted Services test separate.
  - I17 starts with ArcForge closed. Run
    `./services /Applications/ArcForge.app out --share`. The driver
    enables the local extension, uses Finder's Share button with four
    TIFFs and opens one populated draft, first with Existing.zip open
    and then after quitting. Require ArcForge to be frontmost and the
    draft to be its focused window. Expand each draft, check all four
    names, cancel and compare the files and Existing.zip byte for byte.
    To capture a synthetic path, run this once per guest with
    `/Users/Shared/TestShare` as the output directory.
  - I19 starts with indexing enabled on the data volume, the app
    opened once and no user importer. Run
    `python3 -B scripts/macos_spotlight_check.py --open-result ./services /Applications/ArcForge.app`.
    For Free add `--creator /path/to/full/afc` to prepare and verify
    the 7z and RAR fixtures. Check the [two 7z listings](../release.md#spotlight-importer)
    before enabling the importer.
    Find the TAR.XZ by Itinerary.txt with `mdfind`, open it, use
    Command-F to find the nested row and Escape to restore the list.
    Require the same TAR.XZ window throughout and wait for its Untitled
    state after Command-W. Compare the archive bytes after closing.
    Check temporary copies and a similarly named ordinary folder
    directly with `mdimport -t`. Wait for changes, deletion and
    importer removal to reach the index. On a new volume the check
    reports any missing result it asks Spotlight to index again after
    installation or replacement. Require the exact hit list. Do not
    retry individual files before installation or after removal.
    K09 tests the menu itself.
- I20–I22 use the [packaged Shortcuts check](../development.md#shortcuts-actions-in-a-test-vm)
  on a disposable Mac. Require Create → Test, the damage result with
  Stop If Damaged on and off, and a conflict followed by a byte check
  of the original extraction. With Keep Both, route the returned folder
  to Create Archive, then pass Report.zip to Test Archive. Repeat with
  an encrypted input. Only the first action may run. Check its
  `password_unavailable` result, the unchanged destination and that
  ArcForge stayed closed. Record the package and OS separately from
  any signed distribution or editor inspection.
- I23 uses the [App Store drop replay](../../scripts/capture_macos_settings_activity.swift).
  In a fresh container drag Field Notes.zip from Finder into the empty
  window. Drag Outside.txt onto that archive. Cancel the review, check
  both files and repeat. Save the staged addition. Compare both ZIP
  entries independently. A07 covers the separate branch for an archive
  dropped on an existing document.
- I24 uses the [file transfer replay](../../scripts/check_macos_file_transfer.swift).
  Open Out.zip and copy Docs. File URLs must appear only after Finder
  takes focus. Paste into Inbox. Compare both guide.txt and Images/logo.png
  before and after ArcForge exits, check the session copy is gone and
  compare the original ZIP. Require `independent_after_quit` in the
  Free, Full and App Store results. G24 tests a different destination,
  a second editable archive.
- [I25](../../screenshots/macos-workspace/README.md#i25-on-apple-silicon)
  uses the selection from D01. Press Share before Search, or the Share
  segment in a saved combined group. Require a picker under Share, including
  when the toolbar group has no custom view. AppKit supplies the segment
  bounds in screen coordinates. Convert them using the toolbar's own
  window. A hidden or overflow item can use the document fallback.
  Require two recognizable system services in the new picker and
  reject any attached sheet. Dismiss with Escape without selecting
  a service. Require the same document, Overview,
  all three rows and unchanged source bytes. The [AppKit check](../../crates/platform-macos/tests/form_window/menus.rs)
  also exercises the disabled, unsaved and saved states. The [workspace tests](../../crates/ui-egui/src/tests/sharing.rs)
  cover Undo after replacement, opening another document and a reference
  resolving to the wrong file. A [Foundation test](../../crates/platform-macos/src/macos.rs)
  renames the original file after the worker finishes, recreates the old
  path and reads the original bytes through the picker’s reference.
- B09–B11 and B25 use `--workspace-search` in the
  [packaged replay](../../scripts/check_macos_keyboard_workflow.swift).
  With Alpine lake.png selected, click the disclosure triangle twice.
  Focus stays on Illustrations and the selection stays empty. Type
  `.png` one key at a time. Expect Illustrations and its three images.
  The input exposed a race in which the toolbar replaced `.p` with
  `.` before the search action ran. The [AppKit test](../../crates/platform-macos/tests/form_window/menus.rs)
  also exercises a second edit ahead of a delayed frame. The native
  field owns the text until editing ends.
  Search for `summit`. Verify Extract All remains available while
  Extract Selected is unavailable. Escape returns to the list. Repeat
  the image search, click Alpine lake.png and review the proposed
  output in Projects. Require only entry 1, the original path and the
  collision. Go back and cancel. Check all four rows, the query, the
  selected image and the source and destination bytes.
- B12 runs in both appearances after D01. The [packaged replay](../../scripts/check_macos_keyboard_workflow.swift)
  opens only the private Projects favorite. Type `alpine` in Find, then
  Option-Command-F and `maps` in Search Files. Letters.zip disappears
  from Files. Tab out, add New maps.zip to Projects and press Refresh
  Folder. Both matching ZIPs must appear while the archive list still
  shows Alpine lake.png without the other images. Command-F must restore
  the original archive query. The remaining selected image must still
  own the path and the Inspector. Compare the nine color patches in
  B12 with B02 in both appearances. In the [view tests](../../crates/ui-egui/src/tests/views.rs)
  narrow a range to either end, a staged copy or a folder and clear
  the query. Shift must start at the surviving selection. A stored
  folder keeps its entry identity. New matches remain unselected.
  The [AppKit check](../../crates/platform-macos/tests/form_window/menus.rs)
  also resizes the active field beside Refresh. It checks the full,
  short and icon-only states, the editor, query and accessibility label.
- B26 toggles Large List Icons twice, with Illustrations expanded and
  Alpine lake selected. Check the menu mark, the outline row spacing
  (20, 36, then 20 points), keyboard focus and the selected image in
  both appearances. The [pixel check](../../scripts/check_macos_workspace_pixels.swift)
  also requires the Alpine lake grid in the enlarged view. The
  [layout test](../../crates/ui-egui/src/tests/layout.rs) puts the lead
  on the last row in a short window. At simulated 1× and 2× scales the
  icon rectangle changes from 16 to 32 points and back, the font height
  stays fixed and the full row must remain above the footer.
- B01 and B03 share `--workspace-context` with B16, B17 and B21.
  See the [Full captures for B01, B03, B08 and B13–B15](../../screenshots/macos-workspace/README.md#b01-b03-b08-and-b13-to-b15-on-macos-27).
  Highlight Icons in View and verify that Outline alone has a checkmark
  among the layouts. Escape must keep the original rows and selection.
  After the blank-space menu, require Archive info, list focus and no
  selected entries. Use Command-R, choose Projects and verify that the
  sheet targets the whole archive. Cancel without starting extraction.
- B08 extends J03 in `--workspace-columns`. With Size restored after
  relaunch, open View > Columns. Name must be checked and disabled.
  Turn Auto Size Columns back on. Check the original Modified width
  within one point, all five headings in order and the same selected
  image. Verify the menu state again before dismissing it.
- B13 and B14 run `--workspace-files` in the
  [keyboard driver](../../scripts/check_macos_keyboard_workflow.swift)
  on two copies in a disposable Projects folder. Expand the pin, add
  Letters.zip and invoke Refresh Folder. Check that the menu accepts
  the action and both archives appear. The folder watcher can also
  pick up this change. A separate [dispatch test](../../crates/ui-egui/src/tests/keyboard.rs)
  checks the requested path and the pending read without a watcher.
  Reveal the folder and the open ZIP in Finder. Check the sole selected
  item in each case and return to the same selected archive member.
  Show Archive Info must clear it. Stage one deletion. Invoke Rename
  Archive and Move to Trash separately, cancel each save question,
  undo the deletion and unpin Projects. Compare both ZIPs byte for byte.
  B15 uses the K05 system Help search and cancellation check below.
  Read the enabled Extract Selected command's key and modifier mask
  from Archive before searching. AppKit can omit the shortcut in Help.
- B18, J14 and J24 use `--workspace-filter` in the
  [keyboard driver](../../scripts/check_macos_keyboard_workflow.swift).
  Select README.txt. Preview a Name contains `.png` rule and press
  Escape. Search for `readme`. Reopen the editor, apply the unsaved rule
  and check all three selected entries, the toolbar text and keyboard
  focus. Starting again from README.txt, verify those three physical
  entries in the extraction plan. Cancel and check Projects. Stage
  their deletion and press Command-Z once. Verify the original list,
  the preview and the ZIP bytes. Save the rule as PNG illustrations.
  Change to Size is larger than, enter `-1` and check for no results,
  a field explanation and disabled actions. Close and reopen the editor,
  correct the draft to `2 KiB` and check that only Alpine lake.png
  qualifies. Start Over must restore the saved rule and all three paths.
  The [filter tests](../../crates/ui-egui/src/tests/filters.rs) separately
  check the 250 ms delay, a changed archive and unavailable actions
  during recomputation.
  See the [Full captures](../../screenshots/macos-workspace/README.md#b18-j14-and-j24-on-macos-27).
- B19, B24 and M12 use `--workspace-navigation` in the
  [keyboard driver](../../scripts/check_macos_keyboard_workflow.swift).
  Enter Illustrations and select Blue hour.png. Go back and forward,
  then use Command-Up. In Survey, select 72.txt near the end. Click
  the archive in the lower path bar and go back. Compare the entire
  visible row order and the selected row's position within one point.
  Up must select 71.txt. Press Control-Command-F twice to enter full
  screen and return. The original document and 71.txt must keep focus.
  The last row, 79.txt, must remain visible in full screen. Compare the
  entire window frame, visible rows and lead offset after the transition.
  Up must select 70.txt. Enter full screen again, click the newly
  visible 50.txt and exit. The new selection must stay visible and
  focused in the original window. Compare the [M12 captures](../../screenshots/macos-workspace/README.md#m12-on-macos-27).
  Also start a disposable guest at 1024 × 768 with no wider mode. The
  navigation, context menu, filter, Files, flat extraction, large plan
  and split ZIP drivers request the wide mode before launching the app.
  When it is unavailable they use the 900 × 580 point window. Check
  `initial_display_points`, `display_points` and `window_points` in the
  report. Compare the [compact return](../../screenshots/macos-workspace/README.md#compact-m12-on-macos-27).
  The Light reference still requires 1092 × 666 points.
  In Illustrations, use View > Sort By to
  order the images by the hidden CRC-32 key, reverse the order and
  restore Archive Order. Check the marks in the menu and the same
  selection after each command. The [view test](../../crates/ui-egui/src/tests/views.rs)
  checks that only one layout request runs per change, with no hash
  job and no column changes. Compare the [original captures](../../screenshots/macos-workspace/README.md#b19-and-b24-on-macos-27)
  with the report. The ZIP and Projects must be unchanged.
- B16, B17 and B21 use `--workspace-context` in the
  [keyboard driver](../../scripts/check_macos_keyboard_workflow.swift).
  Control-click one image and dismiss the menu. Extend the selection to
  three images, Control-click README.txt and press Escape. Verify that
  the original selection and keyboard lead survive. Control-click the
  middle image and choose Extract Selected. Show All must name exactly
  the three selected physical records. Go back, cancel and Control-click
  below the last row. Check the folder commands and the empty selection
  after Escape. Compare the [four menu captures](../../screenshots/macos-workspace/README.md#b16-b17-and-b21-on-macos-27)
  with the report and compare the ZIP and Projects with the fixture.
- B17 and D01 show a bounded sample of the selection. The
  [layout tests](../../crates/ui-egui/src/tests/layout.rs) check three
  images in one folder, a mixed selection and a return to the archive.
  The [packaged replay](../../scripts/check_macos_keyboard_workflow.swift)
  checks the selected accessibility item, path and Overview before each
  view capture. C10 and C11 check scroll position, the active image and
  both Escape actions. The [pixel check](../../scripts/check_macos_workspace_pixels.swift)
  looks for the nine tiles of Alpine lake in the Inspector and in the
  preview window, then the blue swatch of Blue hour in full screen.
  The window has its title before the picture is decoded, so both steps
  wait up to 15 seconds for a color of the picture in the window and record
  how long it took. Quick Look draws the picture without an image element, so
  the accessibility tree cannot tell a drawn picture from the spinner.
  A frame alone does not establish which renderer ran. When a selection
  has macOS metadata, the [AppleDouble test](../../crates/ui-egui/src/tests/apple_double.rs)
  requires both the item count and the single-item hint with either row active.
- C01–C03 run `--workspace-checksum` in the
  [packaged replay](../../scripts/check_macos_full_integration.sh).
  Select Alpine lake.png in Field notes.zip. Open Information and
  compare the recorded CRC and dimensions with Python's ZIP reader and
  the PNG header. Require both menu choices, a disabled Copy SHA-256
  before Compute and all 64 hexadecimal digits afterward. Read back the
  pasteboard for each algorithm and require its own confirmation. Check
  the selection and archive again. The
  [clipboard test](../../crates/ui-egui/src/tests/help.rs) exercises
  rejection and retry. The [hash tests](../../crates/ui-egui/src/tests/testing.rs)
  cover corruption, source validation, Stop and a reply already queued
  when the user stops the calculation. The
  [image test](../../crates/ui-egui/src/tests/macos_preview.rs) uses a
  reduced raster and the original dimensions. See the
  [Mac captures](../../screenshots/macos-workspace/README.md#c01-to-c03-on-macos-27).
- C29 ends this replay. Enable Keyboard navigation for the run and restore
  the previous setting afterward. In Overview, focus the image row, move to
  the Inspector and use Tab twice. Return on Open Preview Window must open
  the selected image. Pass the compiled [pixel checker](../../scripts/check_macos_workspace_pixels.swift)
  as `REPLAY_PREVIEW_PIXELS`. Allow up to 15 seconds for all nine tiles
  in the same focused window. A title over a spinner fails this check.
  Escape must restore focus to the button. The next Tab
  must leave it with the original member and ZIP intact. See the
  [focused button and Preview](../../screenshots/macos-workspace/README.md#c29-on-macos-27).
- C19 continues in Information. Open Filename and Archive Metadata
  and compare the entire saved path and every byte with the name in
  the ZIP local header. Open Filename Encoding from the Inspector,
  cancel it, then repeat with Shift-Command-E. Require the current path
  and central directory bytes in each review, the same selection after
  both cancellations and the original ZIP contents. The
  [Inspector tests](../../crates/ui-egui/src/tests/macos_preview.rs)
  also exercise Tab and Shift-Tab in a 414-point workspace, a stream
  without a recorded name and the suffix of a long path during a staged
  rename. See the [Mac captures](../../screenshots/macos-workspace/README.md#c19-on-macos-27).
- C04 and C05 use `--workspace-reading` in the same packaged replay.
  The driver creates Survey.zip and reads Notes.txt with an independent ZIP
  reader. Scroll to the last eight bytes in Hex. Compare Copy All Hex and
  Command-A then Command-C in the Preview window against Python’s complete
  offset, byte and ASCII listing. After Escape and Overview, compare the
  UTF-8 copy with all 89,904 saved bytes. Check that selecting Other.txt
  replaces the preview and leaves the ZIP unchanged. The
  [pasteboard tests](../../crates/ui-egui/src/tests/help.rs) cover failure,
  changing the selection, changes on disk and a newer copy in another app.
  A [private pasteboard](../../crates/platform-macos/src/macos/report.rs)
  checks the latter with AppKit. See the [five captures](../../screenshots/macos-workspace/README.md#c04-and-c05-on-macos-27).
- C06, C07, C15 and C27 continue in Survey.zip. The driver requires the
  accessible PDF page labels, the specific error on the middle page
  and the two ticket images in order. A second PDF ends inside its
  catalog. After returning to Overview, wait for the next row and its
  bounds in the same accessible list before clicking once. Check the
  renderer message and View in Hex. Read Markdown
  as inert text, then switch to the original source. Independently inflate
  the clipped PNG's image data and count its complete RGB rows. Check the
  missing row count, the remaining pixels and the verification status.
  Profile.dat has no visual renderer. Read the verified result and use
  View in Hex. Compare each of the five Hex copies with a complete
  listing generated from the saved bytes. The
  [pixel checks](../../scripts/check_macos_workspace_pixels.swift) also
  require the whole image in the C29 window. See the
  [Inspector captures](../../screenshots/macos-workspace/README.md#c06-c07-c15-and-c27-on-macos-27).
- C08, C09 and C12–C14 use `--workspace-budgets` and an empty private
  `TMPDIR` named `recovery.XXXXXX`. The driver generates Surveys.zip.
  Select a 180 MiB Stored CSV and check the disclosure before opening it.
  On page two, compare all 4,096 bytes and offsets in the Hex copy and
  all 4,096 bytes of the text copy. Both views must still report the
  unchecked checksum. The [large JPEG test](../../crates/ui-egui/src/tests.rs)
  also stops Image and checks the original byte page.
  Select a 42 MiB compressed CSV, focus the Inspector, start the read
  and press Stop. Check the original offer and focus, load it again
  and select a different row. For a 144 MiB compressed log, verify
  there is no prepared file before approval. Stop while a partial file
  exists. Check cleanup, retry and compare every byte of the verified
  copy against an independent ZIP reader. Close and check cleanup
  again. See the [large file captures](../../screenshots/macos-workspace/README.md#c08-c09-and-c12-to-c14-on-macos-27).
- C16 and C27 distinguish a changed source from a failed renderer. The
  [Mac preview tests](../../crates/ui-egui/src/tests/macos_preview.rs)
  replace a ZIP under a hidden viewer. A background poll must release the
  old raster, remove the digest and retire the icon cache before another
  frame. A rejected Quick Look presentation keeps the same window and
  checked bytes. The [binary preview test](../../crates/ui-egui/src/tests.rs)
  clicks View in Hex without starting a second read.
- D03 and D06 use the worker's [proposed paths](../../crates/core/src/archive/extraction.rs)
  in an [AppKit review](../../crates/ui-egui/src/extraction_metadata/outputs.rs).
  Check that Back from Activity retains the question, returning to the
  foreground draft discards choices and page two lists the last file
  before a new wrapper exists. The hosted keyboard driver runs separate
  cancel and complete passes in fresh folders. It checks the short form,
  both decisions, the late directory and the final paths. The shell
  compares all output bytes and directories independently.
- C20 uses the [layout tests](../../crates/ui-egui/src/tests/layout.rs)
  to check the folder size and count with a hidden image, a visible
  subfolder and another folder with a similar name. In the packaged
  replay select Illustrations. The [pixel check](../../scripts/check_macos_workspace_pixels.swift)
  requires the nine tiles of Alpine lake, the blue sample to its right
  and the yellow sample below it. In `--workspace-context` require
  8,707 bytes and 1,850 compressed bytes. Command-click Blue hour.png
  and verify the same size for the overlapping selection. Shift-Command-R
  must show two selected rows and exactly three member IDs once each in
  Show All. Cancel without changing either existing output. For C17,
  Control-click Blue hour.png, expand Open With, require a default
  application and dismiss Other with Escape. Check focus and selection.
  See the [Mac captures](../../screenshots/macos-workspace/README.md#c17-and-c20-on-macos-27).
- C18 finishes the row menu replay with a protected ZIP. Check that
  Return cancels the [warning](../../screenshots/macos-workspace/README.md#c18-on-macos-27)
  and that only approving the copy leads to a password prompt. Cancel
  there too and compare the archive bytes. The
  [editor checks](../../crates/ui-egui/src/tests/temporary_copies.rs)
  cover the private folder, inherited download mark and editor refusal.
  The [archive choice tests](../../crates/ui-egui/src/tests/open_choice.rs)
  cover choosing between two destinations after a private read.
- D11, D15 and D20 use the [scope tests](../../crates/ui-egui/src/tests/extraction_sheet/macos_workspace.rs)
  and [empty preset test](../../crates/ui-egui/src/tests/preset_use.rs).
  Count a selected child of a selected folder once. Replace the selection
  while the sheet has an answer and reject the previous IDs. The packaged
  completion pass starts with three PNGs. Include only PDFs and check that
  both Continue and Show All are disabled. Switch to PNGs, exclude First
  light.png and check the remaining names. Collapse the sheet, remove the
  filter and complete the original three-file extraction. In an isolated
  folder, retry a filtered extraction after a low-space warning and
  check that only the two approved files reach the second destination.
  A mixed ZIP with an excluded encrypted entry needs no password for its
  plain sibling. Check that the warning for a missing date survives
  extraction and that the Free edition refuses a filtered task.
- D16–D18 and E13 use `--workspace-metadata` with a fresh fixture root
  and a generated Catalog.zip. The driver sets the download mark and
  asks about AppleDouble. Check the warning in both sizes of the sheet,
  restore protection and cancel at the companion choice and again at
  the metadata review. No files should appear. Then apply the two
  resource forks. Compare the copied destination with the real folder
  and check each file's data, timestamp, permissions and download mark.
  Book.txt must lose its set-user-ID bit. Repeat with Keep as ._ Files
  and Leave Out. Neither can apply a fork. Both must preserve the orphan.
  The [sheet tests](../../crates/ui-egui/src/tests/extraction_sheet/macos_workspace.rs)
  also exercise an opposing preset and an interrupted extraction. The
  [reader tests](../../crates/core/src/archive/extraction_tests.rs)
  use an oversized mark on ZIP and TAR. Review and execution must stop
  before creating a destination even when the Mac would omit the mark.
- D19 and D20 enable Finder for the two matching images and verify the
  summary after collapsing. Turn that action off again before E08 so
  the two Finder requests cannot mask one another. The [preset tests](../../crates/ui-egui/src/tests/preset_use.rs)
  check the exact Finder selection, the program arguments and time limit,
  a trip through the destination picker and a preset set to move the
  original to the Trash. Selecting every record by hand must still
  preserve the archive.
- D04, D05, D24, D28, D27 and D10 use `--workspace-flat` with a separate
  Prints.zip and an empty Projects folder in the private fixture root.
  Expand More Options, leave out the archive’s folders and type
  `Print/Final`. The folder field must keep focus while both Continue
  and Show All stay disabled. Correct the name to Prints. Restore the
  folder hierarchy to hide the repetition policy, then flatten again.
  Keep both must return. Cancel the metadata question and check both
  fields in the expanded draft. No file may have appeared.
  Open Limits. Compare the available space and reserve with Python’s
  `os.statvfs` on Projects, check the 16 bytes recorded in the archive
  and read the depth and path limits. Close Limits and verify the draft.
  The [volume tests](../../crates/core/src/archive/free_space.rs)
  also exercise the smaller reserve on a small volume. The [Mac sheet
  tests](../../crates/ui-egui/src/tests/extraction_sheet/macos_workspace.rs)
  change scope, hold a reply across a destination change, time out a
  measurement and recover without creating a folder.
  Show All must pair North/View.png
  with View.png and South/View.png with View (1).png. Keep the question
  mark in What's new?.txt. The review and metadata choice must leave
  Projects empty. Python compares each result with the original ZIP
  member and checks the entire directory. The [sheet tests](../../crates/ui-egui/src/tests/extraction_sheet/macos_workspace.rs)
  also go back, change the destination, restore the folder hierarchy and
  cancel. Neither destination may contain new files. See the [Full
  capture](../../screenshots/macos-workspace/README.md#d10-on-macos-27).
- D12, D25 and D26 use `--workspace-presets` with Field notes.zip and
  three selected illustrations. Open the Extract arrow and dismiss it.
  Bypass Review Copies once, cancel the chooser, then pick the default.
  Compare the [whole archive and selection](../../screenshots/macos-workspace/README.md#d12-d25-and-d26-on-macos-27)
  plans with the ZIP directory, including entry numbers, inferred parents
  and empty folders. Repeat with a typed folder name. Check Keep both,
  Show results in Finder and the Presets page. Move Projects away after
  opening the sheet. Cancel the replacement chooser and require the
  original draft, selection and ZIP to survive without any writes.
- D13 uses `--workspace-empty` with Packages.zip. Select only Exports,
  leave out empty folders and check the explanation and disabled
  buttons in [both sheets](../../screenshots/macos-workspace/README.md#d13-on-macos-27).
  Include the folder again and compare the reviewed path, report and
  destination. Only Projects/Exports should exist. The [sheet tests](../../crates/ui-egui/src/tests/extraction_sheet/macos_workspace.rs)
  also exercise zero-byte files, inferred parents, directory records
  in List, the selection summary limit and AppleDouble pairs.
- D02 comes from `--workspace-extract` and `--workspace-cancel`. The
  [system panel](../../screenshots/macos-workspace/README.md#d02-on-macos-26)
  must reach Projects from the three selected images. After Cancel the
  same rows and the keyboard focus must return.
- D22 uses a [controlled report](../../crates/ui-egui/src/tests/activity/macos_history.rs)
  after a real extraction. Simulate a failure to store the
  download mark on the destination. Check the warning, the Activity entry and the
  Finder selection. Replace the file and require the second request to
  stop. The [external application tests](../../crates/ui-egui/src/tests/open_choice.rs)
  check both default and chosen applications.
  [`check_macos_unmarked_share.sh`](../../scripts/check_macos_unmarked_share.sh)
  runs `--workspace-share` in a disposable guest against a real Samba
  share that vetoes `._` files. It checks first that the share takes an
  ordinary file and refuses the mark. Compare both files with the ZIP,
  read the warning in the [report, Activity and the copied text](../../screenshots/macos-workspace/README.md#d22-on-macos-27)
  and require Finder to select both. The [volume test](../../crates/core/src/archive/extraction_tests/unmarked_volume.rs)
  runs on such a share and on exFAT. On exFAT an archive can cause the same
  error for one file with a folder named after its `._` file. That file
  must stop the extraction and never appear without its mark. On macOS 27.3 (26C62), exFAT, FAT32,
  WebDAV and Samba without the veto kept the mark, in a `._` file or in a
  stream.
- D21 and D23 use `--workspace-protection` on an isolated Projects
  folder. Make a ZIP and a hard link to it. Check the file and folder
  menus separately. Move the pointer through Replace to Replace if newer.
  Wait for each named item to highlight and check that Ask still holds
  the only checkmark. Dismiss the menu and then choose Replace.
  The [native conflict sheet](../../screenshots/macos-workspace/README.md#d21-and-d23-on-macos-27)
  must protect both names even under that policy. Verify the complete
  directory, the original identity, the new member bytes and the reset
  to Ask. The [placement tests](../../crates/core/src/archive/extraction_tests/placement.rs)
  also exercise Keep Newer with a newer member.
- E12 uses a [controlled job](../../crates/ui-egui/src/tests/operations.rs)
  to check the native progress model before the total is known, once
  the worker announces it and after it becomes unknown again. Stop and
  Run in Background must remain available.
- E14 uses the [post-action tests](../../crates/ui-egui/src/tests/post_actions.rs)
  to substitute another folder at the destination of the archive move.
  Closing the warning must leave the archive and extracted files in
  place. After the original folder returns, Try Again may move the
  archive only if the extracted file still matches. Check its identity,
  timestamp and contents. In a separate run, edit the extracted file
  before retrying. The archive must stay in place and the second warning
  must identify the changed file. Check both Activity results and make
  sure the notification is delivered only once.
- D14 uses `--workspace-plan` with a separate Surveys.7z in the run
  directory. This optional replay needs a large archive so that the
  check is still running when the driver cancels it. Prepare the usual
  [fixtures](#reproduce-the-first-route), then run the following in a
  fresh run directory with `7zz` on PATH. The temporary tree contains
  360,000 empty files.

  ```sh
  python3 -B - <<'PY'
  from pathlib import Path
  import subprocess
  import tempfile

  archive = Path("Surveys.7z").resolve()
  if archive.exists():
      raise FileExistsError(archive)
  with tempfile.TemporaryDirectory() as root:
      years = [str(year) for year in range(2018, 2027)]
      for year in years:
          folder = Path(root, year)
          folder.mkdir()
          if year != "2018":
              folder = folder / "Terrain" / "Alps" / "Dolomiti" / "Cortina" / "Lago di Misurina"
              folder.mkdir(parents=True)
          for index in range(40_000):
              (folder / f"Sample {index:05}.txt").touch(exist_ok=False)
      subprocess.run(["7zz", "a", "-mx=1", "-mmt=1", str(archive), *years],
                     cwd=root, check=True)
  subprocess.run(["7zz", "t", str(archive)], check=True)
  PY
  ```

  Command-R, Projects and Show All must show a measured entry count
  without a percentage. Cancel Extraction must return to the draft.
  Dismiss it, expand 2018 and verify that Projects is empty, the archive
  is unchanged and no late review took focus. See the [Mac captures](../../screenshots/macos-workspace/README.md#d14-on-macos-27).
  The [worker tests](../../crates/core/src/archive/extraction_tests.rs)
  cover the last partial batch, cancellation and mixed byte totals.
  A [solid 7z with metadata](../../crates/core/src/archive/extraction_spool_tests.rs)
  exercises the automatic second pass without resetting the count.
- D09 exercises two different policies followed by a late directory. The
  [extraction regression](../../crates/ui-egui/src/tests/extraction_sheet.rs)
  inspects the actual conflict list, output bytes and untouched source.
  [Independent fixture tests](../../scripts/test_macos_workspace.py)
  reject extra files, swapped contents and a lost concurrent edit.
  The [workspace tests](../../crates/ui-egui/src/tests/extraction_sheet/macos_workspace.rs)
  move the destination or remove its permissions before writing. Both
  outcomes leave the old files intact. For E06 and E08 they request
  Stop after the last write but before the UI receives the reply. The
  result must say Completed and match all three files byte for byte.
- E07–E09 use [Activity on Mac](../../crates/ui-egui/src/tests/activity/macos_history.rs)
  to stop during the third file, both for a new file and for a replacement.
  Compare the retained bytes, the names requested from Finder and the
  report after restarting. Change an earlier output while the next file
  is being written and change its identity again after restart. A checksum
  failure and a deliberate skip must have different reasons. The
  [post-action cases](../../crates/core/src/archive/post_action/tests/extraction.rs)
  check that an incomplete extraction cannot move the source. A solid
  RAR that resumes inside the review job must leave one report, without
  claiming an existing folder as a new file. The packaged E08 replay
  compares the copied report with Finder's actual selection of three
  images, then returns to Activity and verifies the report again.
- E05 uses the [keyboard driver](../../scripts/check_macos_keyboard_workflow.swift)
  with `--workspace-waiting` and `--workspace-waiting-stop` in separate
  disposable Mac sessions. Prepare the [fixtures](#reproduce-the-first-route)
  in an empty run directory under `Archive fixtures`. Leave Survey.zip
  and Projects absent. The driver creates both. It reviews 24,001 files,
  introduces Guide.txt in Projects, starts extraction and continues in
  the background during the destination check. If the check ends before
  the driver detaches, the run fails.
  Open Delivery.zip by path and select Field notes.zip. Review the
  waiting Survey.zip job. Require the original archive and Projects
  on the paths and conflict sheets. Go Back and check that the same
  job is still waiting. In the first run choose Keep both and confirm
  Guide 2.txt. Compare all extracted files with Python's zipfile
  and the original Guide.txt with its preexisting bytes. In the second run use Stop
  before writing. Both runs must keep the selection, preserve both ZIPs
  and record exactly one outcome against the original archive and folder.
  See the [review and result](../../screenshots/macos-workspace/README.md#e05-on-macos-27).
- E01–E03 and E06–E07 use the optional `--workspace-progress` and
  `--workspace-progress-stop` modes. In a disposable Mac with more
  than 4 GiB free, run each in a fresh directory with the usual
  [fixtures](#reproduce-the-first-route). Place Survey.zip beside
  Archive fixtures. Generate it once and copy it to each run.

  ```sh
  python3 -B - <<'PY'
  import random
  import zipfile

  with zipfile.ZipFile("Archive fixtures/Field notes.zip") as notes:
      photo = notes.read("Illustrations/Blue hour.png")
  with zipfile.ZipFile("Survey.zip", "x", compression=zipfile.ZIP_BZIP2, compresslevel=1) as survey:
      for i in range(1, 4):
          chunk = random.Random(i).randbytes(2048) * 512
          with survey.open(f"0{i}.raw", "w") as member:
              for _ in range(1024):
                  member.write(chunk)
      survey.writestr("Blue hour.png", photo)
  PY
  ```

  Select the three RAW files. Review each proposed path before Extract.
  In the first run wait for a measured speed, continue in the background,
  move to Blue hour.png and select the running row in Activity. Close
  Activity and verify all 3 GiB with Python's ZIP reader. In the second
  run send Command-Period after the third file starts. Compare both
  complete files and the entire retained prefix of the third file.
  Verify the original archive, the file list and a single terminal
  Activity entry in each run. See the
  [Full captures](../../screenshots/macos-workspace/README.md#e01e03-and-e06e07-on-macos-27).
  For a third run, generate Survey.zip in a fresh directory using
  `compresslevel=9` and `random.Random(i).randbytes(16384) * 64` above.
  Run `--workspace-progress-switch`. Detach as soon as the control is
  available. Open Delivery.zip by path and select Field notes.zip there.
  In Activity require a live Survey.zip extraction with a measured rate
  and a member from the original selection. Close Activity before the
  job completes. Check the original output against all three members,
  require one completed extraction for Survey.zip, then verify both ZIPs,
  the active window and the selection in Delivery.zip.
  For N07, use a fresh directory, replace `ZIP_BZIP2` with `ZIP_DEFLATED`
  and keep `compresslevel=1` and the original 2,048-byte pattern.
  Run `--workspace-progress-close`. Select Field notes.zip in Delivery.zip.
  Open Survey.zip in a second window and extract in the background.
  Press its close button while the third file is growing. Require the
  first window and selection to survive. Verify a single canceled report,
  both complete members, every retained byte of 03.raw and the unchanged
  archives. In Activity use Copy and compare all three names and the
  partial byte count with the actual files. See the
  [two windows](../../screenshots/macos-workspace/README.md#n07-on-macos-27).
- E01–E05 use the [job meter](../../crates/ui-egui/src/extraction_progress.rs)
  and [Activity tests](../../crates/ui-egui/src/tests/activity.rs). Sample
  a steady transfer every half second with known, unknown and solid totals.
  Hold the extraction while a second archive has the same numeric entry ID.
  The sheet and Activity must use the first archive's name, progress and
  destination. Retry a waiting decision, dismiss it and verify the original
  output bytes. Check an encrypted header and a queue of two extractions
  from an encrypted parent. The proposed subfolder and decrypted names
  must not appear in the progress sheet or the copied Activity entry.
- E10 supplies the worker's preflight error to the Mac form with 254 MiB
  free, 10.1 MiB needed and a 256 MiB reserve. Cancel must write nothing.
  Answer the folder panel with a different destination, verify all three
  selected images and the custom folder, then extract there. A changed
  document, a different selection or a partial report cannot reuse this
  action. The [space tests](../../crates/core/src/archive/free_space.rs)
  cover the small-volume reserve and repeated checks during a write.
- E11 uses the [Mac history tests](../../crates/ui-egui/src/tests/activity/macos_history.rs).
  Hold the first history notification while selecting and copying a new
  report. Repeat with Clear Log and verify that old rows stay gone. Check
  Copy All with a filter, cancel the question, then clear while Test runs.
  Reopen a log with only a damaged copy, make one deletion fail and retry.
  Switching to session history must also remove that copy on disk and keep
  the preference on relaunch.
  The packaged extraction replay uses a new portable home. It copies the
  selected report before and after Cancel, clears the saved log, verifies
  the empty window and returns to the three images. The separate Python
  comparison checks the retained files. The [AppKit test](../../crates/platform-macos/tests/form_window/tables.rs)
  measures both notices between the search field and the list.
- H03 and H04 use `--workspace-repair`. Damage byte 5,000 of the
  [RAR 3 sample](../../tests/fixtures/rars/rar15_40/rar300/with_recovery_rar300.rar).
  Check the message, proposed filename and Repair Copy action in the
  native save sheet. Cancel once, then repair. Compare the copy with the
  pristine bytes. A second repair with the packaged CLI must find no
  further work. For [RAR 5 volumes](../../tests/fixtures/rar-recovery-volumes.hex)
  first leave two missing parts and one recovery volume. No rebuild
  action may be offered. With one missing part and two recovery volumes,
  cancel once. Move part three aside during a second review and require
  a new decision naming both missing parts with no output. Cancel and put
  part three back. Inspect all six records in Details, rebuild the missing
  second part and open data.bin in the listing. Compare all existing
  files and the new part byte for byte. The CLI must find all parts intact.
  The [recovery tests](../../crates/ui-egui/src/tests/recovery.rs)
  also exercise existing destinations, a held cancellation, a damaged
  part that needs another folder, a missing recovery record, a changed
  set during folder selection and a replaced archive or identical part.
- H05 and H06 use `--workspace-tools`. Convert Workshop.zip to 7z.
  Leave the local dates unchecked, then check both losses and cancel.
  Reopen, verify that each checkbox independently gates Convert, and
  publish. The system archive reader compares all eight names and
  payloads. Stage Portable Cleanup on the original ZIP. Inspect the
  reasons for retaining an orphan, malformed AppleDouble, ordinary
  .DS_Store and oversized candidate. Undo, redo and save a separate ZIP.
  Python checks the seven retained records and their comments in order.
  The [conversion tests](../../crates/ui-egui/src/tests.rs) also exercise
  a 501st omission, special mode bits, an unavailable confirmation sheet
  and a link whose target cannot be decoded until the write job starts.
- H07, H08 and H24 use `--workspace-names`. Entry 7 has two valid Unicode
  path fields that disagree. Apply must wait for a choice. Cancel preserves
  North.txt, then the local header gives South.txt on the same row. Check
  that all seven other names remain in the list. In a separate ZIP read
  Tromsø.txt using CP850, cancel a reset and choose Windows-1252 for its
  Café comment. Undo and redo the conversion before Save As. Python
  checks the local and central names, both UTF-8 flags, the comment, both
  payloads and both original files. The [Mac tests](../../crates/ui-egui/src/tests.rs)
  also check the fields to remove, the choice on reopening and Reset.
- H09 through H13 use `--workspace-policies`. Start with three protected
  files in Private.zip. Change ZIP Write Limits to Standard and macOS
  Metadata in Archives to Ask. Reopen each question, cancel and check
  both preferences on disk. [Review the native sheets](../../screenshots/macos-workspace/README.md#zip-settings-and-passwords-on-macos-27).
  Cancel Set Password, then press Return in the removal confirmation.
  Reopen it and explicitly stage removal. Undo. Type a mismatch in two
  secure fields, complete the match, stage and undo the change. Turn on
  Direct Mode. Verify both immediate save warnings, cancel removal with
  Return and cancel the change with Escape. Compare the source after
  every dismissal. The [password tests](../../crates/ui-egui/src/tests/archive_passwords.rs)
  also exercise the current password prompt, removal on Save, retry
  warnings and reopening with the new password. The GUI replay does
  not authorize a direct write.
- H16–H18 and H26 use copies of Field notes.zip on a disposable Mac.
  [Review the archive and Finder together](../../screenshots/macos-workspace/README.md#move-rename-and-trash-on-macos-27).
  In `--workspace-relocation`, cancel a rename and check the selection,
  apply a new name, then pick Projects on the harness's second APFS
  volume. Revoke write access to the private source folder before
  confirming. Require the exact new and original paths under the right
  headings, matching bytes at both locations, only the new path in
  Open Recent and Show in Finder selecting the original. Eject the
  temporary image on exit. The [core tests](../../crates/core/src/archive/relocation.rs)
  cover stopping before publication and removing the stage. The
  [workspace tests](../../crates/ui-egui/src/tests/relocation.rs) cover
  an external rename, an unsuccessful reopen, retained pending edits
  and a refused Trash operation.
  In `--workspace-trash`, use the pinned file's menu. Check the
  document closes and the last recent path and bookmark disappear.
  In Finder select just the test archive and choose Put Back. Check
  both bytes and path before reopening. Only reopening may restore
  the recent entry. Never empty the Trash.
- H20 uses `--workspace-updates` to [compare the four Update from Disk reviews](../../screenshots/macos-workspace/README.md#update-and-freshen-on-macos-27).
  Check both the counts and the paths in each review. Every variant
  replaces the older Latest.txt. Only Update adds Extra.txt. Both folder
  variants keep the Prints prefix. Cancel each time and check the same
  selection, original ZIP and input files. Check writes and timestamp
  ties in the [provider tests](../../crates/core/src/archive/provider_tests/add_files.rs).
  The fifth command has a [separate synchronization replay](../../screenshots/macos-workspace/README.md#g02-on-macos-15)
  with an explicit deletion review.
- H23 uses `--workspace-forks` with [macbinary3.bin](../../tests/fixtures/mac-files/macbinary3.bin)
  and a copy of the [reference manifest](../../tests/fixtures/mac-files/manifest.txt)
  named mac-manifest.txt in the fixture folder. Select Resume 1.txt.
  Scroll Overview to the [resource fork](../../screenshots/macos-workspace/README.md#macbinary-forks-on-macos-27).
  Check Finder type, creator and resource length without leaving the
  selected file. With Ask selected, extract twice into separate empty
  folders. Apply to Files must reproduce the original data and resource
  digests and TEXT/ttxt Finder fields. Keep as ._ Files must reproduce
  both files in the manifest without attaching a fork to the data file.
  The [envelope tests](../../crates/core/src/archive/source/tests/mac_files.rs)
  also require the standalone AppleDouble input to expose just its
  companion. No empty counterpart is synthesized.
- H14 uses `--workspace-listing` to rename a collapsed folder and open the
  three menu levels by keyboard. Follow the approved native macOS behavior
  for H14. Escape closes all menus and returns to the document with the
  renamed folder still selected. Reopen the format menu and press Left to
  return one level to Selection. Up must then move to Current View.
  Neither dismissal may start an export.
  The Save panel must describe the scope, count and staged names for each
  export. Read back the selection and archive CSV files and the current
  view text file independently. The selected folder contributes two records
  once each. The two visible files appear in display order and the full
  archive retains all four records in archive order. Undo the folder rename
  and compare the original ZIP bytes after each export.
- H15 and H27 use `--workspace-mail`. In a private copy of the
  [synthetic Outlook file](../../tests/fixtures/outlook/export.pst)
  damage the block of image2.png and reserve Inbox/0003 Page.eml.
  Select Inbox and export to Mail. Verify the warning and Activity
  both identify Inbox/0003 Page 2.eml and the missing attachment.
  [Python](../../scripts/macos_workspace.py) reads all ten MIME messages,
  checks the hierarchy, subjects and bytes of both intact pictures, and requires
  the omission notice only in Page. The source and occupied name must
  remain byte-identical. The [Mac test](../../crates/ui-egui/src/tests/message_export.rs)
  also stops the job just after Page. The [export tests](../../crates/core/src/archive/outlook/tests/export.rs)
  stop during a write and check that only complete files remain.
- H02 and H22 continue the packaged save run with Field damage.zip.
  Flip one payload byte in Illustrations/First light.png and keep both
  headers intact. Check the name, failed checksum, 88 intact entries and
  absence of Repair. Escape must leave the report open. Return dismisses
  it with README.txt still selected and Intact visible. Test again and choose Select Damaged
  Entries. Check the only selected row in the expanded folder and the
  visible Inspector verdict. Compare the original bytes and independently
  reproduce the CRC failure with Python.
- H22 also starts with a preview of the intact second Report.txt. In the
  [archive test](../../crates/ui-egui/src/tests/testing.rs), Select Damaged
  Entries must reveal the first Report.txt and retire the other preview.
  Check the hidden member too. If a folder has to open, reveal the row
  only after the new list is ready. The damaged archive stays unchanged.
- I02 runs as `--workspace-preparing` in the
  [hosted Finder check](../../scripts/check_macos_workspace_folders.sh).
  Wait for Cancel Operation to become available while Open as Folder
  in Finder is disabled. Press Command-Period. Select Cover.txt again,
  require the two commands to reverse availability and check the source
  bytes and mount table. The [preparation frame](../../screenshots/macos-workspace/README.md#i02-on-macos-27)
  shows Stop. The [workspace test](../../crates/ui-egui/src/tests/archive_folders.rs)
  also holds the worker at 1,024 entries and clicks Stop.
- I01, I03–I05 and I07–I09 run in the [hosted Finder check](../../scripts/check_macos_workspace_folders.sh)
  with the verified full direct package. Open Photos.zip as a folder and
  compare both files through the read-only filesystem. Close Finder and
  show the same mount again. Compare the disk image identity across
  both commands. Hold One.txt open, cancel the first busy
  warning, then close the reader and retry. Replace the source ZIP while
  mounted. Hold Two.bin open across the replacement and require a read
  error 11 MiB into that file while the same image is still attached.
  Close the reader and wait for ejection. Open New Version must show
  the two new payloads. Attach Portfolio.zip at the same time. Only
  Public.txt is visible and the app explains one omission and how to
  extract. Eject Photos.zip and recheck the other volume before ejecting
  it. Verify the source bytes, protected entry and absence of attached
  archive images. Finder captures include the file area only.
  The [separate VM exercises](../development.md#macos-archive-folders)
  cover longer reads and forced ejection. For I06 run
  `check_macos_finder_folders.py check_long_read` in the disposable
  guest. Stop the first read of Late.txt and check the reader's error.
  Start a new read, open Extract while it is still pending and cancel
  the sheet. The original reader must finish with exactly `late`, the
  four bytes after Front.bin in the single XZ block. Eject the image
  and check that no archive mounts remain.
- I10 opens File in the [Store extraction replay](../../scripts/capture_macos_settings_activity.swift)
  on a saved ZIP. **Open as Folder in Finder** must be disabled and
  **Archive Folders** absent. Capture the menu, dismiss it and verify
  cancellation and successful extraction. The [AppKit menu test](../../crates/platform-macos/tests/form_window/menus.rs)
  checks the tooltip directly, changes purchase levels while the
  restriction is active and restores the menu when the restriction ends.
- I12 runs the [Quick Look controller](../../crates/quicklook-macos/src/macos/render.rs)
  offscreen. With a fresh directory, decode `tests/fixtures/native-preview.hex`
  using `xxd -r -p` to `Trip Photos.zip`. Run
  `cargo run --locked -p arcforge-quicklook-macos --features render-scenes --example render_scenes -- DIR DIR --workspace`.
  Expand Trip Photos recursively, select the second readme.txt, show Packed
  Size and turn Show Hidden Items on, off and back on. Check the selection
  by node identity, column visibility, menu checkmark, expansion and hidden
  count after the changes. The renderer never saves column preferences.
  Verify the physical clicks and Finder panel separately with the installed
  provider.
- I11 and I13–I14 use the [packaged Full extension](../../scripts/check_macos_quicklook.py).
  In a disposable account press Space in Finder, check keyboard focus
  and match the last close to the process that served the preview.
  Require a second Space to close Trip Photos.zip before cleanup. Use
  Open in ArcForge on a ZIP and a gzip TAR and check the same process
  holds both originals. For Encrypted Names.rar and both copies of
  Volumes.part01.rar, require the [message instead of a listing](../../screenshots/macos-workspace/README.md#finder-previews-on-macos-15).
  Put all parts beside one copy and leave the other by itself.
- I15 uses the [Store extension](../../scripts/check_macos_store_quicklook.py).
  Confirm Finder offers the installed bundle and the panel shows the
  archive outline without Open in ArcForge. After the panel closes,
  verify the same ZIP is selected and use File > Open With > ArcForge
  in Finder. On [Intel macOS 15](https://github.com/stokaro/arcforge/actions/runs/52879292598/job/163717027149)
  the File menu was visible while System Events reported an invalid
  index for its menu bar. Only the Open With lookup can repeat on
  error `-1719`, up to 20 observations 100 ms apart. A different error
  or a persistent failure must stop the test. Try to dismiss the menu
  before cleanup. Never repeat the File click or the Open With action.
  Require a single matching item. Check the installed process
  holds the original file by device and inode for two seconds and quits
  normally. Compare all bytes and check for extra files before and after
  opening the app. Check provider and handler removal separately.
- L01 uses Notes.zip with one text file and a cleared Xcode store.
  Compare the [Free toolbar](../../screenshots/macos-workspace/README.md#free-and-default-applications-on-macos-15)
  with File, Edit and Archive. Require New Archive, Extract All and
  Test Archive, and check that paid editing commands and the Presets
  and Filters pages are absent. Choose ArcForge Pro and Ultimate from
  the app menu. Opening the comparison must leave the ledger empty.
  See the [edition tests](../../crates/ui-egui/src/tests/editions.rs)
  for the supported commands and formats. This replay does not test
  a live store or every result in Help search.
- For L02–L04, L06–L13 and L15–L17 compare the
  [packaged windows](../../screenshots/macos-workspace/README.md#levels-and-unpacker-on-macos-15).
  The [purchase driver](../../scripts/check_macos_store_purchases.py)
  checks the empty ledger between opening the comparison and starting
  the trial. Buy Pro with 75 seconds left in a test trial. Require the
  original deadline after both purchases are verified, then watch the
  same window through expiry. Check the elapsed time and the upgrade
  offer. Restore a paid purchase and an empty account separately.
  Compare the [empty result and trial transition](../../screenshots/macos-workspace/README.md#restoring-purchases-and-keeping-pro-on-macos-27).
  The [message checks](../../scripts/check_macos_restore.swift) also
  cover an incomplete scan and a lost paid level during a trial.
  They do not simulate Apple's signature verification. An actual
  unverified response, TestFlight and live account behavior need
  separate evidence.
- [L05](../../screenshots/macos-workspace/README.md#repeated-upgrade-request)
  uses the [local test store](../../crates/store-macos/test-store/HostTests/Session.swift).
  Two clicks on the same offer in one window must leave a single request.
  The second click explains how to retry. Verify that approval in the open
  window replaces that message and grants the new level. After a canceled
  purchase, first rule out any grant or pending request in the host.
  Reset the test store and check its empty ledger. On macOS 15, clearing
  only the injected error can leave the test store unable to respond.
  Retry Pro in the same window and process. Require confirmation,
  exactly one purchase and the verified grant.
  An enabled button alone cannot distinguish a cancellation from a pending
  request. The
  [decline case](../mac-app-store-capabilities.md) has different requirements.
- M01–M04 and M10–M11 run on a disposable hosted Mac with the verified
  direct package. The [integration script](../../scripts/check_macos_full_integration.sh)
  requests a 1092 × 666 light window with Reduce Motion off and a 900 × 580
  dark window with Reduce Motion on. AppKit saves window frames outside
  portable settings. Confirm both dimensions through Accessibility.
  At B02, compare the native path and count frames with M04 after hiding
  the panes. Record the three widths in points. With a fresh profile,
  expect approximately 18%, 49% and 33% at both sizes. Resizing the
  window alone must leave pane preferences unset. After a divider drag,
  both widths survive resizing and restart, subject to available space
  and rounding to whole points. The [layout tests](../../crates/ui-egui/src/tests/layout.rs)
  also check the default columns with both panes visible.
  The script restores the runner's original motion preference.
  In each mode the pointer replays use Light appearance, the 200-row
  long Outline fixture and a separate Field notes window with saved
  widths of 230 and 300 points. The run records the drag through collapse
  and reopen, release beyond each edge and the stability of the visible
  selection afterward. For M10 and M11 check the initial count against
  the exact range of pressed and dragged rows. After release, count
  from the anchor through the last visible row in the drag direction,
  allowing one partly clipped row beyond the accessible row centers.
  The status line must include rows that scrolled away. Keep the pointer
  outside and sample the count, selected pixels and visible row indices
  at least three times over at least two seconds. After confirming
  stability below the window, use the scroll wheel to reach the final
  row, entry-199.txt. Keep the selection count and require the bottom
  rows to stay in place during the next in-list capture. Start the
  upward drag there. In the [earlier replay](https://github.com/stokaro/arcforge/actions/runs/52831473334/job/163542247252)
  the upward drag started only 44 rows from the top. It reached
  entry-001.txt, too close to the edge to measure release reliably.
  Compare the
  [two directions](../../screenshots/macos-workspace/README.md#m10-and-m11-on-both-mac-architectures).
  To run just these gestures on a fresh disposable Apple silicon guest,
  compile `scripts/check_macos_marquee.swift` with `swiftc -warnings-as-errors`.
  Prepare an empty directory containing only `marquee-demo.zip` from
  `scripts/generate_ui_fixture.py` with `--long-outline 200`. Pass the
  app executable and that directory to the driver. Set
  `ARCFORGE_DISPOSABLE_MAC=1`, `ARCFORGE_PROBE_ROWS=200`,
  `ARCFORGE_FIXTURE_SHA256` to the ZIP checksum and `PRODUCT_SOURCE`
  to the build revision. Check the motion setting in `marquee.json`
  and compare the ZIP with the input after exit.
  In a held drag the Inspector and rows draw before the rectangle updates
  the range for the next frame. ArcForge sets the native path bar in the
  same pass, but macOS shows its new text one frame before the picture of
  that pass. So a held drag gives the path bar the count and size that the
  last frame drew. After mouse-up the committed range is authoritative. The
  [marquee test](../../crates/ui-egui/src/tests.rs) checks the count over
  70 frames in each direction and immediately after release. Also
  compare the two counts in the captured window. egui applies an animated
  scroll one frame late, which once moved the list after the release and
  left the new row out ([Intel run](https://github.com/stokaro/arcforge/actions/runs/53000473870/job/164105121319)).
  A second test in the same file releases the button at several frame
  rates in every view and requires the list to stay in place. The
  [moving frame](../../screenshots/macos-workspace/M11-bottom-held.png)
  on macOS 27.3 shows the difference of one that this removed. Both counts
  agree again [after release](../../screenshots/macos-workspace/M11-bottom-release.png).
  [measure_macos_marquee_counts.swift](../../scripts/measure_macos_marquee_counts.swift)
  reads both counts from every frame of the window
  ([results](../../screenshots/macos-workspace/README.md#counts-during-a-held-marquee)).
  The keyboard trace samples the native path control
  and selection label during a reversal. Read the moving origin first
  and reverse as soon as it travels two points. Reaching the endpoint
  before a reversal with normal motion fails the check. Accessibility
  may skip frames.
  Measure display cadence separately on physical hardware for #693.
- For M01–M03 and M05 run `--workspace-dividers` on a disposable Mac
  with Field notes.zip. [Compare the saved frames](../../screenshots/macos-workspace/README.md#mac-divider-drags-and-compact-columns).
  Hide both panes to measure the native path and count insets. At
  1,092 points widen Files to 313 while the Inspector stays at 360.
  Collapse, reverse and collapse again before letting go. Restore Files
  with Command-B. At 900 points scroll horizontally from Name to Ratio
  and back. Ignore the [one-point VoiceOver targets](../../crates/ui-egui/src/accessible_bounds.rs)
  when checking visible headings. Widen the window and check both widths.
  Move Files back to 197, drag the Inspector to 287 and select Information.
  Repeat the held reversal on the right, release while hidden and restore
  the same page with Command-I. Check the selected image, row position and
  original ZIP bytes. Repeat the Files drag in the Survey folder with
  72.txt selected near the end. Require 79.txt in view and 00.txt out of
  view. Compare the row order and the lead's offset before and after the
  drag. Up must select 71.txt.
- For M06 the [overflow replay](../../scripts/check_macos_toolbar_overflow.swift)
  compares the enabled states of Archive, Files and Modes at 1260 points
  in Full with their commands in More at 1050 and 900 points. No group
  may split. Free starts at 1180 points and must omit paid commands.
  The keyboard replay opens More with Space, dismisses it with Escape, tabs to the list,
  moves down and returns with Shift-Tab. At 900 points, navigate to
  Archive > Test with the arrow keys. Require the exact highlighted
  command, the integrity alert for Overflow.zip and unchanged ZIP bytes.
  The manual workflow restores the prior keyboard navigation setting.
  The Full package at `61e848e16d0304846a36426a46e8322bd7c5aaaf`
  passed all 14 steps on macOS 27.3 (26C62), Apple silicon, including
  the return to More after Escape and the integrity check at 900 points.
- For M07 narrow Files below 100 points and hover a shortened name in
  the archive. Check the full tooltip and accessible name against the
  selected entry in the Inspector. Select two entries with the same
  abbreviated label in turn and check the preview bytes. The [layout
  test](../../crates/ui-egui/src/tests/layout.rs) varies the available
  width from 12 to 320 points and checks both sides of the ellipsis for
  split accents, flags, joined emoji and Devanagari clusters.
- M14 starts with the archive list active in both appearances. With
  Alpine lake.png selected, the [hosted replay](../../scripts/check_macos_keyboard_workflow.swift)
  turns on Increase Contrast and Reduce Transparency in System Settings.
  Read both effective AppKit values from fresh helper processes before,
  during and after the change. Record the long-running observer's readings
  separately. Check the same path, size,
  active list, selected image and actual preview colors before turning
  the options off again. Down and Up must visit Blue hour.png and
  return to Alpine lake.png. On macOS 27.3, switching Reduce Transparency
  reset a size assigned with AXSize to the window's launch size even
  when the display resolution stayed the same. Record the size and check that
  the same document, selection and keyboard focus survived. Restore
  the requested frame before measuring the panes in M04. Require the
  same size on both sides of the collapse. The shell restores both original settings
  on exit. For a range, the [keyboard test](../../crates/ui-egui/src/tests/keyboard.rs)
  checks the foreground outline on the lead alone. Entering a native
  text field removes the outline while leaving both rows selected.
- M15 extends the [two-display test](../../screenshots/display-moves/README.md)
  in an isolated Mac VM. Compile `set_hosted_macos_reduce_motion.swift`
  as `./motion` in the guest and pass `--workspace` after the output
  folder with `ARCFORGE_DISPOSABLE_MAC=1`. The two-display driver also
  requires a virtual Mac. On the 1× screen, drag the lower right corner
  vertically. [M14](../../screenshots/macos-workspace/README.md#m14-on-macos-27)
  checks the selected report, preview and live resize through both changes
  without setting the frame. The width, height and horizontal position
  must stay unchanged. Allow one point of vertical movement as the
  menu bar changes. Choose Large List Icons, click the lower part
  of the second row, then return to the first report with Up. Move to
  the 2× screen and repeat. Compare row pitch, toolbar and pane widths
  in points and inspect the captured text and icons at native resolution.
  Restore normal icons on return. A virtual display does not measure
  the cadence of a physical Retina or ProMotion panel.


## A Quick Look view that never loads

The packaged document replay sometimes failed because a system PDF view kept
its spinner: on the first view, after Reload Quick Look and on return from
Hex. A [bare `QLPreviewView`](../../scripts/probe_macos_quick_look_stall.swift)
without any ArcForge code does the same on GitHub's Macs. With the large
Pages.pdf, [120 rounds of each kind](https://github.com/stokaro/arcforge/actions/runs/52995293322)
stalled this often:

| Round | macOS 15 Intel | macOS 15 Apple silicon | macOS 26 Apple silicon |
| --- | --- | --- | --- |
| Close a view and attach the next at once | 6 | 1 | 2 |
| Attach the next view, then close the old one | 3 | 1 | 13 |
| Close a view, attach the next after 0.3 seconds | 0 | 0 | 1 |
| First view of a new process, 60 rounds | 0 | 0 | 1 |

The small PDF stalled 4 times in 120 rounds on macOS 26, so the size is not
the cause. In a disposable macOS 27.3 guest the large one stalled in 2 of 350
rounds, and a new view showed the page both times. In the [log of a stalled Reload](https://github.com/stokaro/arcforge/actions/runs/52993839813/job/164082885447)
the Quick Look service of the application created its window and never logged
the document that it was to present. Half a second later the view gave up
waiting and showed the spinner. A Reload that worked logs the document within
50 milliseconds.

In [350 rounds on each of the three systems](https://github.com/stokaro/arcforge/actions/runs/52998532483)
a view stalled 14 times. An `NSProgressIndicator` was among its children each
time. `refreshPreviewItem` helped in none of 6 tries. A new view after a pause
of 0.3 seconds showed the page in all 14.

ArcForge therefore waits 0.3 seconds between two views of the same file, and
replaces a view whose spinner stays for 5 seconds, then once more after 15.
In a disposable macOS 27.3 guest, `--large-stall` suspended the service. The
build from `55dfef3e8` kept the spinner. The changed build replaced the view
after 5.7 seconds and passed the rest of the large PDF replay. A wait of more
than 5 seconds can also be a slow document. The second view gets 15 seconds
for that reason, and the third is left alone.

Only time in which the window could draw counts, at most one second between two
looks. A menu or a slow attach holds back the spinner too, and must not pass
for a page that arrived. In the same kind of guest `--large-stall` now keeps
the service suspended through both replacements, which came after 5.7 and
another 15.8 seconds. No third one came within 20 seconds, and the page showed
as soon as the service ran again. Every document replay fails when ArcForge
replaces more than two views on its own.

## Disposable Keychain replay

Run the [Keychain driver](../../scripts/check_macos_workspace_keychain.py)
only in a newly cloned test Mac without a signed-in account. Use a clean
Full direct ZIP, set `package` to its absolute path and set `host` to
the [VM host](../development.md#macos-test-vms). From the repository
root, with 7-Zip (`7zz`) on the build Mac, prepare the public ZIP
fixture, a second archive with one selectable entry, and two synthetic
7z archives with encrypted headers. Their public recipe names are
the test passwords. Only these files, the application package, the
compiled driver and the runner go to the guest.

```sh
work=$(mktemp -d)
xcrun swiftc -warnings-as-errors scripts/check_macos_keyboard_workflow.swift -o "$work/keyboard"
python3 -B scripts/check_macos_workspace_keychain.py prepare "$work/Archive fixtures"
python3 -B scripts/macos_test_vm.py --host "$host" run 27 \
  --put "$package" --put "$work/keyboard" --put scripts/check_macos_workspace_keychain.py \
  --put "$work/Archive fixtures:out" --get out --results "$work/results" -- '
  set -e
  ditto -xk arcforge-0*.zip extracted
  ARCFORGE_DISPOSABLE_MAC=1 python3 -B -u check_macos_workspace_keychain.py \
    extracted/arcforge-*/ArcForge.app/Contents/MacOS/arcforge "$PWD/keyboard" "$PWD/out"'
```

The runner checks both VM indicators, stops Siri's daemon, which would
otherwise ask for the test keychain in front of ArcForge, and installs an
empty temporary keychain as the only user search destination. It locks only that file.
The driver checks the destination again before invoking the relevant
actions. It never requests item data or reads a secure field value. Its
only two frames show Activity and the empty question of E04. After each
phase the runner waits for the application
and driver to exit before proceeding. If shutdown cannot be confirmed it
leaves the guest isolated for VM deletion. Otherwise it restores and
verifies the original configuration even on failure. The [runner
tests](../../scripts/test_macos_workspace_keychain.py) exercise this
cleanup with a simulated store and a stalled process with a child.

On macOS 27.3 (26C62), Apple silicon, the Full packages from
`3ad5e6a8de53c53e188017573deea61470a9ffe9` and
`756e7a029ec31b8f4dd661768e28b594f7aa2b3d` passed the following checks.
The second run also verified both ZIP copies and the original and revised
7z inputs against their fixture bytes after restoring the Keychain configuration.

- **J11** used Test Archive on two copies of the encrypted ZIP. Remember
  started unchecked in both sheets. A new process with the test keychain
  locked showed the locked-store explanation and a focused secure field.
  One-time input verified all seven files. Unlocking the store restored
  automatic verification in a new process.
- **H21** removed the saved password for the first copy. The open document
  still passed Test Archive. After restarting, the second ZIP verified
  without a prompt and the first required input again.
- **J17** opened Forget All from the Archive menu and Settings › Passwords
  after moving the second copy. Return chose Cancel in both sheets.
  Settings kept the Passwords page selected. The stored item still worked
  after restart. Confirmation from Archive reported two removals. The open
  document still verified. After moving the second ZIP back and reopening
  each path, both requested passwords. Both ZIPs matched the input bytes.
- **H25** switched between two header-protected 7z archives at the same
  `Revised.7z` path. File › Open by Path opened the revision over
  `Previous.zip`. After the saved password failed, the secure field had
  focus and Remember was checked. Escape kept the same window and
  `Previous.txt` selection. The next launch asked for a password without
  retrying the rejected one. A verified replacement with consent worked
  automatically after restart. Clearing Remember on the next replacement
  brought the prompt back after restart. Both inputs kept their original
  bytes.

- **E04** used the Full debug app from
  `5e04dcd6177e3b0ebdbae11404fbd686f068fcf5` on the same system. The Keychain held the password of an
  earlier Survey.7z, and another archive with another password had taken
  its place. An extraction of 40,001 files into Projects ran first, which
  left time to send Survey.7z to the background and open Previous.zip.
  Survey.7z then [waited for its password in Activity](../../screenshots/macos-workspace/README.md#e04-on-macos-27)
  without making a folder. Review named Survey.7z over Previous.zip with
  an empty focused field and Remember unchecked. Escape and a wrong
  password with Remember checked both left it waiting. The right password
  with consent finished the same job, both files matched byte for byte,
  and a new process tested the archive without a prompt. In the second
  round a password without consent finished the job and left the stored
  one as it was. Previous.zip kept its selection throughout.

This run uses an isolated file keychain. Check interactive login keychain
unlock and the Store sandbox separately.

## A · Launch and open archives

| States | At baseline | What to check | Related checks | Earlier evidence |
| --- | --- | --- | --- | --- |
| [A01](https://github.com/stokaro/arcforge/blob/6ef218692b7fbdc76ba3c79b0839641ad0313cf7/docs/design/macos-workspace/A.md#a01 "An empty document") | Review | Keep both launch actions visible at minimum width | [layout](../../crates/ui-egui/src/tests/layout.rs) | [compact startup workspace](../../screenshots/compact-startup-workspace/) |
| [A02](https://github.com/stokaro/arcforge/blob/6ef218692b7fbdc76ba3c79b0839641ad0313cf7/docs/design/macos-workspace/A.md#a02 "Target the Drop Bar") [A03](https://github.com/stokaro/arcforge/blob/6ef218692b7fbdc76ba3c79b0839641ad0313cf7/docs/design/macos-workspace/A.md#a03 "One report for a batch") | Existing | Drag targets and one batch result | [drop bar](../../crates/ui-egui/src/tests/drop_bar.rs) | [drop bar collect](../../screenshots/drop-bar-collect/) |
| [A04](https://github.com/stokaro/arcforge/blob/6ef218692b7fbdc76ba3c79b0839641ad0313cf7/docs/design/macos-workspace/A.md#a04 "Collect copied files from Finder") | Existing | Watch new Finder copies for one session | [collect](../../crates/ui-egui/src/tests/collect.rs) | [drop bar collect](../../screenshots/drop-bar-collect/) |
| [A05](https://github.com/stokaro/arcforge/blob/6ef218692b7fbdc76ba3c79b0839641ad0313cf7/docs/design/macos-workspace/A.md#a05 "System Open panel") [A06](https://github.com/stokaro/arcforge/blob/6ef218692b7fbdc76ba3c79b0839641ad0313cf7/docs/design/macos-workspace/A.md#a06 "Open in progress") | Existing | Open panels and canceling an in-flight listing | [large open](../../crates/ui-egui/src/tests/large_open.rs) | [archive open progress](../../screenshots/archive-open-progress/) |
| [A07](https://github.com/stokaro/arcforge/blob/6ef218692b7fbdc76ba3c79b0839641ad0313cf7/docs/design/macos-workspace/A.md#a07 "Drop an archive into an editable one") | Existing | Choose between opening and staging | [disk drop](../../crates/ui-egui/src/tests/disk_drop.rs) | [archive disk drop](../../screenshots/archive-disk-drop/) |
| [A08](https://github.com/stokaro/arcforge/blob/6ef218692b7fbdc76ba3c79b0839641ad0313cf7/docs/design/macos-workspace/A.md#a08 "Unlock encrypted names") [A09](https://github.com/stokaro/arcforge/blob/6ef218692b7fbdc76ba3c79b0839641ad0313cf7/docs/design/macos-workspace/A.md#a09 "Retry without remembering an invalid password") | Existing | Unlock and retry without storing a rejected attempt | [passwords](../../crates/ui-egui/src/tests/passwords.rs) | [native password input](../../screenshots/native-password-input/) |
| [A10](https://github.com/stokaro/arcforge/blob/6ef218692b7fbdc76ba3c79b0839641ad0313cf7/docs/design/macos-workspace/A.md#a10 "Locate a missing volume") | Existing | Retry with missing volumes | [open failure](../../crates/ui-egui/src/tests/open_failure.rs) | [volume sets](../../screenshots/volume-sets/) |
| [A11](https://github.com/stokaro/arcforge/blob/6ef218692b7fbdc76ba3c79b0839641ad0313cf7/docs/design/macos-workspace/A.md#a11 "Incomplete ZIP download") | Existing | Distinguish an incomplete directory | [open failure](../../crates/ui-egui/src/tests/open_failure.rs) | [zip open failure](../../screenshots/zip-open-failure/) |
| [A12](https://github.com/stokaro/arcforge/blob/6ef218692b7fbdc76ba3c79b0839641ad0313cf7/docs/design/macos-workspace/A.md#a12 "Choose an interpretation") | Existing | Explicit interpretation | [open choice](../../crates/ui-egui/src/tests/open_choice.rs) | [open as](../../screenshots/open-as/) |
| [A13](https://github.com/stokaro/arcforge/blob/6ef218692b7fbdc76ba3c79b0839641ad0313cf7/docs/design/macos-workspace/A.md#a13 "Resolve a dependent image") | Existing | Locate a dependency | [open failure](../../crates/ui-egui/src/tests/open_failure.rs) | [missing base wim](../../screenshots/missing-base-wim/) |
| [A14](https://github.com/stokaro/arcforge/blob/6ef218692b7fbdc76ba3c79b0839641ad0313cf7/docs/design/macos-workspace/A.md#a14 "Locate a moved recent archive") | Review | Review missing recents with two equal basenames | [system open](../../crates/ui-egui/src/tests/system_open.rs) | [archive file relocation](../../screenshots/archive-file-relocation/) |
| [A15](https://github.com/stokaro/arcforge/blob/6ef218692b7fbdc76ba3c79b0839641ad0313cf7/docs/design/macos-workspace/A.md#a15 "Unsupported content") | Existing | An unsupported input must not replace the current document | [open failure](../../crates/ui-egui/src/tests/open_failure.rs) | [zip open failure](../../screenshots/zip-open-failure/) |
| [A16](https://github.com/stokaro/arcforge/blob/6ef218692b7fbdc76ba3c79b0839641ad0313cf7/docs/design/macos-workspace/A.md#a16 "Request access to related files") | Package | A scoped grant or refusal belongs to one open request | [file access](../../crates/ui-egui/src/tests/file_access.rs) | [mac app store access](../../screenshots/mac-app-store-access/) |
| [A17](https://github.com/stokaro/arcforge/blob/6ef218692b7fbdc76ba3c79b0839641ad0313cf7/docs/design/macos-workspace/A.md#a17 "Recovered entries in a read-only listing") | Review | Check read-only recovery against the partial input | [open failure](../../crates/ui-egui/src/tests/open_failure.rs) | [zip open failure](../../screenshots/zip-open-failure/) |
| [A18](https://github.com/stokaro/arcforge/blob/6ef218692b7fbdc76ba3c79b0839641ad0313cf7/docs/design/macos-workspace/A.md#a18 "Open by path") | Existing | Typed paths and previous document | [system open](../../crates/ui-egui/src/tests/system_open.rs) | [macos open by path](../../screenshots/macos-open-by-path/) |
| [A19](https://github.com/stokaro/arcforge/blob/6ef218692b7fbdc76ba3c79b0839641ad0313cf7/docs/design/macos-workspace/A.md#a19 "Many open documents") | Review | Track the high-window limit separately in #1167 | [check macos open documents](../../scripts/check_macos_open_documents.py) | [archive document windows](../../screenshots/archive-document-windows/) |
| [A20](https://github.com/stokaro/arcforge/blob/6ef218692b7fbdc76ba3c79b0839641ad0313cf7/docs/design/macos-workspace/A.md#a20 "Recent archives with matching names") | Review | Distinguish both parents in Recents and Window | [system open](../../crates/ui-egui/src/tests/system_open.rs) | [archive document windows](../../screenshots/archive-document-windows/) |

## B · Browse, search and select

| States | At baseline | What to check | Related checks | Earlier evidence |
| --- | --- | --- | --- | --- |
| [B01](https://github.com/stokaro/arcforge/blob/6ef218692b7fbdc76ba3c79b0839641ad0313cf7/docs/design/macos-workspace/B.md#b01 "Archive overview") | Existing | No implicit selection on open | [layout](../../crates/ui-egui/src/tests/layout.rs) | [compact inspector overview](../../screenshots/compact-inspector-overview/) |
| [B02](https://github.com/stokaro/arcforge/blob/6ef218692b7fbdc76ba3c79b0839641ad0313cf7/docs/design/macos-workspace/B.md#b02 "Outline and image overview") | Missing | Add the selection count and size next to the path | [layout](../../crates/ui-egui/src/tests/layout.rs) | [archive path bar](../../screenshots/archive-path-bar/) |
| [B03](https://github.com/stokaro/arcforge/blob/6ef218692b7fbdc76ba3c79b0839641ad0313cf7/docs/design/macos-workspace/B.md#b03 "View menu") [B04](https://github.com/stokaro/arcforge/blob/6ef218692b7fbdc76ba3c79b0839641ad0313cf7/docs/design/macos-workspace/B.md#b04 "List with complete paths") | Review | Compare truncation against the full accessible path | [views](../../crates/ui-egui/src/tests/views.rs) | [archive views](../../screenshots/archive-views/) |
| [B05](https://github.com/stokaro/arcforge/blob/6ef218692b7fbdc76ba3c79b0839641ad0313cf7/docs/design/macos-workspace/B.md#b05 "Columns") | Missing | Keep the child selected after disclosure in Outline | [views](../../crates/ui-egui/src/tests/views.rs) | [archive views](../../screenshots/archive-views/) |
| [B06](https://github.com/stokaro/arcforge/blob/6ef218692b7fbdc76ba3c79b0839641ad0313cf7/docs/design/macos-workspace/B.md#b06 "Icons and thumbnails") [B07](https://github.com/stokaro/arcforge/blob/6ef218692b7fbdc76ba3c79b0839641ad0313cf7/docs/design/macos-workspace/B.md#b07 "Flat List") | Review | Track the same physical member through Icons and Flat List | [views](../../crates/ui-egui/src/tests/views.rs) | [archive views](../../screenshots/archive-views/) |
| [B08](https://github.com/stokaro/arcforge/blob/6ef218692b7fbdc76ba3c79b0839641ad0313cf7/docs/design/macos-workspace/B.md#b08 "Column settings") | Existing | Keep Name and retain custom widths | [check macos keyboard workflow](../../scripts/check_macos_keyboard_workflow.swift) | [archive column settings](../../screenshots/archive-column-settings/) |
| [B09](https://github.com/stokaro/arcforge/blob/6ef218692b7fbdc76ba3c79b0839641ad0313cf7/docs/design/macos-workspace/B.md#b09 "Collapse and clear hidden selection") | Existing | Clear only hidden selections | [keyboard](../../crates/ui-egui/src/tests/keyboard.rs) | [archive selection variants](../../screenshots/archive-selection-variants/) |
| [B10](https://github.com/stokaro/arcforge/blob/6ef218692b7fbdc76ba3c79b0839641ad0313cf7/docs/design/macos-workspace/B.md#b10 "Find inside the archive") [B11](https://github.com/stokaro/arcforge/blob/6ef218692b7fbdc76ba3c79b0839641ad0313cf7/docs/design/macos-workspace/B.md#b11 "No matches") | Existing | Archive query and empty results | [keyboard](../../crates/ui-egui/src/tests/keyboard.rs) | [close archive search](../../screenshots/close-archive-search/) |
| [B12](https://github.com/stokaro/arcforge/blob/6ef218692b7fbdc76ba3c79b0839641ad0313cf7/docs/design/macos-workspace/B.md#b12 "Search in Files") [B13](https://github.com/stokaro/arcforge/blob/6ef218692b7fbdc76ba3c79b0839641ad0313cf7/docs/design/macos-workspace/B.md#b13 "Folder actions in Favorites") [B14](https://github.com/stokaro/arcforge/blob/6ef218692b7fbdc76ba3c79b0839641ad0313cf7/docs/design/macos-workspace/B.md#b14 "An open archive in the sidebar") | Existing | Separate Files search and sidebar commands | [keyboard](../../crates/ui-egui/src/tests/keyboard.rs) | [files search](../../screenshots/files-search/) |
| [B15](https://github.com/stokaro/arcforge/blob/6ef218692b7fbdc76ba3c79b0839641ad0313cf7/docs/design/macos-workspace/B.md#b15 "Menu command search") | Existing | Help searches the native menu | [help](../../crates/ui-egui/src/tests/help.rs) | [desktop help](../../screenshots/desktop-help/) |
| [B16](https://github.com/stokaro/arcforge/blob/6ef218692b7fbdc76ba3c79b0839641ad0313cf7/docs/design/macos-workspace/B.md#b16 "Command scope on a single row") [B17](https://github.com/stokaro/arcforge/blob/6ef218692b7fbdc76ba3c79b0839641ad0313cf7/docs/design/macos-workspace/B.md#b17 "A context menu for three files") | Existing | Preserve the scope of a selected range | [context menus](../../crates/ui-egui/src/tests/context_menus.rs) | [archive context menu](../../screenshots/archive-context-menu/) |
| [B18](https://github.com/stokaro/arcforge/blob/6ef218692b7fbdc76ba3c79b0839641ad0313cf7/docs/design/macos-workspace/B.md#b18 "Select by Filter") | Existing | Preview a selection before applying | [filters](../../crates/ui-egui/src/tests/filters.rs) | [filters presets](../../screenshots/filters-presets/) |
| [B19](https://github.com/stokaro/arcforge/blob/6ef218692b7fbdc76ba3c79b0839641ad0313cf7/docs/design/macos-workspace/B.md#b19 "Sort without changing identity") | Existing | Display order does not change record identity | [views](../../crates/ui-egui/src/tests/views.rs) | [archive views](../../screenshots/archive-views/) |
| [B20](https://github.com/stokaro/arcforge/blob/6ef218692b7fbdc76ba3c79b0839641ad0313cf7/docs/design/macos-workspace/B.md#b20 "Inspector commands") | Review | Verify keyboard access at compact widths | [keyboard](../../crates/ui-egui/src/tests/keyboard.rs) | [macos inspector preview](../../screenshots/macos-inspector-preview/) |
| [B21](https://github.com/stokaro/arcforge/blob/6ef218692b7fbdc76ba3c79b0839641ad0313cf7/docs/design/macos-workspace/B.md#b21 "Context on blank space") | Existing | Use folder context on blank space | [context menus](../../crates/ui-egui/src/tests/context_menus.rs) | [archive context menu](../../screenshots/archive-context-menu/) |
| [B22](https://github.com/stokaro/arcforge/blob/6ef218692b7fbdc76ba3c79b0839641ad0313cf7/docs/design/macos-workspace/B.md#b22 "Icons and Text") [B23](https://github.com/stokaro/arcforge/blob/6ef218692b7fbdc76ba3c79b0839641ad0313cf7/docs/design/macos-workspace/B.md#b23 "Text Only") | Review | Review toolbar styles with overflow | [check macos toolbar overflow](../../scripts/check_macos_toolbar_overflow.swift) | [toolbar settings](../../screenshots/toolbar-settings/) |
| [B24](https://github.com/stokaro/arcforge/blob/6ef218692b7fbdc76ba3c79b0839641ad0313cf7/docs/design/macos-workspace/B.md#b24 "Navigate by path and history") | Existing | Back and Forward cross archive levels | [nested archives](../../crates/ui-egui/src/tests/nested_archives.rs) | [archive path bar](../../screenshots/archive-path-bar/) |
| [B25](https://github.com/stokaro/arcforge/blob/6ef218692b7fbdc76ba3c79b0839641ad0313cf7/docs/design/macos-workspace/B.md#b25 "A selected search result") | Existing | Revealing a match keeps the query | [keyboard](../../crates/ui-egui/src/tests/keyboard.rs) | [archive selection variants](../../screenshots/archive-selection-variants/) |
| [B26](https://github.com/stokaro/arcforge/blob/6ef218692b7fbdc76ba3c79b0839641ad0313cf7/docs/design/macos-workspace/B.md#b26 "Large list icons") | Review | Inspect text baselines with large icons | [layout](../../crates/ui-egui/src/tests/layout.rs) | [archive list icon size](../../screenshots/archive-list-icon-size/) |

## C · Inspector, Quick Look and external viewers

| States | At baseline | What to check | Related checks | Earlier evidence |
| --- | --- | --- | --- | --- |
| [C01](https://github.com/stokaro/arcforge/blob/6ef218692b7fbdc76ba3c79b0839641ad0313cf7/docs/design/macos-workspace/C.md#c01 "Information and recorded properties") [C02](https://github.com/stokaro/arcforge/blob/6ef218692b7fbdc76ba3c79b0839641ad0313cf7/docs/design/macos-workspace/C.md#c02 "Hash the saved member") [C03](https://github.com/stokaro/arcforge/blob/6ef218692b7fbdc76ba3c79b0839641ad0313cf7/docs/design/macos-workspace/C.md#c03 "Copy the complete digest") | Existing | Separate recorded and computed values | [check macos keyboard workflow](../../scripts/check_macos_keyboard_workflow.swift) | [inspector checksums](../../screenshots/inspector-checksums/) |
| [C04](https://github.com/stokaro/arcforge/blob/6ef218692b7fbdc76ba3c79b0839641ad0313cf7/docs/design/macos-workspace/C.md#c04 "Hex in the Inspector") [C05](https://github.com/stokaro/arcforge/blob/6ef218692b7fbdc76ba3c79b0839641ad0313cf7/docs/design/macos-workspace/C.md#c05 "Read UTF-8 text") | Existing | Original bytes and UTF-8 views | [replay](../../scripts/check_macos_keyboard_workflow.swift) and [clipboard tests](../../crates/ui-egui/src/tests/help.rs) | [bytes and text](../../screenshots/macos-workspace/README.md#c04-and-c05-on-macos-27) |
| [C06](https://github.com/stokaro/arcforge/blob/6ef218692b7fbdc76ba3c79b0839641ad0313cf7/docs/design/macos-workspace/C.md#c06 "PDF in Overview") [C07](https://github.com/stokaro/arcforge/blob/6ef218692b7fbdc76ba3c79b0839641ad0313cf7/docs/design/macos-workspace/C.md#c07 "Read a rendered document") | Existing | PDF pages, inert Markdown and readable source | [reader](../../scripts/check_macos_keyboard_workflow.swift) and [pixels](../../scripts/check_macos_workspace_pixels.swift) | [Mac captures](../../screenshots/macos-workspace/README.md#c06-c07-c15-and-c27-on-macos-27) |
| [C08](https://github.com/stokaro/arcforge/blob/6ef218692b7fbdc76ba3c79b0839641ad0313cf7/docs/design/macos-workspace/C.md#c08 "Ask before reading a large entry") [C09](https://github.com/stokaro/arcforge/blob/6ef218692b7fbdc76ba3c79b0839641ad0313cf7/docs/design/macos-workspace/C.md#c09 "Complete read with cancellation") | Existing | Full read, Stop, focus and retry | [replay](../../scripts/check_macos_keyboard_workflow.swift) | [Mac captures](../../screenshots/macos-workspace/README.md#c08-c09-and-c12-to-c14-on-macos-27) |
| [C10](https://github.com/stokaro/arcforge/blob/6ef218692b7fbdc76ba3c79b0839641ad0313cf7/docs/design/macos-workspace/C.md#c10 "Quick Look for an image") [C11](https://github.com/stokaro/arcforge/blob/6ef218692b7fbdc76ba3c79b0839641ad0313cf7/docs/design/macos-workspace/C.md#c11 "Image browsing in full screen") | Review | Review icon origin and return focus | [check macos quicklook lifecycle](../../scripts/check_macos_quicklook_lifecycle.py) | [fullscreen image browsing](../../screenshots/fullscreen-image-browsing/) |
| [C12](https://github.com/stokaro/arcforge/blob/6ef218692b7fbdc76ba3c79b0839641ad0313cf7/docs/design/macos-workspace/C.md#c12 "Offer a paged read") [C13](https://github.com/stokaro/arcforge/blob/6ef218692b7fbdc76ba3c79b0839641ad0313cf7/docs/design/macos-workspace/C.md#c13 "Navigate a byte range") [C14](https://github.com/stokaro/arcforge/blob/6ef218692b7fbdc76ba3c79b0839641ad0313cf7/docs/design/macos-workspace/C.md#c14 "Prepare a compressed entry") | Existing | Ranges, verification, Stop and prepared-file cleanup | [replay](../../scripts/check_macos_keyboard_workflow.swift) and [PDF ranges](../../scripts/probe_macos_pdf_ranges.swift) | [Mac captures](../../screenshots/macos-workspace/README.md#c08-c09-and-c12-to-c14-on-macos-27) |
| [C15](https://github.com/stokaro/arcforge/blob/6ef218692b7fbdc76ba3c79b0839641ad0313cf7/docs/design/macos-workspace/C.md#c15 "A partial image") | Existing | Partial image and verified bytes | [damaged images](../../crates/ui-egui/src/tests/damaged_images.rs) and [pixels](../../scripts/check_macos_workspace_pixels.swift) | [Mac captures](../../screenshots/macos-workspace/README.md#c06-c07-c15-and-c27-on-macos-27) |
| [C16](https://github.com/stokaro/arcforge/blob/6ef218692b7fbdc76ba3c79b0839641ad0313cf7/docs/design/macos-workspace/C.md#c16 "Reject a stale preview") | Existing | Reject a stale result | [tests](../../crates/ui-egui/src/tests.rs) | [preview integrity](../../screenshots/preview-integrity/) |
| [C17](https://github.com/stokaro/arcforge/blob/6ef218692b7fbdc76ba3c79b0839641ad0313cf7/docs/design/macos-workspace/C.md#c17 "Launch Services and Open With") [C18](https://github.com/stokaro/arcforge/blob/6ef218692b7fbdc76ba3c79b0839641ad0313cf7/docs/design/macos-workspace/C.md#c18 "Confirm an external decrypted copy") | Existing | Select the viewer and confirm a protected copy | [editor tests](../../crates/ui-egui/src/tests/temporary_copies.rs) | [Open With](../../screenshots/macos-workspace/README.md#c17-and-c20-on-macos-27) and [approval](../../screenshots/macos-workspace/README.md#c18-on-macos-27) |
| [C19](https://github.com/stokaro/arcforge/blob/6ef218692b7fbdc76ba3c79b0839641ad0313cf7/docs/design/macos-workspace/C.md#c19 "See original name evidence") | Existing | Inspect the saved path and bytes, then cancel both reviews | [keyboard workflow](../../scripts/check_macos_keyboard_workflow.swift) | [Information and encoding](../../screenshots/macos-workspace/README.md#c19-on-macos-27) |
| [C20](https://github.com/stokaro/arcforge/blob/6ef218692b7fbdc76ba3c79b0839641ad0313cf7/docs/design/macos-workspace/C.md#c20 "Folder totals and scope") | Existing | Compare overlapping folders with the selection total and physical output list | [keyboard workflow](../../scripts/check_macos_keyboard_workflow.swift) | [folder and child](../../screenshots/macos-workspace/README.md#c17-and-c20-on-macos-27) |
| [C21](https://github.com/stokaro/arcforge/blob/6ef218692b7fbdc76ba3c79b0839641ad0313cf7/docs/design/macos-workspace/C.md#c21 "Embedded Quick Look for a PDF") [C22](https://github.com/stokaro/arcforge/blob/6ef218692b7fbdc76ba3c79b0839641ad0313cf7/docs/design/macos-workspace/C.md#c22 "Switch to the built-in PDF viewer") | Existing | System and built-in PDF views | [probe macos embedded pdf](../../scripts/probe_macos_embedded_pdf.swift) | [macos embedded pdf](../../screenshots/macos-embedded-pdf/) |
| [C23](https://github.com/stokaro/arcforge/blob/6ef218692b7fbdc76ba3c79b0839641ad0313cf7/docs/design/macos-workspace/C.md#c23 "Formatted rich text") | Existing | Rich text with original bytes available | [preview formatted](../../crates/ui-egui/src/preview_formatted.rs) | [formatted preview](../../screenshots/formatted-preview/) |
| [C24](https://github.com/stokaro/arcforge/blob/6ef218692b7fbdc76ba3c79b0839641ad0313cf7/docs/design/macos-workspace/C.md#c24 "A PDF beyond the normal preview limit") [C25](https://github.com/stokaro/arcforge/blob/6ef218692b7fbdc76ba3c79b0839641ad0313cf7/docs/design/macos-workspace/C.md#c25 "Prepare the original for Quick Look") [C26](https://github.com/stokaro/arcforge/blob/6ef218692b7fbdc76ba3c79b0839641ad0313cf7/docs/design/macos-workspace/C.md#c26 "Return to a prepared PDF") | Existing | Prepare once and return to the previous byte page | [probe macos pdf ranges](../../scripts/probe_macos_pdf_ranges.swift) | [macos large pdf quick look](../../screenshots/macos-large-pdf-quick-look/) |
| [C27](https://github.com/stokaro/arcforge/blob/6ef218692b7fbdc76ba3c79b0839641ad0313cf7/docs/design/macos-workspace/C.md#c27 "Verified content with no renderer") | Existing | Verified bytes without a visual renderer | [Mac preview](../../crates/ui-egui/src/tests/macos_preview.rs) and [RAR](../../crates/core/src/archive/rar/damaged_preview_tests.rs) | [Mac captures](../../screenshots/macos-workspace/README.md#c06-c07-c15-and-c27-on-macos-27) |
| [C28](https://github.com/stokaro/arcforge/blob/6ef218692b7fbdc76ba3c79b0839641ad0313cf7/docs/design/macos-workspace/C.md#c28 "An external open with related files") | Deferred | Companion files remain excluded by #885 | [open with](../../crates/ui-egui/src/tests/open_with.rs) | [temporary copies](../../screenshots/temporary-copies/) |
| [C29](https://github.com/stokaro/arcforge/blob/6ef218692b7fbdc76ba3c79b0839641ad0313cf7/docs/design/macos-workspace/C.md#c29 "Keyboard access to the preview button") | Existing | Tab to Preview, press Return and return with Escape | [keyboard workflow](../../scripts/check_macos_keyboard_workflow.swift) | [button and image](../../screenshots/macos-workspace/README.md#c29-on-macos-27) |

## D · Plan extraction

| States | At baseline | What to check | Related checks | Earlier evidence |
| --- | --- | --- | --- | --- |
| [D01](https://github.com/stokaro/arcforge/blob/6ef218692b7fbdc76ba3c79b0839641ad0313cf7/docs/design/macos-workspace/D.md#d01 "Choose an extraction scope") [D02](https://github.com/stokaro/arcforge/blob/6ef218692b7fbdc76ba3c79b0839641ad0313cf7/docs/design/macos-workspace/D.md#d02 "Choose a folder in the system panel") [D03](https://github.com/stokaro/arcforge/blob/6ef218692b7fbdc76ba3c79b0839641ad0313cf7/docs/design/macos-workspace/D.md#d03 "Review before writing") [D04](https://github.com/stokaro/arcforge/blob/6ef218692b7fbdc76ba3c79b0839641ad0313cf7/docs/design/macos-workspace/D.md#d04 "Expand extraction options") [D05](https://github.com/stokaro/arcforge/blob/6ef218692b7fbdc76ba3c79b0839641ad0313cf7/docs/design/macos-workspace/D.md#d05 "Correct a wrapper name") | Existing | One draft and one destination across both forms | [extraction sheet](../../crates/ui-egui/src/tests/extraction_sheet.rs) | [p1 desktop](../../screenshots/p1-desktop/) |
| [D06](https://github.com/stokaro/arcforge/blob/6ef218692b7fbdc76ba3c79b0839641ad0313cf7/docs/design/macos-workspace/D.md#d06 "Preview all resolved paths") [D07](https://github.com/stokaro/arcforge/blob/6ef218692b7fbdc76ba3c79b0839641ad0313cf7/docs/design/macos-workspace/D.md#d07 "Decide each conflict") [D08](https://github.com/stokaro/arcforge/blob/6ef218692b7fbdc76ba3c79b0839641ad0313cf7/docs/design/macos-workspace/D.md#d08 "Check each final action") [D09](https://github.com/stokaro/arcforge/blob/6ef218692b7fbdc76ba3c79b0839641ad0313cf7/docs/design/macos-workspace/D.md#d09 "Handle a new collision") [D10](https://github.com/stokaro/arcforge/blob/6ef218692b7fbdc76ba3c79b0839641ad0313cf7/docs/design/macos-workspace/D.md#d10 "Distinguish repeated names on a Mac") | Review | Recheck a late directory and retain two independent choices | [extraction sheet](../../crates/ui-egui/src/tests/extraction_sheet.rs) | [zip extract into](../../screenshots/zip-extract-into/) |
| [D11](https://github.com/stokaro/arcforge/blob/6ef218692b7fbdc76ba3c79b0839641ad0313cf7/docs/design/macos-workspace/D.md#d11 "Do not broaden an empty selection") [D12](https://github.com/stokaro/arcforge/blob/6ef218692b7fbdc76ba3c79b0839641ad0313cf7/docs/design/macos-workspace/D.md#d12 "Start from a preset") [D13](https://github.com/stokaro/arcforge/blob/6ef218692b7fbdc76ba3c79b0839641ad0313cf7/docs/design/macos-workspace/D.md#d13 "Extract an empty folder") | Existing | Distinguish empty input from an empty folder | [extraction sheet](../../crates/ui-egui/src/tests/extraction_sheet.rs) | [extraction new names](../../screenshots/extraction-new-names/) |
| [D14](https://github.com/stokaro/arcforge/blob/6ef218692b7fbdc76ba3c79b0839641ad0313cf7/docs/design/macos-workspace/D.md#d14 "Calculate a large plan") | Review | Review cancellation on large plans | [extraction sheet](../../crates/ui-egui/src/tests/extraction_sheet.rs) | [queued operations](../../screenshots/queued-operations/) |
| [D15](https://github.com/stokaro/arcforge/blob/6ef218692b7fbdc76ba3c79b0839641ad0313cf7/docs/design/macos-workspace/D.md#d15 "Apply a filter once") | Existing | Avoid applying a preset filter twice | [filters](../../crates/ui-egui/src/tests/filters.rs) | [filters presets](../../screenshots/filters-presets/) |
| [D16](https://github.com/stokaro/arcforge/blob/6ef218692b7fbdc76ba3c79b0839641ad0313cf7/docs/design/macos-workspace/D.md#d16 "Review times and permissions") [D17](https://github.com/stokaro/arcforge/blob/6ef218692b7fbdc76ba3c79b0839641ad0313cf7/docs/design/macos-workspace/D.md#d17 "Pass on the download mark") [D18](https://github.com/stokaro/arcforge/blob/6ef218692b7fbdc76ba3c79b0839641ad0313cf7/docs/design/macos-workspace/D.md#d18 "Apply verified AppleDouble metadata") | Existing | Review effective metadata and provenance | [mac metadata](../../crates/ui-egui/src/tests/extraction_sheet/mac_metadata.rs) | [extraction metadata](../../screenshots/extraction-metadata/) |
| [D19](https://github.com/stokaro/arcforge/blob/6ef218692b7fbdc76ba3c79b0839641ad0313cf7/docs/design/macos-workspace/D.md#d19 "Choose what happens afterward") | Existing | Scope follow-up actions to the right job | [post actions](../../crates/ui-egui/src/tests/post_actions.rs) | [settings and activity](../../screenshots/settings-and-activity/) |
| [D20](https://github.com/stokaro/arcforge/blob/6ef218692b7fbdc76ba3c79b0839641ad0313cf7/docs/design/macos-workspace/D.md#d20 "Return to a compact draft") [D21](https://github.com/stokaro/arcforge/blob/6ef218692b7fbdc76ba3c79b0839641ad0313cf7/docs/design/macos-workspace/D.md#d21 "Protect the source itself") | Existing | Keep advanced choices and protect the source | [extraction sheet](../../crates/ui-egui/src/tests/extraction_sheet.rs) | [p1 desktop](../../screenshots/p1-desktop/) |
| [D22](https://github.com/stokaro/arcforge/blob/6ef218692b7fbdc76ba3c79b0839641ad0313cf7/docs/design/macos-workspace/D.md#d22 "Warn when a volume cannot retain the mark") | Package | Exercise a destination without metadata support | [share replay](../../scripts/check_macos_unmarked_share.sh) | [Samba share](../../screenshots/macos-workspace/README.md#d22-on-macos-27) |
| [D23](https://github.com/stokaro/arcforge/blob/6ef218692b7fbdc76ba3c79b0839641ad0313cf7/docs/design/macos-workspace/D.md#d23 "Choose an existing-file rule") [D24](https://github.com/stokaro/arcforge/blob/6ef218692b7fbdc76ba3c79b0839641ad0313cf7/docs/design/macos-workspace/D.md#d24 "Choose the rule for flattened output") [D25](https://github.com/stokaro/arcforge/blob/6ef218692b7fbdc76ba3c79b0839641ad0313cf7/docs/design/macos-workspace/D.md#d25 "Use the Extract toolbar menu") [D26](https://github.com/stokaro/arcforge/blob/6ef218692b7fbdc76ba3c79b0839641ad0313cf7/docs/design/macos-workspace/D.md#d26 "Confirm a preset’s initial scope") | Existing | Collision defaults and initial preset scope | [extraction sheet](../../crates/ui-egui/src/tests/extraction_sheet.rs) | [zip extract into](../../screenshots/zip-extract-into/) |
| [D27](https://github.com/stokaro/arcforge/blob/6ef218692b7fbdc76ba3c79b0839641ad0313cf7/docs/design/macos-workspace/D.md#d27 "Inspect the effective output limits") [D28](https://github.com/stokaro/arcforge/blob/6ef218692b7fbdc76ba3c79b0839641ad0313cf7/docs/design/macos-workspace/D.md#d28 "Choose whether to restore metadata") | Existing | Check output budgets and metadata review | [mac metadata](../../crates/ui-egui/src/tests/extraction_sheet/mac_metadata.rs) | [operation limits](../../screenshots/operation-limits/) |

## E · Activity, cancellation and results

For E04, [the Mac Activity tests](../../crates/ui-egui/src/tests/extraction_sheet/macos_passwords.rs)
hold the worker replies and use an in-memory Keychain. Run
`cargo test --locked -p arcforge-ui-egui --lib -- macos_activity_ a_background_7z_extraction a_background_extraction_that_needs_its_password`.
The original encrypted 7z must keep its job ID while a second ZIP is
active. Review tries the saved password once. After a refusal, Cancel
leaves the job waiting. A second wrong password with Remember checked
cannot overwrite the item. Correcting it with and without consent must
produce the same file and different store histories. Stop after the
worker finishes but before delivery must prevent both writing and saving.
Changing the original path to point at the other ZIP must leave both
accounts untouched. The unavailable-store test includes empty input
and a wrong answer. Neither may restore the Remember choice. These tests
exercise the real archive reader and the question sent to the native
presenter. The [stale password tests](../../crates/ui-egui/src/tests/extraction_sheet/stale_passwords.rs)
start with a password that 7z accepted on trust. Neither the background job
nor the sheet may write before the right one arrives. Stop must not open a
question, and a late refusal must not drop a password proved since. The
[Keychain replay](#disposable-keychain-replay) runs the background case in
the application.

| States | At baseline | What to check | Related checks | Earlier evidence |
| --- | --- | --- | --- | --- |
| [E01](https://github.com/stokaro/arcforge/blob/6ef218692b7fbdc76ba3c79b0839641ad0313cf7/docs/design/macos-workspace/E.md#e01 "Track foreground progress") [E02](https://github.com/stokaro/arcforge/blob/6ef218692b7fbdc76ba3c79b0839641ad0313cf7/docs/design/macos-workspace/E.md#e02 "Browse while extraction continues") [E03](https://github.com/stokaro/arcforge/blob/6ef218692b7fbdc76ba3c79b0839641ad0313cf7/docs/design/macos-workspace/E.md#e03 "Manage running and waiting jobs") | Review | Verify the Activity owner after document switching | [activity](../../crates/ui-egui/src/tests/activity.rs) | [queued operations](../../screenshots/queued-operations/) |
| [E04](https://github.com/stokaro/arcforge/blob/6ef218692b7fbdc76ba3c79b0839641ad0313cf7/docs/design/macos-workspace/E.md#e04 "Retry a Keychain password") | Package | Distinguish a locked Keychain from rejected credentials | [Activity retry](../../crates/ui-egui/src/tests/extraction_sheet/macos_passwords.rs) | [native password input](../../screenshots/native-password-input/) |
| [E05](https://github.com/stokaro/arcforge/blob/6ef218692b7fbdc76ba3c79b0839641ad0313cf7/docs/design/macos-workspace/E.md#e05 "Return to a question for a different archive") | Existing | Resume the right background decision | [extraction sheet](../../crates/ui-egui/src/tests/extraction_sheet.rs) | [queued operations](../../screenshots/queued-operations/) |
| [E06](https://github.com/stokaro/arcforge/blob/6ef218692b7fbdc76ba3c79b0839641ad0313cf7/docs/design/macos-workspace/E.md#e06 "Request a stop") [E07](https://github.com/stokaro/arcforge/blob/6ef218692b7fbdc76ba3c79b0839641ad0313cf7/docs/design/macos-workspace/E.md#e07 "Inspect retained output") [E08](https://github.com/stokaro/arcforge/blob/6ef218692b7fbdc76ba3c79b0839641ad0313cf7/docs/design/macos-workspace/E.md#e08 "Inspect the completed result") [E09](https://github.com/stokaro/arcforge/blob/6ef218692b7fbdc76ba3c79b0839641ad0313cf7/docs/design/macos-workspace/E.md#e09 "Describe incomplete results honestly") | Existing | Report completed and retained files at Stop | [extraction sheet](../../crates/ui-egui/src/tests/extraction_sheet.rs) | [late extraction cancellation](../../screenshots/late-extraction-cancellation/) |
| [E10](https://github.com/stokaro/arcforge/blob/6ef218692b7fbdc76ba3c79b0839641ad0313cf7/docs/design/macos-workspace/E.md#e10 "Recover before the first write") [E11](https://github.com/stokaro/arcforge/blob/6ef218692b7fbdc76ba3c79b0839641ad0313cf7/docs/design/macos-workspace/E.md#e11 "Clear activity history") [E12](https://github.com/stokaro/arcforge/blob/6ef218692b7fbdc76ba3c79b0839641ad0313cf7/docs/design/macos-workspace/E.md#e12 "Show progress without a known total") | Existing | Restart, unknown totals and history | [activity](../../crates/ui-egui/src/tests/activity.rs) | [settings and activity](../../screenshots/settings-and-activity/) |
| [E13](https://github.com/stokaro/arcforge/blob/6ef218692b7fbdc76ba3c79b0839641ad0313cf7/docs/design/macos-workspace/E.md#e13 "Report the actual metadata result") | Existing | Report only applied metadata | [mac metadata](../../crates/ui-egui/src/tests/extraction_sheet/mac_metadata.rs) | [extraction metadata](../../screenshots/extraction-metadata/) |
| [E14](https://github.com/stokaro/arcforge/blob/6ef218692b7fbdc76ba3c79b0839641ad0313cf7/docs/design/macos-workspace/E.md#e14 "Handle a failed follow-up action") | Existing | Keep successful file output after a failed follow-up | [post actions](../../crates/ui-egui/src/tests/post_actions.rs) | [completion alerts](../../screenshots/completion-alerts/) |

## F · Create archives

| States | At baseline | What to check | Related checks | Earlier evidence |
| --- | --- | --- | --- | --- |
| [F01](https://github.com/stokaro/arcforge/blob/6ef218692b7fbdc76ba3c79b0839641ad0313cf7/docs/design/macos-workspace/F.md#f01 "Create from one page") [F02](https://github.com/stokaro/arcforge/blob/6ef218692b7fbdc76ba3c79b0839641ad0313cf7/docs/design/macos-workspace/F.md#f02 "Correct mismatched passwords") | Existing | Short creation and password corrections | [assistant](../../crates/platform-macos/tests/form_window/assistant.rs) | [p1 desktop](../../screenshots/p1-desktop/) |
| [F03](https://github.com/stokaro/arcforge/blob/6ef218692b7fbdc76ba3c79b0839641ad0313cf7/docs/design/macos-workspace/F.md#f03 "Choose inputs in the full assistant") [F04](https://github.com/stokaro/arcforge/blob/6ef218692b7fbdc76ba3c79b0839641ad0313cf7/docs/design/macos-workspace/F.md#f04 "Choose the purpose") [F05](https://github.com/stokaro/arcforge/blob/6ef218692b7fbdc76ba3c79b0839641ad0313cf7/docs/design/macos-workspace/F.md#f05 "Review compression settings") [F06](https://github.com/stokaro/arcforge/blob/6ef218692b7fbdc76ba3c79b0839641ad0313cf7/docs/design/macos-workspace/F.md#f06 "Protect file contents") [F07](https://github.com/stokaro/arcforge/blob/6ef218692b7fbdc76ba3c79b0839641ad0313cf7/docs/design/macos-workspace/F.md#f07 "Set a size for ZIP volumes") [F08](https://github.com/stokaro/arcforge/blob/6ef218692b7fbdc76ba3c79b0839641ad0313cf7/docs/design/macos-workspace/F.md#f08 "Review the destination and consequences") | Existing | Six steps retain inputs and effective choices | [assistant](../../crates/platform-macos/tests/form_window/assistant.rs) | [new archive assistant](../../screenshots/new-archive-assistant/) |
| [F09](https://github.com/stokaro/arcforge/blob/6ef218692b7fbdc76ba3c79b0839641ad0313cf7/docs/design/macos-workspace/F.md#f09 "Save settings without a password") [F10](https://github.com/stokaro/arcforge/blob/6ef218692b7fbdc76ba3c79b0839641ad0313cf7/docs/design/macos-workspace/F.md#f10 "Preserve advanced choices in one page") | Existing | Preset storage and switching forms | [presets](../../crates/ui-egui/src/tests/presets.rs) | [p1 desktop](../../screenshots/p1-desktop/) |
| [F11](https://github.com/stokaro/arcforge/blob/6ef218692b7fbdc76ba3c79b0839641ad0313cf7/docs/design/macos-workspace/F.md#f11 "Reserve names for the entire set") [F12](https://github.com/stokaro/arcforge/blob/6ef218692b7fbdc76ba3c79b0839641ad0313cf7/docs/design/macos-workspace/F.md#f12 "Write and verify before publication") [F13](https://github.com/stokaro/arcforge/blob/6ef218692b7fbdc76ba3c79b0839641ad0313cf7/docs/design/macos-workspace/F.md#f13 "Keep the completed set after Cancel") | Review | Check all names before publication and a late stop | [operations](../../crates/ui-egui/src/tests/operations.rs) | [volume sets](../../screenshots/volume-sets/) |
| [F14](https://github.com/stokaro/arcforge/blob/6ef218692b7fbdc76ba3c79b0839641ad0313cf7/docs/design/macos-workspace/F.md#f14 "Start without files") [F15](https://github.com/stokaro/arcforge/blob/6ef218692b7fbdc76ba3c79b0839641ad0313cf7/docs/design/macos-workspace/F.md#f15 "Expand inputs in the short form") [F16](https://github.com/stokaro/arcforge/blob/6ef218692b7fbdc76ba3c79b0839641ad0313cf7/docs/design/macos-workspace/F.md#f16 "Explain an unreadable input") | Existing | Recover from empty or inaccessible input | [add inputs](../../crates/ui-egui/src/tests/add_inputs.rs) | [p1 desktop](../../screenshots/p1-desktop/) |
| [F17](https://github.com/stokaro/arcforge/blob/6ef218692b7fbdc76ba3c79b0839641ad0313cf7/docs/design/macos-workspace/F.md#f17 "Offer the free creation workflow") | Package | Limit the free form to eligible options | [editions](../../crates/ui-egui/src/tests/editions.rs) | [free edition](../../screenshots/free-edition/) |
| [F18](https://github.com/stokaro/arcforge/blob/6ef218692b7fbdc76ba3c79b0839641ad0313cf7/docs/design/macos-workspace/F.md#f18 "Handle a format that cannot encrypt") [F19](https://github.com/stokaro/arcforge/blob/6ef218692b7fbdc76ba3c79b0839641ad0313cf7/docs/design/macos-workspace/F.md#f19 "Add recovery information to a RAR set") | Package | Writer-specific protection and recovery | [assistant](../../crates/platform-macos/tests/form_window/assistant.rs) | [writer settings](../../screenshots/writer-settings/) |
| [F20](https://github.com/stokaro/arcforge/blob/6ef218692b7fbdc76ba3c79b0839641ad0313cf7/docs/design/macos-workspace/F.md#f20 "Create one archive for each item") [F21](https://github.com/stokaro/arcforge/blob/6ef218692b7fbdc76ba3c79b0839641ad0313cf7/docs/design/macos-workspace/F.md#f21 "Resolve several taken names together") [F22](https://github.com/stokaro/arcforge/blob/6ef218692b7fbdc76ba3c79b0839641ad0313cf7/docs/design/macos-workspace/F.md#f22 "Open after the complete set is saved") [F23](https://github.com/stokaro/arcforge/blob/6ef218692b7fbdc76ba3c79b0839641ad0313cf7/docs/design/macos-workspace/F.md#f23 "Show the newly created archive") [F24](https://github.com/stokaro/arcforge/blob/6ef218692b7fbdc76ba3c79b0839641ad0313cf7/docs/design/macos-workspace/F.md#f24 "Finish a batch without replacing the document") | Review | Check batch results against the complete output set | [assistant](../../crates/platform-macos/tests/form_window/assistant.rs) | [preset naming](../../screenshots/preset-naming/) |

## G · Edit and save

| States | At baseline | What to check | Related checks | Earlier evidence |
| --- | --- | --- | --- | --- |
| [G01](https://github.com/stokaro/arcforge/blob/6ef218692b7fbdc76ba3c79b0839641ad0313cf7/docs/design/macos-workspace/G.md#g01 "Review files to add") [G02](https://github.com/stokaro/arcforge/blob/6ef218692b7fbdc76ba3c79b0839641ad0313cf7/docs/design/macos-workspace/G.md#g02 "Synchronize a folder") | Existing | One review and one undo | [add inputs](../../crates/ui-egui/src/tests/add_inputs.rs) | [native update from disk](../../screenshots/native-update-from-disk/) |
| [G03](https://github.com/stokaro/arcforge/blob/6ef218692b7fbdc76ba3c79b0839641ad0313cf7/docs/design/macos-workspace/G.md#g03 "Rename a member inline") | Existing | Inline stem selection and commit | [inline rename](../../crates/ui-egui/src/tests/inline_rename.rs) | [zip rename](../../screenshots/zip-rename/) |
| [G04](https://github.com/stokaro/arcforge/blob/6ef218692b7fbdc76ba3c79b0839641ad0313cf7/docs/design/macos-workspace/G.md#g04 "Review only staged rows") [G05](https://github.com/stokaro/arcforge/blob/6ef218692b7fbdc76ba3c79b0839641ad0313cf7/docs/design/macos-workspace/G.md#g05 "Undo the last rename") | Existing | Changed-only filter and Undo | [staged changes](../../crates/ui-egui/src/tests/staged_changes.rs) | [zip staged changes](../../screenshots/zip-staged-changes/) |
| [G06](https://github.com/stokaro/arcforge/blob/6ef218692b7fbdc76ba3c79b0839641ad0313cf7/docs/design/macos-workspace/G.md#g06 "Close an edited document") [G07](https://github.com/stokaro/arcforge/blob/6ef218692b7fbdc76ba3c79b0839641ad0313cf7/docs/design/macos-workspace/G.md#g07 "Source changed on disk") | Existing | Close and preserve a concurrent source change | [change warning](../../crates/ui-egui/src/tests/change_warning.rs) | [zip save review](../../screenshots/zip-save-review/) |
| [G08](https://github.com/stokaro/arcforge/blob/6ef218692b7fbdc76ba3c79b0839641ad0313cf7/docs/design/macos-workspace/G.md#g08 "Direct Mode confirmation") [G09](https://github.com/stokaro/arcforge/blob/6ef218692b7fbdc76ba3c79b0839641ad0313cf7/docs/design/macos-workspace/G.md#g09 "Interrupted Direct Mode save") | Existing | Direct save consent and interruption | [direct mode](../../crates/ui-egui/src/tests/direct_mode.rs) | [direct mode](../../screenshots/direct-mode/) |
| [G10](https://github.com/stokaro/arcforge/blob/6ef218692b7fbdc76ba3c79b0839641ad0313cf7/docs/design/macos-workspace/G.md#g10 "Accept a change from Preview") [G11](https://github.com/stokaro/arcforge/blob/6ef218692b7fbdc76ba3c79b0839641ad0313cf7/docs/design/macos-workspace/G.md#g11 "Keep an external edit separately") | Existing | Resolve an external revision | [temporary copies](../../crates/ui-egui/src/tests/temporary_copies.rs) | [external editor save back](../../screenshots/external-editor-save-back/) |
| [G12](https://github.com/stokaro/arcforge/blob/6ef218692b7fbdc76ba3c79b0839641ad0313cf7/docs/design/macos-workspace/G.md#g12 "Save a nested ZIP") [G13](https://github.com/stokaro/arcforge/blob/6ef218692b7fbdc76ba3c79b0839641ad0313cf7/docs/design/macos-workspace/G.md#g13 "Publish the outer archive separately") | Existing | Save from inner to outer archive | [nested archives](../../crates/ui-egui/src/tests/nested_archives.rs) | [nested zip save back](../../screenshots/nested-zip-save-back/) |
| [G14](https://github.com/stokaro/arcforge/blob/6ef218692b7fbdc76ba3c79b0839641ad0313cf7/docs/design/macos-workspace/G.md#g14 "Recover an interrupted editor session") | Existing | Recover a working copy | [temporary copies](../../crates/ui-egui/src/tests/temporary_copies.rs) | [temporary copies](../../screenshots/temporary-copies/) |
| [G15](https://github.com/stokaro/arcforge/blob/6ef218692b7fbdc76ba3c79b0839641ad0313cf7/docs/design/macos-workspace/G.md#g15 "Review a replacement before Save As") [G16](https://github.com/stokaro/arcforge/blob/6ef218692b7fbdc76ba3c79b0839641ad0313cf7/docs/design/macos-workspace/G.md#g16 "Revert to the last saved archive") [G17](https://github.com/stokaro/arcforge/blob/6ef218692b7fbdc76ba3c79b0839641ad0313cf7/docs/design/macos-workspace/G.md#g17 "Edit the archive comment") | Existing | Separate destination and staged metadata | [tests](../../crates/ui-egui/src/tests.rs) | [zip save transaction](../../screenshots/zip-save-transaction/) |
| [G18](https://github.com/stokaro/arcforge/blob/6ef218692b7fbdc76ba3c79b0839641ad0313cf7/docs/design/macos-workspace/G.md#g18 "Copy into the same folder") [G19](https://github.com/stokaro/arcforge/blob/6ef218692b7fbdc76ba3c79b0839641ad0313cf7/docs/design/macos-workspace/G.md#g19 "Delete and restore a member") [G20](https://github.com/stokaro/arcforge/blob/6ef218692b7fbdc76ba3c79b0839641ad0313cf7/docs/design/macos-workspace/G.md#g20 "Create and name a folder") | Existing | Copy and stage member operations | [copying](../../crates/ui-egui/src/tests/copying.rs) | [zip copy entries](../../screenshots/zip-copy-entries/) |
| [G21](https://github.com/stokaro/arcforge/blob/6ef218692b7fbdc76ba3c79b0839641ad0313cf7/docs/design/macos-workspace/G.md#g21 "Direct Mode after a successful write") | Existing | Keep the correct revision after publication | [direct mode](../../crates/ui-egui/src/tests/direct_mode.rs) | [direct mode](../../screenshots/direct-mode/) |
| [G22](https://github.com/stokaro/arcforge/blob/6ef218692b7fbdc76ba3c79b0839641ad0313cf7/docs/design/macos-workspace/G.md#g22 "Inspect a read-only child") | Existing | Respect a read-only child | [nested archives](../../crates/ui-egui/src/tests/nested_archives.rs) | [nested archives](../../screenshots/nested-archives/) |
| [G23](https://github.com/stokaro/arcforge/blob/6ef218692b7fbdc76ba3c79b0839641ad0313cf7/docs/design/macos-workspace/G.md#g23 "Move within the outline") | Existing | Move within an archive | [drag targets](../../crates/ui-egui/src/tests/drag_targets.rs) | [zip move entries](../../screenshots/zip-move-entries/) |
| [G24](https://github.com/stokaro/arcforge/blob/6ef218692b7fbdc76ba3c79b0839641ad0313cf7/docs/design/macos-workspace/G.md#g24 "Transfer between two windows") | Existing | Transfer across document owners | [check macos file transfer](../../scripts/check_macos_file_transfer.swift) | [file transfer](../../screenshots/file-transfer/) |
| [G25](https://github.com/stokaro/arcforge/blob/6ef218692b7fbdc76ba3c79b0839641ad0313cf7/docs/design/macos-workspace/G.md#g25 "Recover a duplicate name") | Existing | Return to the proposed name on conflict | [inline rename](../../crates/ui-egui/src/tests/inline_rename.rs) | [zip rename](../../screenshots/zip-rename/) |
| [G26](https://github.com/stokaro/arcforge/blob/6ef218692b7fbdc76ba3c79b0839641ad0313cf7/docs/design/macos-workspace/G.md#g26 "Resolve editor changes before closing") [G27](https://github.com/stokaro/arcforge/blob/6ef218692b7fbdc76ba3c79b0839641ad0313cf7/docs/design/macos-workspace/G.md#g27 "Opt in to confirmed editor saves") | Existing | Watch only after explicit approval | [temporary copies](../../crates/ui-egui/src/tests/temporary_copies.rs) | [external editor save back](../../screenshots/external-editor-save-back/) |
| [G28](https://github.com/stokaro/arcforge/blob/6ef218692b7fbdc76ba3c79b0839641ad0313cf7/docs/design/macos-workspace/G.md#g28 "Recover an unpublished verified archive") | Existing | Preserve a verified unpublished copy | [recovery](../../crates/ui-egui/src/tests/temporary_copies.rs) | [zip save transaction](../../screenshots/zip-save-transaction/) |

## H · Tools, format decisions and file operations

| States | At baseline | What to check | Related checks | Earlier evidence |
| --- | --- | --- | --- | --- |
| [H01](https://github.com/stokaro/arcforge/blob/6ef218692b7fbdc76ba3c79b0839641ad0313cf7/docs/design/macos-workspace/H.md#h01 "Complete a test on macOS") [H02](https://github.com/stokaro/arcforge/blob/6ef218692b7fbdc76ba3c79b0839641ad0313cf7/docs/design/macos-workspace/H.md#h02 "Report a damaged entry") | Existing | Whole-archive scope and damage | [testing](../../crates/ui-egui/src/tests/testing.rs) | [archive test](../../screenshots/archive-test/) |
| [H03](https://github.com/stokaro/arcforge/blob/6ef218692b7fbdc76ba3c79b0839641ad0313cf7/docs/design/macos-workspace/H.md#h03 "Repair a RAR copy") [H04](https://github.com/stokaro/arcforge/blob/6ef218692b7fbdc76ba3c79b0839641ad0313cf7/docs/design/macos-workspace/H.md#h04 "Rebuild missing RAR volumes") | Package | Only eligible sets expose recovery | [recovery](../../crates/ui-egui/src/tests/recovery.rs) | [rar recovery](../../screenshots/rar-recovery/) |
| [H05](https://github.com/stokaro/arcforge/blob/6ef218692b7fbdc76ba3c79b0839641ad0313cf7/docs/design/macos-workspace/H.md#h05 "Convert to a new format") | Existing | Explicit loss review | [operations](../../crates/ui-egui/src/tests/operations.rs) | [archive conversion](../../screenshots/archive-conversion/) |
| [H06](https://github.com/stokaro/arcforge/blob/6ef218692b7fbdc76ba3c79b0839641ad0313cf7/docs/design/macos-workspace/H.md#h06 "Review portable cleanup") | Existing | Preserve unrelated records | [apple double](../../crates/ui-egui/src/tests/apple_double.rs) | [portable cleanup replay](../../screenshots/portable-cleanup-replay/) |
| [H07](https://github.com/stokaro/arcforge/blob/6ef218692b7fbdc76ba3c79b0839641ad0313cf7/docs/design/macos-workspace/H.md#h07 "Read a legacy filename") [H08](https://github.com/stokaro/arcforge/blob/6ef218692b7fbdc76ba3c79b0839641ad0313cf7/docs/design/macos-workspace/H.md#h08 "Stage UTF-8 names and comments") | Existing | Separate reinterpretation from staged conversion | [tests](../../crates/ui-egui/src/tests.rs) | [macos filename review](../../screenshots/macos-filename-review/) |
| [H09](https://github.com/stokaro/arcforge/blob/6ef218692b7fbdc76ba3c79b0839641ad0313cf7/docs/design/macos-workspace/H.md#h09 "Set ZIP write limits") | Existing | Review ZIP writer budgets | [tests](../../crates/ui-egui/src/tests.rs) | [zip write limits](../../screenshots/zip-write-limits/) |
| [H10](https://github.com/stokaro/arcforge/blob/6ef218692b7fbdc76ba3c79b0839641ad0313cf7/docs/design/macos-workspace/H.md#h10 "Apply macOS metadata to files") | Existing | Check the selected metadata policy | [apple double](../../crates/ui-egui/src/tests/apple_double.rs) | [macos archive metadata](../../screenshots/macos-archive-metadata/) |
| [H11](https://github.com/stokaro/arcforge/blob/6ef218692b7fbdc76ba3c79b0839641ad0313cf7/docs/design/macos-workspace/H.md#h11 "Choose an encryption change") [H12](https://github.com/stokaro/arcforge/blob/6ef218692b7fbdc76ba3c79b0839641ad0313cf7/docs/design/macos-workspace/H.md#h12 "Set or change a ZIP password") [H13](https://github.com/stokaro/arcforge/blob/6ef218692b7fbdc76ba3c79b0839641ad0313cf7/docs/design/macos-workspace/H.md#h13 "Remove protection on save") | Existing | Stage and undo changes to protection | [archive passwords](../../crates/ui-egui/src/tests/archive_passwords.rs) | [protected folders](../../screenshots/protected-folders/) |
| [H14](https://github.com/stokaro/arcforge/blob/6ef218692b7fbdc76ba3c79b0839641ad0313cf7/docs/design/macos-workspace/H.md#h14 "Export a listing by scope") | Existing | Preserve listing scope and order | [tests](../../crates/ui-egui/src/tests.rs) | [archive views](../../screenshots/archive-views/) |
| [H15](https://github.com/stokaro/arcforge/blob/6ef218692b7fbdc76ba3c79b0839641ad0313cf7/docs/design/macos-workspace/H.md#h15 "Export mail as EML") | Existing | Export messages under free names | [message export](../../crates/ui-egui/src/tests/message_export.rs) | [message export](../../screenshots/message-export/) |
| [H16](https://github.com/stokaro/arcforge/blob/6ef218692b7fbdc76ba3c79b0839641ad0313cf7/docs/design/macos-workspace/H.md#h16 "Move the archive on disk") [H17](https://github.com/stokaro/arcforge/blob/6ef218692b7fbdc76ba3c79b0839641ad0313cf7/docs/design/macos-workspace/H.md#h17 "Rename the archive itself") [H18](https://github.com/stokaro/arcforge/blob/6ef218692b7fbdc76ba3c79b0839641ad0313cf7/docs/design/macos-workspace/H.md#h18 "Return an archive from the Trash") [H19](https://github.com/stokaro/arcforge/blob/6ef218692b7fbdc76ba3c79b0839641ad0313cf7/docs/design/macos-workspace/H.md#h19 "Refuse a conflicting move") | Existing | Move or restore the archive itself | [relocation](../../crates/ui-egui/src/tests/relocation.rs) | [archive file relocation](../../screenshots/archive-file-relocation/) |
| [H20](https://github.com/stokaro/arcforge/blob/6ef218692b7fbdc76ba3c79b0839641ad0313cf7/docs/design/macos-workspace/H.md#h20 "Update and freshen from disk") | Existing | Update and freshen inputs | [add inputs](../../crates/ui-egui/src/tests/add_inputs.rs) | [native update from disk](../../screenshots/native-update-from-disk/) |
| [H21](https://github.com/stokaro/arcforge/blob/6ef218692b7fbdc76ba3c79b0839641ad0313cf7/docs/design/macos-workspace/H.md#h21 "Forget a single Keychain entry") | Package | Forget a credential independently of staged edits | [Keychain replay](#disposable-keychain-replay), [passwords](../../crates/ui-egui/src/tests/passwords.rs) | [native password input](../../screenshots/native-password-input/) |
| [H22](https://github.com/stokaro/arcforge/blob/6ef218692b7fbdc76ba3c79b0839641ad0313cf7/docs/design/macos-workspace/H.md#h22 "Find the damaged member") | Existing | Select the damaged physical member | [testing](../../crates/ui-egui/src/tests/testing.rs) | [archive test](../../screenshots/archive-test/) |
| [H23](https://github.com/stokaro/arcforge/blob/6ef218692b7fbdc76ba3c79b0839641ad0313cf7/docs/design/macos-workspace/H.md#h23 "Inspect a Mac resource fork") | Existing | Resource fork and data fork | [apple double](../../crates/ui-egui/src/tests/apple_double.rs) | [mac files](../../screenshots/mac-files/) |
| [H24](https://github.com/stokaro/arcforge/blob/6ef218692b7fbdc76ba3c79b0839641ad0313cf7/docs/design/macos-workspace/H.md#h24 "Resolve conflicting name evidence") | Existing | Inspect conflicting headers | [tests](../../crates/ui-egui/src/tests.rs) | [zip name evidence](../../screenshots/zip-name-evidence/) |
| [H25](https://github.com/stokaro/arcforge/blob/6ef218692b7fbdc76ba3c79b0839641ad0313cf7/docs/design/macos-workspace/H.md#h25 "Replace a rejected remembered password") | Package | Replace only after verification | [Keychain replay](#disposable-keychain-replay), [passwords](../../crates/ui-egui/src/tests/passwords.rs) | [native password input](../../screenshots/native-password-input/) |
| [H26](https://github.com/stokaro/arcforge/blob/6ef218692b7fbdc76ba3c79b0839641ad0313cf7/docs/design/macos-workspace/H.md#h26 "Move across volumes with a retained original") | Package | Confirm both paths after a cross-volume failure | [relocation](../../crates/ui-egui/src/tests/relocation.rs) | [archive file relocation](../../screenshots/archive-file-relocation/) |
| [H27](https://github.com/stokaro/arcforge/blob/6ef218692b7fbdc76ba3c79b0839641ad0313cf7/docs/design/macos-workspace/H.md#h27 "Report an incomplete message attachment") | Existing | Record incomplete attachments separately | [message export](../../crates/ui-egui/src/tests/message_export.rs) | [message export](../../screenshots/message-export/) |

## I · Finder, Quick Look extension and automation

| States | At baseline | What to check | Related checks | Earlier evidence |
| --- | --- | --- | --- | --- |
| [I01](https://github.com/stokaro/arcforge/blob/6ef218692b7fbdc76ba3c79b0839641ad0313cf7/docs/design/macos-workspace/I.md#i01 "Open as Folder in Finder") [I02](https://github.com/stokaro/arcforge/blob/6ef218692b7fbdc76ba3c79b0839641ad0313cf7/docs/design/macos-workspace/I.md#i02 "Prepare a read-only volume") [I03](https://github.com/stokaro/arcforge/blob/6ef218692b7fbdc76ba3c79b0839641ad0313cf7/docs/design/macos-workspace/I.md#i03 "Read a member in Finder") [I04](https://github.com/stokaro/arcforge/blob/6ef218692b7fbdc76ba3c79b0839641ad0313cf7/docs/design/macos-workspace/I.md#i04 "Manage open archive folders") [I05](https://github.com/stokaro/arcforge/blob/6ef218692b7fbdc76ba3c79b0839641ad0313cf7/docs/design/macos-workspace/I.md#i05 "Eject one volume") [I06](https://github.com/stokaro/arcforge/blob/6ef218692b7fbdc76ba3c79b0839641ad0313cf7/docs/design/macos-workspace/I.md#i06 "Wait for a late solid member") [I07](https://github.com/stokaro/arcforge/blob/6ef218692b7fbdc76ba3c79b0839641ad0313cf7/docs/design/macos-workspace/I.md#i07 "A program still uses the volume") [I08](https://github.com/stokaro/arcforge/blob/6ef218692b7fbdc76ba3c79b0839641ad0313cf7/docs/design/macos-workspace/I.md#i08 "The archive changed under Finder") [I09](https://github.com/stokaro/arcforge/blob/6ef218692b7fbdc76ba3c79b0839641ad0313cf7/docs/design/macos-workspace/I.md#i09 "Protected members are omitted") [I10](https://github.com/stokaro/arcforge/blob/6ef218692b7fbdc76ba3c79b0839641ad0313cf7/docs/design/macos-workspace/I.md#i10 "Explain the App Store boundary") | Package | Direct-build volume sessions and the sandbox boundary | [check macos archive volumes](../../scripts/check_macos_archive_volumes.py) | [macos archive folders](../../screenshots/macos-archive-folders/) |
| [I11](https://github.com/stokaro/arcforge/blob/6ef218692b7fbdc76ba3c79b0839641ad0313cf7/docs/design/macos-workspace/I.md#i11 "Finder Quick Look") [I12](https://github.com/stokaro/arcforge/blob/6ef218692b7fbdc76ba3c79b0839641ad0313cf7/docs/design/macos-workspace/I.md#i12 "Configure the Quick Look outline") [I13](https://github.com/stokaro/arcforge/blob/6ef218692b7fbdc76ba3c79b0839641ad0313cf7/docs/design/macos-workspace/I.md#i13 "An encrypted directory in Quick Look") [I14](https://github.com/stokaro/arcforge/blob/6ef218692b7fbdc76ba3c79b0839641ad0313cf7/docs/design/macos-workspace/I.md#i14 "Other volumes needed") | Package | Finder extension and incomplete directories | [check macos quicklook user route](../../scripts/check_macos_quicklook_user_route.py) | [macos archive quick look](../../screenshots/macos-archive-quick-look/) |
| [I15](https://github.com/stokaro/arcforge/blob/6ef218692b7fbdc76ba3c79b0839641ad0313cf7/docs/design/macos-workspace/I.md#i15 "Quick Look in the Store build") | Package | Test the packaged Store extension separately | [check macos store quicklook](../../scripts/check_macos_store_quicklook.py) | [quicklook lifecycle](../../screenshots/quicklook-lifecycle/) |
| [I16](https://github.com/stokaro/arcforge/blob/6ef218692b7fbdc76ba3c79b0839641ad0313cf7/docs/design/macos-workspace/I.md#i16 "Finder Services") | Package | Finder Services with fresh and active documents | [check macos finder services](../../scripts/check_macos_finder_services.swift) | [native archive workflow](../../screenshots/native-archive-workflow/) |
| [I17](https://github.com/stokaro/arcforge/blob/6ef218692b7fbdc76ba3c79b0839641ad0313cf7/docs/design/macos-workspace/I.md#i17 "Finder Share to ArcForge") | Package | Share extension cold and warm starts | [disk drop](../../crates/ui-egui/src/tests/disk_drop.rs) | [share extension](../../screenshots/share-extension/) |
| [I18](https://github.com/stokaro/arcforge/blob/6ef218692b7fbdc76ba3c79b0839641ad0313cf7/docs/design/macos-workspace/I.md#i18 "Drag a member to Finder") | Existing | Drag verified copies to Finder | [Finder replay](../../scripts/probe_macos_archive_outbound_drop.swift) | [Keep Both and Stop](../../screenshots/macos-workspace/README.md#i18-on-apple-silicon) |
| [I19](https://github.com/stokaro/arcforge/blob/6ef218692b7fbdc76ba3c79b0839641ad0313cf7/docs/design/macos-workspace/I.md#i19 "Return an archive from Spotlight") | Package | Managed importer | [macos spotlight check](../../scripts/macos_spotlight_check.py) | [macos dmg](../../screenshots/macos-dmg/) |
| [I20](https://github.com/stokaro/arcforge/blob/6ef218692b7fbdc76ba3c79b0839641ad0313cf7/docs/design/macos-workspace/I.md#i20 "Create and test in Shortcuts") [I21](https://github.com/stokaro/arcforge/blob/6ef218692b7fbdc76ba3c79b0839641ad0313cf7/docs/design/macos-workspace/I.md#i21 "Extract into a chosen folder") [I22](https://github.com/stokaro/arcforge/blob/6ef218692b7fbdc76ba3c79b0839641ad0313cf7/docs/design/macos-workspace/I.md#i22 "Fail without a hidden password prompt") | Package | Shortcuts without hidden prompts | [check shortcuts vm](../../scripts/check_shortcuts_vm.py) | [native archive workflow](../../screenshots/native-archive-workflow/) |
| [I23](https://github.com/stokaro/arcforge/blob/6ef218692b7fbdc76ba3c79b0839641ad0313cf7/docs/design/macos-workspace/I.md#i23 "Drag ordinary files into a document") [I24](https://github.com/stokaro/arcforge/blob/6ef218692b7fbdc76ba3c79b0839641ad0313cf7/docs/design/macos-workspace/I.md#i24 "Choose a local destination from Finder") | Existing | Drag inputs and choose the destination | [disk drop](../../crates/ui-egui/src/tests/disk_drop.rs) | [archive disk drop](../../screenshots/archive-disk-drop/) |
| [I25](https://github.com/stokaro/arcforge/blob/6ef218692b7fbdc76ba3c79b0839641ad0313cf7/docs/design/macos-workspace/I.md#i25 "Share from the archive toolbar") | Package | System sharing with a saved document | [sharing](../../crates/ui-egui/src/tests/sharing.rs) | [toolbar settings](../../screenshots/toolbar-settings/) |

## J · Settings, filters and presets

J07 and J22 use the [Settings driver](../../scripts/capture_macos_settings_activity.swift).
In a disposable Mac guest, check the ZIP and TAR handlers with Keep,
Use and a mixed answer across the TAR types. Read each handler again
after the system prompt. Check the selected row, the list of unchanged
types and the button state. The [form tests](../../crates/ui-egui/src/tests/forms.rs)
cover a refused change and partial success. On the packaged Store route,
filter the selected ZIP row with `zip`, require the
[denial and Finder instructions](../../screenshots/macos-workspace/README.md#free-and-default-applications-on-macos-15)
and verify the original ZIP handler directly. Require the same query
and selected row after the refusal. Earlier
[ZIP and TAR prompts](../../screenshots/settings-and-activity/README.md#macos)
include both answers on macOS 26.

J23 runs at the end of the packaged [App Store creation scene](../../scripts/capture_macos_settings_activity.swift)
with a local StoreKit purchase. Wait for the new ZIP to open after
restart. Import Print handoff with a notification and a program from
outside the granted input folder. Check the warning before import and
the selected preset afterward. In Afterward, require Remove Programs
and no approval button. Cancel once and check that the program remains
in the saved preset. Repeat and save. Check the notification, the
absence of a saved program or approval and the original transfer bytes.
See the [Store results for J22 and J23](../../screenshots/macos-workspace/README.md#j22-and-j23-in-the-store-build).
The [preset tests](../../crates/ui-egui/src/tests/presets.rs) also check
the restriction before Save. The package replay never runs a program.

B02, B22, B23 and J02 share the [toolbar replay](../../scripts/check_macos_keyboard_workflow.swift).
Use `--workspace-toolbar` with `ARCFORGE_DISPOSABLE_MAC=1` and
`REPLAY_SOURCE` set to the Full package revision in a fresh VirtualMac
guest. AppKit saves customizations outside the portable profile.
Keep Alpine lake.png selected. Compare command order and availability
across the three display modes. In Text Only require separate Collect
and Direct Mode titles. Invoke Hide Inspector and Show Inspector in the
toolbar and check the pane and the next available action both ways.
Use Option-Command-T twice.
In Customize Toolbar, drag Archive past Files, then remove Archive.
Run Test Archive from its menu and restore the standard set from the
palette. Require the exact entry count, selection and original ZIP bytes.
The [AppKit tests](../../crates/platform-macos/tests/form_window/menus.rs)
also exercise a saved combined group, a one-command edition, reinserting
the default set while changing styles and the enabled state of Save
through two transitions. In Text Only, AppKit can expose a disabled
group member as enabled. The shell updates the accessibility state of
the matching text button using the native command's availability.

J03 uses the [keyboard driver](../../scripts/check_macos_keyboard_workflow.swift)
with `--workspace-columns` in the [Full package replay](../../scripts/check_macos_full_integration.sh).
Use a fresh portable profile and Field notes.zip on a disposable Mac.
The runner enables Keyboard navigation temporarily. With Alpine lake.png
selected, resize Modified and drag Size to its left. Open Columns with
Command-Comma and the sidebar arrow keys. Name must be checked and locked.
Hide Size with Space, move Modified above it using Move Up, then close
Settings. Check the document order and selection. Relaunch the app,
select the same image and restore Size. Check the visible order, manual
width and original ZIP bytes. See the [two native windows](../../screenshots/macos-workspace/README.md#j03-on-macos-27).

J04–J10, J15, J16, J19 and J20 use `--workspace-preferences`
in the Full package on an isolated Mac. Start from Field notes.zip,
Weekly, Review copies and a missing favorite. The driver creates all
settings in a new portable profile. Use the
[Settings and preset captures](../../screenshots/macos-workspace/README.md#mac-settings-and-presets-on-macos-27)
to compare the controls and the attached questions.

- Leave the download mark in place. Choose the expanded extraction sheet
  and Standard ZIP write limits. New Archive must still start compact.
  Check the control identifiers on all seven pages before editing.
- Type `Release-{name}` in Weekly. Check the example and the saved file
  before Save. Cancel first, repeat and save. Repeat both decisions with
  the new-folder placement in Review copies. Set it as the extraction
  default and check the creation default separately.
- Sort Formats and search for `zip`. Require a narrower result with ZIP
  selected. Add a folder through the Places panel, move and rename it,
  then remove the favorite. Keep the missing favorite and verify the
  actual folder and its file. Duplicate Empty Folders and compare the
  saved rules and the JSON on the system pasteboard.
- In the App Store variant use `app-store-favorites` for J08. Pin the
  folder, relaunch and check that the list follows a rename. Replace
  the folder at the same path. Cancel the access request, authorize it
  on the next attempt and [open the new ZIP after restarting](../../screenshots/macos-workspace/README.md#j08-after-replacing-a-favorite).
- Reject one invalid preset after a valid record. Compare the entire
  settings file. Choose Studio presets.json and review both names before
  writing. Escape must leave the file unchanged. Confirm the same transfer
  and check the selected numbered copy and both default identifiers.
  In Print handoff, cancel local approval, then save it. Change the
  timeout to one minute and verify that approval disappears. A marker
  would reveal an unintended program launch.
- In Opening Files, wait for the encoding override to become available
  after choosing CP850. Click Review and check the encoding and 89 paths.
  Cancel and check the original selection. Open a new extraction and
  check the expanded layout with Review copies. Collapse and cancel.
  Verify both saved options, the absence of an output folder and the
  original ZIP bytes.

| States | At baseline | What to check | Related checks | Earlier evidence |
| --- | --- | --- | --- | --- |
| [J01](https://github.com/stokaro/arcforge/blob/6ef218692b7fbdc76ba3c79b0839641ad0313cf7/docs/design/macos-workspace/J.md#j01 "General and appearance") [J02](https://github.com/stokaro/arcforge/blob/6ef218692b7fbdc76ba3c79b0839641ad0313cf7/docs/design/macos-workspace/J.md#j02 "Customize the native toolbar") [J03](https://github.com/stokaro/arcforge/blob/6ef218692b7fbdc76ba3c79b0839641ad0313cf7/docs/design/macos-workspace/J.md#j03 "Column visibility and order") | Review | Appearance, toolbar and column order | [check macos keyboard workflow](../../scripts/check_macos_keyboard_workflow.swift) | [general settings](../../screenshots/general-settings/) |
| [J04](https://github.com/stokaro/arcforge/blob/6ef218692b7fbdc76ba3c79b0839641ad0313cf7/docs/design/macos-workspace/J.md#j04 "Extraction preferences") [J05](https://github.com/stokaro/arcforge/blob/6ef218692b7fbdc76ba3c79b0839641ad0313cf7/docs/design/macos-workspace/J.md#j05 "Creating and saving") [J06](https://github.com/stokaro/arcforge/blob/6ef218692b7fbdc76ba3c79b0839641ad0313cf7/docs/design/macos-workspace/J.md#j06 "Opening files and preferred editors") | Existing | Defaults and editor choices | [forms](../../crates/ui-egui/src/tests/forms.rs) | [settings and activity](../../screenshots/settings-and-activity/) |
| [J07](https://github.com/stokaro/arcforge/blob/6ef218692b7fbdc76ba3c79b0839641ad0313cf7/docs/design/macos-workspace/J.md#j07 "Formats and default application") | Package | Refresh system default applications | [forms](../../crates/ui-egui/src/tests/forms.rs) | [format support](../../screenshots/format-support/) |
| [J08](https://github.com/stokaro/arcforge/blob/6ef218692b7fbdc76ba3c79b0839641ad0313cf7/docs/design/macos-workspace/J.md#j08 "Favorite folders and offline volumes") | Existing | Offline places and navigation | [keyboard](../../crates/ui-egui/src/tests/keyboard.rs) | [files pinned locations](../../screenshots/files-pinned-locations/) |
| [J09](https://github.com/stokaro/arcforge/blob/6ef218692b7fbdc76ba3c79b0839641ad0313cf7/docs/design/macos-workspace/J.md#j09 "Manage saved filters") [J10](https://github.com/stokaro/arcforge/blob/6ef218692b7fbdc76ba3c79b0839641ad0313cf7/docs/design/macos-workspace/J.md#j10 "Creation and extraction presets") | Existing | Reusable rules and distinct preset types | [presets](../../crates/ui-egui/src/tests/presets.rs) | [filters presets](../../screenshots/filters-presets/) |
| [J11](https://github.com/stokaro/arcforge/blob/6ef218692b7fbdc76ba3c79b0839641ad0313cf7/docs/design/macos-workspace/J.md#j11 "Login Keychain") | Package | Login Keychain and one-time entry | [Keychain replay](#disposable-keychain-replay), [passwords](../../crates/ui-egui/src/tests/passwords.rs) | [native password input](../../screenshots/native-password-input/) |
| [J12](https://github.com/stokaro/arcforge/blob/6ef218692b7fbdc76ba3c79b0839641ad0313cf7/docs/design/macos-workspace/J.md#j12 "Concurrency and activity retention") [J13](https://github.com/stokaro/arcforge/blob/6ef218692b7fbdc76ba3c79b0839641ad0313cf7/docs/design/macos-workspace/J.md#j13 "Search Settings by synonym") | Review | Inspect search focus and advanced controls | [forms](../../crates/ui-egui/src/tests/forms.rs) | [settings and activity](../../screenshots/settings-and-activity/) |
| [J14](https://github.com/stokaro/arcforge/blob/6ef218692b7fbdc76ba3c79b0839641ad0313cf7/docs/design/macos-workspace/J.md#j14 "Select by filter and inspect matches") [J15](https://github.com/stokaro/arcforge/blob/6ef218692b7fbdc76ba3c79b0839641ad0313cf7/docs/design/macos-workspace/J.md#j15 "Creation preset and output pattern") [J16](https://github.com/stokaro/arcforge/blob/6ef218692b7fbdc76ba3c79b0839641ad0313cf7/docs/design/macos-workspace/J.md#j16 "Import preset names and collisions") | Existing | Match previews and import decisions | [presets](../../crates/ui-egui/src/tests/presets.rs) | [filters presets](../../screenshots/filters-presets/) |
| [J17](https://github.com/stokaro/arcforge/blob/6ef218692b7fbdc76ba3c79b0839641ad0313cf7/docs/design/macos-workspace/J.md#j17 "Forget all remembered passwords") | Package | Confirm a full Keychain reset | [Keychain replay](#disposable-keychain-replay), [passwords](../../crates/ui-egui/src/tests/passwords.rs) | [native password input](../../screenshots/native-password-input/) |
| [J18](https://github.com/stokaro/arcforge/blob/6ef218692b7fbdc76ba3c79b0839641ad0313cf7/docs/design/macos-workspace/J.md#j18 "Reset Settings and layout") [J19](https://github.com/stokaro/arcforge/blob/6ef218692b7fbdc76ba3c79b0839641ad0313cf7/docs/design/macos-workspace/J.md#j19 "Extraction preset and inherited options") | Existing | Reset and inherited options | [forms](../../crates/ui-egui/src/tests/forms.rs) | [general settings](../../screenshots/general-settings/) |
| [J20](https://github.com/stokaro/arcforge/blob/6ef218692b7fbdc76ba3c79b0839641ad0313cf7/docs/design/macos-workspace/J.md#j20 "Approve an imported program locally") | Existing | Require local approval | [post actions](../../crates/ui-egui/src/tests/post_actions.rs) | [filters presets](../../screenshots/filters-presets/) |
| [J21](https://github.com/stokaro/arcforge/blob/6ef218692b7fbdc76ba3c79b0839641ad0313cf7/docs/design/macos-workspace/J.md#j21 "Unreadable preferences") | Existing | Preserve unreadable settings | [forms](../../crates/ui-egui/src/tests/forms.rs) | [future settings](../../screenshots/future-settings/) |
| [J22](https://github.com/stokaro/arcforge/blob/6ef218692b7fbdc76ba3c79b0839641ad0313cf7/docs/design/macos-workspace/J.md#j22 "Confirm a default application") [J23](https://github.com/stokaro/arcforge/blob/6ef218692b7fbdc76ba3c79b0839641ad0313cf7/docs/design/macos-workspace/J.md#j23 "Imported actions in the sandbox") | Package | Default applications and sandbox restrictions | [editions](../../crates/ui-egui/src/tests/editions.rs) | [mac app store access](../../screenshots/mac-app-store-access/) |
| [J24](https://github.com/stokaro/arcforge/blob/6ef218692b7fbdc76ba3c79b0839641ad0313cf7/docs/design/macos-workspace/J.md#j24 "Invalid filter draft") | Existing | Keep an invalid filter editable | [filters](../../crates/ui-egui/src/tests/filters.rs) | [filters presets](../../screenshots/filters-presets/) |

## K · Help, diagnostics and installation

Run `--workspace-help` in the [packaged direct replay](../../scripts/check_macos_full_integration.sh)
on a disposable account. It clears that account's pasteboard. Require K01–K05
frames, the actual build revision in copied diagnostics, visible copy receipts,
the Desktop Setup checks and a matching version and distribution in About.
Command-W with About focused must close just that panel, leaving every
previous window, the document title and the selection intact. Repeat from
Untitled in N02 with Close Archive disabled for that window. In K05 enter
`extract` in the system Help menu and read the matching command below the
query. Locate the menu before typing. The system can stop reporting its
bounds through accessibility while the results are visible. Dismiss the
menu with Escape, reopen Help and type `extract selected` directly,
verify the matching row again and invoke it with Down and Return. Cancel the
destination panel and compare the selection, both queries and archive. The replay
does not submit issues or open external links.

The [link tests](../../crates/platform-macos/src/macos/cli_tool/link/tests.rs)
and [importer tests](../../crates/platform-macos/src/macos/spotlight/files.rs)
use temporary folders. Replacing a managed importer requires a matching manifest
and an unchanged tree. Removal checks the copy shown for confirmation again
before deleting it. Keep live installation, repair and removal on a disposable
Mac separate from these file tests.

On a GitHub-hosted Mac, `--workspace-installers` uses a verified copy of the
direct package, a private home and a PATH without the user bin folder.
For N01 verify that the application menu shows exactly one command per
component before installation, after a move, when installed and after
removal. Check both ways of changing the task before choosing a location.
The [command inventory](../commands.md) lists both possible actions.
The menu reads a background check at startup and after each operation.
Actual changes require a fresh inspection of the selected destination. For
K06–K08, cancel and confirm installation, quit and move that copy, repair the
stale link and remove it alongside a managed legacy link. Compare the link target before invoking
`afc --version`. Reject replacement of an unrelated link or changes to shell
startup files. For K09–K10, cancel and confirm both operations and compare the
installed importer with the package before removal. An unrelated file must
survive. Run this group last because the app requests real background indexing
on the disposable Mac. The checks cover files in the private home. Administrator
approval, registration and actual search results need separate checks.

| States | At baseline | What to check | Related checks | Earlier evidence |
| --- | --- | --- | --- | --- |
| [K01](https://github.com/stokaro/arcforge/blob/6ef218692b7fbdc76ba3c79b0839641ad0313cf7/docs/design/macos-workspace/K.md#k01 "Help menu and support") [K02](https://github.com/stokaro/arcforge/blob/6ef218692b7fbdc76ba3c79b0839641ad0313cf7/docs/design/macos-workspace/K.md#k02 "Copy diagnostics locally") [K03](https://github.com/stokaro/arcforge/blob/6ef218692b7fbdc76ba3c79b0839641ad0313cf7/docs/design/macos-workspace/K.md#k03 "Desktop setup report") [K04](https://github.com/stokaro/arcforge/blob/6ef218692b7fbdc76ba3c79b0839641ad0313cf7/docs/design/macos-workspace/K.md#k04 "About ArcForge") [K05](https://github.com/stokaro/arcforge/blob/6ef218692b7fbdc76ba3c79b0839641ad0313cf7/docs/design/macos-workspace/K.md#k05 "Find a command in Help") | Existing | Help, local diagnostics and setup | [help](../../crates/ui-egui/src/tests/help.rs) | [desktop help](../../screenshots/desktop-help/) |
| [K06](https://github.com/stokaro/arcforge/blob/6ef218692b7fbdc76ba3c79b0839641ad0313cf7/docs/design/macos-workspace/K.md#k06 "Install the command-line tool") [K07](https://github.com/stokaro/arcforge/blob/6ef218692b7fbdc76ba3c79b0839641ad0313cf7/docs/design/macos-workspace/K.md#k07 "Repair a moved installation") [K08](https://github.com/stokaro/arcforge/blob/6ef218692b7fbdc76ba3c79b0839641ad0313cf7/docs/design/macos-workspace/K.md#k08 "Remove the command-line link") | Package | Check installation ownership in a direct build | [check macos full integration](../../scripts/check_macos_full_integration.sh) | [macos cli link](../../screenshots/macos-cli-link/) |
| [K09](https://github.com/stokaro/arcforge/blob/6ef218692b7fbdc76ba3c79b0839641ad0313cf7/docs/design/macos-workspace/K.md#k09 "Install the Spotlight importer") [K10](https://github.com/stokaro/arcforge/blob/6ef218692b7fbdc76ba3c79b0839641ad0313cf7/docs/design/macos-workspace/K.md#k10 "Remove the Spotlight importer") | Package | Install and remove the managed importer | [macos spotlight check](../../scripts/macos_spotlight_check.py) | [macos dmg](../../screenshots/macos-dmg/) |

## L · Mac App Store, direct builds and Unpacker

The [Unpacker replay](../../scripts/capture_macos_settings_activity.swift)
opens a real RAR under both `.rar` and `.zip` names. For L18 and L19, check
the default OK button, the level and the optional store action on the
sheet, then use Return and find the same document with Route.txt. A KWAJ
header must produce a format diagnosis without a referral. Dismiss that
ordinary error with Cancel. Use the existing encrypted 7-Zip ZIP fixture
and check that the sheet has no credential field. The
[variant tests](../../crates/core/tests/unpacker.rs) also exercise an
incomplete ZIP and an unknown file. In the full build, compare each
advertised reader and its minimum level with the format records.

For L20, open Documents.zip, select Overview.pdf and follow View in Hex.
Read six eight-byte rows from the accessibility tree and compare all
48 bytes and offsets with the encrypted PDF fixture. Extract Selected
must write exactly that member, byte for byte. The inspector link
uses the existing inline Hex action in the archive content. AppKit still
owns the Inspector tabs, alert, destination panel and extraction sheets.

| States | At baseline | What to check | Related checks | Earlier evidence |
| --- | --- | --- | --- | --- |
| [L01](https://github.com/stokaro/arcforge/blob/6ef218692b7fbdc76ba3c79b0839641ad0313cf7/docs/design/macos-workspace/L.md#l01 "Free level in the Mac App Store") [L02](https://github.com/stokaro/arcforge/blob/6ef218692b7fbdc76ba3c79b0839641ad0313cf7/docs/design/macos-workspace/L.md#l02 "Recognized format above the current level") [L03](https://github.com/stokaro/arcforge/blob/6ef218692b7fbdc76ba3c79b0839641ad0313cf7/docs/design/macos-workspace/L.md#l03 "Compare levels and start a trial") [L04](https://github.com/stokaro/arcforge/blob/6ef218692b7fbdc76ba3c79b0839641ad0313cf7/docs/design/macos-workspace/L.md#l04 "A trial with its own deadline") | Package | Store levels, trial and format gates | [check macos store purchases](../../scripts/check_macos_store_purchases.py) | [p1 desktop](../../screenshots/p1-desktop/) |
| [L05](https://github.com/stokaro/arcforge/blob/6ef218692b7fbdc76ba3c79b0839641ad0313cf7/docs/design/macos-workspace/L.md#l05 "Waiting for approval") | Package | Verify approval and silent decline independently | [check macos store purchases](../../scripts/check_macos_store_purchases.py) | [p1 desktop](../../screenshots/p1-desktop/) |
| [L06](https://github.com/stokaro/arcforge/blob/6ef218692b7fbdc76ba3c79b0839641ad0313cf7/docs/design/macos-workspace/L.md#l06 "Upgrade from Pro to Ultimate") [L07](https://github.com/stokaro/arcforge/blob/6ef218692b7fbdc76ba3c79b0839641ad0313cf7/docs/design/macos-workspace/L.md#l07 "Restore a verified Ultimate purchase") [L08](https://github.com/stokaro/arcforge/blob/6ef218692b7fbdc76ba3c79b0839641ad0313cf7/docs/design/macos-workspace/L.md#l08 "Work offline without stale prices") [L09](https://github.com/stokaro/arcforge/blob/6ef218692b7fbdc76ba3c79b0839641ad0313cf7/docs/design/macos-workspace/L.md#l09 "Refund of Pro with the upgrade retained") [L10](https://github.com/stokaro/arcforge/blob/6ef218692b7fbdc76ba3c79b0839641ad0313cf7/docs/design/macos-workspace/L.md#l10 "Explicit restore in progress") [L11](https://github.com/stokaro/arcforge/blob/6ef218692b7fbdc76ba3c79b0839641ad0313cf7/docs/design/macos-workspace/L.md#l11 "Purchase could not be verified") [L12](https://github.com/stokaro/arcforge/blob/6ef218692b7fbdc76ba3c79b0839641ad0313cf7/docs/design/macos-workspace/L.md#l12 "No purchase for the active account") [L13](https://github.com/stokaro/arcforge/blob/6ef218692b7fbdc76ba3c79b0839641ad0313cf7/docs/design/macos-workspace/L.md#l13 "Keep Pro after an Ultimate trial") | Package | Check current ownership, not the available products | [check macos store purchases](../../scripts/check_macos_store_purchases.py) | [p1 desktop](../../screenshots/p1-desktop/) |
| [L14](https://github.com/stokaro/arcforge/blob/6ef218692b7fbdc76ba3c79b0839641ad0313cf7/docs/design/macos-workspace/L.md#l14 "GitHub build without a store") | Package | GitHub build without StoreKit | [editions](../../crates/ui-egui/src/tests/editions.rs) | [free edition](../../screenshots/free-edition/) |
| [L15](https://github.com/stokaro/arcforge/blob/6ef218692b7fbdc76ba3c79b0839641ad0313cf7/docs/design/macos-workspace/L.md#l15 "ArcForge Unpacker at launch") [L16](https://github.com/stokaro/arcforge/blob/6ef218692b7fbdc76ba3c79b0839641ad0313cf7/docs/design/macos-workspace/L.md#l16 "Read-only Unpacker workspace") [L17](https://github.com/stokaro/arcforge/blob/6ef218692b7fbdc76ba3c79b0839641ad0313cf7/docs/design/macos-workspace/L.md#l17 "Unpacker File menu") [L18](https://github.com/stokaro/arcforge/blob/6ef218692b7fbdc76ba3c79b0839641ad0313cf7/docs/design/macos-workspace/L.md#l18 "Encrypted ZIP in Unpacker") [L19](https://github.com/stokaro/arcforge/blob/6ef218692b7fbdc76ba3c79b0839641ad0313cf7/docs/design/macos-workspace/L.md#l19 "Unsupported archive in Unpacker") [L20](https://github.com/stokaro/arcforge/blob/6ef218692b7fbdc76ba3c79b0839641ad0313cf7/docs/design/macos-workspace/L.md#l20 "Unavailable preview with bytes intact") | Package | Independent Unpacker routes and unsupported data | [unpacker](../../crates/ui-egui/src/tests/unpacker.rs) | [p1 desktop](../../screenshots/p1-desktop/) |

## M · Adaptive layout, keyboard and accessibility

| States | At baseline | What to check | Related checks | Earlier evidence |
| --- | --- | --- | --- | --- |
| [M01](https://github.com/stokaro/arcforge/blob/6ef218692b7fbdc76ba3c79b0839641ad0313cf7/docs/design/macos-workspace/M.md#m01 "Widen the Files sidebar") [M02](https://github.com/stokaro/arcforge/blob/6ef218692b7fbdc76ba3c79b0839641ad0313cf7/docs/design/macos-workspace/M.md#m02 "Collapse Files while holding the divider") [M03](https://github.com/stokaro/arcforge/blob/6ef218692b7fbdc76ba3c79b0839641ad0313cf7/docs/design/macos-workspace/M.md#m03 "Change the Inspector width independently") [M04](https://github.com/stokaro/arcforge/blob/6ef218692b7fbdc76ba3c79b0839641ad0313cf7/docs/design/macos-workspace/M.md#m04 "Work with both side panes hidden") [M05](https://github.com/stokaro/arcforge/blob/6ef218692b7fbdc76ba3c79b0839641ad0313cf7/docs/design/macos-workspace/M.md#m05 "Compact window with both panes") | Review | Check both edges through a reversal and display changes | [check macos pane width restoration](../../scripts/check_macos_pane_width_restoration.swift) | [desktop pane motion](../../screenshots/desktop-pane-motion/) |
| [M06](https://github.com/stokaro/arcforge/blob/6ef218692b7fbdc76ba3c79b0839641ad0313cf7/docs/design/macos-workspace/M.md#m06 "Reach toolbar overflow from Search") | Existing | Focus across toolbar overflow | [check macos toolbar overflow](../../scripts/check_macos_toolbar_overflow.swift) | [compact toolbar overflow](../../screenshots/compact-toolbar-overflow/) |
| [M07](https://github.com/stokaro/arcforge/blob/6ef218692b7fbdc76ba3c79b0839641ad0313cf7/docs/design/macos-workspace/M.md#m07 "Protect long names at low width") | Review | Long names on a compact display | [layout](../../crates/ui-egui/src/tests/layout.rs) | [compact archive columns](../../screenshots/compact-archive-columns/) |
| [M08](https://github.com/stokaro/arcforge/blob/6ef218692b7fbdc76ba3c79b0839641ad0313cf7/docs/design/macos-workspace/M.md#m08 "VoiceOver in the archive group") | Review | Capture the spoken row once | [check macos voiceover row](../../scripts/check_macos_voiceover_row.swift) | [macos accessibility tree](../../screenshots/macos-accessibility-tree/) |
| [M09](https://github.com/stokaro/arcforge/blob/6ef218692b7fbdc76ba3c79b0839641ad0313cf7/docs/design/macos-workspace/M.md#m09 "Full Keyboard Access in the Inspector") | Review | Verify both keyboard navigation settings | [keyboard](../../crates/ui-egui/src/tests/keyboard.rs) | [workspace pane focus](../../screenshots/workspace-pane-focus/) |
| [M10](https://github.com/stokaro/arcforge/blob/6ef218692b7fbdc76ba3c79b0839641ad0313cf7/docs/design/macos-workspace/M.md#m10 "Hold a rectangle outside the window") [M11](https://github.com/stokaro/arcforge/blob/6ef218692b7fbdc76ba3c79b0839641ad0313cf7/docs/design/macos-workspace/M.md#m11 "Stop selection on outside release") | Existing | Release outside both edges | [check macos marquee](../../scripts/check_macos_marquee.swift) | [desktop marquee](../../screenshots/desktop-marquee/) |
| [M12](https://github.com/stokaro/arcforge/blob/6ef218692b7fbdc76ba3c79b0839641ad0313cf7/docs/design/macos-workspace/M.md#m12 "Use the document in full screen") [M13](https://github.com/stokaro/arcforge/blob/6ef218692b7fbdc76ba3c79b0839641ad0313cf7/docs/design/macos-workspace/M.md#m13 "Switch between document windows") | Review | Preserve the key document and scroll anchor | [check macos minimized windows](../../scripts/check_macos_minimized_windows.py) | [archive document windows](../../screenshots/archive-document-windows/) |
| [M14](https://github.com/stokaro/arcforge/blob/6ef218692b7fbdc76ba3c79b0839641ad0313cf7/docs/design/macos-workspace/M.md#m14 "Increase contrast and reduce transparency") | Review | Check accent and contrast independently | [appearance](../../crates/ui-egui/src/tests/appearance.rs) | [system appearance](../../screenshots/system-appearance/) |
| [M15](https://github.com/stokaro/arcforge/blob/6ef218692b7fbdc76ba3c79b0839641ad0313cf7/docs/design/macos-workspace/M.md#m15 "Reflow on a Retina display") | Review | Verify physical display transitions | [check macos display moves](../../scripts/check_macos_display_moves.swift) | [display moves](../../screenshots/display-moves/) |
| [M16](https://github.com/stokaro/arcforge/blob/6ef218692b7fbdc76ba3c79b0839641ad0313cf7/docs/design/macos-workspace/M.md#m16 "Keep multi-selection when moving assistive focus") | Existing | Preserve ranges as assistive focus moves | [keyboard](../../crates/ui-egui/src/tests/keyboard.rs) | [macos accessibility tree](../../screenshots/macos-accessibility-tree/) |

## N · Application menus and document lifetime

| States | At baseline | What to check | Related checks | Earlier evidence |
| --- | --- | --- | --- | --- |
| [N01](https://github.com/stokaro/arcforge/blob/6ef218692b7fbdc76ba3c79b0839641ad0313cf7/docs/design/macos-workspace/N.md#n01 "Application menu and distribution") | Package | Check the menu for each package | [menus](../../crates/platform-macos/tests/form_window/menus.rs) | [archive menu](../../screenshots/archive-menu/) |
| [N02](https://github.com/stokaro/arcforge/blob/6ef218692b7fbdc76ba3c79b0839641ad0313cf7/docs/design/macos-workspace/N.md#n02 "Target the correct document") [N03](https://github.com/stokaro/arcforge/blob/6ef218692b7fbdc76ba3c79b0839641ad0313cf7/docs/design/macos-workspace/N.md#n03 "Use a hidden toolbar") | Review | Key window and hidden toolbar | [check macos minimized windows](../../scripts/check_macos_minimized_windows.py) | [toolbar visibility](../../screenshots/toolbar-visibility/) |
| [N04](https://github.com/stokaro/arcforge/blob/6ef218692b7fbdc76ba3c79b0839641ad0313cf7/docs/design/macos-workspace/N.md#n04 "Change appearance without changing the document") | Existing | Preserve the document on appearance changes | [appearance](../../crates/ui-egui/src/tests/appearance.rs) | [system appearance](../../screenshots/system-appearance/) |
| [N05](https://github.com/stokaro/arcforge/blob/6ef218692b7fbdc76ba3c79b0839641ad0313cf7/docs/design/macos-workspace/N.md#n05 "Reveal hidden records") [N06](https://github.com/stokaro/arcforge/blob/6ef218692b7fbdc76ba3c79b0839641ad0313cf7/docs/design/macos-workspace/N.md#n06 "Two records with an identical path") | Existing | Hidden records and repeated paths | [views](../../crates/ui-egui/src/tests/views.rs) | [archive selection variants](../../screenshots/archive-selection-variants/) |
| [N07](https://github.com/stokaro/arcforge/blob/6ef218692b7fbdc76ba3c79b0839641ad0313cf7/docs/design/macos-workspace/N.md#n07 "Close during an active operation") | Existing | Stop once and wait for the worker | [operations](../../crates/ui-egui/src/tests/operations.rs) | [queued operations](../../screenshots/queued-operations/) |
| [N08](https://github.com/stokaro/arcforge/blob/6ef218692b7fbdc76ba3c79b0839641ad0313cf7/docs/design/macos-workspace/N.md#n08 "Protect a changed decrypted copy") [N09](https://github.com/stokaro/arcforge/blob/6ef218692b7fbdc76ba3c79b0839641ad0313cf7/docs/design/macos-workspace/N.md#n09 "Quit with a working copy still in use") | Existing | Resolve each working copy before quitting | [temporary copies](../../crates/ui-egui/src/tests/temporary_copies.rs) | [editor release timeout](../../screenshots/editor-release-timeout/) |
