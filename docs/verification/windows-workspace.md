# Windows workspace review

[Task #1200](https://github.com/stokaro/arcforge/issues/1200) · [Design states and related evidence](../../screenshots/windows-workspace/SCENES.md) · [Menu inventory](windows-workspace.csv) · [Real Windows captures](../../screenshots/windows-workspace/README.md) · [Earlier desktop results](../../.research/skills/arcforge-native-ui-ux/references/parity-matrix.md)

## Reading the inventory

The comparison uses the same standard desktop source for AppKit and Windows (25b42686b1fe8688496b5cb67b6feec7f1d0592d, based on 1106d2c4791f419b27187d34ae30fa0b817fdcfe). Start with an editable classic ZIP and an ordinary writable destination. Use the full product feature set for the comparison. The [edition filter](../../crates/ui-egui/src/edition.rs) additionally restricts Store, free and Unpacker commands. A read-only provider, nested source, pending operation, unavailable Shell service, missing credential store, or absent decoder can independently disable a route.

The CSV has one row per static menu route on either desktop, including repeated labels with different scopes. Operation names with a suffix identify parameters or platform services. They are review keys, not a second dispatch table. The contract column joins each row to the precondition and outcome below. Both platforms use the named result unless an OS disposition says otherwise. Cancellation and focus are expected outcomes that still require replay on the named desktop. **I** is source coverage, **V** a cited live observation, **G** a gap and **U** an unverified session. OS rows record platform-specific commands. The historic desktop matrix retains its earlier revision and environment.

Run `python3 scripts/check_windows_workspace_inventory.py` after regenerating the [menu tables](../commands.md). It checks each platform including menu nesting, shortcuts and multiplicity. There are 149 Mac and 132 Windows rows at this revision. The [command tests](../../crates/ui-egui/src/tests/commands.rs) also check the command model and edition availability independently of the CSV.

## Shared command contracts

| Contract | Eligibility and disabled state | Result | Cancellation and return |
| --- | --- | --- | --- |
| Open | An idle window that can replace the document | Open the chosen source after any pending-save decision | Cancel keeps the current source, return to its list |
| Create | Creation enabled, readable inputs and writable destination | Review name, type, preset and password, then create and verify | Cancel preserves inputs, return to the owner |
| Lifecycle | Save needs dirty editable content, replacement needs a current source | Save commits verified changes, Save As writes a copy, revert reloads, close releases the document | Cancel preserves work and returns to the list |
| Collection | Collection enabled, inputs needed for create or clear | Collect disk items, consume them through creation or clear the collection | Dismissing review keeps the collection |
| Edit | Writable member or valid destination, edition and provider allow the operation | Stage the named member change, Direct Mode saves after consent | Escape cancels the draft, keep the current row where valid |
| Inputs | Editable source and compatible disk inputs | Review additions, updates, freshness or sync differences before staging | Cancel keeps the archive and returns to the list |
| History | A matching undo or redo step outside Direct Mode | Apply one history step, follow surviving entry IDs | Immediate, editors retain local undo |
| Selection | Visible entries or a selection, depending on the command | Change visible selection, or copy it to the clipboard | Cancel the filter without changing selection, return to list |
| Search | The target pane or command catalog is available | Filter the requested pane or dispatch one enabled result | Escape dismisses the inner surface first, return to caller |
| View | Existing columns, panes or preferences, a document for list operations | Set view, sort direction, visible columns, theme or pane state | Immediate, preserve surviving selection and pane focus |
| Navigate | Valid target, parent or history step | Enter folder or restore location | No transition if target disappears, list regains focus |
| Inspect | Supported selection, available reader and bounded preview | Inspect properties, bytes or rendered content | Close child preview and return to the same selection |
| Extract | Readable source and eligible archive, results or explicit entries | Show plan, review exceptional decisions, write only after approval | Cancel the draft with no writes, retain original selection. Stop during work waits for a report |
| Job | Activity can open without a running task, Stop requires a cancellable job | Open the log or request cancellation by job ID | Closing Activity leaves work running, return to owner |
| Tools | Provider-specific test, repair, volume or conversion capability | Run the chosen maintenance job or prepare cleanup | Cancel review before writing, show actual retained outputs after Stop |
| Export | Available entries in the named scope and a valid target | Write the requested listing or message files | Cancel the picker and return to the archive |
| Protection | Supported password action or available saved credential | Review the password or forget the named credentials | Cancel before confirmation preserves credentials |
| Encoding | Available original name evidence, edit support for conversion | Reinterpret in memory or stage explicit conversion | Cancel keeps the old projection and returns to list |
| Settings | No blocking picker or question | Open the requested page, accepted preferences apply immediately | Escape clears a query first, Back preserves the current document |
| System | The requested platform service is present. Relocation also requires a movable source | Hand off to the OS, move the archive file or present the specified support command | Cancel system UI returns to the owner, immediate shell commands follow OS focus rules |

## Dynamic, contextual and pointer paths

| Operation and state | Mac route | Windows route | Eligibility, outcome and return | Evidence |
| --- | --- | --- | --- | --- |
| RecentArchive.Removed / Cleared | File › Open Recent | File › Open recent or Files › Recent archives | Reopen by native path or remove history only. Dismiss returns to caller | I · [menu](../../crates/ui-egui/src/desktop_menu.rs) |
| OpenMountedFolder / UnmountArchive | Finder archive folders | Explorer archive folders | Live mount required. Opening or closing a read-only view leaves the archive intact | I · [integration](../automation.md#read-an-archive-as-a-folder-on-windows) |
| ForgetRememberedPassword / ForgetAllRememberedPasswords | Keychain, Archive or Settings | Credential store, Archive or Settings | Only eligible stored credentials, with native confirmation where required | I · [credential conditions](../../crates/ui-egui/src/desktop_menu.rs) |
| NewArchiveWith / ExtractWith | Preset menus | File, Archive and Extract arrow | Existing preset and provider support required, review draft before output | I · [preset handling](../../crates/ui-egui/src/preset_use.rs) |
| ExtractResults | Filter then select matches | Filtered list, Extract results | Exact matches only. Empty or stale results cannot submit. Cancel returns to list | V · [x64 zero and one match](../../screenshots/windows-workspace/README.md#extract-search-results-without-selecting-a-row), [pane tests](../../crates/ui-egui/src/tests/extraction_sheet.rs) |
| ExtractTo | Destination panel | Files folder menu, pinned destination or Files drop | Valid source and unchanged drag generation. Open the plan without writing | V · [Drop into Projects](../../screenshots/windows-workspace/projects/field-notes.json), I · [Files and archive commands](../../crates/ui-egui/src/row_menu.rs) |
| MovePayload | Drag selected rows to another folder | Drag, Ctrl-drag copy | Editable destination, prevent cycles. Escape leaves membership unchanged | I · [move and copy](../../crates/ui-egui/src/moving.rs) |
| External file drag | Finder | Explorer | Outside the window, use the platform transfer protocol. Replay cancellation and a changed source separately | V · [x64 and ARM64 cancellation and retry](../../screenshots/windows-workspace/README.md#explorer-transfer-cancellation-and-another-drop), V · [replacement on both architectures](../../screenshots/windows-workspace/README.md#replacing-the-source-during-an-explorer-drag) |
| OpenWith / OpenWithOther | Application list or chooser | Registered or packaged apps and chooser | Supported working copy only. Cancel returns to selection, external changes require review | I · [open choices](../../crates/ui-egui/src/row_menu.rs) |
| ShowChecksum / filename evidence | Inspector menus | Inspector menus | Eligible single item. Copy digest or review encoding, no implicit conversion | I · [Inspector commands](../../crates/ui-egui/src/row_menu.rs) |
| Heading focus | AppKit menu bar | Alt, F10, native popup switching | Return to caller after Escape. Changing groups must not activate a command | V · [two displays](../../screenshots/windows-workspace/menus/replay.json) for pointer switching |
| NewArchive short and full | Native sheet | Native name and More options | Retain typed options while changing form length | V · [Narrator recap](../../screenshots/windows-workspace/menus/narrator.json) for name and options speech |
| Three selected photos | Shared selected extraction | Shift+Down twice then Extract 3 files | Read-only preview, Escape returns with selection | V · [first pass](../../screenshots/windows-workspace/field-notes.json) |
| Inspector totals, selected extraction and conflict retry | Shared extraction | Shift+Down, Extract, Review conflicts, Keep both | Totals use distinct file IDs. One choice leaves Extract disabled. Cancel retains the three original files | V · [Windows 11 ARM64, both themes](../../screenshots/windows-workspace/README.md#windows-11-arm64) |
| Rename and Save As | Save As | F2, Ctrl+Z, Ctrl+Y, Ctrl+Z, second rename, Ctrl+Shift+S | Keep source ZIP and write one renamed entry with unchanged bytes | V · [x64 native picker and file checks](../../screenshots/windows-workspace/README.md#conflict-decisions-and-save-as) |
| Search, Settings and menu return | Separate Settings | Ctrl+Comma, Escape, Ctrl+F, Alt+F, Escape | Same selected rows, same filter after menu dismissal | V · [ARM64](../../screenshots/windows-workspace/win11-arm64/field-notes.json) and [12 Settings pages and search by synonym](../../screenshots/windows-workspace/README.md#keyboard-navigation-in-settings) |
| Keyboard workflow and pinning | Keyboard and accessibility services | Open, search, rename, Save As, browse, extract, sort, Files | Verify the saved copy, extracted bytes, pinning and focus return from Files search | V · [x64 through close](../../screenshots/windows-workspace/README.md#pinning-and-keyboard-navigation-through-close) |
| Hide or reorder toolbar | Customize toolbar | Hide toolbar or remove Extract, Ctrl+Shift+P, unzip | Extract all remains reachable. Extract selected needs a selection. Escape writes nothing | V · [x64 in two configurations](../../screenshots/windows-workspace/README.md#hidden-and-customized-toolbar) |
| Document ownership | Raise an open document | Reopen North, cancel close in foreground and when minimized, return to South | No duplicate window, no change to South’s filter or destination on cancel | V · [x64 two documents](../../screenshots/windows-workspace/README.md#two-document-windows) |
| Screen reader and contrast | VoiceOver | Narrator, Tab, Ctrl+1, Ctrl+2 and Ctrl+Comma | Hear file, position, state, level in Outline, checksum algorithm and General tab | V · [x64 Speech recap](../../screenshots/windows-workspace/README.md#narrator-in-a-windows-contrast-theme) |
| Focus after a native context menu | Platform keyboard navigation | Shift+F10, Escape, F10 twice | File heading, then the original selected tree item | V · [x64 focus trail](../../screenshots/windows-workspace/README.md#immediate-f10-after-shiftf10) |
| Extract with a screen reader | Platform accessibility services | Narrator in a Windows contrast theme | Hear scope, action, result and Done. After dismissal the selection remains and Inspector has focus | V · [x64 speech and bytes](../../screenshots/windows-workspace/README.md#narrator-through-extraction-and-the-first-late-arrival-observation) |
| Late conflict after two decisions | Shared planner | Preflight, revalidate before extraction | Another file appears at a planned path. Do not start the write | V · [Linux CLI](../../screenshots/windows-workspace/linux/outputs.json), [x64 desktop and six files](../../screenshots/windows-workspace/README.md#late-collision-and-verified-folder-choice) |
| Text size independent of DPI | Platform font preferences | Change text to 175% and relaunch | Field moves below the strip and grows. Restore user preference. Verify the same search and extraction | V · [x64 at 96 DPI](../../screenshots/windows-workspace/text175-fixed/routes.json) |

## Regression scenarios

These are the [eleven acceptance scenarios](https://github.com/stokaro/arcforge/issues/1200#8-delivery-and-acceptance). Each link identifies the portion exercised. The [Windows 11 ARM64 replay](../../screenshots/windows-workspace/README.md#field-notes-on-the-arm64-client-after-the-rename-changes) also covered the filter, collapsed selection, Inspector round trip and saved image rename. Both architectures produced the same ZIP hash. A shared Rust test alone cannot establish focus, native dialog ownership or speech on Windows.

| Scenario | Evidence | Further observation |
| --- | --- | --- |
| Alpine lake.png in Preview, Info and Hex | [Preview](../../screenshots/windows-workspace/edits/image-Preview.png), [Info and CRC32](../../screenshots/windows-workspace/edits/image-Info.png) and [Hex](../../screenshots/windows-workspace/edits/image-Hex.png) show the same selected row and 2,667,590 verified bytes | Repeat on Windows 10 |
| Three images, placement and folder structure | [Short and expanded previews and file checks](../../screenshots/windows-workspace/win11-arm64/field-notes.json), [placement and folder combinations](../../crates/ui-egui/src/tests/extraction_sheet.rs) | [Verified on both Windows 11 ARM64 executable routes](../../screenshots/windows-workspace/README.md#three-files-by-keyboard-and-a-drop-into-projects), including all four layouts |
| Collapse a parent over a selected row and press Delete | [Focus on the unselected parent](../../screenshots/windows-workspace/edits/field-notes.json) and [the four original children after Delete](../../screenshots/windows-workspace/edits/expanded-after-delete.png) | Repeat with Narrator |
| Four matches, one selection, then zero | [One selected row](../../screenshots/windows-workspace/edits/search-selected.png), [zero matches](../../screenshots/windows-workspace/edits/search-cleared-selection.png) and [single result extraction](../../screenshots/windows-workspace/results/routes.json) | Repeat with Narrator |
| Rename, sort, undo, redo, save and reopen | [Braies.png, the original name after Undo and the saved copy](../../screenshots/windows-workspace/README.md#hiding-a-selection-and-saving-a-sorted-rename) with twelve verified members | Repeat on Windows 10 |
| Cancel one decision, retry, then handle a third file | [x64 native review and all six files](../../screenshots/windows-workspace/late/field-notes.json), [Windows 11 ARM64](../../screenshots/windows-workspace/edits-arm64/field-notes.json) and [CLI comparison](../../screenshots/windows-workspace/linux/outputs.json) | Repeat on Windows 10 |
| Edit a nested ZIP and cancel the parent save | [Nested archive tests](../../crates/ui-egui/src/tests/nested_archives.rs) cover duplicate parent names, a separate verified child file, a cancelled parent replacement, retry, undo and recovery | [Windows 11 ARM64 replacement question, cancellation and Undo](../../screenshots/windows-workspace/README.md#filtering-the-selection-and-cancelling-the-parent-save). Repeat on Windows 10 |
| Switch documents with a background job waiting | [Extraction job tests](../../crates/ui-egui/src/tests/extraction_sheet.rs) pin the archive and job ID across a document switch, password retry and late conflict. [Activity tests](../../crates/ui-egui/src/tests/activity.rs) check retained output | Observe the waiting prompt and a stop near completion in a packaged build |
| Browse 100,000 rows and move between displays | [Large archive](../../screenshots/windows-workspace/large/large.json) and [monitor move](../../screenshots/windows-workspace/menus/replay.json) | Repeat with a preview in flight during a document switch |
| Menu input while searching | [Search, Alt+F and Escape](../../screenshots/windows-workspace/win11-arm64/field-notes.json), [heading change](../../screenshots/windows-workspace/documents/replay.json), [immediate F10](../../screenshots/windows-workspace/focus/replay.json) | Repeat with client DPI and input methods |
| Keyboard and speech under contrast | [Keyboard](../../screenshots/windows-workspace/pins/replay.json), [Narrator speech and extraction](../../screenshots/windows-workspace/spoken/narrator.json) | [Three-file keyboard workflow and nine spoken checkpoints](../../screenshots/windows-workspace/README.md#narrator-through-conflicts-and-save-as) on Server x64. Repeat on client Windows |

## Code and CLI checks

See also the [100,000-entry Windows comparison](../../screenshots/windows-workspace/README.md#large-archive-comparison) for first row, wheel, End, Home and working set on the same display.

The application code and Rust tests below are at 5d8d16dfbe1fd8cb5fa8fbbe3a6a334572e40e32. Later evidence commits and desktop observers are tracked by the [capture notes](../../screenshots/windows-workspace/README.md). These checks ran on Debian 13 x86-64 with Rust 1.100.1.

| Command | Observed result |
| --- | --- |
| `cargo xtask check` | Exit 0 including the final all-features build. Summed test summaries give 6,907 passed and 38 ignored. A native temporary directory under /var/tmp supports permissions and ACL tests. Two self-spawning tests in a prior concurrent run lost the previous test binary. Both passed separately and again in the complete run. |
| `cargo test --locked -p arcforge-ui-egui --all-features --lib windows_` | Both new extraction tests failed before the placement and preference changes. All 31 focused tests passed on the updated code. The complete run also checked the Settings save and reload cycle. |
| `cargo check --locked --tests --target x86_64-pc-windows-msvc -p arcforge-ui-egui -p arcforge-platform-windows -p arcforge --features arcforge/native-capture` | Exit 0 for the x64 MSVC target. Native observations are listed separately. |
| `cargo tree --locked -p arcforge --target x86_64-pc-windows-msvc --edges normal --prefix none` | No WinUI, XAML or Windows App SDK package. The Cargo manifests, lockfile and installer manifests are unchanged from 1106d2c. |
| `python3 -B scripts/check_workspace_outputs.py --cli target/debug/afc` | The [recorded digests](../../screenshots/windows-workspace/linux/outputs.json) matched after the final build. Covers clean extraction, cancellation, retry, a late collision and Keep both, Skip and Replace. |

### Further verification

[CI 52489899252](https://github.com/stokaro/arcforge/actions/runs/52489899252) ran the shared automation contract on the merge of 41145d2441f32f959671c5cdab1e4c955d58e7f1 and 1106d2c. All six native jobs passed that step, including the independent CLI output comparison. The inputs and expected digests are in [check_workspace_outputs.py](../../scripts/check_workspace_outputs.py). The table records individual steps, not overall job conclusions.

| Platform | x64 | ARM64 |
| --- | --- | --- |
| Windows | [Server 2025](https://github.com/stokaro/arcforge/actions/runs/52489899252/job/162390126035) | [Windows 11](https://github.com/stokaro/arcforge/actions/runs/52489899252/job/162390125912) |
| macOS | [Intel](https://github.com/stokaro/arcforge/actions/runs/52489899252/job/162390125951) | [Apple silicon](https://github.com/stokaro/arcforge/actions/runs/52489899252/job/162390126097) |
| Linux | [x86-64](https://github.com/stokaro/arcforge/actions/runs/52489899252/job/162390126005) | [AArch64](https://github.com/stokaro/arcforge/actions/runs/52489899252/job/162390126026) |

Two later steps failed. The Windows ARM64 gallery waited for an open Files pane at 450 points even though it had folded. The observer now requires a folded pane at that width on Windows, checks the list and Inspector widths, and checks restoration. In the Linux x64 speech artifact both New Archive controls were spoken and the replay JSON reported success, but cleanup raced the document portal. The script now waits for the private mount to disappear and fails on timeout. Neither failed job counts as a full pass.

On Debian 13 x64 with Rust 1.100.1, the next full run covering system text size passed 6,909 tests with 38 ignored. After the Files adjustment, `cargo test --locked -p arcforge-ui-egui --all-features --lib -- windows_ favorites` passed 38 tests. The folded pane test failed at 450 points before the fix and passed afterwards. The Settings and zoom observers passed seven tests with `cargo test --locked -p xtask --bin xtask -- gui_capture::choices zoomed_workspace`. Both `cargo clippy --locked -p xtask --all-targets -- -D warnings` and the x64 MSVC target Clippy check for the app, UI and Windows platform tests passed.

The [two application architectures on Windows 11 ARM64](../../screenshots/windows-workspace/README.md#two-executable-architectures-on-the-windows-11-arm64-host) each passed the desktop replay and 1,502 UI tests with four ignored. Linux x64 passed 6,910 tests with 38 ignored at 4cc6f37. The [native gallery](../../screenshots/windows-workspace/README.md#native-zoom-progress-creation-and-error-windows) subsequently verified the zoom sequence and captured the creation, writing and error windows before stopping at scene 79.

The [packaged CLI comparison](../../screenshots/windows-workspace/README.md#packaged-outputs-across-operating-systems) on merge commit 4728f4c includes 72 created outputs, 71 independent readings and one missing independent RAR reader on Linux ARM64. The x64 MSVC target Clippy gate passed on d8e3e1c with native-capture and tests. The Linux command `cargo test --locked -p arcforge-ui-egui --lib -- windows_ the_forms_name_only_limits_that_exist` passed 36 tests. The new warning and limits test failed first with no policy and then with the policy below the viewport. The current order keeps the warning visible even after folding options.

The [Windows gallery rerun](../../screenshots/windows-workspace/README.md#complete-windows-gallery-replay) completed all 175 repository scenes at f017d5b. This covered both sides of the resize, RAR, Settings and the native dialogs. The keyboard and pointer [three-file replays](../../screenshots/windows-workspace/README.md#three-files-by-keyboard-and-a-drop-into-projects) also ran the long shared destination prefix case. Its new egui test reproduced the truncated names before the fix. At 9a1b011, `cargo test --locked -p arcforge-ui-egui --lib -- expanding_four_paths_then_removing windows_` passed all 36 selected tests and Clippy passed for x64 MSVC with test targets.

At 2b2f808 the [temporary filter](../../screenshots/windows-workspace/filter/filter-applied.png) narrowed three selected entries to two verified paths. The original egui button test failed before implementation. The Debian x64 run of `cargo test --locked -p arcforge-ui-egui --lib -- windows_ expanding_four_paths_then_removing` passed all 39 selected tests. The new tests also checked both bytes and membership on disk, a zero result and a cancelled change to automatic placement. The x64 MSVC target Clippy check with tests and native-capture passed.

## Reproduction and follow-up

Create a new fixture directory with `python3 scripts/windows_workspace_fixtures.py /tmp/field-notes --large`. Keep the existing workspace-demo.zip control. The new scene includes four 2400 × 1800 PNGs, a PDF, text and two already occupied names under Projects. Nested.zip contains an editable child. Collisions.zip puts two basenames in distinct folders. Duplicates.zip repeats the same name with different bytes. Names.zip and Protected.7z use the repository's name evidence and AES header fixtures. Large.zip has 100,000 numbered entries.

The PR author tracks U items on [#1200](https://github.com/stokaro/arcforge/issues/1200). Record Windows 10 and Windows 11 x64 client runs, packaged scaling, client keyboard and Narrator results, and the same Mac inputs before closing. A prior client screenshot does not establish a result for a changed route.
