# Extraction actions and Windows preset editor repaint

[Run](https://github.com/stokaro/arcforge/actions/runs/52596252787) · [replay](https://github.com/stokaro/arcforge/blob/1bb7b888267d14f2fcb5d8c48f251835f15bb6bb/scripts/check_windows_transfer_supplement.ps1) · [before](../preset-review/README.md)

Windows Server 2025 x64, 96 DPI, native debug executable with the Rust sources at 644a0dd. A fresh extraction of Notes.txt starts without a reveal request. Show extracted files remains visible after folding the options. This desktop replay cancels that draft. The local Rust test also performs the extraction and checks the directory delivered to the test desktop.

The same two imports, two cancellations and filename edits as the earlier replay passed. Compare creation-invalid and confirm-preview to the earlier frames. Changing the number of lines in the validation hint no longer leaves the old button under Save pattern. The source ZIP digest stayed unchanged.

| Observation | Original Windows frames in order |
| --- | --- |
| [settings](settings.json) | [actions-default](actions-default.png) · [actions-enabled](actions-enabled.png) · [actions-folded](actions-folded.png) · [empty](empty.png) · [rejected-picker](rejected-picker.png) · [rejected-result](rejected-result.png) · [escape-picker](escape-picker.png) · [escape-review](escape-review.png) · [escape-result](escape-result.png) · [first-picker](first-picker.png) · [first-review](first-review.png) · [first-result](first-result.png) · [creation-general](creation-general.png) · [creation-invalid](creation-invalid.png) · [creation-preview](creation-preview.png) · [creation-back](creation-back.png) · [extracting](extracting.png) · [extraction-general](extraction-general.png) · [extraction-back](extraction-back.png) · [cancel-picker](cancel-picker.png) · [cancel-review](cancel-review.png) · [cancel-result](cancel-result.png) · [again-picker](again-picker.png) · [again-review](again-review.png) · [again-result](again-result.png) · [confirm-general](confirm-general.png) · [confirm-invalid](confirm-invalid.png) · [confirm-preview](confirm-preview.png) · [confirm-back](confirm-back.png) |

[SHA-256 of all frames and observations](SHA256SUMS)
