# G02 — synchronize just Illustrations

[Desktop run](https://github.com/stokaro/arcforge/actions/runs/52583078174/job/162704800248) · [input driver and file bodies](https://github.com/stokaro/arcforge/blob/e29a24d10af5fec63f4a7a0607c7a7eafb24a837/scripts/check_windows_archive_supplement.ps1)

Windows Server 2025 Datacenter 24H2 build 26100.34034 x64, 1920 × 1080. Light, 96 DPI, debug 0.4.0-dev with native-capture, e29a24d with the same Rust sources and lockfile as bb6cfe2. Disposable settings, disk folder and ZIP. The selected folder was Illustrations. The disk folder was Records. The archive had Notes.txt outside that scope.

Reviewed one addition, one replacement and one removal. Staged the group. One Ctrl+Z cleared pending changes. Ctrl+Y restored them. Ctrl+Shift+S created Reviewed.zip and reopened it without a pending marker. The original ZIP retained its hash. A separate Python zipfile read on Windows and again on Linux matched the three names and every byte, including the untouched Notes.txt. Archive only.txt disappeared. The new and updated files both landed in Illustrations.

Reviewed.zip SHA-256 is `bdf03003274589ef254ec572864ab40bfc0415450f61f6521cf9505c34cde8c4`.

| Observation | Original Windows frames in order |
| --- | --- |
| [selection](selection.json) | [selection-start](selection-start.png) · [folder-selected](folder-selected.png) · [selection-menu](selection-menu.png) · [selection-picker](selection-picker.png) · [selection-review](selection-review.png) · [folder-staged](folder-staged.png) · [folder-undone](folder-undone.png) · [folder-redone](folder-redone.png) · [folder-reopened](folder-reopened.png) |

[SHA-256 of all frames and observations](SHA256SUMS)
