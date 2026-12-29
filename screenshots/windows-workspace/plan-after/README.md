# Empty folders, changing scope, protecting the source and reading a PDF

[Run 52574363095](https://github.com/stokaro/arcforge/actions/runs/52574363095) · [Driver and deterministic fixture](https://github.com/stokaro/arcforge/blob/d369b7563cbd9ff108610f38ad1a1f472fdd74f3/scripts/check_windows_plan_supplement.ps1) · [PR #1202](https://github.com/stokaro/arcforge/pull/1202)

Windows Server 2025 x64 24H2 (26100.34034), light, 1920 × 1080 at 96 DPI, 1262 × 981 main window. The standard desktop debug executable at d369b75 has native capture enabled. The Rust sources match 4a614b7. Each original frame contains the native window and its visible popups or owned dialogs. The observer checked that Current.zip retained its SHA-256 and was the only path under the fixture directory at the end of each run.

- C06. Space opened a separate preview for the four-page Overview.pdf. Page Down moved from the first page, “One - North”, to the second, “Two - South”. Page Up returned to the first. Escape restored the selected PDF. The page labels and contents were reviewed visually.
- D05. A wrapper with two path components left focus in Folder name and disabled extraction. A single corrected component produced Field notes/Keep.txt.
- D11. With one entry selected and the wrapper set to Travels, Ctrl+F and a query matching nothing invalidated the plan. Clearing the search left extraction disabled. Explicitly selecting Keep.txt and confirming the scope restored the Travels path.
- D13. The [first run](https://github.com/stokaro/arcforge/actions/runs/52571443174) showed [Continue enabled when the only path was skipped](../empty-before/empty-failed.png). The corrected review retains the selected folder and the Skip line, explains why there is no output and disables Continue. Clearing Skip empty folders restored the one-folder plan.
- D21. A member named Current.zip targeted its own archive. The native review marked it “This archive”. The open bulk menu offered Keep both and Skip as its two decisions. The driver closed the review without writing.

| Observation | Original Windows frames in order |
| --- | --- |
| [empty](empty.json) | [empty-start](empty-start.png) · [empty-before](empty-before.png) · [empty-excluded](empty-excluded.png) · [empty-restored](empty-restored.png) |
| [pages](pages.json) | [pages-start](pages-start.png) · [pages-preview](pages-preview.png) · [pages-first](pages-first.png) · [pages-second](pages-second.png) · [pages-back](pages-back.png) · [pages-return](pages-return.png) |
| [scope](scope.json) | [scope-start](scope-start.png) · [scope-before](scope-before.png) · [scope-lost](scope-lost.png) · [scope-reselected](scope-reselected.png) · [scope-restored](scope-restored.png) |
| [source](source.json) | [source-start](source-start.png) · [source-plan](source-plan.png) · [source-review](source-review.png) · [source-options](source-options.png) · [source-return](source-return.png) |
| [wrapper](wrapper.json) | [wrapper-start](wrapper-start.png) · [wrapper-invalid](wrapper-invalid.png) · [wrapper-valid](wrapper-valid.png) |

[SHA-256 of all frames and observations](SHA256SUMS)
