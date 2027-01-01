# Dismissing Forget all restores Passwords

[Windows run](https://github.com/stokaro/arcforge/actions/runs/52596743910) · [replay](https://github.com/stokaro/arcforge/blob/bb8d3b3766f937548210213c15c5b715d647f66d/scripts/check_windows_program_review.ps1) · [before](../program-review-before/README.md)

Windows Server 2025 x64 at 96 DPI, native debug executable with the Rust sources at ff99812 and an isolated profile. Importing Print handoff and viewing its Afterward page left the local approval list empty. The program path is fictitious. No program was approved or run.

The observer recorded initial focus on Cancel in the native Forget all question. It pressed Escape and verified both the Passwords heading and the restored Forget all button through UI Automation. The same ZIP remained open. The observer never issued a request to delete credentials.

| Observation | Original Windows frames in order |
| --- | --- |
| [settings](settings.json) | [empty](empty.png) · [program-picker](program-picker.png) · [program-review](program-review.png) · [program-result](program-result.png) · [unapproved](unapproved.png) · [after-return](after-return.png) · [passwords](passwords.png) · [forget-all](forget-all.png) · [forget-cancel](forget-cancel.png) |

[SHA-256 of all frames and observations](SHA256SUMS)
