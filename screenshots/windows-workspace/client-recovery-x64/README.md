# Failed replacements and Activity on Windows 11, emulated x64

[Job and target](https://github.com/stokaro/arcforge/actions/runs/52581828883/job/162700445816) · [driver and fixtures](https://github.com/stokaro/arcforge/blob/04eff7a74bb5e362064c906f044aa412717b5a93/scripts/check_windows_open_supplement.ps1)

Windows 11 Enterprise 25H2 build 26200.10251, Windows 11 ARM64 hosted image, 1024 × 768. The registry product string still says Windows 10. The image and build identify Windows 11. x64 executable under emulation on ARM64. This is not a native x64 desktop. Full debug build 0.4.0-dev with native-capture at 96 DPI, revision 04eff7a with the same Rust sources and lockfile as bb6cfe2.

Start with Current.zip and a verified Keep.txt selection. Try a missing recent path with an identically named alternative, an exclusively locked ZIP, a damaged ZIP and an unsupported binary. Check the original document after failed replacement, remove only the missing recent path, choose a file and recover. Extract Keep.txt, verify the bytes, open Activity and check both cancel and confirm when clearing history. All paths and settings are disposable. Each JSON includes the binary hash, desktop, input digest and native frame sizes.

| Observation | Original Windows frames in order |
| --- | --- |
| [damaged](damaged.json) | [damaged-start](damaged-start.png) · [damaged-prompt](damaged-prompt.png) · [damaged-return](damaged-return.png) |
| [locked](locked.json) | [locked-start](locked-start.png) · [locked-recent](locked-recent.png) · [locked-prompt](locked-prompt.png) · [locked-return](locked-return.png) · [locked-picker](locked-picker.png) · [locked-restored](locked-restored.png) |
| [log](log.json) | [log-start](log-start.png) · [log-result](log-result.png) · [log-before](log-before.png) · [log-cancel](log-cancel.png) · [log-after-cancel](log-after-cancel.png) · [log-confirm](log-confirm.png) · [log-after-confirm](log-after-confirm.png) |
| [missing](missing.json) | [missing-start](missing-start.png) · [missing-recent](missing-recent.png) · [missing-prompt](missing-prompt.png) · [missing-return](missing-return.png) · [missing-removed](missing-removed.png) · [missing-north](missing-north.png) · [missing-restored](missing-restored.png) |
| [unsupported](unsupported.json) | [unsupported-start](unsupported-start.png) · [unsupported-prompt](unsupported-prompt.png) · [unsupported-return](unsupported-return.png) |

[SHA-256 of all frames and observations](SHA256SUMS)
