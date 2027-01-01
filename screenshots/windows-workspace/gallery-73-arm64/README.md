# Native Windows gallery on Windows 11 Enterprise ARM64

[Run](https://github.com/stokaro/arcforge/actions/runs/53190262671) · [original artifact](https://github.com/stokaro/arcforge/actions/runs/53190262671/artifacts/18423135877) · [application](https://github.com/stokaro/arcforge/commit/38a7f03ce14f63b3bcb7bd1ca886043cdf2c93e6) · [verified index](index.json) · [all file hashes](SHA256SUMS)

Microsoft Windows [Version 10.0.26200.10251]. This is the clean 38a7f03c debug application with native capture and the About focus fix. The replay used an isolated Win32 desktop and the CI Mesa driver. The capture manifest recorded the same executable hash before and after the replay. The main workspace-demo.zip control archive retained its hash. The full report lists additional per-scene fixtures.

The 175 gallery entries include 175 native captures and 129 client-area PNGs. Every gallery record has its own verified window PNG. I downloaded the archive and verified every declared native PNG hash and size, each listed client hash and the associated metadata hashes. All verified native captures used 96 DPI. The index records dimensions and system caption hit tests where available. [Browse all 175 paired scenes](../gallery-73-arm64/PAIRS.md) with one link to each original window on both systems. Below are 61 original native captures from the available states.

The [first run](../gallery-70-arm64/README.md) at the same application revision lacked native frames after handing a document to Notepad. The [verification driver](https://github.com/stokaro/arcforge/blob/854c5efb6ec853b677f094a8a42e1cfbbe063b3a/scripts/run_windows_native_desktop.ps1) now minimizes the foreground Notepad window on the disposable desktop when it blocks the ArcForge capture. For the editor handoff it restores Notepad after the frame, so the existing replay can edit and save the actual document. It does not change ArcForge or the captured pixels. 38 of the 38 affected states have verified window captures here.

These are named automation scenes. They are counted separately from the 191 design states in #1200. File checks cannot certify visual parity or all transitions between the designs.

![00-fresh-start](00-fresh-start-native-window.png)

![01-text-preview](01-text-preview-native-window.png)

![61-compact-toolbar](61-compact-toolbar-native-window.png)

![62-zoomed-workspace](62-zoomed-workspace-native-window.png)

![63-restored-workspace](63-restored-workspace-native-window.png)

![13-staged-rename](13-staged-rename-native-window.png)

![02-image-preview](02-image-preview-native-window.png)

![05-staged-delete](05-staged-delete-native-window.png)

![08-save-collision](08-save-collision-native-window.png)

![09-saved-copy](09-saved-copy-native-window.png)

![15-listing-exported](15-listing-exported-native-window.png)

![16-cp850-fallback](16-cp850-fallback-native-window.png)

![17-filename-conflict](17-filename-conflict-native-window.png)

![18-filename-selected](18-filename-selected-native-window.png)

![19-filename-group-preview](19-filename-group-preview-native-window.png)

![20-filename-cancelled](20-filename-cancelled-native-window.png)

![21-filename-remembered](21-filename-remembered-native-window.png)

![22-filename-reset](22-filename-reset-native-window.png)

![23-filename-restored](23-filename-restored-native-window.png)

![24-filename-conversion-preview](24-filename-conversion-preview-native-window.png)

![25-filename-conversion-staged](25-filename-conversion-staged-native-window.png)

![27-filename-conversion-saved](27-filename-conversion-saved-native-window.png)

![28-filename-collision](28-filename-collision-native-window.png)

![29-saved-in-place](29-saved-in-place-native-window.png)

![30-source-changed](30-source-changed-native-window.png)

![31-archive-comment](31-archive-comment-native-window.png)

![32-move-drag](32-move-drag-native-window.png)

![33-moved-entries](33-moved-entries-native-window.png)

![34-new-folder](34-new-folder-native-window.png)

![35-extract-options](35-extract-options-native-window.png)

![36-extract-conflicts](36-extract-conflicts-native-window.png)

![112-extract-progress](112-extract-progress-native-window.png)

![113-extract-progress-canceled](113-extract-progress-canceled-native-window.png)

![120-two-operations](120-two-operations-native-window.png)

![37-staged-copies](37-staged-copies-native-window.png)

![38-staged-changes](38-staged-changes-native-window.png)

![39-background-context-menu](39-background-context-menu-native-window.png)

![40-unselected-row-menu](40-unselected-row-menu-native-window.png)

![41-dark-staged-changes](41-dark-staged-changes-native-window.png)

![43-dark-row-menu](43-dark-row-menu-native-window.png)

![03-empty-window](03-empty-window-native-window.png)

![128-memory-opened](128-memory-opened-native-window.png)

![45-open-failure-alert](45-open-failure-alert-native-window.png)

![65-scanned-archive-info](65-scanned-archive-info-native-window.png)

![129-memory-test-completed](129-memory-test-completed-native-window.png)

![47-before-add](47-before-add-native-window.png)

![49-add-cancelled](49-add-cancelled-native-window.png)

![50-save-review](50-save-review-native-window.png)

![51-save-review-expired](51-save-review-expired-native-window.png)

![192-new-archive-simple](192-new-archive-simple-native-window.png)

![174-new-archive-compression](174-new-archive-compression-native-window.png)

![60-new-archive-created](60-new-archive-created-native-window.png)

![183-dark-new-archive-purpose](183-dark-new-archive-purpose-native-window.png)

![187-dark-new-archive-save](187-dark-new-archive-save-native-window.png)

![109-editor-handoff](109-editor-handoff-native-window.png)

![130-nested-child-staged](130-nested-child-staged-native-window.png)

![131-nested-parent-saved](131-nested-parent-saved-native-window.png)

![151-direct-mode-alert](151-direct-mode-alert-native-window.png)

![152-direct-mode-rename](152-direct-mode-rename-native-window.png)

![153-collect-mode](153-collect-mode-native-window.png)

![154-archive-from-collection](154-archive-from-collection-native-window.png)
