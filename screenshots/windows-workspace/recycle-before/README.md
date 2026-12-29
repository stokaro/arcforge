# H18 · Windows shell warning before the fix

[Run 52623947690](https://github.com/stokaro/arcforge/actions/runs/52623947690) · [test and source](https://github.com/stokaro/arcforge/blob/0d419a9155bd53108c755d2ba1ed17b252fd2802/scripts/check_windows_recycle_replay.ps1) · [observations](observations.json) · [SHA-256](SHA256SUMS)

Windows Server 2025 Datacenter x64 at 96 DPI, light appearance, 1920 × 1080 desktop. A standard debug build with native capture support used fresh portable settings. These are unmodified application window captures including the caption on a disposable interactive desktop. The test scripts and inputs are separate from the product build.

On an empty, file-backed 64 MiB FAT16 volume created for the test, a disposable ZIP with a 40 MiB stored payload was too large for the Recycle Bin. The shell's own permanent-delete confirmation had Yes focused. The observer only pressed Escape. It verified that the file's digest and the selected North.txt row were unchanged. This tests the oversized case, without changing the user’s Recycle Bin settings.

[original](original.png) · [command](command.png) · [system](system.png) · [decline](decline.png)
