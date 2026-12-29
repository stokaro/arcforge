# I10 before the narrow Inspector change

[Original job](https://github.com/stokaro/arcforge/actions/runs/52583763133/job/162707171724) · [reproduction](https://github.com/stokaro/arcforge/blob/dd9f08efce20b68950a1a93e74830f03893aebcc/scripts/check_windows_zoom_supplement.ps1)

Windows Server 2025 Datacenter 24H2 build 26100.34034 x64, 1920 × 1080. Light, 96 DPI, debug 0.4.0-dev with native-capture, dd9f08e with the same Rust sources as bb6cfe2. Field notes.zip from the Windows fixture generator. Search for .png, select Alpine lake.png, apply ten Ctrl+= steps to reach 200% UI zoom in a 900-point client area, then Alt+V, Inspector tab, Info.

The app kept the list and the narrow Inspector side by side. The two-line tabs and narrow metadata values are visible in zoom-info.png. The existing list navigation has its own Back control, so the observer checks for the list itself as well. It failed because Archive contents was still exposed. The local Rust regression also failed because there was no Back button in a dedicated view.

| Observation | Original Windows frames in order |
| --- | --- |
| [inspect](inspect.json) | [inspect-start](inspect-start.png) · [zoom-selected](zoom-selected.png) · [zoom-narrow](zoom-narrow.png) · [zoom-info](zoom-info.png) · [inspect-failed](inspect-failed.png) |

[SHA-256 of all frames and observations](SHA256SUMS)
