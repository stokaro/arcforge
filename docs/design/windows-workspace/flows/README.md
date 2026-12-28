# Stokaro ArcForge for Windows

[Issue #1200](https://github.com/stokaro/arcforge/issues/1200) · **191 screen designs** · 5 storyboards · 2 control sheets

Use the existing Rust and egui workspace to express Windows interaction conventions. Keep macOS task coverage and Windows integrations. These are design renders using sample data. They illustrate the target and provide test cases. Verification still requires the shipping application on Windows.

## Screen index

Open a chapter, then follow a screen ID to jump to a related state. Entries describe both the gesture that gets there and the result, including alternative branches. Examples may vary the archive, theme and scale to isolate a behaviour.

| Chapter | Screens | Count |
| --- | --- | ---: |
| [A · Open and recover an archive](A.md) | A01–A17 | 17 |
| [B · Browse, search and select](B.md) | B01–B24 | 24 |
| [C · Inspect and preview files](C.md) | C01–C20 | 20 |
| [D · Plan extraction and resolve conflicts](D.md) | D01–D22 | 22 |
| [E · Follow operations and recover output](E.md) | E01–E12 | 12 |
| [F · Create an archive](F.md) | F01–F13 | 13 |
| [G · Edit, save and recover](G.md) | G01–G24 | 24 |
| [H · Maintain, convert, protect and export](H.md) | H01–H21 | 21 |
| [I · Explorer, display and accessibility](I.md) | I01–I14 | 14 |
| [J · Settings and reusable choices](J.md) | J01–J21 | 21 |
| [K · Help and desktop setup](K.md) | K01–K03 | 3 |

## Walkthroughs

Open a linked task for an overview image. Follow the individual screen links for the full view. The rows include alternatives and failure injections.

| Task | Screens | Expected behaviour |
| --- | --- | --- |
| [Find and preview](S01.png) | [A01](A.md#a01-start-and-recent-archives) → [A06](A.md#a06-opening-an-archive) → [B01](B.md#b01-archive-without-a-selection) → [B02](B.md#b02-outline-and-keyboard-focus) → [C10](C.md#c10-detached-preview) → [C11](C.md#c11-browse-images-in-full-screen) | Open Field notes.zip, select Alpine lake.png and press Space. Move to Blue hour.png in full screen. The first Escape leaves full screen. The next closes the viewer. Keep Blue hour.png focused. |
| [Drop, review and extract](S02.png) | [B17](B.md#b17-multi-selection-context-menu) → [D02](D.md#d02-drag-to-a-pinned-folder) → [D03](D.md#d03-review-the-destination-in-the-inspector) → [D06](D.md#d06-inspect-every-output-path) → [D07](D.md#d07-resolve-each-collision) → [D08](D.md#d08-check-the-final-names-and-changes) → [D09](D.md#d09-review-a-new-collision) → [E01](E.md#e01-track-a-foreground-extraction) → [E08](E.md#e08-verify-the-completed-report) | Drop three selected files on Projects. Keep both versions of Alpine lake.png. Replace Blue hour.png only if newer. When First light.png becomes a directory, keep both. Confirm the revised names. Exactly three files should be written. For a stop during the last write, follow [E06](E.md#e06-request-a-stop-without-declaring-a-result) → [E07](E.md#e07-inspect-retained-output-after-cancellation) instead. |
| [Create a split archive](S03.png) | [F01](F.md#f01-new-archive-in-one-step) → [F03](F.md#f03-files-and-exclusions) → [F04](F.md#f04-purpose-and-format) → [F05](F.md#f05-compression-and-zip-limits) → [F06](F.md#f06-protect-file-contents) → [F07](F.md#f07-split-zip-into-volumes) → [F08](F.md#f08-review-and-save) → [F10](F.md#f10-short-form-with-advanced-choices) → [F11](F.md#f11-a-name-is-already-in-use) → [F12](F.md#f12-verify-the-new-set) → [F13](F.md#f13-opening-stopped-after-publication) | Start from four TIFFs. Set protection and a volume size, collapse the full form and create. Resolve the filename for the whole set. Stop while verifying to discard the temporary set. Cancelling only the subsequent open leaves every published part intact. |
| [Rename and save a copy](S04.png) | [G03](G.md#g03-rename-in-the-file-list) → [G04](G.md#g04-only-staged-changes) → [G05](G.md#g05-undo-and-redo) → [G06](G.md#g06-close-with-unsaved-edits) → [G07](G.md#g07-changed-on-disk) → [G15](G.md#g15-save-as-and-review-replacement) | Rename, filter to pending edits, undo and redo. Request Close and choose Save after the source changed. Do not overwrite that source. Dismiss the failed save, reopen and revalidate the pending edit where possible. Try Save As to an existing target. Cancel before replacing it and verify both disk files and the draft. |
| [Read an archive in Explorer](S05.png) | [I01](I.md#i01-open-a-saved-archive-from-explorer) → [I02](I.md#i02-prepare-a-read-only-archive-folder) → [I03](I.md#i03-read-a-file-in-explorer) → [I04](I.md#i04-manage-open-archive-folders) → [I05](I.md#i05-release-a-folder-and-keep-the-others) → [I06](I.md#i06-explain-when-the-folder-service-is-unavailable) | Start the Shell command for an eligible archive. The large listing illustrates preparation. Field notes.zip illustrates the ready view. Closing Explorer leaves the view available. Release it explicitly. An unavailable service is an alternative branch, with a route back to extraction. |
| Wrong password | [A08](A.md#a08-unlock-encrypted-names) → [A09](A.md#a09-wrong-password) → [A08](A.md#a08-unlock-encrypted-names) → [B01](B.md#b01-archive-without-a-selection) | Keep focus in the cleared password field. A correct retry opens the intended source. Escape returns to the preceding window. |
| Independent searches | [B12](B.md#b12-browse-the-filesystem) → [B13](B.md#b13-independent-search-in-files) → [B10](B.md#b10-archive-search) → [B11](B.md#b11-zero-matches) → [B01](B.md#b01-archive-without-a-selection) | Alternate Ctrl+Shift+F and Ctrl+F. Clearing the archive query must leave the Files query untouched. |
| Invalidated plan | [D03](D.md#d03-review-the-destination-in-the-inspector) → [D04](D.md#d04-expand-the-extraction-options) → [D15](D.md#d15-filter-the-proposed-output) → [D19](D.md#d19-actions-after-successful-extraction) → [D20](D.md#d20-preserve-the-draft-when-options-collapse) → [D11](D.md#d11-stop-when-the-selection-disappears) | Change a filter and a follow-up action. Collapse the panel and hide the selected rows. Confirm stays disabled until the user resolves the new scope. |
| Request while browsing | [E01](E.md#e01-track-a-foreground-extraction) → [E02](E.md#e02-browse-while-the-job-runs) → [E03](E.md#e03-manage-running-and-waiting-jobs) → [E04](E.md#e04-retry-a-password-for-the-original-job) → [E05](E.md#e05-resolve-a-question-after-switching-archives) | Start a second job that needs input. Switch documents, then review the original request in Activity. Confirm against that job ID only. |
| Editor round trip | [C17](C.md#c17-open-with) → [G10](G.md#g10-a-change-from-another-app) → [G11](G.md#g11-keep-the-edit-separately) | Hand out a verified working copy. Update only the original member after revalidation. When that fails, let the user keep a separate file. |
| Nested save | [G12](G.md#g12-save-a-nested-zip) → [G13](G.md#g13-publish-the-enclosing-zip) → [G05](G.md#g05-undo-and-redo) | Write and verify a child copy. Stage its replacement in the parent and undo that edit. Retain the verified child copy. [G22](G.md#g22-read-only-child-archive) covers an ineligible child. |
| Names and protection | [H07](H.md#h07-read-a-legacy-file-name) → [H08](H.md#h08-stage-utf-8-names-and-comments) → [H12](H.md#h12-set-or-change-a-zip-password) → [H13](H.md#h13-remove-protection-on-save) → [H21](H.md#h21-forget-one-stored-credential) → [J17](J.md#j17-forget-every-saved-password) | Test display policy separately from a staged name conversion. Test encryption edits separately from forgetting one credential or all saved credentials. |
| Return to work | [D03](D.md#d03-review-the-destination-in-the-inspector) → [J13](J.md#j13-settings-search-by-synonym) → [J04](J.md#j04-extraction-defaults) → [D03](D.md#d03-review-the-destination-in-the-inspector) → [D12](D.md#d12-plan-a-single-file-in-a-narrow-window) → [I14](I.md#i14-reflow-across-monitors-and-keep-keyboard-access) | Switch to Settings while reviewing a destination. Find the download-mark preference, go back, then narrow and widen the window. Keep this plan and restore focus. |
| Move between archives | [G23](G.md#g23-move-entries-within-an-archive) → [G24](G.md#g24-cut-and-paste-between-two-archive-windows) → [H19](H.md#h19-a-move-would-overwrite-a-member) | Compare a one-document move, a two-document transfer and the refusal branch for a destination collision. The two-document transfer saves the destination before removing the source. |

## Controls and motion

![Light theme states](S06.png)

![Dark theme states](S07.png)

### Interaction and transition rules

These timings are proposed starting values for the egui presentation. Use system behaviour for system-owned surfaces. Tie every state change to actual input or a worker result. A visual effect must never grant permission to write, acknowledge a prompt or delay the next command.

| Change | Visible response | Focus, cancellation and interruption |
| --- | --- | --- |
| Pointer, keyboard and toggle | Show pressed, checked, unavailable and keyboard focus as distinct states. Apply press and focus on the next frame. An optional hover tint may settle over 80 ms. | Capture the exact half of a split button. Releasing outside cancels. Keyboard invocation has the same scope as a click. A hidden label retains its accessible name. |
| Row or layout change | Update selection, path and extraction count together. Remove obsolete preview content immediately. Fade in ready content over at most 100 ms. | Bind results to the document revision and member ID. A late reply cannot change another row. Never start the external editor from selection alone. |
| Menu or popup | Anchor to the invoking control, reposition within the monitor work area and keep a checked state visible. | Up and Down traverse items. Right and Left enter and leave groups. Escape closes one level. Return focus to the invoking item or its nearest surviving owner. |
| Inspector ↔ extraction | Keep the divider fixed. Replace just the pane contents. Allow a 120 ms fade. Show the effective count, destination and final action together. | Enter on a field validates it. The split button opens the plan. Only the explicit commit action can write. Back and Cancel restore the previous tab, row and position. |
| Option disclosure | Expand beneath the trigger over 120–160 ms. Keep the footer reachable. Show a summary when the changed options are hidden. | Preserve one draft. Cancel obsolete plan calculations. A stale preview cannot enable confirmation. On validation failure retain the typed value and focus the first invalid field. |
| Full page, compact view or Settings | Switch at the measured minimum content width. A forward transition may move 8 logical pixels over 160 ms with ease-out. Back reverses direction. | Save the originating pane, focused control, selection anchor and scroll offset. Never persist an automatic collapse as an explicit user preference. Reflow immediately during resize. |
| Dialog and system picker | Use one owner. Keep its document visible underneath. Use the platform prompt for passwords, file selection and Shell actions. | Focus the safe action or affected input. Block duplicate submissions. Escape closes the innermost cancellable surface. Never send the dismissing keystroke through to the list. |
| Drag inside or outside | Mark the current valid target with an outline. An internal folder can expand after a 700 ms dwell. A pin previews extraction. An Explorer target uses the Shell effect. | Leaving clears feedback and cancels pending expansion. Escape aborts. Recheck source identity and destination on release. A drop on a pin opens a draft without writing. |
| Background work | Unknown totals stay indeterminate. Preserve job identity as the foreground panel becomes a status item. Stop becomes Stopping until the worker responds. | Activity restores the exact job. Report completed, cancelled, failed and retained output independently. If completion won the race, display the completed report. |
| High contrast, motion and DPI | Use system contrast colours. With reduced motion or animations off, switch immediately. Recalculate metrics, popups and hit areas on monitor changes. | Keep keyboard focus visible, announce meaningful state changes once, avoid reading progress ticks, and leave all actions available by keyboard. |

**Interruption tests.** Reverse a pane transition halfway through, type during a pending search, rapidly switch members while a large preview runs, change monitors with a menu open, and close a window while Save is waiting. The latest valid state wins. Do not retain invisible hit targets, stale spinners, stale checkmarks, repeated prompts or duplicate jobs.

## Verification

For each route, record the application revision, edition, archive fixture and format, command or input gesture, starting selection and focused control, resulting paths and file contents, undo history, focus on return and accessibility announcements. Compare the same task on macOS and Windows. Record unsupported capabilities and edition restrictions explicitly. Pair real screenshots with command and filesystem assertions. Keep design images separate from test output.

[Desktop commands](https://github.com/stokaro/arcforge/blob/68dde963e9a07deae3765626444094084e27114e/docs/commands.md) · [Archive behaviour](https://github.com/stokaro/arcforge/blob/68dde963e9a07deae3765626444094084e27114e/docs/zip-browser.md) · [Icon credits](NOTICES.md)
