# Imported program and the password confirmation

[Run](https://github.com/stokaro/arcforge/actions/runs/52595333010) · [replay](https://github.com/stokaro/arcforge/blob/1bc1d62ffccb0639aa651ac089e2af88b6568250/scripts/check_windows_program_review.ps1)

The Server 2025 x64 desktop used a disposable profile at 96 DPI and a debug executable with the Rust sources at ba839b6. The imported Print handoff preset points to an intentionally nonexistent application. Review warns before import. The Afterward page requires local approval. Opening and closing it left the approval list empty. The observer never grants approval or runs a program.

The Forget all question opens over the archive with Cancel focused. Pressing Escape dismisses the prompt without deleting anything. The replay recorded an empty list of password controls after cancellation and the final frame shows that it dropped the user back to the archive instead of returning to Settings. The initial observer did not assert that last condition.

| Observation | Original Windows frames in order |
| --- | --- |
| [settings](settings.json) | [empty](empty.png) · [program-picker](program-picker.png) · [program-review](program-review.png) · [program-result](program-result.png) · [unapproved](unapproved.png) · [after-return](after-return.png) · [passwords](passwords.png) · [forget-all](forget-all.png) · [forget-cancel](forget-cancel.png) |

[SHA-256 of all frames and observations](SHA256SUMS)
