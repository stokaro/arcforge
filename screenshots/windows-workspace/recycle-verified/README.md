# H18 · Enter preserves the original and a smaller archive reaches the bin

[Run 52630684284](https://github.com/stokaro/arcforge/actions/runs/52630684284) · [test and source](https://github.com/stokaro/arcforge/blob/911e8a277a36a0b4ba6d75ffdaaf027ca10f815b/scripts/check_windows_recycle_replay.ps1) · [observations](observations.json) · [SHA-256](SHA256SUMS)

Windows Server 2025 Datacenter x64 at 96 DPI, light appearance, 1920 × 1080 desktop. A standard debug build with native capture support used fresh portable settings. These are unmodified application window captures including the caption on a disposable interactive desktop. The test scripts and inputs are separate from the product build.

On a new file-backed FAT disk the operating system refused to recycle the 40 MiB test ZIP. UI Automation identified No as the initially focused button on the permanent deletion warning. The replay confirmed that choice with Enter, then checked the same SHA-256 and selected North.txt row. A second, smaller ZIP on the same volume went to the Recycle Bin. The archive closed, the original path was absent and the physical file reported by the shell in the bin matched the smaller ZIP by SHA-256. The oversized ZIP still had the original digest. Compare the [original default](../recycle-before/system.png).

[original](original.png) · [command](command.png) · [system](system.png) · [decline](decline.png) · [small](small.png) · [recycle](recycle.png) · [closed](closed.png)
