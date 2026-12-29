# E12 · Gzip extraction without a known unpacked length

[Run 52623266579](https://github.com/stokaro/arcforge/actions/runs/52623266579) · [test and source](https://github.com/stokaro/arcforge/blob/18dd1c40535e682c6c5794c2fdcbe0bf46a2ebf1/scripts/check_windows_stream_replay.ps1) · [observations](observations.json) · [SHA-256](SHA256SUMS)

Windows Server 2025 Datacenter x64 at 96 DPI, light appearance, 1920 × 1080 desktop. A standard debug build with native capture support used fresh portable settings. These are unmodified application window captures including the caption on a disposable interactive desktop. The test scripts and inputs are separate from the product build.

The driver generated 12,288 blocks of the same deterministic 24 KiB sequence. The unknown size in Info remained unknown during extraction. The Windows progress panel reported bytes written, showed the indeterminate indicator and offered Continue in background and Cancel extraction. No percentage or remaining time appeared. UI Automation sampled before each screenshot, so the byte count in a frame can be newer. The test let extraction finish. All 301,989,888 output bytes matched the original SHA-256, with the same digest for the compressed input before and after the operation.

[input](input.png) · [plan](plan.png) · [progress-1](progress-1.png) · [progress-2](progress-2.png) · [progress-3](progress-3.png) · [result](result.png)
