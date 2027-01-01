# Hiding a selection under Narrator on Windows Server 2025 x64

[Replay](https://github.com/stokaro/arcforge/actions/runs/53163539169) · [Full ZIP source](https://github.com/stokaro/arcforge/commit/67db53ccd70f1db9bd506770bfcb91be0f817d85) · [Observer](https://github.com/stokaro/arcforge/commit/2af41db08668d7314fd0970acf3cd4c9c2eeece5) · [Speech excerpts and input hashes](observations.json)

System build 26100.34034, native x64, 96 DPI, contrast theme, 1024 × 768 isolated desktop. These are unmodified native window captures from the packaged application using the test Mesa driver. The archive is the same Field notes.zip used for the nine-step Narrator replay.

The empty result count was spoken once. Collapsing Illustrations removed the child selection. After Delete, keyboard focus stayed on the unselected folder. Expanding it again showed no selected child. The SHA-256 digest of the input archive stayed unchanged. Each of four new speech intervals contained the expected phrase on the first read.

![dark open](dark-open.png)

![keys search](keys-search.png)

![search selected](search-selected.png)

![search cleared selection](search-cleared-selection.png)

![collapsed delete](collapsed-delete.png)

![expanded after delete](expanded-after-delete.png)
