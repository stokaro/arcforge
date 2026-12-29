# Inspector at 200% zoom on Windows 11, emulated x64

[Job and target](https://github.com/stokaro/arcforge/actions/runs/52587212216/job/162719093238) · [driver and fixtures](https://github.com/stokaro/arcforge/blob/c99a1ad1ee7092f6d906a710c9cc59702d60fdfc/scripts/check_windows_zoom_supplement.ps1)

Windows 11 Enterprise 25H2 build 26200.10251, Windows 11 ARM64 hosted image, 1024 × 768. The registry product string still says Windows 10. The image and build identify Windows 11. x64 executable under emulation on ARM64. This is not a native x64 desktop. Full debug build 0.4.0-dev with native-capture at 96 DPI, revision c99a1ad with the same Rust sources and lockfile as 8b49ade.

Search Field notes.zip for .png and select Alpine lake.png. Apply ten Ctrl+= steps, go to View, Inspector tab, Info, then Hex and Preview. Back kept the filter and all four results. The selected row retained keyboard focus and the top of its bounding box was 409 px before and after. Expand followed by Escape returned to the same selection. Ctrl+0 while expanded restored the split. The archive digest was unchanged.

| Observation | Original Windows frames in order |
| --- | --- |
| [inspect](inspect.json) | [inspect-start](inspect-start.png) · [zoom-selected](zoom-selected.png) · [zoom-narrow](zoom-narrow.png) · [zoom-info](zoom-info.png) · [zoom-hex](zoom-hex.png) · [zoom-preview](zoom-preview.png) · [zoom-back](zoom-back.png) · [zoom-expand](zoom-expand.png) · [zoom-escape](zoom-escape.png) · [zoom-restored](zoom-restored.png) |

[SHA-256 of all frames and observations](SHA256SUMS)
