# Retrying a blocked replacement in Direct Mode

[Windows run](https://github.com/stokaro/arcforge/actions/runs/52594727172) · [replay](https://github.com/stokaro/arcforge/blob/0ae8c9450abacf6dabdf0b2ff33ef4f6a3948f89/scripts/check_windows_lock_recovery.ps1)

Windows Server 2025 x64 at 96 DPI, native debug executable with the Rust sources at ba839b6.

The Direct Mode check **failed**. A read handle on the disposable ZIP withheld delete sharing during the automatic save. ArcForge reported that another application had the file open. The ZIP hash was unchanged. After the handle was released Ctrl+S saved the rename. The last frame says Saved Field notes.zip but the selection is empty and the Inspector shows the archive. The combined wait for a changed digest and a selected Revised.txt timed out, so the observer did not perform its final decoded-byte check here.

The second check uses the encrypted ZIP fixture from the repository. Choosing Remove password staged one change, Undo removed it and the original ZIP digest remained unchanged. This check covers the choice and staging only.

| Observation | Original Windows frames in order |
| --- | --- |
| [direct](direct.json) | [direct-start](direct-start.png) · [direct-choice](direct-choice.png) · [direct-question](direct-question.png) · [direct-on](direct-on.png) · [direct-edit](direct-edit.png) · [direct-blocked](direct-blocked.png) · [direct-after-failure](direct-after-failure.png) · [direct-failed](direct-failed.png) |
| [existing](existing.json) | [existing-start](existing-start.png) · [existing-menu](existing-menu.png) · [remove-question](remove-question.png) · [remove-response](remove-response.png) · [remove-back](remove-back.png) |

[SHA-256 of all frames and observations](SHA256SUMS)
