# Windows screen index

[Task #1200](https://github.com/stokaro/arcforge/issues/1200) · [Design source](https://github.com/stokaro/arcforge/blob/042881e01a3f8798afe4cbcb0feeee3a4fa744f4/docs/design/windows-workspace/flows/README.md) · [Builds and reproduction steps](README.md) · [Regression scenarios](../../docs/verification/windows-workspace.md#regression-scenarios)

Each ID opens the design and its transitions at the original design commit. 157 rows link to related application images. 2 more link to keyboard traces. 32 have no evidence linked here. The last column describes the observed part of the task. A related image does not establish that the layout, every action or the platform matrix passes. The [175 automated scenes](README.md#complete-windows-gallery-replay) use different IDs.

## A · Opening

| Design | Task | Running application |
| --- | --- | --- |
| [A01](https://github.com/stokaro/arcforge/blob/042881e01a3f8798afe4cbcb0feeee3a4fa744f4/docs/design/windows-workspace/flows/A.md#a01-start-and-recent-archives) | Start and recent archives | [Initial screen](keyboard/00-empty-start.png) |
| [A02](https://github.com/stokaro/arcforge/blob/042881e01a3f8798afe4cbcb0feeee3a4fa744f4/docs/design/windows-workspace/flows/A.md#a02-drop-bar-target) | Drop Bar target | Open |
| [A03](https://github.com/stokaro/arcforge/blob/042881e01a3f8798afe4cbcb0feeee3a4fa744f4/docs/design/windows-workspace/flows/A.md#a03-batch-test-report) | Batch test report | Open |
| [A04](https://github.com/stokaro/arcforge/blob/042881e01a3f8798afe4cbcb0feeee3a4fa744f4/docs/design/windows-workspace/flows/A.md#a04-collect-copied-files) | Collect copied files | [New archive from a collection](secondary/154-archive-from-collection-native-window.png) |
| [A05](https://github.com/stokaro/arcforge/blob/042881e01a3f8798afe4cbcb0feeee3a4fa744f4/docs/design/windows-workspace/flows/A.md#a05-open-by-path) | Open by path | [Open by Path prompt and retained draft](input/open-by-path-windows.png) |
| [A06](https://github.com/stokaro/arcforge/blob/042881e01a3f8798afe4cbcb0feeee3a4fa744f4/docs/design/windows-workspace/flows/A.md#a06-opening-an-archive) | Opening an archive | [Preparing the list](operations/106-list-preparation-native-window.png) |
| [A07](https://github.com/stokaro/arcforge/blob/042881e01a3f8798afe4cbcb0feeee3a4fa744f4/docs/design/windows-workspace/flows/A.md#a07-open-or-add-a-dropped-archive) | Open or add a dropped archive | Open |
| [A08](https://github.com/stokaro/arcforge/blob/042881e01a3f8798afe4cbcb0feeee3a4fa744f4/docs/design/windows-workspace/flows/A.md#a08-unlock-encrypted-names) | Unlock encrypted names | [Encrypted archive prompt](checks/74-encrypted-open-alert-native-window.png) |
| [A09](https://github.com/stokaro/arcforge/blob/042881e01a3f8798afe4cbcb0feeee3a4fa744f4/docs/design/windows-workspace/flows/A.md#a09-wrong-password) | Wrong password | [Retry](checks/81-wrong-password-retry-native-window.png) |
| [A10](https://github.com/stokaro/arcforge/blob/042881e01a3f8798afe4cbcb0feeee3a4fa744f4/docs/design/windows-workspace/flows/A.md#a10-missing-volume) | Missing volume | [Missing split ZIP volume](checks/96-split-zip-missing-native-window.png) |
| [A11](https://github.com/stokaro/arcforge/blob/042881e01a3f8798afe4cbcb0feeee3a4fa744f4/docs/design/windows-workspace/flows/A.md#a11-incomplete-download) | Incomplete download | [Missing ZIP end record and scan offer](open-after/damaged-prompt.png) |
| [A12](https://github.com/stokaro/arcforge/blob/042881e01a3f8798afe4cbcb0feeee3a4fa744f4/docs/design/windows-workspace/flows/A.md#a12-choose-an-interpretation) | Choose an interpretation | [Review an ambiguous name](names/18-filename-selected-native-window.png) |
| [A13](https://github.com/stokaro/arcforge/blob/042881e01a3f8798afe4cbcb0feeee3a4fa744f4/docs/design/windows-workspace/flows/A.md#a13-locate-a-base-image) | Locate a base image | [Missing WIM base](checks/190-missing-base-wim-native-window.png) |
| [A14](https://github.com/stokaro/arcforge/blob/042881e01a3f8798afe4cbcb0feeee3a4fa744f4/docs/design/windows-workspace/flows/A.md#a14-unavailable-recent-file) | Unavailable recent file | [Missing recent file and recovery actions](open-after/missing-prompt.png) |
| [A15](https://github.com/stokaro/arcforge/blob/042881e01a3f8798afe4cbcb0feeee3a4fa744f4/docs/design/windows-workspace/flows/A.md#a15-unsupported-format) | Unsupported format | [Unrecognized binary and return to the original archive](open-after/unsupported-prompt.png) |
| [A16](https://github.com/stokaro/arcforge/blob/042881e01a3f8798afe4cbcb0feeee3a4fa744f4/docs/design/windows-workspace/flows/A.md#a16-an-inaccessible-source) | An inaccessible source | [Sharing violation with Retry and Choose file](open-after/locked-prompt.png) |
| [A17](https://github.com/stokaro/arcforge/blob/042881e01a3f8798afe4cbcb0feeee3a4fa744f4/docs/design/windows-workspace/flows/A.md#a17-inspect-a-recovered-listing) | Inspect a recovered listing | [Scanned archive information](checks/65-scanned-archive-info-native-window.png) |

## B · Browsing and commands

| Design | Task | Running application |
| --- | --- | --- |
| [B01](https://github.com/stokaro/arcforge/blob/042881e01a3f8798afe4cbcb0feeee3a4fa744f4/docs/design/windows-workspace/flows/B.md#b01-archive-without-a-selection) | Archive without a selection | [Field notes.zip](win11-arm64/light-open.png) |
| [B02](https://github.com/stokaro/arcforge/blob/042881e01a3f8798afe4cbcb0feeee3a4fa744f4/docs/design/windows-workspace/flows/B.md#b02-outline-and-keyboard-focus) | Outline and keyboard focus | [Focused Outline row](narrator/01-row-focus.png) |
| [B03](https://github.com/stokaro/arcforge/blob/042881e01a3f8798afe4cbcb0feeee3a4fa744f4/docs/design/windows-workspace/flows/B.md#b03-view-and-layout) | View and layout | [View menu](views/views-menu.png) |
| [B04](https://github.com/stokaro/arcforge/blob/042881e01a3f8798afe4cbcb0feeee3a4fa744f4/docs/design/windows-workspace/flows/B.md#b04-full-paths) | Full paths | [List view with focus](narrator/03-list-row-focus.png) |
| [B05](https://github.com/stokaro/arcforge/blob/042881e01a3f8798afe4cbcb0feeee3a4fa744f4/docs/design/windows-workspace/flows/B.md#b05-columns) | Columns | [Selected image in the second column](inside/views-inside.png) |
| [B06](https://github.com/stokaro/arcforge/blob/042881e01a3f8798afe4cbcb0feeee3a4fa744f4/docs/design/windows-workspace/flows/B.md#b06-icons-and-real-thumbnails) | Icons and real thumbnails | [Icons and thumbnails in Illustrations](full-screen/views-thumbnails.png) |
| [B07](https://github.com/stokaro/arcforge/blob/042881e01a3f8798afe4cbcb0feeee3a4fa744f4/docs/design/windows-workspace/flows/B.md#b07-flat-list-with-folder-context) | Flat list with folder context | [Flat list](views/views-flat.png) |
| [B08](https://github.com/stokaro/arcforge/blob/042881e01a3f8798afe4cbcb0feeee3a4fa744f4/docs/design/windows-workspace/flows/B.md#b08-header-menu) | Header menu | [Visible columns in View](views/views-visible-columns.png) |
| [B09](https://github.com/stokaro/arcforge/blob/042881e01a3f8798afe4cbcb0feeee3a4fa744f4/docs/design/windows-workspace/flows/B.md#b09-collapse-a-selected-descendant) | Collapse a selected descendant | [Delete after collapse](edits-arm64/collapsed-delete.png) |
| [B10](https://github.com/stokaro/arcforge/blob/042881e01a3f8798afe4cbcb0feeee3a4fa744f4/docs/design/windows-workspace/flows/B.md#b10-archive-search) | Archive search | [One of four matches selected](edits-arm64/search-selected.png) |
| [B11](https://github.com/stokaro/arcforge/blob/042881e01a3f8798afe4cbcb0feeee3a4fa744f4/docs/design/windows-workspace/flows/B.md#b11-zero-matches) | Zero matches | [No hidden selection](edits-arm64/search-cleared-selection.png) |
| [B12](https://github.com/stokaro/arcforge/blob/042881e01a3f8798afe4cbcb0feeee3a4fa744f4/docs/design/windows-workspace/flows/B.md#b12-browse-the-filesystem) | Browse the filesystem | [Files context menu](keyboard/13-files-item-menu.png) |
| [B13](https://github.com/stokaro/arcforge/blob/042881e01a3f8798afe4cbcb0feeee3a4fa744f4/docs/design/windows-workspace/flows/B.md#b13-independent-search-in-files) | Independent search in Files | [Keyboard trace through Files search](pins/replay.json) |
| [B14](https://github.com/stokaro/arcforge/blob/042881e01a3f8798afe4cbcb0feeee3a4fa744f4/docs/design/windows-workspace/flows/B.md#b14-manage-a-pin) | Manage a pin | [Pinned folders](pins/13-pinned-folders.png) |
| [B15](https://github.com/stokaro/arcforge/blob/042881e01a3f8798afe4cbcb0feeee3a4fa744f4/docs/design/windows-workspace/flows/B.md#b15-overflow-and-keyboard-menus) | Overflow and keyboard menus | [File heading after a row menu](focus/13-heading-after-context.png) |
| [B16](https://github.com/stokaro/arcforge/blob/042881e01a3f8798afe4cbcb0feeee3a4fa744f4/docs/design/windows-workspace/flows/B.md#b16-find-a-command) | Find a command | [Search with toolbar hidden](routes/hidden-synonym.png) |
| [B17](https://github.com/stokaro/arcforge/blob/042881e01a3f8798afe4cbcb0feeee3a4fa744f4/docs/design/windows-workspace/flows/B.md#b17-multi-selection-context-menu) | Multi-selection context menu | [Two selected files](views/views-context.png) |
| [B18](https://github.com/stokaro/arcforge/blob/042881e01a3f8798afe4cbcb0feeee3a4fa744f4/docs/design/windows-workspace/flows/B.md#b18-select-by-filter) | Select by filter | [Eight live matches for harbor](revert/03-filter-typed.png) |
| [B19](https://github.com/stokaro/arcforge/blob/042881e01a3f8798afe4cbcb0feeee3a4fa744f4/docs/design/windows-workspace/flows/B.md#b19-sort-and-restore-archive-order) | Sort and restore archive order | [Sort by Size menu](keyboard/11-sort-by-size-menu.png) |
| [B20](https://github.com/stokaro/arcforge/blob/042881e01a3f8798afe4cbcb0feeee3a4fa744f4/docs/design/windows-workspace/flows/B.md#b20-additional-sort-keys) | Additional sort keys | [Sort by submenu](views/views-sort-by.png) |
| [B21](https://github.com/stokaro/arcforge/blob/042881e01a3f8798afe4cbcb0feeee3a4fa744f4/docs/design/windows-workspace/flows/B.md#b21-disambiguate-recent-archives) | Disambiguate recent archives | [Both paths in the native recent menu](open-after/missing-recent.png) |
| [B22](https://github.com/stokaro/arcforge/blob/042881e01a3f8798afe4cbcb0feeee3a4fa744f4/docs/design/windows-workspace/flows/B.md#b22-toolbar-with-text-labels-only) | Toolbar with text labels only | [Custom toolbar](routes/custom-open.png) |
| [B23](https://github.com/stokaro/arcforge/blob/042881e01a3f8798afe4cbcb0feeee3a4fa744f4/docs/design/windows-workspace/flows/B.md#b23-toolbar-with-icons-only) | Toolbar with icons only | [The last selected row with labels off](revert/08-icons-only.png) |
| [B24](https://github.com/stokaro/arcforge/blob/042881e01a3f8798afe4cbcb0feeee3a4fa744f4/docs/design/windows-workspace/flows/B.md#b24-folder-history-and-breadcrumbs) | Folder history and breadcrumbs | [Keyboard history trace](pins/replay.json) |

## C · Inspector and previews

| Design | Task | Running application |
| --- | --- | --- |
| [C01](https://github.com/stokaro/arcforge/blob/042881e01a3f8798afe4cbcb0feeee3a4fa744f4/docs/design/windows-workspace/flows/C.md#c01-inspect-a-saved-file) | Inspect a saved file | [Alpine lake.png](win11-arm64/light-preview.png) |
| [C02](https://github.com/stokaro/arcforge/blob/042881e01a3f8798afe4cbcb0feeee3a4fa744f4/docs/design/windows-workspace/flows/C.md#c02-calculate-a-checksum) | Calculate a checksum | [CRC32 control](narrator/02-checksum-focus.png) |
| [C03](https://github.com/stokaro/arcforge/blob/042881e01a3f8798afe4cbcb0feeee3a4fa744f4/docs/design/windows-workspace/flows/C.md#c03-copy-a-complete-digest) | Copy a complete digest | [Copy SHA-256 verified against the second member](supplement/South-copy.png) |
| [C04](https://github.com/stokaro/arcforge/blob/042881e01a3f8798afe4cbcb0feeee3a4fa744f4/docs/design/windows-workspace/flows/C.md#c04-raw-bytes-in-the-inspector) | Raw bytes in the Inspector | [Verified bytes in Hex](edits-arm64/image-Hex.png) |
| [C05](https://github.com/stokaro/arcforge/blob/042881e01a3f8798afe4cbcb0feeee3a4fa744f4/docs/design/windows-workspace/flows/C.md#c05-text-preview) | Text preview | [Return to the Inspector](narrator/04-round-trip-inspector.png) |
| [C06](https://github.com/stokaro/arcforge/blob/042881e01a3f8798afe4cbcb0feeee3a4fa744f4/docs/design/windows-workspace/flows/C.md#c06-pdf-page-and-navigation) | PDF page and navigation | [Page Down to page two of four in the separate preview](plan-after/pages-second.png) |
| [C07](https://github.com/stokaro/arcforge/blob/042881e01a3f8798afe4cbcb0feeee3a4fa744f4/docs/design/windows-workspace/flows/C.md#c07-rendered-document-and-source) | Rendered document and source | [Rendered Markdown](operations/150-rendered-markdown-native-window.png) |
| [C08](https://github.com/stokaro/arcforge/blob/042881e01a3f8798afe4cbcb0feeee3a4fa744f4/docs/design/windows-workspace/flows/C.md#c08-an-entry-above-the-automatic-budget) | An entry above the automatic budget | [Manual loading of a 63 MiB entry](switch-preview/05-on-demand.png) |
| [C09](https://github.com/stokaro/arcforge/blob/042881e01a3f8798afe4cbcb0feeee3a4fa744f4/docs/design/windows-workspace/flows/C.md#c09-full-read-in-progress) | Full read in progress | [Stop available before Ctrl+O](switch-preview/06-reading.png) |
| [C10](https://github.com/stokaro/arcforge/blob/042881e01a3f8798afe4cbcb0feeee3a4fa744f4/docs/design/windows-workspace/flows/C.md#c10-detached-preview) | Detached preview | [Space and Escape on Alpine lake.png](inside/views-detached.png) |
| [C11](https://github.com/stokaro/arcforge/blob/042881e01a3f8798afe4cbcb0feeee3a4fa744f4/docs/design/windows-workspace/flows/C.md#c11-browse-images-in-full-screen) | Browse images in full screen | [Right to Blue hour.png in full screen](full-screen/views-fullscreen.png) |
| [C12](https://github.com/stokaro/arcforge/blob/042881e01a3f8798afe4cbcb0feeee3a4fa744f4/docs/design/windows-workspace/flows/C.md#c12-direct-paged-preview) | Direct paged preview | [The first page of a 65 MiB stored member](switch-preview/01-partial.png) |
| [C13](https://github.com/stokaro/arcforge/blob/042881e01a3f8798afe4cbcb0feeee3a4fa744f4/docs/design/windows-workspace/flows/C.md#c13-read-a-range-without-claiming-verification) | Read a range without claiming verification | [Next page with checksum unchecked](switch-preview/02-second.png) |
| [C14](https://github.com/stokaro/arcforge/blob/042881e01a3f8798afe4cbcb0feeee3a4fa744f4/docs/design/windows-workspace/flows/C.md#c14-prepare-a-compressed-entry) | Prepare a compressed entry | [Preparation and temporary space notice](switch-preview/03-before-preparing.png) |
| [C15](https://github.com/stokaro/arcforge/blob/042881e01a3f8798afe4cbcb0feeee3a4fa744f4/docs/design/windows-workspace/flows/C.md#c15-partial-image) | Partial image | [Damaged image](reports/188-damaged-picture-native-window.png) |
| [C16](https://github.com/stokaro/arcforge/blob/042881e01a3f8798afe4cbcb0feeee3a4fa744f4/docs/design/windows-workspace/flows/C.md#c16-the-source-changed) | The source changed | [Replaced ZIP during a drag](replaced-arm64/explorer-after-source-change.png) |
| [C17](https://github.com/stokaro/arcforge/blob/042881e01a3f8798afe4cbcb0feeee3a4fa744f4/docs/design/windows-workspace/flows/C.md#c17-open-with) | Open With | [Application choice](secondary/167-open-choice-native-window.png) |
| [C18](https://github.com/stokaro/arcforge/blob/042881e01a3f8798afe4cbcb0feeee3a4fa744f4/docs/design/windows-workspace/flows/C.md#c18-confirm-an-external-working-copy) | Confirm an external working copy | Open |
| [C19](https://github.com/stokaro/arcforge/blob/042881e01a3f8798afe4cbcb0feeee3a4fa744f4/docs/design/windows-workspace/flows/C.md#c19-additional-properties) | Additional properties | [Entry information and CRC32](edits-arm64/image-Info.png) |
| [C20](https://github.com/stokaro/arcforge/blob/042881e01a3f8798afe4cbcb0feeee3a4fa744f4/docs/design/windows-workspace/flows/C.md#c20-folder-summary) | Folder summary | [Large Payload folder after Stop](explorer-arm64/explorer-after-stop.png) |

## D · Output planning

| Design | Task | Running application |
| --- | --- | --- |
| [D01](https://github.com/stokaro/arcforge/blob/042881e01a3f8798afe4cbcb0feeee3a4fa744f4/docs/design/windows-workspace/flows/D.md#d01-choose-what-to-extract) | Choose what to extract | [Three selected images](win11-arm64/light-three.png) |
| [D02](https://github.com/stokaro/arcforge/blob/042881e01a3f8798afe4cbcb0feeee3a4fa744f4/docs/design/windows-workspace/flows/D.md#d02-drag-to-a-pinned-folder) | Drag to a pinned folder | [Drop into Projects](projects/projects-sample.png) |
| [D03](https://github.com/stokaro/arcforge/blob/042881e01a3f8798afe4cbcb0feeee3a4fa744f4/docs/design/windows-workspace/flows/D.md#d03-review-the-destination-in-the-inspector) | Review the destination in the Inspector | [Selected output paths](win11-arm64/dark-output.png) |
| [D04](https://github.com/stokaro/arcforge/blob/042881e01a3f8798afe4cbcb0feeee3a4fa744f4/docs/design/windows-workspace/flows/D.md#d04-expand-the-extraction-options) | Expand the extraction options | [Expanded options](filter/projects-more.png) |
| [D05](https://github.com/stokaro/arcforge/blob/042881e01a3f8798afe4cbcb0feeee3a4fa744f4/docs/design/windows-workspace/flows/D.md#d05-validate-the-wrapper-separately) | Validate the wrapper separately | [Invalid wrapper blocks extraction](plan-after/wrapper-invalid.png) |
| [D06](https://github.com/stokaro/arcforge/blob/042881e01a3f8798afe4cbcb0feeee3a4fa744f4/docs/design/windows-workspace/flows/D.md#d06-inspect-every-output-path) | Inspect every output path | [All proposed paths](projects/projects-drop.png) |
| [D07](https://github.com/stokaro/arcforge/blob/042881e01a3f8798afe4cbcb0feeee3a4fa744f4/docs/design/windows-workspace/flows/D.md#d07-resolve-each-collision) | Resolve each collision | [One choice made](conflicts/conflicts-partial.png) |
| [D08](https://github.com/stokaro/arcforge/blob/042881e01a3f8798afe4cbcb0feeee3a4fa744f4/docs/design/windows-workspace/flows/D.md#d08-check-the-final-names-and-changes) | Check the final names and changes | [Decisions before extraction](late/conflicts-ready-1.png) |
| [D09](https://github.com/stokaro/arcforge/blob/042881e01a3f8798afe4cbcb0feeee3a4fa744f4/docs/design/windows-workspace/flows/D.md#d09-review-a-new-collision) | Review a new collision | [New conflict after review](late/conflicts-late.png) |
| [D10](https://github.com/stokaro/arcforge/blob/042881e01a3f8798afe4cbcb0feeee3a4fa744f4/docs/design/windows-workspace/flows/D.md#d10-handle-repeated-names-and-invalid-characters) | Handle repeated names and invalid characters | [Renamed files report](reports/162-extract-new-names-native-window.png) |
| [D11](https://github.com/stokaro/arcforge/blob/042881e01a3f8798afe4cbcb0feeee3a4fa744f4/docs/design/windows-workspace/flows/D.md#d11-stop-when-the-selection-disappears) | Stop when the selection disappears | [The previous plan is unavailable after a search with no hits](plan-after/scope-lost.png) |
| [D12](https://github.com/stokaro/arcforge/blob/042881e01a3f8798afe4cbcb0feeee3a4fa744f4/docs/design/windows-workspace/flows/D.md#d12-plan-a-single-file-in-a-narrow-window) | Plan a single file in a narrow window | [One 16-byte output at the minimum window width](supplement/narrow-plan.png) |
| [D13](https://github.com/stokaro/arcforge/blob/042881e01a3f8798afe4cbcb0feeee3a4fa744f4/docs/design/windows-workspace/flows/D.md#d13-explain-an-empty-folder-selection) | Explain an empty-folder selection | [No output when skipping the only empty folder](plan-after/empty-excluded.png) |
| [D14](https://github.com/stokaro/arcforge/blob/042881e01a3f8798afe4cbcb0feeee3a4fa744f4/docs/design/windows-workspace/flows/D.md#d14-calculate-a-large-archive-plan) | Calculate a large archive plan | [Checking paths with Extract disabled](supplement/large-checking.png) |
| [D15](https://github.com/stokaro/arcforge/blob/042881e01a3f8798afe4cbcb0feeee3a4fa744f4/docs/design/windows-workspace/flows/D.md#d15-filter-the-proposed-output) | Filter the proposed output | [Two outputs from three selected images](filter/filter-draft.png) |
| [D16](https://github.com/stokaro/arcforge/blob/042881e01a3f8798afe4cbcb0feeee3a4fa744f4/docs/design/windows-workspace/flows/D.md#d16-review-metadata-after-resolving-names) | Review metadata after resolving names | [AppleDouble review](reports/98-appledouble-review-native-window.png) |
| [D17](https://github.com/stokaro/arcforge/blob/042881e01a3f8798afe4cbcb0feeee3a4fa744f4/docs/design/windows-workspace/flows/D.md#d17-inspect-the-download-mark) | Inspect the download mark | [Effective download policy](limits/projects-more.png) |
| [D18](https://github.com/stokaro/arcforge/blob/042881e01a3f8798afe4cbcb0feeee3a4fa744f4/docs/design/windows-workspace/flows/D.md#d18-show-the-effective-output-limits) | Show the effective output limits | [Disk reserve and path limits](limits/projects-limits.png) |
| [D19](https://github.com/stokaro/arcforge/blob/042881e01a3f8798afe4cbcb0feeee3a4fa744f4/docs/design/windows-workspace/flows/D.md#d19-actions-after-successful-extraction) | Actions after successful extraction | Open |
| [D20](https://github.com/stokaro/arcforge/blob/042881e01a3f8798afe4cbcb0feeee3a4fa744f4/docs/design/windows-workspace/flows/D.md#d20-preserve-the-draft-when-options-collapse) | Preserve the draft when options collapse | [Restored short form](projects/projects-short.png) |
| [D21](https://github.com/stokaro/arcforge/blob/042881e01a3f8798afe4cbcb0feeee3a4fa744f4/docs/design/windows-workspace/flows/D.md#d21-prevent-replacement-of-the-source-archive) | Prevent replacement of the source archive | [Source collision allows Keep both or Skip](plan-after/source-options.png) |
| [D22](https://github.com/stokaro/arcforge/blob/042881e01a3f8798afe4cbcb0feeee3a4fa744f4/docs/design/windows-workspace/flows/D.md#d22-summarise-a-non-fatal-mark-warning) | Summarise a non-fatal mark warning | Open |

## E · Progress and Activity

| Design | Task | Running application |
| --- | --- | --- |
| [E01](https://github.com/stokaro/arcforge/blob/042881e01a3f8798afe4cbcb0feeee3a4fa744f4/docs/design/windows-workspace/flows/E.md#e01-track-a-foreground-extraction) | Track a foreground extraction | [Writing files](actions/127-extract-writing-progress-native-window.png) |
| [E02](https://github.com/stokaro/arcforge/blob/042881e01a3f8798afe4cbcb0feeee3a4fa744f4/docs/design/windows-workspace/flows/E.md#e02-browse-while-the-job-runs) | Browse while the job runs | [Two active operations](operations/120-two-operations-native-window.png) |
| [E03](https://github.com/stokaro/arcforge/blob/042881e01a3f8798afe4cbcb0feeee3a4fa744f4/docs/design/windows-workspace/flows/E.md#e03-manage-running-and-waiting-jobs) | Manage running and waiting jobs | [Review a waiting extraction from Activity](activity/05-waiting.png) |
| [E04](https://github.com/stokaro/arcforge/blob/042881e01a3f8798afe4cbcb0feeee3a4fa744f4/docs/design/windows-workspace/flows/E.md#e04-retry-a-password-for-the-original-job) | Retry a password for the original job | Open |
| [E05](https://github.com/stokaro/arcforge/blob/042881e01a3f8798afe4cbcb0feeee3a4fa744f4/docs/design/windows-workspace/flows/E.md#e05-resolve-a-question-after-switching-archives) | Resolve a question after switching archives | [The original archive’s late conflict after opening Other.zip](activity/06-late.png) |
| [E06](https://github.com/stokaro/arcforge/blob/042881e01a3f8798afe4cbcb0feeee3a4fa744f4/docs/design/windows-workspace/flows/E.md#e06-request-a-stop-without-declaring-a-result) | Request a stop without declaring a result | [Stop during an Explorer transfer](explorer-arm64/explorer-stop-writing.png) |
| [E07](https://github.com/stokaro/arcforge/blob/042881e01a3f8798afe4cbcb0feeee3a4fa744f4/docs/design/windows-workspace/flows/E.md#e07-inspect-retained-output-after-cancellation) | Inspect retained output after cancellation | [Destination after Explorer cancellation](explorer-arm64/explorer-after-stop.png) |
| [E08](https://github.com/stokaro/arcforge/blob/042881e01a3f8798afe4cbcb0feeee3a4fa744f4/docs/design/windows-workspace/flows/E.md#e08-verify-the-completed-report) | Verify the completed report | [Completion after Keep both](win11-arm64/conflicts-complete.png) |
| [E09](https://github.com/stokaro/arcforge/blob/042881e01a3f8798afe4cbcb0feeee3a4fa744f4/docs/design/windows-workspace/flows/E.md#e09-report-a-damaged-entry-separately) | Report a damaged entry separately | [Damaged file report](reports/168-extract-damaged-report-native-window.png) |
| [E10](https://github.com/stokaro/arcforge/blob/042881e01a3f8798afe4cbcb0feeee3a4fa744f4/docs/design/windows-workspace/flows/E.md#e10-recover-before-the-first-write) | Recover before the first write | Open |
| [E11](https://github.com/stokaro/arcforge/blob/042881e01a3f8798afe4cbcb0feeee3a4fa744f4/docs/design/windows-workspace/flows/E.md#e11-clear-the-log-without-touching-files) | Clear the log without touching files | [Clearing the log with the output hash checked](open-after/log-confirm.png) |
| [E12](https://github.com/stokaro/arcforge/blob/042881e01a3f8798afe4cbcb0feeee3a4fa744f4/docs/design/windows-workspace/flows/E.md#e12-show-progress-with-no-known-total) | Show progress with no known total | Open |

## F · New archive

| Design | Task | Running application |
| --- | --- | --- |
| [F01](https://github.com/stokaro/arcforge/blob/042881e01a3f8798afe4cbcb0feeee3a4fa744f4/docs/design/windows-workspace/flows/F.md#f01-new-archive-in-one-step) | New archive in one step | [Short form](menus/short.png) |
| [F02](https://github.com/stokaro/arcforge/blob/042881e01a3f8798afe4cbcb0feeee3a4fa744f4/docs/design/windows-workspace/flows/F.md#f02-password-confirmation) | Password confirmation | [Toggle and both masked edits in view](protect/confirmation.png) |
| [F03](https://github.com/stokaro/arcforge/blob/042881e01a3f8798afe4cbcb0feeee3a4fa744f4/docs/design/windows-workspace/flows/F.md#f03-files-and-exclusions) | Files and exclusions | [Expanded form](menus/full.png) |
| [F04](https://github.com/stokaro/arcforge/blob/042881e01a3f8798afe4cbcb0feeee3a4fa744f4/docs/design/windows-workspace/flows/F.md#f04-purpose-and-format) | Purpose and format | [Purpose](creation/173-new-archive-purpose-native-window.png) |
| [F05](https://github.com/stokaro/arcforge/blob/042881e01a3f8798afe4cbcb0feeee3a4fa744f4/docs/design/windows-workspace/flows/F.md#f05-compression-and-zip-limits) | Compression and ZIP limits | [Compression](creation/174-new-archive-compression-native-window.png) |
| [F06](https://github.com/stokaro/arcforge/blob/042881e01a3f8798afe4cbcb0feeee3a4fa744f4/docs/design/windows-workspace/flows/F.md#f06-protect-file-contents) | Protect file contents | [Protection](creation/175-new-archive-protection-native-window.png) |
| [F07](https://github.com/stokaro/arcforge/blob/042881e01a3f8798afe4cbcb0feeee3a4fa744f4/docs/design/windows-workspace/flows/F.md#f07-split-zip-into-volumes) | Split ZIP into volumes | [Parts](creation/176-new-archive-parts-native-window.png) |
| [F08](https://github.com/stokaro/arcforge/blob/042881e01a3f8798afe4cbcb0feeee3a4fa744f4/docs/design/windows-workspace/flows/F.md#f08-review-and-save) | Review and save | [Save](creation/177-new-archive-save-native-window.png) |
| [F09](https://github.com/stokaro/arcforge/blob/042881e01a3f8798afe4cbcb0feeee3a4fa744f4/docs/design/windows-workspace/flows/F.md#f09-name-the-reusable-preset) | Name the reusable preset | Open |
| [F10](https://github.com/stokaro/arcforge/blob/042881e01a3f8798afe4cbcb0feeee3a4fa744f4/docs/design/windows-workspace/flows/F.md#f10-short-form-with-advanced-choices) | Short form with advanced choices | Open |
| [F11](https://github.com/stokaro/arcforge/blob/042881e01a3f8798afe4cbcb0feeee3a4fa744f4/docs/design/windows-workspace/flows/F.md#f11-a-name-is-already-in-use) | A name is already in use | [Occupied name](creation/178-new-archive-name-taken-native-window.png) |
| [F12](https://github.com/stokaro/arcforge/blob/042881e01a3f8798afe4cbcb0feeee3a4fa744f4/docs/design/windows-workspace/flows/F.md#f12-verify-the-new-set) | Verify the new set | [Archive after creation](operations/60-new-archive-created-native-window.png) |
| [F13](https://github.com/stokaro/arcforge/blob/042881e01a3f8798afe4cbcb0feeee3a4fa744f4/docs/design/windows-workspace/flows/F.md#f13-opening-stopped-after-publication) | Opening stopped after publication | Open |

## G · Changes and recovery

| Design | Task | Running application |
| --- | --- | --- |
| [G01](https://github.com/stokaro/arcforge/blob/042881e01a3f8798afe4cbcb0feeee3a4fa744f4/docs/design/windows-workspace/flows/G.md#g01-review-files-to-add) | Review files to add | [Add after the file picker](actions/53-add-picked-review-native-window.png) |
| [G02](https://github.com/stokaro/arcforge/blob/042881e01a3f8798afe4cbcb0feeee3a4fa744f4/docs/design/windows-workspace/flows/G.md#g02-synchronize-one-folder) | Synchronize one folder | Open |
| [G03](https://github.com/stokaro/arcforge/blob/042881e01a3f8798afe4cbcb0feeee3a4fa744f4/docs/design/windows-workspace/flows/G.md#g03-rename-in-the-file-list) | Rename in the file list | [Inline editor](audit/01-rename-editor.png) |
| [G04](https://github.com/stokaro/arcforge/blob/042881e01a3f8798afe4cbcb0feeee3a4fa744f4/docs/design/windows-workspace/flows/G.md#g04-only-staged-changes) | Only staged changes | [List of staged changes](changes/38-staged-changes-native-window.png) |
| [G05](https://github.com/stokaro/arcforge/blob/042881e01a3f8798afe4cbcb0feeee3a4fa744f4/docs/design/windows-workspace/flows/G.md#g05-undo-and-redo) | Undo and redo | [Redo after sorting](edits-arm64/image-redo.png) |
| [G06](https://github.com/stokaro/arcforge/blob/042881e01a3f8798afe4cbcb0feeee3a4fa744f4/docs/design/windows-workspace/flows/G.md#g06-close-with-unsaved-edits) | Close with unsaved edits | [Unsaved changes question](audit/08-alert-unsaved-changes.png) |
| [G07](https://github.com/stokaro/arcforge/blob/042881e01a3f8798afe4cbcb0feeee3a4fa744f4/docs/design/windows-workspace/flows/G.md#g07-changed-on-disk) | Changed on disk | [ZIP changed on disk](changes/30-source-changed-native-window.png) |
| [G08](https://github.com/stokaro/arcforge/blob/042881e01a3f8798afe4cbcb0feeee3a4fa744f4/docs/design/windows-workspace/flows/G.md#g08-direct-mode-confirmation) | Direct Mode confirmation | [Direct Mode prompt](secondary/151-direct-mode-alert-native-window.png) |
| [G09](https://github.com/stokaro/arcforge/blob/042881e01a3f8798afe4cbcb0feeee3a4fa744f4/docs/design/windows-workspace/flows/G.md#g09-direct-mode-interrupted) | Direct Mode interrupted | Open |
| [G10](https://github.com/stokaro/arcforge/blob/042881e01a3f8798afe4cbcb0feeee3a4fa744f4/docs/design/windows-workspace/flows/G.md#g10-a-change-from-another-app) | A change from another app | [Changed working copy](secondary/83-changed-copy-question-native-window.png) |
| [G11](https://github.com/stokaro/arcforge/blob/042881e01a3f8798afe4cbcb0feeee3a4fa744f4/docs/design/windows-workspace/flows/G.md#g11-keep-the-edit-separately) | Keep the edit separately | Open |
| [G12](https://github.com/stokaro/arcforge/blob/042881e01a3f8798afe4cbcb0feeee3a4fa744f4/docs/design/windows-workspace/flows/G.md#g12-save-a-nested-zip) | Save a nested ZIP | [Separate child copy staged in parent](nested/nested-parent.png) |
| [G13](https://github.com/stokaro/arcforge/blob/042881e01a3f8798afe4cbcb0feeee3a4fa744f4/docs/design/windows-workspace/flows/G.md#g13-publish-the-enclosing-zip) | Publish the enclosing ZIP | [Saved parent](secondary/131-nested-parent-saved-native-window.png) |
| [G14](https://github.com/stokaro/arcforge/blob/042881e01a3f8798afe4cbcb0feeee3a4fa744f4/docs/design/windows-workspace/flows/G.md#g14-recover-an-interrupted-session) | Recover an interrupted session | [Recovery prompt](secondary/84-recovery-alert-native-window.png) |
| [G15](https://github.com/stokaro/arcforge/blob/042881e01a3f8798afe4cbcb0feeee3a4fa744f4/docs/design/windows-workspace/flows/G.md#g15-save-as-and-review-replacement) | Save As and review replacement | [Confirm Save As](nested/nested-confirm.png) |
| [G16](https://github.com/stokaro/arcforge/blob/042881e01a3f8798afe4cbcb0feeee3a4fa744f4/docs/design/windows-workspace/flows/G.md#g16-revert-to-saved) | Revert to saved | [The native Revert confirmation](revert/10-confirm-Revert.png) |
| [G17](https://github.com/stokaro/arcforge/blob/042881e01a3f8798afe4cbcb0feeee3a4fa744f4/docs/design/windows-workspace/flows/G.md#g17-archive-comment-draft) | Archive comment draft | [ZIP comment](changes/31-archive-comment-native-window.png) |
| [G18](https://github.com/stokaro/arcforge/blob/042881e01a3f8798afe4cbcb0feeee3a4fa744f4/docs/design/windows-workspace/flows/G.md#g18-copy-and-paste-in-the-same-archive) | Copy and paste in the same archive | [Pending copies](changes/37-staged-copies-native-window.png) |
| [G19](https://github.com/stokaro/arcforge/blob/042881e01a3f8798afe4cbcb0feeee3a4fa744f4/docs/design/windows-workspace/flows/G.md#g19-stage-a-deletion-and-restore-it) | Stage a deletion and restore it | [Staged deletion](changes/05-staged-delete-native-window.png) |
| [G20](https://github.com/stokaro/arcforge/blob/042881e01a3f8798afe4cbcb0feeee3a4fa744f4/docs/design/windows-workspace/flows/G.md#g20-create-and-name-a-folder) | Create and name a folder | [Newly created folder](changes/34-new-folder-native-window.png) |
| [G21](https://github.com/stokaro/arcforge/blob/042881e01a3f8798afe4cbcb0feeee3a4fa744f4/docs/design/windows-workspace/flows/G.md#g21-direct-mode-after-a-verified-save) | Direct Mode after a verified save | [Direct Mode rename](changes/152-direct-mode-rename-native-window.png) |
| [G22](https://github.com/stokaro/arcforge/blob/042881e01a3f8798afe4cbcb0feeee3a4fa744f4/docs/design/windows-workspace/flows/G.md#g22-read-only-child-archive) | Read-only child archive | Open |
| [G23](https://github.com/stokaro/arcforge/blob/042881e01a3f8798afe4cbcb0feeee3a4fa744f4/docs/design/windows-workspace/flows/G.md#g23-move-entries-within-an-archive) | Move entries within an archive | [Moved entries](changes/33-moved-entries-native-window.png) |
| [G24](https://github.com/stokaro/arcforge/blob/042881e01a3f8798afe4cbcb0feeee3a4fa744f4/docs/design/windows-workspace/flows/G.md#g24-cut-and-paste-between-two-archive-windows) | Cut and paste between two archive windows | [Removal staged after target save](clipboard/cut-removal-staged.png) |

## H · Archive tools

| Design | Task | Running application |
| --- | --- | --- |
| [H01](https://github.com/stokaro/arcforge/blob/042881e01a3f8798afe4cbcb0feeee3a4fa744f4/docs/design/windows-workspace/flows/H.md#h01-test-finished-without-errors) | Test finished without errors | [Completed test](operations/129-memory-test-completed-native-window.png) |
| [H02](https://github.com/stokaro/arcforge/blob/042881e01a3f8798afe4cbcb0feeee3a4fa744f4/docs/design/windows-workspace/flows/H.md#h02-damaged-entry-in-the-test-report) | Damaged entry in the test report | [Damaged archive alert](checks/46-test-damaged-alert-native-window.png) |
| [H03](https://github.com/stokaro/arcforge/blob/042881e01a3f8798afe4cbcb0feeee3a4fa744f4/docs/design/windows-workspace/flows/H.md#h03-repair-a-rar-copy) | Repair a RAR copy | [Repair result](reports/92-repair-result-native-window.png) |
| [H04](https://github.com/stokaro/arcforge/blob/042881e01a3f8798afe4cbcb0feeee3a4fa744f4/docs/design/windows-workspace/flows/H.md#h04-rebuild-missing-rar-volumes) | Rebuild missing RAR volumes | [Volume check](reports/91-rebuild-volumes-check-native-window.png) |
| [H05](https://github.com/stokaro/arcforge/blob/042881e01a3f8798afe4cbcb0feeee3a4fa744f4/docs/design/windows-workspace/flows/H.md#h05-convert-to-a-new-archive) | Convert to a new archive | [Conversion review](secondary/119-archive-conversion-review-native-window.png) |
| [H06](https://github.com/stokaro/arcforge/blob/042881e01a3f8798afe4cbcb0feeee3a4fa744f4/docs/design/windows-workspace/flows/H.md#h06-review-portable-cleanup) | Review portable cleanup | Open |
| [H07](https://github.com/stokaro/arcforge/blob/042881e01a3f8798afe4cbcb0feeee3a4fa744f4/docs/design/windows-workspace/flows/H.md#h07-read-a-legacy-file-name) | Read a legacy file name | [Legacy name in CP850](names/16-cp850-fallback-native-window.png) |
| [H08](https://github.com/stokaro/arcforge/blob/042881e01a3f8798afe4cbcb0feeee3a4fa744f4/docs/design/windows-workspace/flows/H.md#h08-stage-utf-8-names-and-comments) | Stage UTF-8 names and comments | [Pending name conversion](names/25-filename-conversion-staged-native-window.png) |
| [H09](https://github.com/stokaro/arcforge/blob/042881e01a3f8798afe4cbcb0feeee3a4fa744f4/docs/design/windows-workspace/flows/H.md#h09-zip-write-limits) | ZIP write limits | [Limits dialog](checks/64-write-limits-native-window.png) |
| [H10](https://github.com/stokaro/arcforge/blob/042881e01a3f8798afe4cbcb0feeee3a4fa744f4/docs/design/windows-workspace/flows/H.md#h10-macos-metadata-on-windows) | macOS metadata on Windows | [Metadata preference](secondary/170-macos-metadata-setting-native-window.png) |
| [H11](https://github.com/stokaro/arcforge/blob/042881e01a3f8798afe4cbcb0feeee3a4fa744f4/docs/design/windows-workspace/flows/H.md#h11-existing-archive-password) | Existing archive password | Open |
| [H12](https://github.com/stokaro/arcforge/blob/042881e01a3f8798afe4cbcb0feeee3a4fa744f4/docs/design/windows-workspace/flows/H.md#h12-set-or-change-a-zip-password) | Set or change a ZIP password | Open |
| [H13](https://github.com/stokaro/arcforge/blob/042881e01a3f8798afe4cbcb0feeee3a4fa744f4/docs/design/windows-workspace/flows/H.md#h13-remove-protection-on-save) | Remove protection on save | Open |
| [H14](https://github.com/stokaro/arcforge/blob/042881e01a3f8798afe4cbcb0feeee3a4fa744f4/docs/design/windows-workspace/flows/H.md#h14-export-a-listing-by-scope) | Export a listing by scope | [Listing destination](actions/14-listing-save-panel-native-window.png) |
| [H15](https://github.com/stokaro/arcforge/blob/042881e01a3f8798afe4cbcb0feeee3a4fa744f4/docs/design/windows-workspace/flows/H.md#h15-export-outlook-messages-as-eml) | Export Outlook messages as EML | [Export result](reports/165-message-export-report-native-window.png) |
| [H16](https://github.com/stokaro/arcforge/blob/042881e01a3f8798afe4cbcb0feeee3a4fa744f4/docs/design/windows-workspace/flows/H.md#h16-move-the-archive-file) | Move the archive file | [File menu and destination choices](archive-move/09-move-archive-to.png) |
| [H17](https://github.com/stokaro/arcforge/blob/042881e01a3f8798afe4cbcb0feeee3a4fa744f4/docs/design/windows-workspace/flows/H.md#h17-rename-the-archive-on-disk) | Rename the archive on disk | [Rename the archive during a move](archive-move/11-name-taken.png) |
| [H18](https://github.com/stokaro/arcforge/blob/042881e01a3f8798afe4cbcb0feeee3a4fa744f4/docs/design/windows-workspace/flows/H.md#h18-recycle-bin-unavailable) | Recycle Bin unavailable | Open |
| [H19](https://github.com/stokaro/arcforge/blob/042881e01a3f8798afe4cbcb0feeee3a4fa744f4/docs/design/windows-workspace/flows/H.md#h19-a-move-would-overwrite-a-member) | A move would overwrite a member | Open |
| [H20](https://github.com/stokaro/arcforge/blob/042881e01a3f8798afe4cbcb0feeee3a4fa744f4/docs/design/windows-workspace/flows/H.md#h20-update-and-freshen-from-disk) | Update and freshen from disk | Open |
| [H21](https://github.com/stokaro/arcforge/blob/042881e01a3f8798afe4cbcb0feeee3a4fa744f4/docs/design/windows-workspace/flows/H.md#h21-forget-one-stored-credential) | Forget one stored credential | Open |

## I · Windows integration

| Design | Task | Running application |
| --- | --- | --- |
| [I01](https://github.com/stokaro/arcforge/blob/042881e01a3f8798afe4cbcb0feeee3a4fa744f4/docs/design/windows-workspace/flows/I.md#i01-open-a-saved-archive-from-explorer) | Open a saved archive from Explorer | [Registered open on the installed client](handler-before-arm64/05-open-archive.png) |
| [I02](https://github.com/stokaro/arcforge/blob/042881e01a3f8798afe4cbcb0feeee3a4fa744f4/docs/design/windows-workspace/flows/I.md#i02-prepare-a-read-only-archive-folder) | Prepare a read-only archive folder | [Building the 30,000-entry folder](folder-arm64/07-listing-progress.png) |
| [I03](https://github.com/stokaro/arcforge/blob/042881e01a3f8798afe4cbcb0feeee3a4fa744f4/docs/design/windows-workspace/flows/I.md#i03-read-a-file-in-explorer) | Read a file in Explorer | [File read through Explorer](folder-arm64/01-explorer.png) |
| [I04](https://github.com/stokaro/arcforge/blob/042881e01a3f8798afe4cbcb0feeee3a4fa744f4/docs/design/windows-workspace/flows/I.md#i04-manage-open-archive-folders) | Manage open archive folders | [Active read-only folder menu](folder-arm64/05-folder-menu.png) |
| [I05](https://github.com/stokaro/arcforge/blob/042881e01a3f8798afe4cbcb0feeee3a4fa744f4/docs/design/windows-workspace/flows/I.md#i05-release-a-folder-and-keep-the-others) | Release a folder and keep the others | [Keyboard close for one folder](folder-arm64/05-folder-menu.png) |
| [I06](https://github.com/stokaro/arcforge/blob/042881e01a3f8798afe4cbcb0feeee3a4fa744f4/docs/design/windows-workspace/flows/I.md#i06-explain-when-the-folder-service-is-unavailable) | Explain when the folder service is unavailable | Open |
| [I07](https://github.com/stokaro/arcforge/blob/042881e01a3f8798afe4cbcb0feeee3a4fa744f4/docs/design/windows-workspace/flows/I.md#i07-preview-an-archive-inside-explorer) | Preview an archive inside Explorer | [Explorer preview tree expanded with the keyboard](explorer-preview-arm/23-keyboard-expanded.png) |
| [I08](https://github.com/stokaro/arcforge/blob/042881e01a3f8798afe4cbcb0feeee3a4fa744f4/docs/design/windows-workspace/flows/I.md#i08-drag-an-entry-into-an-explorer-folder) | Drag an entry into an Explorer folder | [Second Explorer drop](explorer-arm64/explorer-after-second-drop.png) |
| [I09](https://github.com/stokaro/arcforge/blob/042881e01a3f8798afe4cbcb0feeee3a4fa744f4/docs/design/windows-workspace/flows/I.md#i09-use-the-windows-10-frame) | Use the Windows 10 frame | Open |
| [I10](https://github.com/stokaro/arcforge/blob/042881e01a3f8798afe4cbcb0feeee3a4fa744f4/docs/design/windows-workspace/flows/I.md#i10-give-the-inspector-its-own-view) | Give the Inspector its own view | Open |
| [I11](https://github.com/stokaro/arcforge/blob/042881e01a3f8798afe4cbcb0feeee3a4fa744f4/docs/design/windows-workspace/flows/I.md#i11-navigate-in-a-contrast-theme) | Navigate in a contrast theme | [Narrator in contrast mode](spoken-zip/dark-three.png) |
| [I12](https://github.com/stokaro/arcforge/blob/042881e01a3f8798afe4cbcb0feeee3a4fa744f4/docs/design/windows-workspace/flows/I.md#i12-enlarge-text-without-clipping-commands) | Enlarge text without clipping commands | [175% text at 96 DPI](text175-fixed/large-filtered.png) |
| [I13](https://github.com/stokaro/arcforge/blob/042881e01a3f8798afe4cbcb0feeee3a4fa744f4/docs/design/windows-workspace/flows/I.md#i13-distinguish-long-paths-and-multilingual-entries) | Distinguish long paths and multilingual entries | [Duplicate leaf beneath South and multilingual list](supplement/South-info.png) |
| [I14](https://github.com/stokaro/arcforge/blob/042881e01a3f8798afe4cbcb0feeee3a4fa744f4/docs/design/windows-workspace/flows/I.md#i14-reflow-across-monitors-and-keep-keyboard-access) | Reflow across monitors and keep keyboard access | [Menu on the second display](menus/edit-second.png) |

## J · Settings

| Design | Task | Running application |
| --- | --- | --- |
| [J01](https://github.com/stokaro/arcforge/blob/042881e01a3f8798afe4cbcb0feeee3a4fa744f4/docs/design/windows-workspace/flows/J.md#j01-general-and-appearance) | General and appearance | [General page](settings-pages/results-settings-general.png) |
| [J02](https://github.com/stokaro/arcforge/blob/042881e01a3f8798afe4cbcb0feeee3a4fa744f4/docs/design/windows-workspace/flows/J.md#j02-command-strip-customization) | Command strip customization | [Toolbar page](settings-pages/results-settings-toolbar.png) |
| [J03](https://github.com/stokaro/arcforge/blob/042881e01a3f8798afe4cbcb0feeee3a4fa744f4/docs/design/windows-workspace/flows/J.md#j03-column-order-and-visibility) | Column order and visibility | [Columns page](settings-pages/results-settings-columns.png) |
| [J04](https://github.com/stokaro/arcforge/blob/042881e01a3f8798afe4cbcb0feeee3a4fa744f4/docs/design/windows-workspace/flows/J.md#j04-extraction-defaults) | Extraction defaults | [Extracting page](settings-pages/results-settings-extracting.png) |
| [J05](https://github.com/stokaro/arcforge/blob/042881e01a3f8798afe4cbcb0feeee3a4fa744f4/docs/design/windows-workspace/flows/J.md#j05-creating-and-saving-zip-archives) | Creating and saving ZIP archives | [Creating and Saving page](settings-pages/results-settings-creating-and-saving.png) |
| [J06](https://github.com/stokaro/arcforge/blob/042881e01a3f8798afe4cbcb0feeee3a4fa744f4/docs/design/windows-workspace/flows/J.md#j06-file-handling-and-preferred-applications) | File handling and preferred applications | [Opening Files page](settings-pages/results-settings-opening-files.png) |
| [J07](https://github.com/stokaro/arcforge/blob/042881e01a3f8798afe4cbcb0feeee3a4fa744f4/docs/design/windows-workspace/flows/J.md#j07-formats-capabilities-and-windows-defaults) | Formats, capabilities and Windows defaults | [Formats page](settings-pages/results-settings-formats.png) |
| [J08](https://github.com/stokaro/arcforge/blob/042881e01a3f8798afe4cbcb0feeee3a4fa744f4/docs/design/windows-workspace/flows/J.md#j08-pinned-places-and-unavailable-drives) | Pinned places and unavailable drives | [Places page](settings-pages/results-settings-places.png) |
| [J09](https://github.com/stokaro/arcforge/blob/042881e01a3f8798afe4cbcb0feeee3a4fa744f4/docs/design/windows-workspace/flows/J.md#j09-manage-saved-filters) | Manage saved filters | [Filters page](settings-pages/results-settings-filters.png) |
| [J10](https://github.com/stokaro/arcforge/blob/042881e01a3f8798afe4cbcb0feeee3a4fa744f4/docs/design/windows-workspace/flows/J.md#j10-creation-and-extraction-presets) | Creation and extraction presets | [Presets page](settings-pages/results-settings-presets.png) |
| [J11](https://github.com/stokaro/arcforge/blob/042881e01a3f8798afe4cbcb0feeee3a4fa744f4/docs/design/windows-workspace/flows/J.md#j11-remembered-passwords) | Remembered passwords | [Passwords page](settings-pages/results-settings-passwords.png) |
| [J12](https://github.com/stokaro/arcforge/blob/042881e01a3f8798afe4cbcb0feeee3a4fa744f4/docs/design/windows-workspace/flows/J.md#j12-concurrency-and-activity-retention) | Concurrency and activity retention | [Advanced page](settings-pages/results-settings-advanced.png) |
| [J13](https://github.com/stokaro/arcforge/blob/042881e01a3f8798afe4cbcb0feeee3a4fa744f4/docs/design/windows-workspace/flows/J.md#j13-settings-search-by-synonym) | Settings search by synonym | [Search results](settings-pages/results-settings-search.png) |
| [J14](https://github.com/stokaro/arcforge/blob/042881e01a3f8798afe4cbcb0feeee3a4fa744f4/docs/design/windows-workspace/flows/J.md#j14-select-by-filter-and-inspect-matches) | Select by filter and inspect matches | [Rows affected by the saved filter](revert/04-filter-saved.png) |
| [J15](https://github.com/stokaro/arcforge/blob/042881e01a3f8798afe4cbcb0feeee3a4fa744f4/docs/design/windows-workspace/flows/J.md#j15-creation-preset-and-output-pattern) | Creation preset and output pattern | Open |
| [J16](https://github.com/stokaro/arcforge/blob/042881e01a3f8798afe4cbcb0feeee3a4fa744f4/docs/design/windows-workspace/flows/J.md#j16-import-review-and-duplicate-names) | Import review and duplicate names | Open |
| [J17](https://github.com/stokaro/arcforge/blob/042881e01a3f8798afe4cbcb0feeee3a4fa744f4/docs/design/windows-workspace/flows/J.md#j17-forget-every-saved-password) | Forget every saved password | Open |
| [J18](https://github.com/stokaro/arcforge/blob/042881e01a3f8798afe4cbcb0feeee3a4fa744f4/docs/design/windows-workspace/flows/J.md#j18-reset-preferences-and-layout) | Reset preferences and layout | [Reset confirmation focused on Cancel](repair/05-cancel.png) |
| [J19](https://github.com/stokaro/arcforge/blob/042881e01a3f8798afe4cbcb0feeee3a4fa744f4/docs/design/windows-workspace/flows/J.md#j19-extraction-preset-and-inherited-options) | Extraction preset and inherited options | Open |
| [J20](https://github.com/stokaro/arcforge/blob/042881e01a3f8798afe4cbcb0feeee3a4fa744f4/docs/design/windows-workspace/flows/J.md#j20-local-approval-for-an-imported-program) | Local approval for an imported program | Open |
| [J21](https://github.com/stokaro/arcforge/blob/042881e01a3f8798afe4cbcb0feeee3a4fa744f4/docs/design/windows-workspace/flows/J.md#j21-unreadable-preferences-and-recovery) | Unreadable preferences and recovery | [Retry on Advanced with preferences still unreadable](repair/03-before-repair.png) |

## K · Help and setup

| Design | Task | Running application |
| --- | --- | --- |
| [K01](https://github.com/stokaro/arcforge/blob/042881e01a3f8798afe4cbcb0feeee3a4fa744f4/docs/design/windows-workspace/flows/K.md#k01-help-documents-and-issue-reporting) | Help, documents and issue reporting | [Native Help menu](views/views-help.png) |
| [K02](https://github.com/stokaro/arcforge/blob/042881e01a3f8798afe4cbcb0feeee3a4fa744f4/docs/design/windows-workspace/flows/K.md#k02-copy-diagnostics-and-review-the-summary) | Copy diagnostics and review the summary | [Clipboard confirmation](views/views-diagnostics.png) |
| [K03](https://github.com/stokaro/arcforge/blob/042881e01a3f8798afe4cbcb0feeee3a4fa744f4/docs/design/windows-workspace/flows/K.md#k03-desktop-setup-for-the-portable-build) | Desktop setup for the portable build | [Desktop Setup report](views/views-setup.png) |
