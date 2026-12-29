# Retrying a blocked replacement after the selection fix

[Run](https://github.com/stokaro/arcforge/actions/runs/52596252787) · [replay](https://github.com/stokaro/arcforge/blob/1bb7b888267d14f2fcb5d8c48f251835f15bb6bb/scripts/check_windows_lock_recovery.ps1) · [before](../direct-retry-before/README.md)

Windows Server 2025 x64, 96 DPI, native debug executable with the Rust sources at 644a0dd. The disposable Notes.txt has the eleven bytes of Field notes. As before, the observer kept a read handle without delete sharing and the SHA-256 stayed unchanged on the failed replacement. Releasing it and pressing Ctrl+S saved the archive. Revised.txt stayed selected and its verified preview returned. Python zipfile found just Revised.txt, checked every byte and recorded the decoded SHA-256. A separate encrypted input was staged for password removal and undone without rewriting it.

| Observation | Original Windows frames in order |
| --- | --- |
| [direct](direct.json) | [direct-start](direct-start.png) · [direct-choice](direct-choice.png) · [direct-question](direct-question.png) · [direct-on](direct-on.png) · [direct-edit](direct-edit.png) · [direct-blocked](direct-blocked.png) · [direct-after-failure](direct-after-failure.png) · [direct-retried](direct-retried.png) |
| [existing](existing.json) | [existing-start](existing-start.png) · [existing-menu](existing-menu.png) · [remove-question](remove-question.png) · [remove-response](remove-response.png) · [remove-back](remove-back.png) |

[SHA-256 of all frames and observations](SHA256SUMS)
