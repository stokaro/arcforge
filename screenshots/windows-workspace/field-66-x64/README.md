# Field notes on Windows Server 2025 x64

[Run](https://github.com/stokaro/arcforge/actions/runs/53172736047) · [application](https://github.com/stokaro/arcforge/commit/f70274b2430b87d08aa000b4cbb99f30ae7c1fd2) · [desktop observer](https://github.com/stokaro/arcforge/blob/38f0495915fadaf17f11696e5860c3398120abc6/scripts/capture_field_notes.ps1) · [input generator](https://github.com/stokaro/arcforge/blob/f70274b2430b87d08aa000b4cbb99f30ae7c1fd2/scripts/windows_workspace_fixtures.py) · [hashes](SHA256SUMS)

Build 26100.34034, native x64, 1920 × 1080 desktop, 96 DPI, default application zoom. The debug executable used the native capture feature and the test Mesa driver. Window images preserve the original frame and the native dialogs. The document replay used both themes. The additional checks used light. This workflow had separate failing steps.

## Document and edits

[All 64 frames and measurements](document/field-notes.json) cover the single-member archive “-Second open café.zip” and Field notes.zip, four image results, selection after clearing search and collapsing a folder, the Preview, Info and Hex tabs, Test, Projects, the path and wrapper options, short and full extraction, conflicts, Settings and rename. The replay canceled a partial decision, reopened the two conflicts and introduced a third collision before confirmation. All three extracted file digests matched their original members. The saved member manifest matches every original value except for the one renamed path. The keyboard save and the light edit produced the same ZIP hash.

For Nested.zip, Lake.txt became Shore.txt in Child.zip. The observer verified the saved child. Declining replacement of the existing output and canceling Save As left one change pending in the parent. Undo removed it. The original, the occupied destination and the saved child retained their respective hashes.

The [separate internal move and copy](edit/replay.json) created Documents/Review/, moved Move me.txt and copied Copy me.txt with Ctrl held. I downloaded and read both ZIPs, checked their CRCs and compared each of the six output names and byte digests with the expected values. The test did not change the source.

## Background activity and additional preset check

[Activity report](job/check.json) · Projects.zip was extracting 45,000 items when a late collision needed review. Activity showed the right archive after opening Other.zip. The target held only the two pre-existing files at the decision. There were 38,350 paths just before Stop. The final count was 38,606 including the original two. The in-run checker compared 38,604 complete outputs against their ZIP entries and found no bad or partial files. This is the cancellation outcome. It does not exercise completion winning the race.

[The preset step](transfer/settings.json) timed out trying to click Show extracted files below the visible portion of the expanded plan. The last screenshot preserves the interruption. The preset replay needs its own result.

## Captures

![document/sample-test](document/sample-test.png)

![document/sample-text](document/sample-text.png)

![document/dark-open](document/dark-open.png)

![document/keys-search](document/keys-search.png)

![document/dark-preview](document/dark-preview.png)

![document/dark-three](document/dark-three.png)

![document/dark-output](document/dark-output.png)

![document/dark-options](document/dark-options.png)

![document/dark-cancel](document/dark-cancel.png)

![document/dark-complete](document/dark-complete.png)

![document/conflicts-cancel-plan](document/conflicts-cancel-plan.png)

![document/conflicts-partial](document/conflicts-partial.png)

![document/conflicts-resolve-plan](document/conflicts-resolve-plan.png)

![document/conflicts-ready-2](document/conflicts-ready-2.png)

![document/conflicts-late](document/conflicts-late.png)

![document/conflicts-ready-1](document/conflicts-ready-1.png)

![document/conflicts-complete](document/conflicts-complete.png)

![document/keys-Info](document/keys-Info.png)

![document/keys-Hex](document/keys-Hex.png)

![document/keys-Preview](document/keys-Preview.png)

![document/keys-sorted](document/keys-sorted.png)

![document/keys-undo](document/keys-undo.png)

![document/keys-redo](document/keys-redo.png)

![document/keys-reopened](document/keys-reopened.png)

![document/light-open](document/light-open.png)

![document/light-overview](document/light-overview.png)

![document/light-test](document/light-test.png)

![document/light-preview](document/light-preview.png)

![document/light-member-info](document/light-member-info.png)

![document/light-member-hex](document/light-member-hex.png)

![document/light-three](document/light-three.png)

![document/light-output](document/light-output.png)

![document/light-options](document/light-options.png)

![document/light-cancel](document/light-cancel.png)

![document/projects-sample](document/projects-sample.png)

![document/projects-drop](document/projects-drop.png)

![document/projects-nested](document/projects-nested.png)

![document/projects-wrapped](document/projects-wrapped.png)

![document/projects-more](document/projects-more.png)

![document/filter-draft](document/filter-draft.png)

![document/filter-applied](document/filter-applied.png)

![document/projects-limits](document/projects-limits.png)

![document/projects-short](document/projects-short.png)

![document/projects-flat](document/projects-flat.png)

![document/projects-done](document/projects-done.png)

![document/light-settings](document/light-settings.png)

![document/light-search](document/light-search.png)

![document/light-menu](document/light-menu.png)

![document/search-selected](document/search-selected.png)

![document/search-cleared-selection](document/search-cleared-selection.png)

![document/collapsed-delete](document/collapsed-delete.png)

![document/expanded-after-delete](document/expanded-after-delete.png)

![document/image-Info](document/image-Info.png)

![document/image-Hex](document/image-Hex.png)

![document/image-Preview](document/image-Preview.png)

![document/image-sorted](document/image-sorted.png)

![document/image-undo](document/image-undo.png)

![document/image-redo](document/image-redo.png)

![document/image-reopened](document/image-reopened.png)

![document/nested-child](document/nested-child.png)

![document/nested-parent](document/nested-parent.png)

![document/nested-confirm](document/nested-confirm.png)

![document/nested-cancelled](document/nested-cancelled.png)

![document/nested-undo](document/nested-undo.png)

![edit/01-new-folder](edit/01-new-folder.png)

![edit/02-drag-move](edit/02-drag-move.png)

![edit/03-control-drag-copy](edit/03-control-drag-copy.png)

![edit/04-save-chooser](edit/04-save-chooser.png)

![edit/05-saved-copy](edit/05-saved-copy.png)

![job/01-plan](job/01-plan.png)

![job/02-first](job/02-first.png)

![job/03-background](job/03-background.png)

![job/04-second](job/04-second.png)

![job/05-waiting](job/05-waiting.png)

![job/06-late](job/06-late.png)

![job/07-decided](job/07-decided.png)

![job/08-running](job/08-running.png)

![job/09-terminal](job/09-terminal.png)

![job/10-restored](job/10-restored.png)

![Preset replay interruption](transfer/failure.png)
