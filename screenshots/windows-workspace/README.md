# Windows workspace

[191 design states and linked evidence](SCENES.md) · [Regression scenarios](../../docs/verification/windows-workspace.md#regression-scenarios) · [Narrator and keyboard workflow](#narrator-through-conflicts-and-save-as)

## Comparing document controls

[Application captures](design-controls-x64/README.md) · [Measurements](design-controls-x64/dimensions.md) · [Windows run](https://github.com/stokaro/arcforge/actions/runs/52832999996)

The split button in [B02](design-controls-x64/B02.png) spans x 353–593 and y 86–131. The preview spans x 1098–1511. Its top edge is one pixel lower than in the reference. The system caption buttons remain 15 pixels higher. [D03](design-controls-x64/D03.png) shows the checkbox layout, common parent and file icons, collapsed output list and size of the three selected files. These are native desktop frames from the verification branch. The later change to expanded lists with more than nine Files rows is outside these scenes.

## Original window dimensions

[Five native frames with source and hashes](design-reference-x64/README.md) · [B02 measurements](design-reference-x64/dimensions.md) · [Run 52828143753](https://github.com/stokaro/arcforge/actions/runs/52828143753)

[Archive](design-reference-x64/B01.png) · [Selected image](design-reference-x64/B02.png) · [Text](design-reference-x64/C05.png) · [Checked member](design-reference-x64/H01.png) · [Extraction review](design-reference-x64/D03.png)

## Windows visual comparison

[Windows 11 Enterprise ARM64](design-arm64/README.md) · [Windows Server 2025 x64](design-x64/README.md) · [Native desktop run](https://github.com/stokaro/arcforge/actions/runs/52811594385)

| Document state | x64 | ARM64 |
| --- | --- | --- |
| One entry, Ctrl+T, compare with the [earlier Explorer capture](https://github.com/stokaro/arcforge/blob/76511a260907d0793370d1a0fd361390875b247b/screenshots/windows-workspace/contrast-installer-x64/05c-explorer-test.png) | [Test](design-x64/sample-test.png) | [Test](design-arm64/sample-test.png) |
| B01 · Root, Info | [Archive](design-x64/light-overview.png) | [Archive](design-arm64/light-overview.png) |
| B02 · Selected image | [Preview](design-x64/light-preview.png) | [Preview](design-arm64/light-preview.png) |
| H01 · Test, select the image and switch to Info | [Member](design-x64/light-member-info.png) | [Member](design-arm64/light-member-info.png) |
| Same selection in Hex | [Hex](design-x64/light-member-hex.png) | [Hex](design-arm64/light-member-hex.png) |
| D03 · Review before writing | [Output](design-x64/light-output.png) | [Output](design-arm64/light-output.png) |
| Dark appearance, keyboard | [Output](design-x64/dark-output.png) | [Output](design-arm64/dark-output.png) |

These are complete native windows. The linked drivers record DPI, build and source commit. The installer reproduces the one-entry case by invoking a registered Explorer action. The visual comparison prepares the same member bytes and runs Test from the keyboard. Earlier captures below record the respective historical revisions.

## First interactive pass

[Windows type scale run 52390516401](https://github.com/stokaro/arcforge/actions/runs/52390516401) built and drove b7841ac42303ea1746468b109ebe1af3c03f17a8. These are original window captures including the caption. Windows Server 2025 Datacenter x64 24H2 (26100.34034), 1920 × 1080 desktop, standard debug desktop executable with native capture support, isolated portable settings. No design images are used here.

Run the Windows type scale workflow with `live_workspace=true`. [The driver](../../scripts/capture_field_notes.ps1) generates [Field notes.zip](../../scripts/windows_workspace_fixtures.py) in a fresh directory. [Field notes manifest](field-notes.json) records input and binary hashes, dimensions and DPI. Each row is 1102 × 701 physical pixels at 96 DPI.

| Action | Light | Dark |
| --- | --- | --- |
| Open the archive | [Open](light-open.png) | [Open](dark-open.png) |
| Expand Illustrations, select Alpine lake.png while PNG decoding is in progress | [Loading](light-preview.png) | [Loading](dark-preview.png) |
| Extend twice with Shift+Down | [Three selected](light-three.png) | [Three selected](dark-three.png) |
| Click Extract 3 files | [Output preview](light-output.png) | [Output preview](dark-output.png) |
| Expand More options | [Policies](light-options.png) | [Policies](dark-options.png) |

Escape returned to the selection in both themes. The driver checked that First light.png remained selected, that the two candidate output directories were absent and that the input digest was unchanged. This sequence stops before any write.

The list, heading and bottom status stay separate. The Inspector retains its width when controls expand, the footer stays visible and the lower paths scroll. Thin strokes on the toolbar and the low contrast of unavailable controls warrant further review. The highlighted rows retain their accent and legible names. The first light loading capture includes a stray hover label. The preview metadata appears before decoding finishes. Output paths mix Windows and archive separators. These are observations of this revision, not acceptance of these states.

[Scale replay](replay.json) records the separate Live display scale.zip control in the same process across three DPI states, including bounds, selection and native menu checks. Inspect the window and menu at [100%](01-original-100.png) ([File](01-original-100-file-menu.png)), [150%](02-scaled-150.png) ([File](02-scaled-150-file-menu.png)) and [100% again](03-restored-100.png) ([File](03-restored-100-file-menu.png)). This server run does not cover client editions, ARM64 or a screen reader.

## Settings return regression

[Run 52393818394](https://github.com/stokaro/arcforge/actions/runs/52393818394) exercised 97961e4a3275b77e9c0c0097bd0f6d46e51c3b17 on the same x64 Server image, light appearance, 96 DPI, 1102 × 701 including the caption. See [manifest and error](settings/field-notes.json). The driver now waits for image decoding. The [verified PNG preview](settings/light-preview.png) sits above the Inspector properties. The [three outputs](settings/light-output.png) use Windows separators. The [cancelled draft](settings/light-cancel.png) leaves the selection. Ctrl+, opens the [searchable Settings page](settings/light-settings.png) in place. Its search focus ring, page names and General controls are visible.

This run **failed on Escape**. The first implementation read the viewport while holding the egui context write lock during page cleanup. No dark write or DPI replay completed in this run.

## Caption menus and New archive

[Run 52393827380](https://github.com/stokaro/arcforge/actions/runs/52393827380) tested the merge tree fdef4c68a97b57162b7e9130d01ac4e11bdbb00c for 97961e4. Both probes record the same EXE SHA-256. Windows Server 2025 x64 26100.34034, debug desktop, light.

- [Menu replay](menus/replay.json) started at 640 × 520 logical pixels. Reveal the headings with F10, click File and switch menus by pointer at [96 DPI](menus/edit-primary.png), [144 DPI](menus/edit-second.png), near the work area edge and [back at 96](menus/edit-back.png). The script checks the native popup contents and clipping at the edge as well. The popup sits under the active group, with commands and shortcuts aligned across the two scales.
- [Narrator speech and focus](menus/narrator.json) on the 1024 × 768 desktop. Open New archive with Field notes.txt. [Short](menus/short.png) shows the focused prefilled name. Tab to More options and press Space for [full](menus/full.png). The name and options fit the native forms. Speech recap includes the name and both button states. No extraction speech is inferred.

Use the Windows title menus and short forms workflow, including the interactive NarratorReading and CaptionMenus steps. It uses disposable inputs and the system narrator.

## Successful write, Settings return and keyboard search

[Run 52395000059](https://github.com/stokaro/arcforge/actions/runs/52395000059) built and drove 25b42686b1fe8688496b5cb67b6feec7f1d0592d, debug desktop, Windows Server 2025 x64 24H2 26100.34034, 1920 × 1080. The [Field notes manifest](verified/field-notes.json) contains the original input, EXE and three verified file hashes. Each theme uses its own empty parent. Frames include native chrome, 1102 × 701 at 96 DPI, together with the owned popups when visible.

| Steps in the running product | Light | Dark |
| --- | --- | --- |
| Open Field notes.zip | [Archive](verified/light-open.png) | [Archive](verified/dark-open.png) |
| Expand Illustrations, select Alpine lake.png and wait for verification | [Preview](verified/light-preview.png) | [Preview](verified/dark-preview.png) |
| Shift+Down twice | [Three selected](verified/light-three.png) | [Three selected](verified/dark-three.png) |
| Click Extract 3 files | [Paths](verified/light-output.png) | [Paths](verified/dark-output.png) |
| Expand More options | [Options](verified/light-options.png) | [Options](verified/dark-options.png) |
| Escape, verify selection and no writes | [Cancel](verified/light-cancel.png) | [Cancel](verified/dark-cancel.png) |

**Dark.** Open the plan again and press Extract. [The native completion report](verified/dark-complete.png) shows 3 of 3, 7.6 MiB, one directory and unchanged source. The driver enumerated the actual folder and hashed each file and its ZIP member independently. The native report uses the OS dialog theme over the dark workspace.

**Light.** Ctrl+, opens [Settings](verified/light-settings.png). Escape returns to the three selected files. Ctrl+F and `.png` show [four image hits and the enclosing folder](verified/light-search.png). Alt+F opens [File](verified/light-menu.png). Escape returns focus to the intact query. The active menu shortens the caption, leaving the query and the real system buttons visible. The archive overview could explain a multiple selection more clearly.

**Live scale control.** The same run used the separate Live display scale.zip input. [Replay data](verified/replay.json) includes dimensions, control bounds and menu observations at [100%](verified/01-original-100.png), [150%](verified/02-scaled-150.png) and [100% restored](verified/03-restored-100.png). The corresponding File captures are [initial](verified/01-original-100-file-menu.png), [scaled](verified/02-scaled-150-file-menu.png) and [restored](verified/03-restored-100-file-menu.png).

## Scale, contrast and pending edits

[Run 52398538529](https://github.com/stokaro/arcforge/actions/runs/52398538529) exercised 4ca8f9a2c9f66c922da82d9673eb1f0572035823 on Windows Server 2025 x64 24H2 (26100.34034), 1920 × 1080. The debug desktop EXE had native capture enabled. The [live replay](desktop/replay.json) and [Field notes manifest](desktop/field-notes.json) identify the same binary. Reproduce with the live workspace option of the Windows list text workflow. All these Windows frames include native chrome.

- In Field notes.zip select the first three images as above. Expanding More options now keeps all three preview paths above the policy controls in [light](desktop/light-options.png) and [dark](desktop/dark-options.png) at 96 DPI, 1102 × 701. The last options scroll separately from the action row.
- The same Live display scale.zip window went from 100% to 150%, back to 100%, then to [125%](desktop/04-scaled-125.png) (1902 × 1010) and [100%](desktop/05-restored-100.png) (1850 × 981). Alt+F opens the native File menu at [125%](desktop/04-scaled-125-file-menu.png) and [100%](desktop/05-restored-100-file-menu.png).
- At 96 DPI resize to [706 × 563](desktop/06-narrow.png) and open [File](desktop/06-narrow-file-menu.png). The Files pane collapses, the Inspector stays visible and the default automatic layout drops the Modified column. Switch Windows to [high contrast](desktop/07-contrast.png) and check the [native menu](desktop/07-contrast-file-menu.png) at 720 × 570. The yellow caption, cyan focus and system borders are visible. Restore the original Windows theme.
- Select Guide.txt, F2, Ctrl+A, type Trip.txt and press Enter. [The pending bar](desktop/08-pending.png) offers Undo and Save. Ctrl+Z, Ctrl+Y and Ctrl+Z follow the selected name and [remove the pending state](desktop/09-undone.png). The ZIP hash stayed unchanged. This sequence stops before Save.

## Linux peer and file comparison

Debian 13.7 x86_64, source 4ca8f9a, debug desktop built with `cargo build --locked --workspace --all-features`. The EXE SHA-256 was `205d4428a875244625e5654d67b736e40cb888cf8f154bfd994c05610350f952`. Use a fresh portable home with light appearance, a 1100 × 700 client and UTC. These original 1280 × 800 X11 root captures include the Openbox frame, Xvfb at 96 DPI, software OpenGL, with D-Bus and a separate home. Drive the running window with xdotool and capture with `import -window root`.

[Open Field notes.zip](linux/open.png), press Ctrl+F and type [`.png`](linux/search.png). Press Enter and Down twice to [inspect Alpine lake.png](linux/preview.png). Hold Shift and press Down twice for [three selected](linux/three.png). The last shot catches the next preview in flight. The Inspector stays beside the list and the status bar reports three selected. The right edge clips the Ratio column at this width.

`python3 -B scripts/check_workspace_outputs.py --cli target/debug/afc` independently extracts the same selection with the Linux CLI. [Input and output hashes](linux/outputs.json) match the Windows GUI for the archive and each of the three clean outputs. In a separate occupied destination, dry runs report two, one and two unresolved paths across a partial decision and retry. A third file created after review blocks writing the whole set. The resolved run keeps both copies of Alpine lake, skips Blue hour and replaces First light. The probe checks the resulting names and bytes, and the original archive hash. These conflict checks exercise the CLI and shared archive code.

## macOS control

[Native GUI run](https://github.com/stokaro/arcforge/actions/runs/52395006497/job/162069123332) on macOS 26.7.3 (25G342) ARM64, merge c2e6797377b815b99e3b8b21afbca2e913038a26 for 25b4268, debug desktop with native capture. Use the existing `cargo xtask gui-capture` control with workspace-demo.zip, TextEdit and outline scroll enabled. The [selected manifest records](macos/selected-scenes.json) retain the original PNG hashes and window sizes. Native screencapture, light, 1600 × 1200 desktop at 1×. The 1280 × 800 windows include the title bar. The report is its own 260 × 268 window.

[Filter](macos/159-filtered-workspace-native-window.png) · [PNG preview](macos/02-image-preview-native-window.png) · [Staged rename](macos/13-staged-rename-native-window.png) · [One of two conflicts resolved](macos/36-extract-conflicts-native-window.png) · [Writing](macos/127-extract-writing-progress-native-window.png) · [Cancellation](macos/113-extract-progress-canceled-native-window.png) · [Editor extraction report](macos/126-editor-extract-report-native-window.png) · [Nested save](macos/131-nested-parent-saved-native-window.png)

The conflict sheet keeps Extract disabled with only one choice made. The preview and status fit alongside the outline. The GUI job completed, including an independently verified external edit and extraction. The separate packaged App Store split WIM and VoiceOver New archive probes failed in this CI run. These Mac controls use different data from the three-image Windows and Linux comparison.

## 200% Windows text

[Run 52476931449](https://github.com/stokaro/arcforge/actions/runs/52476931449) built fec2d9ec35887c10d106da116bca5150e8dd36a7 for Windows Server 2025 x64. Dispatch the Windows list text workflow at 192 DPI with type-demo.zip. [Build and scene](dpi200/capture-run.json) · [Comparison](dpi200/desktop/comparison.json). These are original client-area captures including the app-drawn caption, without the outer native frame.

| Theme | Arcforge | Native reference | Measured comparison |
| --- | --- | --- | --- |
| Light | [Client](dpi200/desktop/arcforge/arcforge-light.png) | [List view](dpi200/desktop/native-light.png) | [Stems 1.00 and 0.98](dpi200/desktop/compare-light.png) |
| Dark | [Client](dpi200/desktop/arcforge/arcforge-dark.png) | [List view](dpi200/desktop/native-dark.png) | [Stems 1.00 and 0.99](dpi200/desktop/compare-dark.png) |

The two pairs match the [main control](https://github.com/stokaro/arcforge/actions/runs/52476523554). In [the earlier run](https://github.com/stokaro/arcforge/actions/runs/52398199498) a Data tooltip overlapped the Documents sample in dark mode. The driver now parks the pointer outside the samples. The thresholds are unchanged.

## Conflict decisions and Save As

[Run 52477582793](https://github.com/stokaro/arcforge/actions/runs/52477582793) used 1988073d50ce48ee2065f3371dee138f8678781f and the live workspace option on Windows Server 2025 x64 24H2. Native chrome, 100%, debug with native capture. The [Field notes](conflicts/field-notes.json) and [live replay](conflicts/replay.json) probes completed. The separate keyboard probe stopped at its F10 assertion and the header unit test matched the Inspector label.

1. In dark mode, extract the three illustrations, dismiss Done, then repeat against the same directory. [Review the three conflicts](conflicts/conflicts-cancel-plan.png). Choose Skip for one file. [One decision](conflicts/conflicts-partial.png) leaves Extract disabled. Escape preserves all three files.
2. [Review again](conflicts/conflicts-resolve-plan.png). The old decision is gone. [Apply Keep both to all](conflicts/conflicts-ready.png) and extract. [Done](conflicts/conflicts-complete.png) reports the new writes. The driver checked names and bytes of all six files, including the three numbered copies.
3. In Live display scale.zip, rename Guide.txt to Trip.txt, undo, redo, undo, then rename it to Notes.txt. Ctrl+Shift+S opens the [system picker](conflicts/10-save-as.png). [Saved notes.zip](conflicts/11-saved.png) contains only Notes.txt. Independent Python zipfile reads of both downloaded ZIPs passed CRC checks and confirmed identical member bytes and both recorded archive hashes.

## Windows 11 ARM64

[Native ARM64 job 162348428466](https://github.com/stokaro/arcforge/actions/runs/52478936972/job/162348428466) passed for dffa4a31c4229a1742398726f6c4b01b3fa76941 including 1,492 UI tests, 4 ignored. The x64 keyboard and benchmark jobs in that run failed at separate steps described below. Debug desktop with native capture, aarch64-pc-windows-msvc, windows-11-arm image win11-vs2026-arm64, 25H2 build 26200.10251. The registry product string still says Windows 10 Enterprise. The image and build identify Windows 11. Display 1024 × 768, full 946 × 679 native frames at 96 DPI. No clipping at the right screen edge.

Run the live workspace workflow, Field notes job. [Manifest with SHA-256, frame sizes and checks](win11-arm64/field-notes.json). The input ZIP and all three extracted images match the x64 and Linux hashes. Open Illustrations and select Alpine lake.png. The ARM image uses a generic Shell page icon for PNG files. The Inspector decodes the image. Shift+Down twice shows 3 files, 8,004,321 bytes and a separate compressed size, replacing the focused file preview. The selected rows, column headers, right pane and action buttons fit together. Widening the preview of long paths still requires resizing the Inspector.

| Step | Light | Dark |
| --- | --- | --- |
| Open | [Window](win11-arm64/light-open.png) | [Window](win11-arm64/dark-open.png) |
| Inspect the first image | [Preview](win11-arm64/light-preview.png) | [Preview](win11-arm64/dark-preview.png) |
| Select three | [Aggregate](win11-arm64/light-three.png) | [Aggregate](win11-arm64/dark-three.png) |
| Review the actual paths | [Short](win11-arm64/light-output.png) | [Short](win11-arm64/dark-output.png) |
| More options | [Expanded](win11-arm64/light-options.png) | [Expanded](win11-arm64/dark-options.png) |
| Escape, destination unchanged | [Cancel](win11-arm64/light-cancel.png) | [Cancel](win11-arm64/dark-cancel.png) |

Then use Ctrl+, for [Settings](win11-arm64/light-settings.png), Escape and Ctrl+F to [filter](win11-arm64/light-search.png) before [Alt+F](win11-arm64/light-menu.png). The query survives. In dark mode [write the files](win11-arm64/dark-complete.png), [repeat into the occupied destination](win11-arm64/conflicts-cancel-plan.png), [choose once](win11-arm64/conflicts-partial.png), cancel, [start again](win11-arm64/conflicts-resolve-plan.png), [Keep both](win11-arm64/conflicts-ready.png) and [finish](win11-arm64/conflicts-complete.png). The driver verifies all six files.

## Keyboard and focus

[Native run 52479177845](https://github.com/stokaro/arcforge/actions/runs/52479177845) at fe5442b60983dca3663ff48a10437172112fc056, Windows Server 2025 x64 24H2 (26100.34034), 1920 × 1080 at 96 DPI, light, desktop debug build with native capture. The main window is 922 × 611 including the caption. [The replay](keyboard/replay.json) records the inputs, UI Automation focus requests, pointer motion for hover assertions, output checks and failures. Reproduce with live workspace and keyboard only, Desktop smoke.zip.

[Startup](keyboard/00-empty-start.png) · [Ctrl+O](keyboard/01-system-open.png) · [Search](keyboard/03-search.png) · [Rename](keyboard/04-rename-staged.png) · [Save As](keyboard/05-system-save-as.png) · [Extract all](keyboard/07-extract-menu.png) · [Browse](keyboard/08-extraction-folder.png) · [Options](keyboard/09-extraction-options.png) · [Confirmation](keyboard/10-extract-confirmation.png) · [Completed](keyboard/11-extraction-complete.png) · [Sort](keyboard/11-sort-by-size-menu.png) · [F10](keyboard/12-menu-bar.png) · [Escape](keyboard/12-menu-closed.png) · [Files menu](keyboard/13-files-item-menu.png) · [Open from Files](keyboard/13-files-opened.png)

The file operations completed, including an independent check of both extracted member bytes. Escape returned to Guide.txt where the old assertion expected the File heading. The later hover check looked for Help with the headings hidden. The replay failed before pinning. In the separate [first 100,000-entry comparison](https://github.com/stokaro/arcforge/actions/runs/52478936972/job/162348428393), the main build exposed the first row in 3,251 ms but did not select the last row on End. The comparison stopped there. Subsequent code adds Windows Home, End and paging, and compares wheel input common to both builds.

## Hidden and customized toolbar

[Native x64 run 52481516804](https://github.com/stokaro/arcforge/actions/runs/52481516804/job/162357001510) at 00ea285effc0777f0bc5c1dc4721bd2bb6d5c825 ran the [toolbar check](../../scripts/check_windows_workspace_routes.ps1). Debug with native capture, Windows Server 2025 x64 24H2 (26100.34034), light, 1920 × 1080 at 96 DPI, 1002 × 641 window including the native frame. [Results](routes/routes.json).

| Scenario | Open Command catalog.zip | Ctrl+Shift+P, type unzip | Enter |
| --- | --- | --- | --- |
| Toolbar hidden | [Fallback headings](routes/hidden-open.png) | [Enabled result](routes/hidden-synonym.png) | [Two paths](routes/hidden-review.png) |
| Custom text labels, five items and no Extract button | [Reordered strip](routes/custom-open.png) | [Same result](routes/custom-synonym.png) | [Same paths](routes/custom-review.png) |

Both runs selected Extract all with no selection, left Extract selected disabled, and returned without writing on Escape. The toolbar check passed. The separate keyboard script reached Files but timed out on F10 following a native Shift+F10 context menu.

## Two document windows

[Native x64 run 52480113903](https://github.com/stokaro/arcforge/actions/runs/52480113903/job/162352316959) built d8aaf2c29e1afbed165055143a33ceafb1e7a039 and ran the two-document replay. [Steps and EXE hash](documents/replay.json). Debug with native capture, Windows Server 2025 x64 24H2, 1920 × 1080, 100%, light, native frames. The first window is 902 × 701, the second is 1282 × 801 and each owned confirmation is 352 × 170.

Stage a [North rename](documents/01-first-document-staged.png), [filter South](documents/02-second-document-filtered.png), then [open North again](documents/02b-raised-by-second-launch.png) to raise the existing document. Close North from the [foreground](documents/03a-owned-close-question.png) and [while minimized](documents/03b-minimized-close-question.png), cancelling each time. After closing North, [South keeps its query](documents/03-second-document-after-closing-first.png). Switch from File to Edit [by pointer](documents/04-edit-hover.png) and [by keyboard](documents/05-edit-by-key.png), then wrap through Help to Archive. Choose Extract all and Browse. Review the [short](documents/06-extract.png) and [expanded](documents/07-extract-options.png) panes. Escape leaves the directory empty. The window test passed. The other steps in this run stopped at the former File tab label and at a Narrator startup timing error.

## Narrator in a Windows contrast theme

[Run 52483075202](https://github.com/stokaro/arcforge/actions/runs/52483075202/job/162362262923) at 992f59c65d3cde8900c8a5c9b13b12f6289ba3f7. Debug with native capture, Windows Server 2025 x64 24H2 (26100.34034), 1920 × 1080 at 96 DPI, native chrome. The 976 × 659 window uses the system title and the menu and Search archive below it. The focused row has a white outline on cyan. The full filename is in the Inspector and in the path below the list. The separate Speech recap is 660 × 500.

Use the accessibility option of the Windows list text workflow. The [Narrator probe](../../scripts/check_windows_narrator_reading.ps1) reads Narrator's own Speech recap. [Recorded speech, UI Automation focus, fixture and binary](narrator/narrator.json). The desktop returned to its original contrast setting.

- Down selects [Workspace speech proof.txt](narrator/01-row-focus.png). Narrator spoke the name, “1 of 2 level 1, selected”. The [Info control](narrator/02-checksum-focus.png) was spoken as “Checksum algorithm, CRC32, combo box, collapsed”.
- Ctrl+1 moved to the [List](narrator/03-list-row-focus.png). The row kept its position and selection without the tree level. Ctrl+2 [restored the Outline](narrator/04-round-trip-inspector.png). Tab into Files announced Downloads as expanded and selected.
- Ctrl+, and Tab reached the [General tab](narrator/05-settings-focus.png). [Speech recap](narrator/06-speech-recap.png) includes search, Files, all Inspector tabs and the Settings control.

The speech check and two-document test passed. The separate UI Automation audit expected a document tree on the Settings page and a single notice even after Desktop and Downloads were both expanded and empty. Those assertions failed. This speech replay does not cover every extraction decision or job result.

## Pinning and keyboard navigation through close

[Run 52484859977](https://github.com/stokaro/arcforge/actions/runs/52484859977/job/162368195878) at b779003202a34c06d37a0cbeae5e997694f4db61 passed all 23 steps in the [replay](pins/replay.json) and both toolbar configurations. Debug with native capture, Windows Server 2025 x64 24H2 (26100.34034), light, 1920 × 1080 at 96 DPI, 922 × 611 native frame, 961 × 611 with the picker. Use the live workspace and keyboard only switches with Desktop smoke.zip. Input includes SendInput, accessibility focus on rows and a heading, and pointer movement for hover checks. There are no mouse clicks.

[Files selection](pins/13-files-moved-on.png) · [Unavailable command](pins/13-unpin-reason.png) · [Pin a folder](pins/13-pin-folder.png) · [Pinned folders](pins/13-pinned-folders.png) · [Opened ZIP](pins/13-archive-with-pins.png) · [Ctrl+W](pins/14-closed.png)

Escape from Search Files returned focus to the selected Files pane.zip tree item at level three. Enter, Alt+Up, Alt+Left and Alt+Right navigated between Folder and its parent. After close, both the original and the saved copy were unchanged. This run predates the additional immediate F10 assertion after Shift+F10.

## Immediate F10 after Shift+F10

[Run 52485798341](https://github.com/stokaro/arcforge/actions/runs/52485798341/job/162371345431) at a15105010387c983b707c36187902dd577a280c1 repeated the keyboard workflow and both toolbar configurations. Windows Server 2025 x64 24H2 (26100.34034), light, 1920 × 1080 at 96 DPI, 922 × 611 native frame, debug with native capture. Same fixture and input method as the preceding run. [All 23 steps passed](focus/replay.json).

[Multi-selection](focus/12-several-selected.png) · [Inspector menu](focus/12-inspector-tab-menu.png) · [Shift+F10](focus/13-files-item-menu.png) · [First F10 after Escape](focus/13-heading-after-context.png)

The native menu can consume the release of Shift+F10. With the fix the next F10 focused File. The following F10 returned keyboard focus to the selected Files pane.zip tree item at level three. The two focus observations in the Files tree step are recorded as after_context and restored_item.

## Narrator through extraction and the first late-arrival observation

[Run 52488031391](https://github.com/stokaro/arcforge/actions/runs/52488031391/job/162378871521) at 870f6b802bb8bc2ed90d4907ee5a7f246d868514. Debug with native capture, Windows Server 2025 x64 24H2 (26100.34034), 1920 × 1080 at 96 DPI, native frames. Reproduce with the accessibility switch.

**Speech and bytes passed.** In the 976 × 659 contrast window, close Settings and use Tab to [review one file](spoken/07-extract.png), then press Enter on Extract. [The result](spoken/08-result.png) and the [second Speech recap](spoken/narrator.json) record the scope, Extract button, Extraction complete and Done. The sole output was Workspace speech proof.txt. The replay and a separate read of the artifact confirmed all 39 bytes and SHA-256 8eaa4605251d45f457233b50599a950147d143d72d8efd1e9b2e13822beca571. The source hash stayed the same. Selection survived and focus returned to Inspector.

**Late collision observation.** The separate Field notes.zip step in this run failed. In the dark workspace [two choices were ready](late-review/conflicts-ready-2.png) when First light.png arrived. The [timeout frame](late-review/dark-failure.png) shows 0 of 1 chosen and two retained names. The driver could not read the file name from the owner-drawn row. No subsequent output assertion ran. The next driver reads the summary and checks all six files.

**Audit limitations.** [The earlier UI Automation run](https://github.com/stokaro/arcforge/actions/runs/52486794308/job/162374737753) completed its twelve scenes including the Settings tabs. It reported 13 repeated ArcForge observations for two pointer targets without separate Tab stops. The bottom archive breadcrumb duplicates the top navigation control, and the disclosure button uses Left and Right on its tree row. Its extraction step found no files in the requested folder. The artifact contained the files in the default folder shown in the plan. Subsequent checks must read back the picker edit and verify both full paths in the preview and on disk.

## Explorer transfer, cancellation and another drop

[Run 52487542270](https://github.com/stokaro/arcforge/actions/runs/52487542270) at 1b9750cd08ec6fcba4c3a78d40acc9accdd1ec55 built both debug applications with native capture. The [real Explorer replay](../../probe/check-arcforge-explorer.ps1) creates Archive drag.zip and an empty Explorer Drop Target. Full 1024 × 768 hosted desktops, light, native chrome. The script sizes the app to 71% of desktop width and 658 pixels high and sets per-monitor awareness. It does not record an independent DPI reading.

| Runner | Observations |
| --- | --- |
| [Windows Server 2025 x64](https://github.com/stokaro/arcforge/actions/runs/52487542270/job/162377237290), [build 26100](explorer-x64/windows.json) | [Bundle Notes and destination](explorer-x64/explorer-held-1.png) · [Stop and second drop](explorer-x64/stop-result.json) |
| [Windows 11 Enterprise ARM64](https://github.com/stokaro/arcforge/actions/runs/52487542270/job/162377237822), [build 26200](explorer-arm64/windows.json) | [Writing item 1 of 4](explorer-arm64/explorer-stop-writing.png) · [Canceled](explorer-arm64/explorer-after-stop.png) · [Guide.txt delivered](explorer-arm64/explorer-after-second-drop.png) · [Observed output](explorer-arm64/stop-result.json) |

Both jobs passed the marked folder, unmarked folder and unmarked virtual file sequences. Each checked copy, cancellation before drop, copy again, cancel at an existing target and a final copy with staging cleanup. The marked case also compared Zone.Identifier. In the large transfer, Escape during the first of four 256 MiB files left the destination empty. The next drop delivered only Guide.txt. The ZIP was unchanged. These runs do not replace the source mid-drag.

## Extract search results without selecting a row

[Run 52490229644](https://github.com/stokaro/arcforge/actions/runs/52490229644/job/162393075383) at fc7b17a7d1c2b4a5b2bbc0210a3764ca3c6bd9b3. Debug with native capture, Windows Server 2025 x64 24H2 (26100.34034), light, 1920 × 1080 at 100%, 1002 × 641 native window. Use live workspace and keyboard only, Command catalog.zip, expanded extraction options enabled in the portable profile. [Frame sizes, fixture, executable and output hashes](results/routes.json).

Use Ctrl+F and type missing. [Zero matches](results/results-empty.png) disables Extract results. Ctrl+A and Guide gives [one match without selection](results/results-one.png). Tab to Extract results and press Enter. The [full pane](results/results-review.png) shows Guide.txt directly in the destination and leaves it untouched. Fewer options keeps the same [single path](results/results-short.png). Enter on Extract gives [a completed review](results/results-complete.png). Only Guide.txt appeared alongside the source ZIP. The 24 bytes matched and the archive hash stayed unchanged. Both toolbar cases and the separate 23-step keyboard replay passed in the same run.

## Late collision and verified folder choice

[Run 52493047237](https://github.com/stokaro/arcforge/actions/runs/52493047237/job/162395765783) at f0e87bc938eb4e5dcd3ef3a8f1a99c3238ce3d66. Windows Server 2025 x64 24H2 (26100.34034), 1920 × 1080 at 96 DPI, native debug build with capture. Use the accessibility input. All four scenarios passed, including the two-document and Narrator checks.

**Field notes.zip, dark, 1102 × 701 before owned windows.** Cancel after one decision. On retry [two names are settled](late/conflicts-ready-2.png). An independent writer restores First light.png just before confirmation. [The new conflict](late/conflicts-late.png) keeps both previous decisions. Extract is disabled. The driver checks the summary and the three original hashes before proceeding. Choose [Keep both for the third](late/conflicts-ready-1.png), then confirm. [The report](late/conflicts-complete.png) and [disk checks](late/field-notes.json) cover six files. All three original hashes and the ZIP are unchanged. Each new name ends in (2).png and matches its corresponding entry.

**Accessibility audit.zip, light, 1042 × 681 before owned windows.** [Rename editor](audit/01-rename-editor.png) · [Info](audit/02-inspector-info.png) · [Hex](audit/02-inspector-hex.png) · [Settings](audit/03-settings.png) · [Destination after Browse](audit/04-extraction-pane.png) · [Expanded review](audit/05-extract-window.png) · [Unsaved changes](audit/08-alert-unsaved-changes.png).

[UI Automation summary](audit/accessibility.json) records twelve scenes. The script now reads the path back from the native picker and checks the requested folder and the preview against Guide.txt and Docs/Notes.txt inside Accessibility audit-extracted. Both contents match and the ZIP is unchanged. The audit has an empty problems list and 13 application findings across repeated scenes. The bottom breadcrumb duplicates a navigation stop, and the disclosure arrows have Left and Right on the tree row. Neither pointer control adds another Tab stop.

## Large archive comparison

[Run 52493052198](https://github.com/stokaro/arcforge/actions/runs/52493052198/job/162395782149). Windows Server 2025 x64 24H2 (26100.34034), 1024 × 768 at 96 DPI, light, 942 × 661 native frames. Select the large-only workflow input. Both binaries are debug builds with native capture, Rust 1.100.1, separate Cargo target directories and distinct SHA-256 digests. Both read the same unchanged Large.zip with 100,000 numbered files. [Raw observations](large/large.json).

| Build | First row | Wheel down | Wheel up | Working set at open | Peak |
| --- | ---: | ---: | ---: | ---: | ---: |
| main 1106d2c | [5,247 ms](large/baseline-open.png) | [254 ms](large/baseline-down.png) | [412 ms](large/baseline-up.png) | 239.7 MiB | 240.3 MiB |
| f0e87bc | [4,940 ms](large/candidate-open.png) | [164 ms](large/candidate-down.png) | [236 ms](large/candidate-up.png) | 238.7 MiB | 246.4 MiB |

[End](large/candidate-End.png) selected Note 099999.txt in 377 ms. [Home](large/candidate-Home.png) returned to Note 000000.txt in 348 ms. The candidate peak includes those extra actions. One observation per build, baseline first, including startup, drawing and UI Automation polling. The 6.1 MiB higher peak merits repeat measurement under comparable workloads. An earlier run reused the same executable for both builds and is excluded. The driver now rejects matching binaries.

## System text size at unchanged DPI

[Run 52498871054](https://github.com/stokaro/arcforge/actions/runs/52498871054/job/162415369404) at fb933479b494a182d1f32f6f96f054c01871eb48. Windows Server 2025 x64 24H2 (26100.34034), light, 1920 × 1080 at 96 DPI, 1002 × 641 window, debug application with native capture. Use the live workspace and keyboard only inputs. The [driver](../../scripts/check_windows_workspace_routes.ps1) changes the disposable user's text preference before launch and restores the previous value before relaunching with the same Command catalog.zip.

[175%](text175/large-text.png) · [Typing Guide](text175/large-filtered.png) · [Restored](text175/results-text.png) · [Window bounds, DPI, text settings and hashes](text175/routes.json). UI Automation measured a 36 px search field below the command strip and a 37 px file row, compared with 24 px and 31 px at the original setting. The search worked in both layouts. The Downloads count truncates its folder name in this first observation.

[Follow-up 52502869561](https://github.com/stokaro/arcforge/actions/runs/52502869561/job/162428962011) at 4cc6f371cdd9ad3a64425403e645afb713b50f3e used the same setup, size, input and themes. [Larger search](text175-fixed/large-text.png) · [Guide result with the full Downloads name](text175-fixed/large-filtered.png) · [Normal text restored](text175-fixed/results-text.png) · [Measurements](text175-fixed/routes.json). At the larger size Files keeps its expansion arrows and hides the icons and counts. The same row and field measurements, output hash and keyboard replay passed.

## Hiding a selection and saving a sorted rename

[Run 52501931884](https://github.com/stokaro/arcforge/actions/runs/52501931884/job/162425765343) at 342811ee629f06db3a129e399ab4127eeaf4cc28. Windows Server 2025 x64 24H2 (26100.34034), 1920 × 1080 at 96 DPI, 1102 × 701 window, light, debug with native capture. Use the accessibility input and the [Field notes driver](../../scripts/capture_field_notes.ps1). [UI Automation focus and the input, executable, saved ZIP and member hashes](edits/field-notes.json).

1. Search for .png, press Home and Down to select [one of four matches](edits/search-selected.png). Replace the query with missing.png. [No row remains selected](edits/search-cleared-selection.png) and Extract results is disabled.
2. Clear the query, select Alpine lake.png and collapse Illustrations. UI Automation reports keyboard focus on the parent with selected false. [Press Delete](edits/collapsed-delete.png), then [expand again](edits/expanded-after-delete.png). All four children remain, with no pending change or selection.
3. Switch between [Info](edits/image-Info.png), [Hex](edits/image-Hex.png) and [Preview](edits/image-Preview.png) with Tab, Shift+Tab and Space. Illustrations / Alpine lake.png stays selected. The verified size is 2,667,590 bytes. Info shows CRC32 03da0222, matching the ZIP member. Hex begins with the PNG signature.
4. F2 to Braies.png, Alt+V and [Sort by Size](edits/image-sorted.png), [Ctrl+Z](edits/image-undo.png), [Ctrl+Y](edits/image-redo.png). The selection follows the name. Ctrl+Shift+S saves [Braies.zip](edits/image-reopened.png) without a pending marker. Python compared all twelve decompressed member hashes and checked the original ZIP hash. A second comparison against the independently generated Linux fixture matched all twelve.

## Replacing the source during an Explorer drag

[Run 52502239316](https://github.com/stokaro/arcforge/actions/runs/52502239316) at d2f53a14462243d7f3c960a8410caeca94a509aa. The [driver](../../probe/check-arcforge-explorer.ps1) replaces only its disposable Archive drag.zip with a different ZIP containing the same member path while the mouse is held over Explorer. Full 1024 × 768 light desktops with native chrome. Debug with native capture, per-monitor awareness, no separate DPI measurement. An [earlier run](https://github.com/stokaro/arcforge/actions/runs/52498740057) waited indefinitely for the Shell after release and failed the 25-second probe.

- [Windows 11 Enterprise ARM64](https://github.com/stokaro/arcforge/actions/runs/52502239316/job/162426828019), [build 26200](replaced-arm64/windows.json). [Held](replaced-arm64/explorer-held-1.png) · [Source changed](replaced-arm64/explorer-after-source-change.png) · [Hashes and UI Automation](replaced-arm64/changed-source.json). ArcForge asked to reopen. The app stayed open, both ZIP hashes matched, and neither the destination nor private staging contained output.
- [Windows Server 2025 x64](https://github.com/stokaro/arcforge/actions/runs/52502239316/job/162426828539), [build 26100](replaced-x64/windows.json). [Held](replaced-x64/explorer-held-1.png) · [Source changed](replaced-x64/explorer-after-source-change.png) · [Hashes and UI Automation](replaced-x64/changed-source.json). Same outcome. Both architectures also passed the ordinary copies, virtual stream, conflict cancellation and the stop and retry sequence.

## Field notes on the ARM64 client after the rename changes

[Windows 11 Enterprise ARM64](https://github.com/stokaro/arcforge/actions/runs/52503634829/job/162431561457) at 996673a1cf8911c4a2473cf119fd13057cde8a44. Hosted Windows 11 25H2 build 26200.10251, 1024 × 768 at 96 DPI, native debug executable with capture, light, 946 × 679 window. The [manifest](edits-arm64/field-notes.json) records the PE target, OS build, runner and hashes. The compatibility registry string Windows 10 Enterprise is also present on this Windows 11 image.

Repeat the [selection and rename sequence](#hiding-a-selection-and-saving-a-sorted-rename) using the Windows 11 only input. [One of four](edits-arm64/search-selected.png) · [Zero matches](edits-arm64/search-cleared-selection.png) · [Delete after collapse](edits-arm64/collapsed-delete.png) · [Reopened folder](edits-arm64/expanded-after-delete.png) · [Info](edits-arm64/image-Info.png) · [Hex](edits-arm64/image-Hex.png) · [Preview](edits-arm64/image-Preview.png) · [Sorted](edits-arm64/image-sorted.png) · [Undo](edits-arm64/image-undo.png) · [Redo](edits-arm64/image-redo.png) · [Saved copy](edits-arm64/image-reopened.png). The complete Braies.zip hash and all twelve member hashes matched the x64 server run. The separate x64 executable under emulation exited before opening a window with status 0xc000001d in this run.

## Keyboard navigation in Settings

[Run 52503385913](https://github.com/stokaro/arcforge/actions/runs/52503385913/job/162430710321) at 7b21f1b689dee0addf4f1829e21cf1e7fe21cd70. Windows Server 2025 x64 24H2 (26100.34034), light, 1920 × 1080 at 96 DPI, 1002 × 641 window, debug application with native capture. Use the live workspace and keyboard only inputs. Ctrl+Comma opens Settings in Command catalog.zip. [Search for quarantine](settings-pages/results-settings-search.png) finds the download mark. Escape clears the query. Ctrl+F and Down move through the following pages. [UI Automation](settings-pages/routes.json) reported selection and focus on each. Escape returned to the original archive. The subsequent search and extraction of Guide.txt passed.

[General](settings-pages/results-settings-general.png) · [Toolbar](settings-pages/results-settings-toolbar.png) · [Columns](settings-pages/results-settings-columns.png) · [Extracting](settings-pages/results-settings-extracting.png) · [Creating and saving](settings-pages/results-settings-creating-and-saving.png) · [Opening files](settings-pages/results-settings-opening-files.png) · [Formats](settings-pages/results-settings-formats.png) · [Places](settings-pages/results-settings-places.png) · [Filters](settings-pages/results-settings-filters.png) · [Presets](settings-pages/results-settings-presets.png) · [Passwords](settings-pages/results-settings-passwords.png) · [Advanced](settings-pages/results-settings-advanced.png).

## Two executable architectures on the Windows 11 ARM64 host

[Run 52505096496](https://github.com/stokaro/arcforge/actions/runs/52505096496) at 99d2ebf3fa12c8c86521cc14a99c531a4594bf3d. Use Windows 11 only with the [Field notes driver](../../scripts/capture_field_notes.ps1). Separate hosted Windows 11 ARM64 25H2 desktops, build 26200.10251, 1024 × 768 at 96 DPI, light debug captures with native chrome, 946 × 679. The driver validates the PE machine field before launching either application. The emulated process requests 128-bit vectors and SSE2 from the CI-only Mesa driver. The previous run exited at startup. No application or installed system preference changes for this experiment.

| Executable | Verification | Preview | Sorted rename | Saved ZIP |
| --- | --- | --- | --- | --- |
| [Native ARM64](https://github.com/stokaro/arcforge/actions/runs/52505096496/job/162436579764) | [Manifest](client-pair/field-notes.json) | [PNG](client-pair/image-Preview.png) | [Braies.png](client-pair/image-sorted.png) | [Reopened](client-pair/image-reopened.png) |
| [Emulated x64](https://github.com/stokaro/arcforge/actions/runs/52505096496/job/162436579331) | [Manifest](edits-emu/field-notes.json) | [PNG](edits-emu/image-Preview.png) | [Braies.png](edits-emu/image-sorted.png) | [Reopened](edits-emu/image-reopened.png) |

Both runs passed the [selection and rename sequence](#hiding-a-selection-and-saving-a-sorted-rename). Compare [one selected result](edits-emu/search-selected.png), [empty results](edits-emu/search-cleared-selection.png), [Delete](edits-emu/collapsed-delete.png), [four remaining children](edits-emu/expanded-after-delete.png), [Info](edits-emu/image-Info.png), [Hex](edits-emu/image-Hex.png), [Undo](edits-emu/image-undo.png) and [Redo](edits-emu/image-redo.png). The original ZIP, three extracted PNGs, twelve decompressed members and entire saved archive matched the x64 server run. The SHA-256 of Braies.zip was 757c54b644ebb31d40fa5afbf9a4ff0c516c6fe8eb24a585594b4c210dfb7107. A native x64 client remains a separate check.

Each executable also ran the UI library tests with all features. ARM64 and x64 each passed 1,502 tests with four ignored.

## Native zoom, progress, creation and error windows

[Windows gallery 52505947638](https://github.com/stokaro/arcforge/actions/runs/52505947638/job/162439497697) at 6d1df90d4bf96ba97aba1d415799f00065d616eb. Windows Server 2025 x64 build 26100.34034, 96 DPI, debug with native-capture, isolated desktop. Reproduce with the [native scenes input](../../.github/workflows/windows-type-scale.yml) and [fixture generator](../../scripts/generate_ui_fixture.py). The workspace starts with workspace-demo.zip. The driver also prepares damaged, missing-volume, encrypted and write-limited archives, the Field Notes RAR, Download.zip, a dependency on a missing WIM and a six-file creation input.

Each linked JSON is a subset of capture-run.json with original window ownership, dimensions, hashes, source, build and run error. The zoom subset also includes measurements from the matching client metadata. All 43 PNGs are unchanged native window captures and matched their recorded SHA-256. A modal capture includes its own frame. The workspace images include the Windows title bar.

| Group | Observed states |
| --- | --- |
| [Workspace](zoom/frames.json) | [Startup](zoom/00-fresh-start-native-window.png), [text](zoom/01-text-preview-native-window.png), [filtered](zoom/159-filtered-workspace-native-window.png), [900 points](zoom/61-compact-toolbar-native-window.png), [450 points](zoom/62-zoomed-workspace-native-window.png), [restored](zoom/63-restored-workspace-native-window.png) |
| [Actions](actions/frames.json) | [Staged changes in dark mode](actions/41-dark-staged-changes-native-window.png), [close](actions/42-dark-discard-prompt-native-window.png), [add review](actions/53-add-picked-review-native-window.png), [prepare extraction](actions/112-extract-progress-native-window.png), [write the first file](actions/127-extract-writing-progress-native-window.png) |
| [New archive](creation/frames.json) | [Short form](creation/192-new-archive-simple-native-window.png), [files](creation/172-new-archive-files-native-window.png), [purpose](creation/173-new-archive-purpose-native-window.png), [compression](creation/174-new-archive-compression-native-window.png), [protection](creation/175-new-archive-protection-native-window.png), [parts](creation/176-new-archive-parts-native-window.png), [save](creation/177-new-archive-save-native-window.png), [name in use](creation/178-new-archive-name-taken-native-window.png) |
| [Archive checks](checks/frames.json) | [Wrong password](checks/81-wrong-password-retry-native-window.png), [missing part](checks/96-split-zip-missing-native-window.png), [test failure](checks/46-test-damaged-alert-native-window.png), [memory and cancellation](checks/156-memory-extract-cancel-native-window.png), [write limits](checks/64-write-limits-native-window.png), [missing base](checks/190-missing-base-wim-native-window.png) |

At 2× application zoom Files occupied zero points, the list 343.75 and the Inspector 106.25. At 1× the original widths of 172.81, 499.19 and 288 returned. Documents/Guide.txt stayed selected with its verified 170 bytes. Display DPI stayed constant throughout.

The run subsequently stopped in scene 79 because the 376-point Files viewport could not display all fourteen 28-point rows from the XZ stream through the locked RAR. The next capture configuration uses a 680-point window height on Windows. The production window defaults and the requirement to see all six named archive rows are unchanged.

## Packaged outputs across operating systems

[Run 52489899252](https://github.com/stokaro/arcforge/actions/runs/52489899252) used merge commit 4728f4c73fc0aa10a43303e922a55895c3831710. [Recorded package digests, reader versions and member hashes](packaged.json) cover the portable CLI. Each platform created eight TAR variants, seven compressed streams, RAR, CAB and WIM. Each packaged afc listed, tested and extracted the raw data from all 18 of its outputs. The later gallery and desktop checks are separate.

| Package | Successful round trips | Independent reads | Source artifact |
| --- | --- | --- | --- |
| Windows 11 ARM64 full | 18 | 18 | [Windows](https://github.com/stokaro/arcforge/actions/runs/52489899252/artifacts/18137515979) |
| macOS 15.8.3 ARM64 free | 18 | 18 | [macOS](https://github.com/stokaro/arcforge/actions/runs/52489899252/artifacts/18135647901) |
| Linux ARM64 full | 18 | 17 | [Linux ARM64](https://github.com/stokaro/arcforge/actions/runs/52489899252/artifacts/18137645538) |
| Linux x64 full | 18 | 18 | [Linux x64](https://github.com/stokaro/arcforge/actions/runs/52489899252/artifacts/18135119926) |

I verified each downloaded archive against created_sha256 in its bundle-evidence.json. For each of the 71 available independent reads I compared the members array from readers.json, sorted by path, with the corresponding Windows array. Paths, entry kinds, sizes and file hashes agreed. The Linux ARM64 runner lacked an independent RAR reader. The Windows ZIP checks also covered ZIP64 rewrites, late names, portable cleanup and unchanged sources. 7-Zip read the Unicode member ArcForge Привет.txt. These checks cover earlier packaged command-line operations. Launching the installed GUI and testing it at each requested DPI still need separate evidence.

## When a three-file plan lost its visible names

[Run 52509919747](https://github.com/stokaro/arcforge/actions/runs/52509919747/job/162452836233), d8e3e1cb729b4cf782cb8aa8786cc113d1a8d3b2, native Windows 11 ARM64 25H2, 1024 × 768, light debug window at 96 DPI, Field notes.zip. [Before expanding](path-before/projects-sample.png) the Projects drop includes a Merge row and two conflicts. After Show all, enabling a wrapper and flattening left three [indistinguishable paths](path-before/projects-wrapped.png). The [UI Automation records](path-before/field-notes.json) still include all three full names. This is a failed observation. The harness also expected Extract when the expanded form required Continue for the metadata review. No confirmation was sent.

## Complete Windows gallery replay

[175 completed repository scenes](https://github.com/stokaro/arcforge/actions/runs/52509759391/job/162452282395) at f017d5bb52082634f91040e746c292729c5d23ca on Windows Server 2025 x64 build 26100.34034, debug native-capture, 96 DPI, light and dark. Use the same native scenes input and fixtures as the [zoom run](#native-zoom-progress-creation-and-error-windows). I verified the recorded hashes of the 175 metadata files, the available client images and 109 native window images. The remaining 66 scenes have no native-window capture. This sequence is distinct from the 191 designs linked from #1200.

The first resize attempt changed the initial test height to 680, which affected the short Inspector check in scene 75. This run keeps 640, increases it to 680 only for scene 79, and returns to 640 before the next scene. All 14 rows from Agenda.txt.xz through locked.rar fitted. The [measured rows](secondary/frames.json) come from the client metadata. Both Settings scenes were verified in the owning workspace, including the native frame.

| Original native captures | Examples |
| --- | --- |
| [Additional operations](secondary/frames.json) | [Staged child](secondary/130-nested-child-staged-native-window.png), [saved parent](secondary/131-nested-parent-saved-native-window.png), [Direct Mode](secondary/151-direct-mode-alert-native-window.png), [Formats](secondary/166-sorted-formats-native-window.png), [macOS metadata](secondary/170-macos-metadata-setting-native-window.png), [recovery](secondary/84-recovery-alert-native-window.png) |
| [Reports](reports/frames.json) | [Activity](reports/162-extract-new-names-native-window.png), [damaged extraction](reports/168-extract-damaged-report-native-window.png), [repair result](reports/92-repair-result-native-window.png), [export](reports/165-message-export-report-native-window.png) |
| [New archive in dark mode](creation-dark/frames.json) | [Files](creation-dark/182-dark-new-archive-files-native-window.png), [protection](creation-dark/185-dark-new-archive-protection-native-window.png), [save](creation-dark/187-dark-new-archive-save-native-window.png) |

## Three files by keyboard and a drop into Projects

[Windows 11 ARM64, both application architectures](https://github.com/stokaro/arcforge/actions/runs/52511844748) at 9a1b011966acae7147293a132bee2736e84b12c3. Windows 11 Enterprise 25H2 build 26200.10251, 1024 × 768, 946 × 679 frames with chrome at 96 DPI. The legacy registry product string in the manifest says Windows 10. The build, release and runner identity establish Windows 11. Use the [Field notes driver](../../scripts/capture_field_notes.ps1) with windows11_only.

| Scene | Evidence |
| --- | --- |
| Keyboard only after launch, dark | [Search for .png](keyboard-zip/keys-search.png), [select three](keyboard-zip/dark-three.png), [review](keyboard-zip/dark-output.png), [partial choice](keyboard-zip/conflicts-partial.png), [third collision](keyboard-zip/conflicts-late.png), [completion](keyboard-zip/conflicts-complete.png) |
| Same session, keyboard only | [Info](keyboard-zip/keys-Info.png), [Hex](keyboard-zip/keys-Hex.png), [Preview](keyboard-zip/keys-Preview.png), [sort](keyboard-zip/keys-sorted.png), [Undo](keyboard-zip/keys-undo.png), [Redo](keyboard-zip/keys-redo.png), [reopened ZIP](keyboard-zip/keys-reopened.png) |
| Light theme, real pointer drop onto Projects | [Sample](projects/projects-sample.png), [all four rows](projects/projects-drop.png), [wrapper and structure](projects/projects-nested.png), [wrapper only](projects/projects-wrapped.png), [more](projects/projects-more.png), [fewer](projects/projects-short.png), [direct](projects/projects-flat.png), [three written](projects/projects-done.png) |
| x64 under emulation | [Expanded form](projects-emu/projects-more.png), [completed write](projects-emu/projects-done.png), [keyboard Save As](projects-emu/keys-reopened.png) |

The [ARM64](projects/field-notes.json) and [x64](projects-emu/field-notes.json) manifests record the button focus trails. Dark uses keyboard events and reads UI Automation without moving the pointer or assigning focus to controls. Light also uses the mouse. The two routes produced identical Braies.zip digests on both architectures. All 12 decoded members, the original ZIP and all three extracted images matched the independently generated Linux fixture after accounting for the renamed path.

The drop opened the plan without writing. The two existing files and directory count were checked after each change. The three paths are unchanged across More and Fewer. [Before](path-before/projects-wrapped.png) and [after](projects/projects-wrapped.png) show how removing the Merge row now restores wrapped names. Confirmation wrote exactly three extra files under Projects. Both older files stayed unchanged.

Both runs later stopped when the nested test expected Save ZIP As. The application showed Save Edited Child Copy. This run verifies the preceding keyboard and drop steps only.

## Output limits and download policy

[Windows Server 2025 Datacenter x64 build 26100.34034](https://github.com/stokaro/arcforge/actions/runs/52511851253/job/162459326553) at 9a1b011966acae7147293a132bee2736e84b12c3, debug native-capture, light, 1920 × 1080 desktop, 1102 × 951 frame including chrome, 96 DPI. Use the accessibility input with Field notes.zip. Select three PNGs, drop on Projects, enable a wrapper, flatten, then choose [More options](limits/projects-more.png). [Output limits](limits/projects-limits.png) shows the download policy, free space reserve up to 256 MiB, depth 64, path length 4096 bytes and no configured limit for entries, size or time. [Fewer options](limits/projects-short.png) retains the preview.

[The recorded paths](limits/field-notes.json) match before, during and after expansion. Three confirmed outputs matched the three source members. The subsequent child-copy check stopped at the same incorrect dialog title as the first Windows 11 check. That failure does not establish a nested save result.

## Editing an inner ZIP

[Windows 11 Enterprise 25H2 build 26200.10251](https://github.com/stokaro/arcforge/actions/runs/52514350209/job/162467696188), ARM64 native debug window at 44e9d601d7601819eaf66a84abfbfee54ffefb9f, 946 × 679 light frame on 1024 × 768, 96 DPI. Use windows11_only and the same generated Nested.zip. [Rename Lake.txt to Shore.txt in Child.zip](child-prompt/nested-child.png), choose Save Edited Child Copy, write Revised.zip and check the [staged child in Nested.zip](child-prompt/nested-parent.png). The driver independently opened both ZIPs with Python. The original name remained inside Nested.zip, the new name was in Revised.zip, and both files contained the same 16 bytes.

[Save ZIP As with Previous.zip](child-prompt/nested-confirm.png) reached the Windows replacement question. The [record](child-prompt/field-notes.json) stops while looking up No by its UI Automation name. [The emulated x64 run](https://github.com/stokaro/arcforge/actions/runs/52514350209/job/162467696787) reached the same prompt with the same parent and child digests. Both runs verified the earlier Projects writes. Neither establishes cancellation.

## Narrator through conflicts and Save As

[Windows Server 2025 x64 build 26100.34034](https://github.com/stokaro/arcforge/actions/runs/52514859279/job/162469398967), e71d8262f9f734816f9906fd45e2e1dce9627037, debug native-capture, Windows contrast theme, 1920 × 1080 desktop at 96 DPI, 1116 × 739 archive frame with chrome. The driver uses its dark settings profile. Windows contrast takes precedence. Run the accessibility option and inspect the **Hear the three-file keyboard workflow** step. The dedicated speech check passed. The job failed in the separate common dialog test recorded above.

The [Speech recap](spoken-zip/narrator.json) comes from Narrator 10.0.26100.34029. Each checkpoint repeats the current focus with Narrator+Tab and opens recap with Narrator+Alt+X. I compared the longest text field at each checkpoint against the previous one, checked that the previous text was a prefix and matched only the new speech. The driver now checks these differences directly.

| Frame | New speech in this interval |
| --- | --- |
| [Three selected](spoken-zip/dark-three.png) | First light.png, 4 of 5 level 2, selected |
| [Expanded options](spoken-zip/dark-options.png) | Extract 3 files, button |
| [First write](spoken-zip/dark-complete.png) | Extracted 3 files · 7.6 MiB · Source archive unchanged |
| [Partial answer](spoken-zip/conflicts-partial.png) | 3 items already exist |
| [Late arrival](spoken-zip/conflicts-late.png) | First light.png, 1 of 1, selected |
| [Keep both](spoken-zip/conflicts-complete.png) | Extracted 3 files · 7.6 MiB · Source archive unchanged |
| [Sort](spoken-zip/keys-sorted.png) | Braies.png, Renamed from Alpine lake.png, 4 of 5 level 2, selected |
| [Redo](spoken-zip/keys-redo.png) | Braies.png, Renamed from Alpine lake.png, 4 of 5 level 2, selected |
| [Reopen](spoken-zip/keys-reopened.png) | Saved Braies.zip |

The [driver record](spoken-zip/field-notes.json) also covers [search](spoken-zip/keys-search.png), [output preview](spoken-zip/dark-output.png), [Info](spoken-zip/keys-Info.png), [Hex](spoken-zip/keys-Hex.png), [Preview](spoken-zip/keys-Preview.png) and [Undo](spoken-zip/keys-undo.png). Field notes.zip and the three original output digests match the Linux source fixture. The saved ZIP hash matches the two Windows 11 executables. These are keyboard-driven results on this server desktop. Other platforms and other assistive technologies need their own checks.

## Filtering the selection and cancelling the parent save

[Windows 11 ARM64 desktop](https://github.com/stokaro/arcforge/actions/runs/52516091501/job/162473551756), 2b2f80807e9070bb6bc7f062717d208436ac1f8e, 25H2 build 26200.10251, native ARM64 debug application, light 946 × 679 frame on a 1024 × 768 display at 96 DPI. Use windows11_only with Field notes.zip and Nested.zip. The preceding dark keyboard workflow ran in its own empty directory.

1. Drop three selected images over Projects and choose a wrapper without retaining folder structure. In [More options](filter/projects-more.png) use Filters, include `*.png`, exclude `First light.png` and press Escape. All three paths return. Re-enter the [two-file filter](filter/filter-draft.png), apply it and fold options. [Two names and 5.1 MiB](filter/filter-applied.png) remain in the plan while all three original rows stay selected. No directory or file has been created. Clearing the fields restores [the three original outputs](filter/projects-short.png). [Confirmation](filter/projects-done.png) writes them with the three expected hashes, preserving both older files. The two-file write is a separate Rust integration test.
2. Open Child.zip inside Nested.zip. [Rename Lake.txt to Shore.txt](nested/nested-child.png) and save a separate copy. [Child.zip is staged](nested/nested-parent.png) in Nested.zip. Python reads the original and revised members and compares the 16 bytes.
3. Save the parent as Previous.zip, an existing copy of Nested.zip. In [Confirm Save As](nested/nested-confirm.png), Alt+N declines. Escape returns to the archive. [One pending replacement](nested/nested-cancelled.png) is still selected. [Undo](nested/nested-undo.png) clears the pending marker. Nested.zip and Previous.zip both retained SHA-256 `144ccdbf36b836663380e695c35d91e12d24eae61d47e2d635440f182b7f9d10`. Revised.zip retained `d9c8723e07709a1c694d18d61a8c311d00b80f67adb7078be3356e421baea7b1`. See the [complete record](nested/field-notes.json).

The same native ARM64 job then passed 1,507 UI tests, with four ignored.

[The emulated x64 build](https://github.com/stokaro/arcforge/actions/runs/52516091501/job/162473552049) used the same revision and client configuration. [Filter](nested-emu/filter-applied.png), [replacement prompt](nested-emu/nested-confirm.png), [cancelled save](nested-emu/nested-cancelled.png), [Undo](nested-emu/nested-undo.png) and [hashes](nested-emu/field-notes.json) match the ARM64 outcomes. Alt+N was the route actually used on both systems. The driver did not find the No button through GetDlgItem. This observation alone does not determine the implementation of the Shell control.

## Original windows for all 175 gallery scenes

[Windows Server 2025 x64](https://github.com/stokaro/arcforge/actions/runs/52519323640/job/162484455327), 24H2 build 26100.34034, 96 DPI, debug native-capture, clean commit af0c15ab94425b55eceeea23fd7cc20a109a5ad9. Run Windows type scale with `native_scenes=true` to capture every window using the existing workspace-demo.zip and gallery fixtures. The earlier [extra-frame attempt](https://github.com/stokaro/arcforge/actions/runs/52516667463) returned focus to ArcForge while checking the text passed to Notepad. The driver now brings the same Notepad window back after taking that extra picture.

The new run completed 175 scenes. I checked every metadata digest, every available client image, all 175 native PNG digests, the window ownership flag and DPI in the downloaded gallery. The full run is in the workflow artifact. These 32 original windows complement the [previous gallery](#complete-windows-gallery-replay).

| Record | Examples |
| --- | --- |
| [Editing](changes/frames.json) | [Pending changes only](changes/38-staged-changes-native-window.png), [folder](changes/34-new-folder-native-window.png), [changed source](changes/30-source-changed-native-window.png), [Direct Mode rename](changes/152-direct-mode-rename-native-window.png) |
| [Names](names/frames.json) | [CP850](names/16-cp850-fallback-native-window.png), [conflicting names](names/17-filename-conflict-native-window.png), [staged conversion](names/25-filename-conversion-staged-native-window.png), [saved copy](names/27-filename-conversion-saved-native-window.png) |
| [Operations](operations/frames.json) | [Two operations](operations/120-two-operations-native-window.png), [Stop](operations/113-extract-progress-canceled-native-window.png), [Markdown](operations/150-rendered-markdown-native-window.png), [saved RAR](operations/78-rar-saved-copy-native-window.png) |

## View commands and local diagnostics

[Windows Server 2025 x64](https://github.com/stokaro/arcforge/actions/runs/52519139909), 24H2 build 26100.34034, debug b11641e475526d82fc21f2ff29f6d223778e630d, 1920 × 1080 at 96 DPI. Use `live_workspace=true` and `keyboard_only=true`. The [23-step replay](views/keyboard.json) used SendInput, UI Automation focus and pointer moves without clicks. The separate [route record](views/routes.json) includes a two-file Command catalog.zip, 175% text, Settings, and a fresh Field notes.zip for the following checks.

1. Alt+H opened [Help](views/views-help.png). [Copy diagnostics](views/views-diagnostics.png) provided program, renderer and provider information on the local clipboard. The driver rejected fixture names, drive paths and the profile directory. It stored only the outcome. [Desktop Setup](views/views-setup.png) reported the expected missing MSI registrations on the disposable machine. Escape returned to the archive.
2. Alt+V opened [View](views/views-menu.png), [Sort by](views/views-sort-by.png) and [Visible columns](views/views-visible-columns.png). Shift+F10 opened the [two-file menu](views/views-context.png).
3. Ctrl+1 displayed [full paths](views/views-list.png), Ctrl+5 the [flat list](views/views-flat.png), Ctrl+3 [columns](views/views-columns.png), Ctrl+4 [icons](views/views-icons.png) and Ctrl+2 [outline](views/views-outline.png). List and Flat List both offered Extract 1 file. The basename check in the record cannot identify a full path. The root column hid the previous child and the toolbar returned to Extract all. The original ZIP digest was unchanged.

## Filters and parent cancellation on x64

[Windows Server 2025 x64](https://github.com/stokaro/arcforge/actions/runs/52519403355/job/162484719661), same build and display, debug 3ecff64828866ea31992d4071dc6a3b5b6fccbbc, 96 DPI. Use `accessibility=true`. The [normal application replay](server-filter/field-notes.json) completed the same Field notes.zip and Nested.zip checks as on Windows 11. I independently checked both keyboard and pointer ZIP digests, all twelve decoded members, the three output digests and the unchanged original parent. See the [limits](server-filter/projects-limits.png), [filter draft](server-filter/filter-draft.png), [two paths](server-filter/filter-applied.png), [cancelled save](server-filter/nested-cancelled.png) and [Undo](server-filter/nested-undo.png). The separate Narrator replay in this job stopped before choosing Keep both on the second conflict dialog. The earlier [nine speech observations](#narrator-through-conflicts-and-save-as) are from their own run.

## Preview from a second column

[Same x64 desktop and inputs](https://github.com/stokaro/arcforge/actions/runs/52521504312/job/162491831305) at 48927611c06024a201f039480b14851cae29602b. With the five shortcuts above, the driver now checks the actual view label before continuing. In Columns, click Illustrations and then Alpine lake.png in the [second column](inside/views-inside.png). Wait for Data verified and Extract 1 file. Press Space to open the [782 × 572 native preview window](inside/views-detached.png). Escape returns to the original document. Ctrl+4 shows [four files](inside/views-thumbnails.png) with three thumbnails and a generic icon still visible for Pine valley.png at capture time. Ctrl+2 shows the [same selection in Outline](inside/views-outline.png). The [record](inside/routes.json) includes the selection checks, original digest and frame sizes. The keyboard replay also passed all 23 steps.

## Full release ZIPs on two Windows hosts

[Windows type scale, packaged](https://github.com/stokaro/arcforge/actions/runs/52517197735) built both full 0.4.0-dev ZIPs at clean commit 7754b470795afbcab163752301f0febc97218568. Use `packaged=true`. Each job ran `cargo xtask package --target $env:TARGET --variant full`, verified the ZIP checksum before unpacking and checked source revision, target and clean tree in BUILD-INFO.json. ArcForge ran from a disposable unpacked copy with the test desktop graphics driver. These are unsigned release builds without native-capture. Neither run installed an MSI. The first [attempt](https://github.com/stokaro/arcforge/actions/runs/52514593704) stopped at the replacement prompt. In the successful runs Alt+N declined replacement.

| Native application and system | Original release ZIP | Launch and evidence |
| --- | --- | --- |
| [Windows 11 ARM64](https://github.com/stokaro/arcforge/actions/runs/52517197735/job/162477274264), 25H2 build 26200.10251, 1024 × 768, 96 DPI, 946 × 679 window | [Build](portable-arm64/BUILD-INFO.json) and [SHA-256](portable-arm64/arcforge-0.4.0-dev-aarch64-pc-windows-msvc.zip.sha256) | [57 frames recorded](portable-arm64/field-notes.json), [three files](portable-arm64/dark-three.png), [two planned after filtering](portable-arm64/filter-applied.png), [reopened ZIP](portable-arm64/keys-reopened.png), [cancelled save](portable-arm64/nested-cancelled.png) |
| [Windows Server 2025 x64](https://github.com/stokaro/arcforge/actions/runs/52517197735/job/162477274797), 24H2 build 26100.34034, 1920 × 1080, 96 DPI before display changes | [Build](portable-x64/BUILD-INFO.json) and [SHA-256](portable-x64/arcforge-0.4.0-dev-x86_64-pc-windows-msvc.zip.sha256) | [58 frames recorded](portable-x64/field-notes.json), [new conflict](portable-x64/conflicts-late.png), [three written](portable-x64/projects-done.png), [sorted rename](portable-x64/keys-sorted.png), [Undo on parent](portable-x64/nested-undo.png) |

The Windows 11 registry product string still says Windows 10 Enterprise. Build 26200, 25H2 and the win11-vs2026-arm64 image identify the actual Windows 11 host.

On both systems I checked the frame dimensions against the original PNG headers, the input SHA-256 against a fresh Field notes.zip on Linux, and the reported extracted digests against three independently decoded members. The keyboard and pointer copies of Braies.zip on both hosts had SHA-256 `757c54b644ebb31d40fa5afbf9a4ff0c516c6fe8eb24a585594b4c210dfb7107`. All 12 decoded members matched, including the renamed Alpine lake.png. Both runs also checked two retained decisions at a late collision, three original outputs and three renamed copies, the two-file filter preview and both parent paths after cancelling Save As and using Undo.

The same x64 executable opened Live display scale.zip for the [display replay](portable-x64/replay.json). [100%](portable-x64/01-original-100.png) → [150%](portable-x64/02-scaled-150.png) → [100%](portable-x64/03-restored-100.png) → [125%](portable-x64/04-scaled-125.png) → [100%](portable-x64/05-restored-100.png) returned to 1850 × 981 twice. The replay continued at [706 × 563](portable-x64/06-narrow.png), in [contrast](portable-x64/07-contrast.png), through [a pending rename](portable-x64/08-pending.png), [Undo](portable-x64/09-undone.png), [Save As](portable-x64/10-save-as.png) and the [saved copy](portable-x64/11-saved.png).

## Image order, full screen and adjacent tiles

[Windows Server 2025 x64](https://github.com/stokaro/arcforge/actions/runs/52522921990/job/162496650424), 24H2 build 26100.34034, 96 DPI, debug 24ac119c80e370f73f409f028378d77e08c2b263. Repeat the [Columns workflow](#preview-from-a-second-column) with Field notes.zip. From the separate image window, Full Screen, Right and Left changed the preview title to [Blue hour.png at 1920 × 1080](full-screen/views-fullscreen.png) and back to Alpine lake.png. The first Escape left the preview open, the second returned to the archive. All [four thumbnails](full-screen/views-thumbnails.png) appeared in the five-second frame. Shift+Right extended the selection to [two images](full-screen/views-range.png) with Extract 2 files. [Outline](full-screen/views-outline.png) followed. The [route record](full-screen/routes.json) includes the names, keyboard shortcuts, ownership check result for setup, input hash and frame sizes. The application passed the separate 23-step keyboard replay.

## Opening by path, pane motion and clipboard transfer

[Native x64 input steps](https://github.com/stokaro/arcforge/actions/runs/52508236513/job/162448278293) at merge commit d0bd6792bab6b384ed728ce4437c1dec5fb2145b, Windows Server 2025 x64 24H2 build 26100.34034, 1024 × 768, light appearance at 96 DPI, debug with native-capture. The twelve transitions and four clipboard scenarios passed. The later gallery step in this job stopped at scene 75. See the [subsequent completed gallery](#original-windows-for-all-175-gallery-scenes).

- [Selection record](input/marquee.json) from [check_windows_marquee.ps1](../../scripts/check_windows_marquee.ps1). Drag a selection outside the 902 × 541 window over 320 records in marquee-demo.zip, [move down](input/down-02-outside-window.png), then repeat upward and [release](input/up-03-released.png). The two panes each opened and closed with animation disabled, enabled and disabled again. The [intermediate Inspector frame](input/enabled-inspector-close-intermediate.png) is from the animated phase. [Find a command](input/find-a-command-windows.png) found 45 matches out of 140 commands and selected all 320 rows. [Open by Path](input/open-by-path-windows.png) retained the draft and restored its owner on cancel. Confirming opened [Field Notes — Привет.zip](input/open-by-path-confirmed.png).
- [Clipboard record](clipboard/report.json) from [check_windows_file_transfer.ps1](../../scripts/check_windows_file_transfer.ps1). Copy Outside.txt in Explorer and [paste into Target.zip](clipboard/paste-review.png). [Copy a folder](clipboard/copy-source.png) and [paste it in Explorer](clipboard/pasted-in-explorer.png). [Cut notes.txt](clipboard/cut-source.png), cancel the first paste, [review again](clipboard/move-review.png), save the target and observe [one pending deletion in Move.zip](clipboard/cut-removal-staged.png). The source did not stage removal until the target saved. A [read-only TAR](clipboard/tar-refuses-paste.png) rejected paste. The driver checked the archive contents, clipboard data and the absence of remaining transfer sessions.
- The [ARM64 job on this earlier revision](https://github.com/stokaro/arcforge/actions/runs/52508236513/job/162448278329) observed an Inspector divider at 0 then 136 pixels while closing. The driver now retains the sampled pixels, immediate repeat, elapsed times and a window capture on reversal. Its direction and timing checks are unchanged.

## Two existing names, cancellation and a late third file

[Native ARM64](https://github.com/stokaro/arcforge/actions/runs/52523465390/job/162498491422) and [x64 under emulation](https://github.com/stokaro/arcforge/actions/runs/52523465390/job/162498492038) ran Field notes.zip on Windows 11 ARM64 25H2 build 26200.10251, 1024 × 768, 96 DPI, debug 3c2e66d4215b1b8d66a0acb560035de9ba562098. Use `windows11_only=true` with `accessibility=true`. These regular desktop steps both completed before the separate contrast speech check. They cover exactly two occupied paths on both attempts. Earlier runs began with three on the first attempt.

1. Select the three images by keyboard. After checking their extracted bytes, move First light.png aside, with the two other originals still in place. Choose Skip on one row. [One of two chosen](pair-a/conflicts-partial.png) leaves Extract disabled. Escape leaves the third path absent and preserves all three digests.
2. [Retry](pair-a/conflicts-resolve-plan.png). The conflict dialog starts with zero of two chosen. Choose [Keep both on both rows](pair-a/conflicts-ready-2.png). Restore First light.png immediately before confirmation. The new review shows [one unanswered row](pair-a/conflicts-late.png) with two previous decisions retained. There are still only three files and all match their original hashes.
3. [Answer the last question](pair-a/conflicts-ready-1.png) and confirm. The [report](pair-a/conflicts-complete.png) is followed by checks of three originals, three renamed copies, the input archive and both saved ZIPs. See [ARM64](pair-a/field-notes.json) and [x64](pair-x/field-notes.json).

The UI Automation proxy described both native combo boxes as Pane. The driver now compares the active dialog, control IDs 106 and 108 and the actual focused ComboBox HWND before typing. It also checks the foreground process and records the UI Automation focus. No retry sends Apply or Extract twice.

## Windows 11 Narrator in contrast

The x64 debug application under emulation used the same Windows 11 ARM64 host configuration above, 960 × 727 contrast window, and Narrator 10.0.26100.10075. The [speech log](heard-x/narrator.json) and [keyboard record](heard-x/field-notes.json) cover nine checkpoints. Each required new speech since the previous recap. I independently checked the cumulative text and each new interval, all three original ZIP member digests and the saved Braies.zip digest.

[Three selected](heard-x/dark-three.png) → [options](heard-x/dark-options.png) → [first result](heard-x/dark-complete.png) → [one of two decisions](heard-x/conflicts-partial.png) → [one late file](heard-x/conflicts-late.png) → [second result](heard-x/conflicts-complete.png) → [sorted rename](heard-x/keys-sorted.png) → [Redo](heard-x/keys-redo.png) → [saved copy](heard-x/keys-reopened.png).

The native ARM64 attempt at that revision completed seven recap reads. UI Automation could not open the speech history root at Redo. The next revision retries the read inside the existing timeout and records the exception type. It does not repeat the keyboard action.

The [matching x64 Server 2025 job](https://github.com/stokaro/arcforge/actions/runs/52523458782/job/162498469401) at 3c2e66d, build 26100.34034 and 96 DPI, passed both its standalone reading test and the [nine new speech intervals](heard-server/narrator.json). See [one of two](heard-server/conflicts-partial.png), [third arrival](heard-server/conflicts-late.png), [saved copy](heard-server/keys-reopened.png) and the [keyboard output checks](heard-server/field-notes.json). The separate light appearance pointer step failed at Save As. The trail showed File name gaining focus between two reads, then Tab moving away. The next driver uses the same focus sample for the decision and the trail and waits for initial focus before sending Tab.

## Windows 11 pane transitions

[Native ARM64](https://github.com/stokaro/arcforge/actions/runs/52524253908/job/162501193936), a1612648d369c73557dc2eee1b4b6ca832dbe821, Windows 11 25H2 build 26200.10251, light appearance at 96 DPI on the isolated 1024 × 768 client. Run `windows11_only=true` without the speech option. The [motion record](pane-arm64/marquee.json) contains 12 successful transitions across the same three animation settings as the x64 server test. During [Inspector close](pane-arm64/enabled-inspector-close-intermediate.png) the measured widths were 280, 253, 175, 5 and 0 pixels over 381 ms. The previous reversal did not recur in this run. [Find a command](pane-arm64/find-a-command-windows.png), [Open by Path](pane-arm64/open-by-path-windows.png) and [the new window title](pane-arm64/open-by-path-confirmed.png) were also checked. The emulated x64 build in this run passed the archive workflow but failed to locate an ordinary marquee window within seven seconds. The [diagnostic run](https://github.com/stokaro/arcforge/actions/runs/52526179069/job/162507728863) allowed 30 seconds and reported process exit 0xC000001D before an ordinary window opened. This is an illegal instruction. The follow-up restored the original seven-second limit and applied the same SSE2 and 128-bit vector Mesa settings as Field notes only to the emulated x64 test process.

## Server recheck after fixing the picker observation

[All steps passed](https://github.com/stokaro/arcforge/actions/runs/52526173934/job/162507711484) on Windows Server 2025 x64 24H2 build 26100.34034 at 29ccd93ff3a8cbd150c8275c66c38e9b8a61b016. Use `accessibility=true` on a disposable 1920 × 1080 desktop at 96 DPI, debug with native-capture. The driver now checks the same focus sample it records. The save picker accepted the typed path. [Redo](server-final/image-redo.png), [reopened ZIP](server-final/image-reopened.png), [pending child](server-final/nested-parent.png), [cancelled save](server-final/nested-cancelled.png) and [Undo](server-final/nested-undo.png) completed. The [archive record](server-final/field-notes.json) has the expected three output digests and twelve saved member digests.

- [Two-document replay](server-final/documents.json), [standalone Narrator reading](server-final/reading.json) and [nine fresh speech intervals](speech-final/narrator.json) completed. The [keyboard record](speech-final/field-notes.json) shows [one choice](speech-final/conflicts-partial.png), [two choices after retry](speech-final/conflicts-ready-2.png), [third arrival](speech-final/conflicts-late.png), [second extraction](speech-final/conflicts-complete.png) and [reopened copy](speech-final/keys-reopened.png).
- The [12-scene UI Automation audit](server-final/accessibility.json) had an empty problems list. It reported 61 observations, 48 for Windows and 13 for ArcForge. The latter are seven repeats of the archive breadcrumb and six of Expand Docs without individual Tab stops. These duplicate the navigation and row arrow actions. The audit includes the target directory and the two files actually extracted.

## Matching pane checks with the x64 capture driver configured

[Windows 11 native ARM64](https://github.com/stokaro/arcforge/actions/runs/52528030442/job/162514002463) and [x64 under emulation](https://github.com/stokaro/arcforge/actions/runs/52528030442/job/162514002074) at 7aba603ae090d08edeaeb2623e42231483192253. Same 25H2 desktop, 96 DPI, 902 × 541 marquee-demo.zip window, debug application and inputs as the preceding pane check. After applying the emulation settings to the test process, both opened under the original seven-second limit. Each recorded twelve transitions and restored the original Windows animation preference.

| Application | Inspector closing, pixels in capture order | Other observations |
| --- | --- | --- |
| [ARM64 record](panes-a/marquee.json) | [280 → 268 → 182 → 80 → 1 → 0](panes-a/enabled-inspector-close-intermediate.png) | [Open by Path](panes-a/open-by-path-confirmed.png), [palette](panes-a/find-a-command-windows.png), [archive workflow](panes-a/field-notes.json) |
| [x64 record](panes-x/marquee.json) | [280 → 267 → 199 → 76 → 0](panes-x/enabled-inspector-close-intermediate.png) | [Open by Path](panes-x/open-by-path-confirmed.png), [palette](panes-x/find-a-command-windows.png), [archive workflow](panes-x/field-notes.json) |

I verified both archive workflow records against the independent Field notes.zip reader again. The three output hashes, both saved ZIP digests, all twelve members, nested cancellation and undo matched.

## Repeating the speech checks on the client

In [the native ARM64 run](https://github.com/stokaro/arcforge/actions/runs/52527587875/job/162512507501) at 02fe81e, all archive operations completed and the driver collected nine speech samples. The initial result was announced as “Extraction complete” and “Done, button”. Its interval did not include the expected count and bytes. The other eight speech checks passed. The [x64 replay](https://github.com/stokaro/arcforge/actions/runs/52527587875/job/162512508125) reached the correct focused combo but K left Choose an action unchanged. A subsequent driver allows the result announcement to finish before asking Narrator to repeat focus. It uses End, checks Skip and uses Up to choose Keep both before applying the answer. The required result text and the checks before writing are unchanged.

[The emulated x64 run](https://github.com/stokaro/arcforge/actions/runs/52529576480/job/162519269091) at 9fb865fd4ef7454686878cc4f728df344bbae515 passed all [nine fresh speech intervals](client-voice-x/narrator.json). The same Windows 11 25H2 desktop used the contrast theme, 96 DPI, Field notes.zip and the debug x64 application. Both the [initial result](client-voice-x/dark-complete.png) and the [second result](client-voice-x/conflicts-complete.png) had new speech including the count, 7.6 MiB and source status. The [keyboard record](client-voice-x/field-notes.json) includes the three focused controls, both conflict attempts and Braies.zip. I checked every interval and the output digests separately.

The [ARM64 run](https://github.com/stokaro/arcforge/actions/runs/52529576480/job/162519269658) at that revision completed both archive workflows. It captured the first five spoken checkpoints, including the first result, then UI Automation returned an empty Speech recap after a COM error. Empty text did not establish the four remaining announcements. The next driver requires text before leaving the checkpoint and reopens only a missing or empty recap once.

## Opening the next archive during a full preview

[Windows desktop run](https://github.com/stokaro/arcforge/actions/runs/52541986476/job/162561881800) at 805ee3e52fad963454629df5bf811aac4faddd53 used the f076dc3 application sources with a separate observer. The [report](switch-preview/check.json) identifies the CI native-capture executable and both inputs. Server 2025 x64 24H2 (26100.34034), light theme, 1920 × 1080 at 96 DPI, 1122 × 719 main window and 782 × 572 detached preview. All nine PNGs include the native frames.

Use [check_windows_switch_preview.ps1](../../scripts/check_windows_switch_preview.ps1) with -Application and an unused -Output directory on the prepared hosted desktop. It builds Survey.zip with three binary members and 99,997 notes. The original run used the same script under a temporary name in the verification branch. It took 6,091 ms to observe the first row. Peak process working set for the whole replay was 366,448,640 bytes. This fixture is different from the earlier timing comparison.

1. Open a 65 MiB stored member and move from [page one](switch-preview/01-partial.png) to [page two](switch-preview/02-second.png). Both pages correctly state that the checksum is unchecked.
2. Open a 65 MiB compressed member. The [space notice](switch-preview/03-before-preparing.png) precedes the [verified result](switch-preview/04-prepared.png).
3. Select a 63 MiB member, [request a full preview](switch-preview/05-on-demand.png) and press Ctrl+O while [Stop is still available](switch-preview/06-reading.png). Choose Itinerary.zip in the native picker and select Agenda.txt. After five seconds [the new selection and verified preview](switch-preview/07-other.png) were still present with no stale reading status. Both source hashes stayed unchanged. The capture proves when the picker was invoked. It does not time the worker relative to final picker confirmation.

## Caption on two displays and a further speech check

[Original frames, focus, bounds and speech](title-merge/README.md) from the automatic caption job at e0bcbcf include the menu on two virtual displays and the New archive dialog before and after Space. The single exposed toolbar sample on the second display is recorded in the trace.

The [Windows 11 client replay](https://github.com/stokaro/arcforge/actions/runs/52542264225) at 6a17d6583bc91fdf96475fc3d2b15cfed890b629 used [a separate observer](https://github.com/stokaro/arcforge/blob/6a17d6583bc91fdf96475fc3d2b15cfed890b629/scripts/check_windows_narrator_reading.ps1) with the f076dc3 application code and the original Field notes.zip. ARM64 Windows 11 25H2 build 26200.10251, 1024 × 768, contrast theme, 96 DPI, native-capture debug builds. The [earlier failed observations](https://github.com/stokaro/arcforge/tree/b364f224583275911b6e7fa22f63ccd20200f03e/screenshots/windows-workspace/voice-check) include all four transcripts.

- On emulated x64 the [speech log](saved-voice-x/narrator.json) includes all nine expected phrases. I compared successive prefixes and checked only new text in order. The first interval contains selection, scope and output count. The second includes both conflicts and the second result. The third has the renamed selection after sorting. The fourth contains Redo and Saved Braies.zip. Allow eight seconds for speech after [Save As](saved-voice-x/keys-saved.png) before [expanding Illustrations](saved-voice-x/keys-reopened.png). The [keyboard report](saved-voice-x/field-notes.json) has the same saved ZIP SHA-256 as the earlier runs.
- On native ARM64 the bulk selector still showed [Choose an action](saved-voice-a/dark-failure.png) after End, and the [driver stopped](saved-voice-a/narrator.json) before applying a choice. The ordinary archive replays on both builds passed separately. The failed contrast run remains open.

## Selection by filter and the last visible row after F2

[First replay](https://github.com/stokaro/arcforge/actions/runs/52541073383/job/162558742316) at bcf7206f3f08f5da6e06613c6587b6768fa5cb93, [repeat after the fix](https://github.com/stokaro/arcforge/actions/runs/52544985373/job/162572274867) at 6fedf9000984dc076859a523bf029ef7c7a459a7. The change to application code is bba45c0af86eb817915d4e7e074de5deedc5726e. Windows Server 2025 x64 24H2 (26100.34034), light theme, 1920 × 1080 at 96 DPI, native-capture debug build and 1182 × 641 archive window. These are native desktop frames. Both runs also had separate failures in the creation-field and background job observers.

Run [capture_windows_filters_presets.ps1](../../scripts/capture_windows_filters_presets.ps1) with -CheckWorkspace on a prepared hosted desktop. It generates a separate 15-member Field notes.zip with Plan.txt and four photo folders. The SHA-256 is `c0feb1d9f0f25b42aa92716bfc792a748bc9ee71596791f93208b98bc121bf63`.

1. Open Select by filter with Alt+E. Type harbr, use Left and insert o, then insert and remove x. [The affected list follows the edit](revert/03-filter-typed.png). Apply [a saved filter](revert/04-filter-saved.png), test [no matches](revert/06-filter-takes-nothing.png), then restore the filter and [select the entries](revert/07-filter-selected.png).
2. Select Plan.txt at the bottom of the list. Use F2, Ctrl+A, Trip.txt and Enter. [Before the fix](row-before/failure.png) the new pending bar reduced the list height and hid the selected filename. The [first observer](row-before/replay.json) timed out. On the repeat, compare [Plan.txt](revert/08-icons-only.png) with [Trip.txt above Undo and Save](revert/09-pending.png).
3. Use File → Revert to saved, then Escape. [The pending rename stays visible](revert/11-result-Cancel.png). Repeat and [confirm](revert/10-confirm-Revert.png). [Plan.txt returns](revert/11-result-Revert.png) and the pending marker disappears. The [second report](revert/replay.json) verifies that neither action altered the original archive.

## Short form with both password fields in view

[Original check](https://github.com/stokaro/arcforge/actions/runs/52544985373/job/162572274867) at 6fedf9000984dc076859a523bf029ef7c7a459a7 and [replay after fb60a16](https://github.com/stokaro/arcforge/actions/runs/52547913453/job/162582351118) at f37300a044165c753419778ee0189431cb3349de. Server 2025 x64 24H2 (26100.34034), light, 1920 × 1080 at 96 DPI, native-capture debug executable. Original native frames of the 632 × 366 short form and the 842 × 613 full form. The other Activity check in the same job had a separate file comparison failure.

[The script](../../scripts/check_windows_creation_fields.ps1) opens a 24-byte Field notes.txt with --compress. Tab from [Name](protect/initial.png) to Password and press Space. Previously the [first field was cut off](protect-before/failure.png). Now the [checkbox and both blank password fields](protect/confirmation.png) stay in view. The script checks the Win32 Edit class, password style and rectangle against the parent. Open [More options](protect/full.png) and return with Fewer options. Tab to Password and check [both fields again](protect/short.png). The [report](protect/check.json) records bounds, focused filename and source digest. No password was entered. Escape left the file unchanged and wrote no archive. The native short_form tests including focus retention also passed.

## Background conflict and Stop with another document open

[Complete run](https://github.com/stokaro/arcforge/actions/runs/52550878791/job/162592603624) on Server 2025 x64 24H2 (26100.34034). Verification revision e6609a0beef4c5aa7f1de18d805b13e20bc0b622 used the fb60a16 application sources, native-capture debug build, light theme, 1920 × 1080 at 96 DPI. [Original frames, titles, dimensions, hashes and terminal text](activity/check.json) include the 982 × 671 workspace and the 825 × 557 Activity window.

[The observer](../../scripts/check_windows_waiting_job.ps1) creates Projects.zip with 45,000 numbered notes and Other.zip with Untouched.txt. It uses native input in an isolated directory and reads the retained content independently with Python zipfile.

1. Choose Skip for [the first occupied path](activity/02-first.png), introduce Note-44999.txt before confirmation, and [continue in the background](activity/03-background.png). Use Ctrl+O and the system picker to open [Other.zip](activity/04-second.png).
2. In [Activity](activity/05-waiting.png) select the original job, then review [the late collision](activity/06-late.png). Only the two pre-existing files were on disk. Check their original text and both ZIP hashes before [confirming Skip](activity/07-decided.png).
3. Stop [the running extraction](activity/08-running.png) after at least 85% of the destination files appear. There were 38,399 paths before the click. Reselect the terminal history row. The [canceled job](activity/09-terminal.png) reported 38,643 complete files and an incomplete Project/Note-38644.txt with zero bytes written. The final set contained exactly those entries and the two pre-existing files. All complete files matched the corresponding ZIP members byte for byte. The partial file matched the reported length and prefix. Both original files and both ZIPs were unchanged. Escape returned to [Untouched.txt in Other.zip](activity/10-restored.png).
4. The earlier [f37300a observation](https://github.com/stokaro/arcforge/actions/runs/52547913453/job/162582351118) compared a reported zero-byte partial file with its entire member and failed. The revised check requires the exact reported name and length and verifies the prefix. It rejects unexpected files and unreported truncation.

## Archive preview inside Windows Explorer

The [Windows 11 ARM64 client job](https://github.com/stokaro/arcforge/actions/runs/52536906145/job/162545447397) (25H2, 26200.10251) and [Server 2025 x64 job](https://github.com/stokaro/arcforge/actions/runs/52536906145/job/162545447534) (24H2, 26100.34034) ran [the preview handler check](../../scripts/check_windows_preview_handler.ps1) with the release arcforge_preview.dll at PR merge e0bcbcf5fcb2f1eeeeae1b0efdb64be6f10132b6, head f076dc3. The [client](explorer-preview-arm/observations.json) and [server](explorer-preview-x/observations.json) records contain selected fields of preview-handler.json from artifacts 18158966585 and 18159510728, with the original report digest and the sizes and digests of the included frames. The client runner image and build identify Windows 11 even though the compatibility product name says Windows 10 Enterprise.

The original Explorer window frames use PrintWindow and DWM bounds, 978 × 681 or 992 × 688 in a 1024 × 720 work area at 96 DPI. Both systems used the same generated Vacation Photos.zip. The frames show Explorer hosting the shell extension. Opening the desktop application through a file association is a separate check.

1. Select [Vacation Photos.zip](explorer-preview-arm/01-first-selection.png). Use Home, Down, Right twice, Left twice, then Multiply to [expand the tree](explorer-preview-arm/23-keyboard-expanded.png). Enter collapses it. Both handlers recorded parent and child focus and the row count after each key.
2. Toggle [Show hidden items](explorer-preview-x/24-hidden-items-shown.png). The summary changes from seven items with four hidden to eleven items. After 109 selections, both [client](explorer-preview-arm/27-after-quick-selection.png) and [server](explorer-preview-x/27-after-quick-selection.png) showed Field Notes.
3. Check [dark](explorer-preview-arm/28-dark.png) and [contrast](explorer-preview-x/29-high-contrast.png) and restore the original contrast setting. Both reports recorded no modified sources, added files or crash events, and unchanged user sessions.

## Repeat on the release executables

The [native ARM64 job](https://github.com/stokaro/arcforge/actions/runs/52550870238/job/162592569166) and [x64 job](https://github.com/stokaro/arcforge/actions/runs/52550870238/job/162592570217) used verification revision e6609a0beef4c5aa7f1de18d805b13e20bc0b622 with the same Rust sources as fb60a16. Run [Windows list text at 200%](../../.github/workflows/windows-type-scale.yml) with only the packaged option enabled. Each job built the full 0.4.0-dev unsigned ZIP, checked the SHA-256 sidecar, expanded a disposable copy and checked its build identity. The test renderer is a CI addition to the temporary copy. Neither executable used native-capture.

| Platform | Release provenance | Field notes.zip |
| --- | --- | --- |
| Windows 11 ARM64 25H2, build 26200.10251, 1024 × 768, 96 DPI | [Build](release-arm64/BUILD-INFO.json) · [SHA-256](release-arm64/arcforge-0.4.0-dev-aarch64-pc-windows-msvc.zip.sha256) | [57 frame observations](release-arm64/field-notes.json) · [Open](release-arm64/light-open.png) · [Late conflict](release-arm64/conflicts-late.png) · [Saved](release-arm64/keys-reopened.png) |
| Server 2025 x64 24H2, build 26100.34034, 1920 × 1080, 96 DPI | [Build](release-x64/BUILD-INFO.json) · [SHA-256](release-x64/arcforge-0.4.0-dev-x86_64-pc-windows-msvc.zip.sha256) | [58 frame observations](release-x64/field-notes.json) · [Open](release-x64/light-open.png) · [Output](release-x64/dark-output.png) · [Saved](release-x64/keys-reopened.png) |

Both reports include per-executable hashes. I checked the frame dimensions against the PNG headers and compared the input, three extracted PNGs and all 12 decoded members of the renamed copy with the Linux fixture. On each system pointer and keyboard saves produced identical ZIP bytes with SHA-256 `757c54b644ebb31d40fa5afbf9a4ff0c516c6fe8eb24a585594b4c210dfb7107`. Canceling the nested save kept the parent ZIP intact. On x64 the [scale replay](release-x64/replay.json) also passed the [150%](release-x64/02-scaled-150.png), [100%](release-x64/03-restored-100.png), [125%](release-x64/04-scaled-125.png), [restored 100%](release-x64/05-restored-100.png), [narrow](release-x64/06-narrow.png) and [contrast](release-x64/07-contrast.png) checks.

For the [background scenario above](#background-conflict-and-stop-with-another-document-open) the x64 release executable had the same hash in both reports. [Activity](activity-release/05-waiting.png) returned to the original archive's [late decision](activity-release/06-late.png) with two files still on disk. The observer counted 38,445 paths immediately before Stop. [The completed report](activity-release/09-terminal.png) showed a canceled operation, 39,013 complete files and one skipped entry. The final set contained those complete files, the two originals and no partial file. [The independent byte check](activity-release/check.json) verified every retained file, both sources, and the [return to Other.zip](activity-release/10-restored.png). Counts vary with timing. A zero-byte incomplete file was reported in the earlier debug run.

## Archive folders in Explorer and the Open dialog

[Windows 11 Enterprise ARM64](https://github.com/stokaro/arcforge/actions/runs/52556112868/job/162610876583) build 26200 and [Server 2025 x64](https://github.com/stokaro/arcforge/actions/runs/52556112868/job/162610876945) build 26100, both 1920 × 1080 at 96 DPI, light theme. The [archive folder workflow](../../.github/workflows/probe-windows-folders.yml) built the debug application and helper at e6609a0beef4c5aa7f1de18d805b13e20bc0b622. Both jobs separately checked read-only access to two archives under a standard user. The desktop frames below are from the subsequent interactive runner accounts.

1. Open Field Guide.zip with --open-as-folder. The [desktop script](../../scripts/check_windows_archive_folder_ui.ps1) checks that the PNG read through the projected folder matches the source, [Explorer shows three items](folder-arm64/01-explorer.png) and a [Python/Tk file picker](folder-x64/03-file-dialog.png) reads the exact checklist bytes. Windows Search found the path on both desktops.
2. Open File › Archive folders › Field Guide.zip and select [Close folder](folder-arm64/05-folder-menu.png) with the keyboard. The directory disappeared while the app stayed open. After quitting, the root was gone and the ZIP hash was unchanged. [Client report](folder-arm64/desktop.json) · [Server report](folder-x64/desktop.json).
3. The [progress script](../../scripts/check_windows_archive_folder_progress.ps1) creates Survey.zip with 30,000 empty entries. The [client](folder-arm64/07-listing-progress.png) had populated 9,216 entries and the [server](folder-x64/07-listing-progress.png) 5,120 at capture time. Explorer opened after all 30,000 were available. In a separate long read, Contents.txt remained readable while copying another entry. Canceling left no output file. A second copy yielded the expected content. [Client timings](folder-arm64/progress.json) · [Server timings](folder-x64/progress.json).

## Moving and renaming an archive file

[Server 2025 x64 job](https://github.com/stokaro/arcforge/actions/runs/52556957348/job/162613848867), 24H2 build 26100.34034, 1920 × 1080, light theme, 96 DPI. Native-capture debug build bc4ffe85aa012cb5b36974a5c8a8963b5cb0474a. [The keyboard script](../../scripts/capture_windows_settings_activity.ps1) creates Field report.zip and two different folders called Archive. The move and newer-schema steps passed. The separate damaged-profile step exposed a return-to-Settings bug.

1. With -CheckArchiveMoves, follow Edit places to [Places](archive-move/09-places.png) in the workspace. Return to the archive and [move the ZIP](archive-move/09-move-archive-to.png) to R&D archives.
2. Choose the Archive folder containing an existing file called Field report.zip. Respond to the [occupied name](archive-move/11-name-taken.png) with Field report 2. [The window followed the new name](archive-move/12-archive-renamed.png). The [three SHA-256 values](archive-move/replay.json) agreed. The older file still contained Another report. Move the test ZIP to the Recycle Bin and check its original folder and the empty application window.
3. Separately, with ARCFORGE_CAPTURE_FUTURE_SETTINGS=1, launch with schema 99, open Settings and close the app. The warning was visible [at startup](newer-settings/01-status-notice.png) and [in General](newer-settings/02-settings-notice.png). The [original file stayed byte-identical](newer-settings/replay.json).
4. With a truncated settings.json the earlier driver [found Reset](reset-before/02-search.png). After [Escape on Cancel](reset-before/03-cancel.png), focus returned to [the archive](reset-before/failure.png). [The Tab trace](reset-before/replay.json) could no longer reach Reset. The old driver also incorrectly expected Reset to overwrite malformed JSON. The new check repairs a disposable copy externally before testing either reset decision.

## MSI registration and the Explorer extraction regression

[Windows 11 ARM64](https://github.com/stokaro/arcforge/actions/runs/52536906145/job/162545447397) 25H2 build 26200.10251 and [Server 2025 x64](https://github.com/stokaro/arcforge/actions/runs/52536906145/job/162545447534) 24H2 build 26100.34034. Both jobs used the unsigned 0.4.0-dev MSI at PR merge e0bcbcf, head f076dc3. Original 1024 × 720 PrintWindow frames in light appearance. The installer report does not include DPI. [ARM64 observations](handler-before-arm64/observations.json) and [x64 observations](handler-before-x64/observations.json) give the MSI hashes, check outcomes and screen metadata extracted from msi-lifecycle.json in artifacts 18162417137 and 18162321536.

- [The registered handler opened the first ZIP](handler-before-arm64/05-open-archive.png), [opened a second ZIP in another window](handler-before-x64/05b-second-archive.png) and [tested that ZIP in its own window](handler-before-arm64/05c-explorer-test.png). The Test command reported that the entry was intact.
- Both reports then recorded the same failure in open-archive-through-registration. The [installer check](../../scripts/check_windows_msi.ps1) invoked Extract with ArcForge and expected the second window to own the system folder picker. The new in-app destination suggestion had also taken over this external command. There was no picker frame to capture. The ARM64 job also hit 135 minutes while the installer step was still running. Its job budget now matches Windows x64 at 165 minutes. The individual MSI assertions and time limits are unchanged.

## Selection under Narrator on Windows 11

Both [69473bf](https://github.com/stokaro/arcforge/actions/runs/52556492866) and [f5caa26](https://github.com/stokaro/arcforge/actions/runs/52559642668) used Windows 11 ARM64 25H2 build 26200.10251, 1024 × 768, contrast mode at 96 DPI, native-capture debug executables, Field notes.zip and the [four-interval speech observer](https://github.com/stokaro/arcforge/blob/f5caa2655574e12e8707a2a1ffc5247dfa68d787/scripts/check_windows_narrator_reading.ps1). This observer collects nine expectations in order and excludes speech from earlier operations. The regular PR workflow retains its per-checkpoint reads. The latest client images still come from ARM hardware for both executable architectures.

The [earlier UIA trace](saved-voice-a/field-notes.json) recorded control 108 as a Pane named Choose an action with a null value. The observer now checks both the name and the Win32 focus handle before repeating End once if the selection has not changed. It never repeats Apply or Extract.

| Run | Native ARM64 | x64 under emulation |
| --- | --- | --- |
| 69473bf | [8 of 9](combo-arm/narrator.json), both list decisions worked, missing the first count and byte total after [Extraction complete](combo-arm/dark-complete.png) | [9 of 9](combo-emu/narrator.json), including the result, [bulk choice](combo-emu/conflicts-ready-2.png) and Save As |
| f5caa26 | [8 of 9](speech-report-arm/narrator.json), both extraction summaries present, no fresh saved message at the last checkpoint. The [saved copy](speech-report-arm/field-notes.json) had the expected SHA-256 | [No text from the last Speech recap window](speech-report-emu/narrator.json) despite the [reopened ZIP](speech-report-emu/keys-reopened.png) |

Allowing 18 seconds to read each result before changing focus helped capture both native extraction summaries in the second run. It did not establish reliable speech through the whole workflow. An image or UIA name cannot stand in for the missing speech.

## Repairing settings and returning from Reset

[Passing native run](https://github.com/stokaro/arcforge/actions/runs/52563519666/job/162636683892). Server 2025 x64 24H2 (26100.34034), 1920 × 1080 at 96 DPI, native-capture debug build 9484db452cd6933069df3e6394c6a71a13be0b5e with the same Rust sources as 467325e. [The observer](../../scripts/capture_windows_settings_activity.ps1) ran with -CheckSettingsRecovery and a new portable home. The [report](repair/replay.json) includes the three settings file digests, ZIP digest, desktop and frame dimensions. The executable starts with the system theme, switches to dark after repair and returns to the system appearance on Reset.

1. Open Field report.zip with an incomplete settings.json. Use Ctrl+Comma. [Open settings file location and Retry](repair/01-unreadable.png) remain available. Tab to Retry and press Space. The [second read failed](repair/02-unrepaired.png), the original file stayed intact and the observer found no activity.jsonl.
2. Navigate to [Advanced](repair/03-before-repair.png). Repair the temporary profile externally to contain a dark appearance preference. Retry reads the file on a worker. [The same page](repair/04-reloaded.png) now has the repaired appearance and retention. The screen check did not activate the location button.
3. Choose Reset settings. [Cancel has focus](repair/05-cancel.png). Escape returned to [Advanced](repair/06-canceled.png) with the repaired file hash unchanged. Confirm with Alt+R on the [second attempt](repair/05-reset.png). [General](repair/07-defaults.png) now used the default appearance. Escape returned to [the same archive](repair/08-return.png). The ZIP hash matched after quit.
4. The [intermediate driver](https://github.com/stokaro/arcforge/actions/runs/52559634436/job/162623131335) failed when it attempted to read a missing appearance property under PowerShell StrictMode. The reset file contained only schema_version. The final check accepts a missing override or the system value and verifies that the output parses again after quitting.

## Replaying the file manager handoff

The [same run](https://github.com/stokaro/arcforge/actions/runs/52563519666/job/162636683892) used -CheckArchiveMoves to open Field report.zip, then invoked the application again with --extract-archive -- and that path. The [native picker](archive-shell/08-explorer-extract.png) belonged to the first archive window. Escape returned to the workspace. The second process exited successfully. The observer checked the input digest and the complete list of paths below the fixture directory before and after cancellation. It then [moved the ZIP](archive-shell/09-move-archive-to.png), [resolved the occupied name](archive-shell/11-name-taken.png) and checked the three matching hashes in the [report](archive-shell/replay.json). This second-process check is independent of installing the MSI. The registration check runs separately in CI.

## Release ZIPs after the settings change

[Both package jobs](https://github.com/stokaro/arcforge/actions/runs/52560093825) passed at f5caa2655574e12e8707a2a1ffc5247dfa68d787 with the 04fec0e application code, before the file manager picker change. The same unsigned full 0.4.0-dev packaging procedure and fixture as [above](#repeat-on-the-release-executables) ran on [Windows 11 ARM64](profile-arm64/field-notes.json) and [Server x64](profile-x64/field-notes.json). The [client build](profile-arm64/BUILD-INFO.json) and [server build](profile-x64/BUILD-INFO.json) both recorded clean sources. In each report I verified the three extracted images and all 12 decoded members against the Linux fixture. The [client](profile-arm64/keys-reopened.png) and [server](profile-x64/keys-reopened.png) had identical saved ZIP digests. The [scale replay](profile-x64/replay.json) also passed. This time [Activity](profile-x64/09-terminal.png) reported 39,525 complete files and a zero-byte partial Note-39526.txt. The [observer](profile-x64/check.json) verified the entire set of 39,528 paths including the two original files.

## Failed opens and plans with no output

[Four failed replacements before the fix](open-before/README.md) · [The same files after the fix](open-after/README.md) · [PDF and extraction checks](plan-after/README.md) · [Same-name members, narrow review and 100,000 paths](supplement/README.md)

[Windows Server x64 run 52574363095](https://github.com/stokaro/arcforge/actions/runs/52574363095) repeated ten checks with the Rust sources at 4a614b7. All ten passed. Each linked directory includes original screenshots, SHA-256 values, JSON observations, and a link to the input driver at its actual build revision.

| Action | Before | After |
| --- | --- | --- |
| Cancel an incomplete ZIP after selecting Keep.txt | [Empty window](open-before/damaged-failed.png) | [Current.zip, selection and preview retained](open-after/damaged-return.png) |
| Try a locked file with a duplicate recent name | [Only location and cancellation](open-before/locked-prompt.png) | [Retry and file picker](open-after/locked-prompt.png) and [the correct entry after unlocking](open-after/locked-restored.png) |
| Skip the only empty folder | [Continue enabled](empty-before/empty-failed.png) | [Disabled with an explanation](plan-after/empty-excluded.png) and [ready after restoring it](plan-after/empty-restored.png) |

These hosted Server checks cover the indicated windows and controls. Windows 10 and a native Windows 11 x64 desktop remain outstanding.

## Selection at high zoom and keyboard control of ZIP parts

These unedited Windows Server 2025 x64 captures include the window frame. Each linked directory has the exact input driver, commit, OS build, hashes, desktop dimensions and frame sequence. The two zoom runs used 96 DPI, a 900-point client area, light mode and 200% application zoom.

| Check | Initial observation | After the change |
| --- | --- | --- |
| I10, View › Inspector tab › Info | [A narrow split retained the list](inspector-before/README.md) | [The Inspector has the document area](inspector-after/README.md). Back restored all four filtered names and focus on Alpine lake.png at the original 409 px. Escape and Ctrl+0 were checked separately. |
| F07, Down on One file | [The focused radio button did not change](parts-before/README.md) | [Several parts got the focus and its options appeared](parts-after/README.md). The native form test also verified both directions and wraparound across a disabled choice. |
| F09 and F10, return to a draft | [Earlier pointer run](create-preset/README.md) | [Keyboard replay](parts-after/again.png). The same four files, 100 MB parts, folder and name survived changing forms. The two protected fields were empty and Create was disabled. |

At high zoom, compare [Info before](inspector-before/zoom-info.png), [Info after](inspector-after/zoom-info.png), [Hex](inspector-after/zoom-hex.png), [Preview](inspector-after/zoom-preview.png) and [the returned list](inspector-after/zoom-back.png). In the dedicated view the member path and Back precede the tabs, the metadata labels and values have separate columns, and the footer stays below the scroll area. The ordinary split remains available while browsing. At 200% zoom the tabs in that small split wrap and long names shorten. Expand opens the full view without needing to change tabs.

## Further checks on the desktop

- [Two ZIPs on the Drop Bar and three responses to a dropped archive](drop-extra/README.md). The separate drag source was a WinForms process.
- [Seven archive decisions](archive-actions/README.md) and [three changes in one selected folder](sync-selected/README.md). The latter covers Undo, Redo and a saved copy with a byte check of each file.
- [Windows 11 client replay](https://github.com/stokaro/arcforge/pull/1202#issuecomment-8195453386). The x64 build ran under emulation on an ARM64 client. The registry product string on build 26200.10251 is stale.
- [Release ZIPs and 100,000-entry ZIP64 comparison](https://github.com/stokaro/arcforge/pull/1202#issuecomment-8195150822). Two independently decoded outputs on Linux matched the renamed input and each other.

## Presets, extraction actions and retrying an edit

- [Earlier transfer](preset-transfer/README.md) · [review and cancellation](preset-review/README.md) · [native redraw](preset-repaint/README.md). The editor uses a Field notes example and the resolved extension. Only the name pattern waits for Save pattern. The other native editor controls still apply immediately.
- [Before retry recovery](direct-retry-before/README.md) · [after the fix](direct-retry/README.md). The same Windows share mode denied replacement in both tests. The original SHA-256 stayed unchanged until the observer closed its handle. A separate reader compared the renamed file and its contents after Ctrl+S. The encrypted fixture exercise stages a change and undoes it.
- [Actions after extraction](preset-repaint/actions-enabled.png) and [the summary after folding](preset-repaint/actions-folded.png). The Windows observer cancels this draft. The Rust test extracts a member and checks the directory delivered to its simulated desktop.
- [Before](program-review-before/README.md) · [return to Passwords](program-review/README.md). The private profile records no approval for the fictitious program. The observer presses Escape on the password confirmation and verifies the restored controls. It never asks Windows to remove passwords.

These captures are from the native x64 debug application on Server 2025 at 96 DPI. Each directory includes unmodified PNGs, a replay link, an observation file with product identity and a SHA-256 manifest. The program and transfer checks cover UI decisions. They do not prove execution of an imported program or changes to credentials.

## External opens and protected members

For C18, the [first run](external-before/README.md) detected an immediate Notepad handoff. The [repeat with confirmation](external-approval/README.md) verified that Escape preserves selection, releases the private copy and allows a second attempt. Only Open released the file to Notepad. See the [confirmation](external-approval/consent.png) and [status after Cancel](external-approval/declined.png). Each run used a new encrypted fixture with synthetic text.

Two independent tests cover the [G11 separate save after an editor change](keep-edited/README.md) and [G22 read-only ZIP inside an encrypted entry](nested-protected/README.md). Each linked report gives the precise source and test driver, archive checks, limits, original captures and checksums.

## One saved password at a time

[H21 on Server 2025 x64](forget-one/README.md) used different generated passwords for two encrypted ZIPs and five app processes. The [first archive stayed readable](forget-one/Delivery-forgotten.png) after the saved item was removed and [required a password on the next launch](forget-one/Delivery-recheck-prompt.png). The [second archive still opened](forget-one/Postcards-forget-preview.png) with its own item. Both ZIP hashes remained unchanged.

## Windows storage, background input and cancellation

These replays used fresh settings on Windows Server 2025 x64, 96 DPI, light appearance. Each link gives the input, verification revision, driver, native window screenshots and original file checksums. The disposable volumes were built inside a new file-backed disk on a hosted runner.

- **D22 and E10.** [The tiny volume and the mark warning](space-and-mark/README.md) show refusal before any write, then the warning for a destination that cannot store a download mark. [Retry with an edited name](space-retry/README.md) verifies revalidation, retention of the occupied file and the actual bytes at the second destination.
- **E04.** [Switch archives, cancel the prompt, then retry](waiting-password/README.md). A test-only delay expired the password for the generated Postcards.7z session before the first read. The driver checked the native protected field, the absence of output on cancel and on an invalid answer, the resumed file digest and the still-open second archive. The shipping job code has no delay or forced expiry.
- **E12.** [A single gzip stream](stream-unknown/README.md) shows increasing byte counts with no known output total. The 288 MiB output was checked by SHA-256.
- **F13.** [Cancel opening after both volumes appear](stop-after-creation/README.md). A [second run](split-verified/README.md) checked Explorer selection, both entries in the creation report, the set with `7z t` and the digest of a member crossing the split.
- **H18.** Compare [initial selection before the change](recycle-before/README.md) with [Enter on No, then ordinary recycling](recycle-verified/README.md). The first ZIP retained its digest and selection. The second was found in the Recycle Bin with the expected digest. The separate unattended file-operation test [failed before the fix](https://github.com/stokaro/arcforge/actions/runs/52629493100/job/162863942865) and passed on [Server 2025](https://github.com/stokaro/arcforge/actions/runs/52630309034/job/162866674702) and [Server 2022](https://github.com/stokaro/arcforge/actions/runs/52631185047/job/162869690855). The latter also ran the hidden dialog test for both standard negative controls, an unrelated OK dialog and cleanup after the operation.
- **I06.** [Reject redirected local storage](folder-storage/README.md). The [new native warning](folder-extract/README.md) preserved the selected row on Escape. Extract all… opened the normal plan from the warning. No text output was present before confirmation. This covers the storage restriction. Cloud Files was present.

## Standard Windows caption and system menu

The [before run](system-menu-before/README.md) and [fixed run](system-menu/README.md) used the same archived files on Windows Server 2022 x64, build 20348.6019 at 96 DPI. Both used the application's ordinary caption fallback on Windows builds below 22000. Alt+Space opened the real Windows system menu. Previously a printable space reached Search, then Escape closed the popup but left the menu bar tracking. The next period went to the menu. After the fix one Escape returned to the unchanged filter and the first key reached Search. The final string was North.txt with one matching entry. This covers the fallback code path. Windows 10 client verification remains open.

## Keyboard input after the window menu

At 96 DPI, light appearance, the [Server 2025 x64](system-keys-x64/README.md) and [Windows 11 ARM64](system-keys-arm64/README.md) replays each completed 23 steps with no reported problems. Each archive window had a 922 × 611 frame including the caption. Ctrl+F, Alt+Space, Escape and typing notes produced exactly one match. Both desktops then completed rename, Save As, extraction, sorting, menu switching, pinning and closing. The archive input and the saved ZIP had identical SHA-256 values across architectures. Reading both archives and the extracted files independently verified all 36 bytes of Guide.txt and 26 bytes of Notes.txt under its new name.

On the [1024 × 768 ARM64 desktop](folder-extract-arm64/README.md), Escape from the folder warning kept the selection. The second attempt opened the three-file plan without writing data. The runner's default desktop displayed Windows first-run setup, so the repeat used the repository's isolated Win32 desktop. Build 26200.10251 identifies Windows 11.

## Independent searches and folder visits on Windows

B13 and B24 previously linked to a command trace. The [first eight frames](search-history/README.md) show both simultaneous queries, clearing each in turn and Alt+Left, Alt+Up and Alt+Right. The native Back and Forward lists were missing. The first UI test failed on the missing Back list.

At b047ac1 the same Rust sources and keyboard driver as this change ran the full 25 steps on [Windows 11 Enterprise ARM64](history-arm64/README.md) and [Windows Server 2025 x64](history-x64/README.md). Each set includes the two queries, root, Folder and both menus. At 7ac283c the first driver pressed End and timed out without a highlighted entry on [ARM64](https://github.com/stokaro/arcforge/actions/runs/52647220477) and [x64](https://github.com/stokaro/arcforge/actions/runs/52647335193). The passing driver uses the arrow keys and verifies the highlighted Win32 item before Enter. It requests focus through UI Automation. A separate local pointer test opens both menus with the secondary button. Scroll restoration on a long folder list remains unverified.

Reproduce with the [keyboard driver](../../scripts/check_windows_keyboard_workflow.ps1) on an isolated GitHub Windows desktop. It generates Files pane.zip with Folder/Inside.txt and From Files.txt, and compares its hash before and after navigation. A separate pinned Inner folder has no matching ZIP member. The original ZIP on both hosts had SHA-256 `8b0b8efa05f0b721d5019c16ae51103a75e4383ddbc00b4a9d69aa006a187051`.

## Stack use in the window map

[Initial failure, paired builds and original window frames](document-stack/README.md). An x64 debug application exhausted its main-thread stack while the third document was opening. Each map entry now owns the window through a box. The two all-feature builds at 0ab181b and 7f90562 each passed 19 steps on two isolated desktops. The changed map value measured 72 bytes, down from 30,640 bytes. This postpones no work and changes no thread stack size. The original layout also passed these repeats, so the exact failing call remains unknown.

## Speech on the full Windows ZIPs

[Windows 11 Enterprise ARM64](release-speech-arm64/README.md) and [Windows Server 2025 x64](release-speech-x64/README.md) used the release binaries from merge 815dd1d of PR head 1b06ef2. Both completed the [window replay and Narrator checks](https://github.com/stokaro/arcforge/actions/runs/52656242154). These observations predate the history lists and the change to window storage.

The ARM64 release run includes the previously missing Saved Braies.zip. All nine phrases occurred in order in the four Speech recap intervals on both machines. Separate reads of the two downloaded archives verified the contents of all twelve entries. Both archives had the SHA-256 digest `757c54b644ebb31d40fa5afbf9a4ff0c516c6fe8eb24a585594b4c210dfb7107` and also passed a byte comparison. The earlier incomplete speech reads remain recorded above.

## Speech after hiding a selection

While typing a new query, Narrator repeated the same count for queued updates. Windows now exposes the current status to UI Automation throughout typing and waits for 350 ms of inactivity before announcing it. A new search resets the deadline. The matching filter may finish during this pause. A different job, another result or an error interrupts the delay.

| Native desktop at 96 DPI, 1024 × 768, contrast | Original full ZIP | Debug build with the fix |
| --- | ---: | ---: |
| Windows 11 Enterprise ARM64 | [18 announcements](hidden-before-arm64/README.md) | [1 announcement](hidden-after-check-arm64/README.md) |
| Windows Server 2025 x64 | [10 announcements](hidden-before-x64/README.md) | [1 announcement](hidden-after-check-x64/README.md) |

The numbers count the phrase “0 visible rows · 12 archive entries · Search active” in the new portion of Speech recap while replacing .png with missing.png in Field notes.zip. Each host showed [four matches](hidden-after-check-arm64/keys-search.png), [one selected image](hidden-after-check-arm64/search-selected.png), then [no matches with Extract results disabled](hidden-after-check-arm64/search-cleared-selection.png). The search still had focus. After clearing the query, selecting Alpine lake.png and collapsing Illustrations, [Delete left the parent unselected](hidden-after-check-x64/collapsed-delete.png). [Expanding it again](hidden-after-check-x64/expanded-after-delete.png) showed four images with no selection. Both source archive digests were unchanged. The observer asks Narrator to repeat the focused item with Insert+Tab. This can repeat a row name separately from the result count.

The [original run](https://github.com/stokaro/arcforge/actions/runs/52673101420) used the release ZIPs built from 90f6244 for PR 04bcda0. An [initial debug run](https://github.com/stokaro/arcforge/actions/runs/52674179526) observed one zero-result announcement. The [repeat with an exact count check](https://github.com/stokaro/arcforge/actions/runs/52675396013) used 4ba0539 with native-capture, the same UI sources and the same four selection checks as this change. Each folder lists the product, observer, desktop build, file hashes, focus and speech counts. The linked jobs retain the original reports for the artifact lifetime.

To repeat on GitHub-hosted disposable desktops, dispatch [Windows list text at 200%](../../.github/workflows/windows-type-scale.yml) with accessibility enabled for Server x64. Also enable windows11_only for the Windows 11 ARM64 host, which tests both native and emulated executables. In the narrator-selection folder, compare narrator.json with field-notes.json. The latter records visibility, selection, the enabled extraction action and file hashes. The Win32 automation checks complete before each new Speech recap interval is interpreted.

## Keyboard input between Speech recap reads

On [the earlier full ZIPs](https://github.com/stokaro/arcforge/actions/runs/52661288921), the [first attempts](https://github.com/stokaro/arcforge/blob/76efffde2aa729b7727045e11aebb3f606c75449/screenshots/windows-workspace/speech-variations/README.md) sometimes lost a character in the Save As edit. The automation stopped before submitting an unmatched path. The [first paste trial](https://github.com/stokaro/arcforge/actions/runs/52676856758) still found an empty edit on ARM64. The test now waits for the shell, pastes the public fixture path by keyboard on the disposable desktop and checks the value. Only a paste can repeat, once in the same dialog with the same edit focused. The observer asks Narrator to read the completion dialog from the top and allows it to finish before changing focus.

[One run on both targets](https://github.com/stokaro/arcforge/actions/runs/52677989365) at observer 9fb10e0 then passed 19 window steps, 25 keyboard steps and nine speech intervals per host. The [ARM64](https://github.com/stokaro/arcforge/blob/6887fc8e1717b27c43b8cc74506020adbd492b91/screenshots/windows-workspace/checked-zip-arm64/README.md) and [x64](https://github.com/stokaro/arcforge/blob/6887fc8e1717b27c43b8cc74506020adbd492b91/screenshots/windows-workspace/checked-zip-x64/README.md) original frames, digests and speech excerpts cover the release ZIPs built from 90f6244 before the search adjustment. All three extracted hashes matched the source. Both saved ZIPs were byte-identical with 12 verified members.

## Contrast in the expanded Inspector

On the original [Windows 11 release ZIP](https://github.com/stokaro/arcforge/blob/7cc73b447c06e2f61da46999eda9dfd8d7565ac6/screenshots/windows-workspace/current-speech-arm64/dark-options.png), Destination, After extraction and Output preview used the foreground for a selected item over an ordinary window. Compare the same headings after the change on [Windows 11 ARM64](contrast-review-arm64/README.md) and [Windows Server 2025 x64](contrast-review-x64/README.md). The window text is light on the dark panel. The three selected rows still use dark text on a light background.

The [diagnostic run](https://github.com/stokaro/arcforge/actions/runs/52702580766) used the same renderer as 1298542. Both archives retained the expected 12 names and contents after renaming Alpine lake.png to Braies.png. The three extracted file hashes matched the inputs. All nine speech intervals matched on ARM64. On x64 the [first report](contrast-review-x64/dark-complete.png) included “Extraction complete” and “Done” in Speech recap but lacked the detailed live status. The other eight intervals matched, including the later extraction after handling conflicts. The original observation files retain this failure.

On Debian x64 with Rust 1.100.1, the new rendered-text assertion failed on Destination before the fix. The foreground matched selected text (#231d2a) instead of window text (#faf5ef) in the test palette. After the fix, `cargo test --locked -p arcforge-ui-egui --lib tests::appearance::` passed all 12 tests, including the headings and Direct Mode warning. The test uses a mock desktop so the pane offers actions after extraction.

## Announcing the extraction result

In two [earlier](https://github.com/stokaro/arcforge/actions/runs/52702580766) [runs](https://github.com/stokaro/arcforge/actions/runs/52704204168) on Windows Server 2025 x64, Narrator skipped the first extraction summary. The status was visible behind the dialog. Giving the dialog just [one frame](https://github.com/stokaro/arcforge/actions/runs/52783990931) did not restore the missing words. Waiting [250 ms with the same node](https://github.com/stokaro/arcforge/actions/runs/52788659985) allowed the words through but repeated them six times after conflict review on each desktop.

With a separate node for the completed report, the [first run](https://github.com/stokaro/arcforge/actions/runs/52793357582) recorded the first summary once and the result after conflict review twice on each desktop. Both results preceded the focused Done button. The counts come from new Speech recap text between checkpoints. Each link below includes the actual windows, speech excerpts and reproduction commands.

- [Windows 11 Enterprise ARM64](announcement-arm64/README.md)
- [Windows Server 2025 x64](announcement-x64/README.md)

In the [repeat](https://github.com/stokaro/arcforge/actions/runs/52795766663/attempts/1), x64 again matched all nine intervals. On ARM64 the first result was present but the Speech recap window returned no text twice at the late conflict. The [ARM64 retry](https://github.com/stokaro/arcforge/actions/runs/52795766663/attempts/2) completed the replay with eight of nine intervals. The first detailed status was missing after focus returned to the Preview tab. All three extracted hashes and twelve saved names and payloads matched on both completed replays. The timing change alone did not guarantee delivery.

The separate [Windows 11 ARM64](https://github.com/stokaro/arcforge/blob/85c1c450230f1a4df61f03bd33640acd0e4dca6d/screenshots/windows-workspace/spoken-events-arm64/README.md) and [Server 2025 x64](https://github.com/stokaro/arcforge/blob/85c1c450230f1a4df61f03bd33640acd0e4dca6d/screenshots/windows-workspace/spoken-events-x64/README.md) diagnostic builds recorded one publisher call for each extraction. A listener on the archive window received the second event twice, 3 ms apart on ARM64 and 7 ms apart on x64. These counters ran only in the verification branch.

[70dd0a1](https://github.com/stokaro/arcforge/commit/70dd0a1da2a00e3ce775ec30204a7fcc02d861c0) separates Inspector focus, live status and native dialog presentation. With the original speech checks, [Windows 11 ARM64](focus-report-arm64/README.md) and [Windows Server 2025 x64](focus-report-x64/README.md) each matched all nine intervals. On x64 a Narrator updates window took focus before the first checkpoint on the first attempt. The repeat used a fresh desktop at the same revision. Each desktop recorded the first summary once, before Done. After Keep both, ARM64 recorded the summary once and x64 twice. Both produced identical Braies.zip archives. Independent ZIP reads verified all twelve names and payloads and all three extracted hashes.
