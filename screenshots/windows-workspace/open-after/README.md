# Keeping the previous archive through failed opens

[Run 52574363095](https://github.com/stokaro/arcforge/actions/runs/52574363095) · [Desktop driver and fixtures](https://github.com/stokaro/arcforge/blob/d369b7563cbd9ff108610f38ad1a1f472fdd74f3/scripts/check_windows_open_supplement.ps1) · [Previous behavior](../open-before/README.md)

Windows Server 2025 Datacenter x64 24H2 (26100.34034), light, 1920 × 1080 at 96 DPI. Standard desktop debug executable with native capture enabled at d369b75, matching the Rust sources at 4a614b7. Reproduce both sets using the Windows list text workflow at the linked driver revision with live_workspace and keyboard_only enabled. The program opens real files, including two identically named ZIPs with different members. JSON observations identify executable, input hashes, messages and window dimensions. The screenshots are original native desktop frames.

- A11 and A15. A ZIP without the end record and an unsupported binary give different explanations. Dismissing either returns to Keep.txt in Current.zip.
- A14 and B21. Both recent paths were visible. Cancel retained them. Removing only the unavailable South path left the North entry, and opening that entry showed North.txt. Reopening the restored South path showed South.txt.
- A16. Another process held the South archive exclusively. The message included the Windows sharing violation. Choose file opened the owned native picker. Cancel left the original selection intact. Retry after releasing the handle opened the South archive.
- E11. After extracting Keep.txt, the driver canceled Clear log, then confirmed it. The control changed from enabled to disabled and the archive and extracted bytes were unchanged.

| Observation | Original Windows frames in order |
| --- | --- |
| [damaged](damaged.json) | [damaged-start](damaged-start.png) · [damaged-prompt](damaged-prompt.png) · [damaged-return](damaged-return.png) |
| [locked](locked.json) | [locked-start](locked-start.png) · [locked-recent](locked-recent.png) · [locked-prompt](locked-prompt.png) · [locked-return](locked-return.png) · [locked-picker](locked-picker.png) · [locked-restored](locked-restored.png) |
| [log](log.json) | [log-start](log-start.png) · [log-result](log-result.png) · [log-before](log-before.png) · [log-cancel](log-cancel.png) · [log-after-cancel](log-after-cancel.png) · [log-confirm](log-confirm.png) · [log-after-confirm](log-after-confirm.png) |
| [missing](missing.json) | [missing-start](missing-start.png) · [missing-recent](missing-recent.png) · [missing-prompt](missing-prompt.png) · [missing-return](missing-return.png) · [missing-removed](missing-removed.png) · [missing-north](missing-north.png) · [missing-restored](missing-restored.png) |
| [unsupported](unsupported.json) | [unsupported-start](unsupported-start.png) · [unsupported-prompt](unsupported-prompt.png) · [unsupported-return](unsupported-return.png) |

[SHA-256 of all frames and observations](SHA256SUMS)
