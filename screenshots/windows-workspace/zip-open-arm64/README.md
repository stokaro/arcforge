# Failed replacement and Activity from the release ZIP

[Packaged run](https://github.com/stokaro/arcforge/actions/runs/52576179918/job/162680850786) · [driver](https://github.com/stokaro/arcforge/blob/cd1e322223503d33096e9465136d533e62c9b12c/scripts/check_windows_open_supplement.ps1) · [same package and metadata](../zip64-arm64/README.md)

Windows 11 Enterprise 25H2 build 26200.10251, Windows 11 ARM64 hosted image, 1024 × 768. The registry product string still says Windows 10. The image and build identify Windows 11. Full release build 0.4.0-dev at 96 DPI, revision cd1e322, same Rust code as bb6cfe2.

Start with Current.zip and a verified Keep.txt selection. Try a missing recent path with an identically named alternative, an exclusively locked ZIP, a damaged ZIP and an unsupported binary. Check the original document after failed replacement, remove only the missing recent path, choose a file and recover. Extract Keep.txt, verify the bytes, open Activity and check both cancel and confirm when clearing history. All paths and settings are disposable. Each JSON includes the binary hash, desktop, input digest and native frame sizes.

| Observation | Original Windows frames in order |
| --- | --- |
| [damaged](damaged.json) | [damaged-start](damaged-start.png) · [damaged-prompt](damaged-prompt.png) · [damaged-return](damaged-return.png) |
| [locked](locked.json) | [locked-start](locked-start.png) · [locked-recent](locked-recent.png) · [locked-prompt](locked-prompt.png) · [locked-return](locked-return.png) · [locked-picker](locked-picker.png) · [locked-restored](locked-restored.png) |
| [log](log.json) | [log-start](log-start.png) · [log-result](log-result.png) · [log-before](log-before.png) · [log-cancel](log-cancel.png) · [log-after-cancel](log-after-cancel.png) · [log-confirm](log-confirm.png) · [log-after-confirm](log-after-confirm.png) |
| [missing](missing.json) | [missing-start](missing-start.png) · [missing-recent](missing-recent.png) · [missing-prompt](missing-prompt.png) · [missing-return](missing-return.png) · [missing-removed](missing-removed.png) · [missing-north](missing-north.png) · [missing-restored](missing-restored.png) |
| [unsupported](unsupported.json) | [unsupported-start](unsupported-start.png) · [unsupported-prompt](unsupported-prompt.png) · [unsupported-return](unsupported-return.png) |

[SHA-256 of all frames and observations](SHA256SUMS)
