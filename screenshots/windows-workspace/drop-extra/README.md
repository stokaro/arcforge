# Drop Bar and dropped archive decisions

[Windows run](https://github.com/stokaro/arcforge/actions/runs/52576780127) · [Driver](https://github.com/stokaro/arcforge/blob/f848992d3cc65db5798289a734bd8072365225cc/scripts/check_windows_drop_supplement.ps1) · [Separate file source](https://github.com/stokaro/arcforge/blob/f848992d3cc65db5798289a734bd8072365225cc/scripts/windows_file_drag_fixture.ps1)

Windows Server 2025 x64 24H2 (26100.34034), light at 96 DPI, 1920 × 1080 desktop. The standard debug build at f848992 has native capture enabled. The Rust sources match bb6cfe2. Run the linked revision of the Windows list text workflow with live_workspace and keyboard_only enabled. The driver exercises OLE with a separate WinForms process offering real files using FileDrop. The source recorded each drag start, Copy acceptance and final effect. The JSON files include executable and input hashes. This run uses the WinForms source. Separate tests in the PR use Explorer.

- A02 and A03. Drop two ZIP files onto the Test tile in a fresh window. The tile highlights under the pointer. The native report named both archives, checked their entries and reported both intact. Enter restored the empty workspace.
- A07. With Keep.txt selected in Current.zip, drop Other.zip onto the list. Escape preserved the selection with no pending change. Repeat with Alt+O to open the other ZIP and verify Other.txt. Reopen Current.zip and repeat with Alt+A. The Add and Replace review proposed adding Other.zip as one file with no replacements. The observation stops at the review before staging. Only the two original files remained, with both original hashes.

| Observation | Original Windows frames in order |
| --- | --- |
| [batch](batch.json) | [batch-start](batch-start.png) · [batch-hover](batch-hover.png) · [batch-report](batch-report.png) · [batch-return](batch-return.png) |
| [choice](choice.json) | [choice-start](choice-start.png) · [cancel-hover](cancel-hover.png) · [cancel-choice](cancel-choice.png) · [cancel-return](cancel-return.png) · [open-hover](open-hover.png) · [open-choice](open-choice.png) · [open-return](open-return.png) · [add-hover](add-hover.png) · [add-choice](add-choice.png) · [add-result](add-result.png) |

[SHA-256 of all frames and observations](SHA256SUMS)
