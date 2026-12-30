# Checking the original window dimensions

[Run 52822264555](https://github.com/stokaro/arcforge/actions/runs/52822264555) · [desktop driver](https://github.com/stokaro/arcforge/blob/90e990ba49a66d6f1db02fbdbf13efac2d86ec2d/scripts/design_capture.ps1) · [archive inputs](https://github.com/stokaro/arcforge/blob/90e990ba49a66d6f1db02fbdbf13efac2d86ec2d/scripts/design_fixture.py) · [capture report](measurements.json) · [pixel counts](counts.json) · [file hashes](SHA256SUMS)

Windows Server 2025 Datacenter x64 26100.34034, Windows display scale 150%, light theme and default text size. Debug application built on the verification branch at [90e990b](https://github.com/stokaro/arcforge/commit/90e990ba49a66d6f1db02fbdbf13efac2d86ec2d). The driver changes the display mode, sets the Windows scaling preference and adjusts the actual window with SetWindowPos until its DWM dimensions equal the example. Screenshots include native chrome. Every source PNG is unchanged.

The replay reached all five states and confirmed the input digest was unchanged after cancelling extraction.

| Design | Capture | Frame | Selected rows | Different RGBA pixels / total |
| --- | --- | --- | --- | ---: |
| [B01](https://github.com/stokaro/arcforge/blob/042881e01a3f8798afe4cbcb0feeee3a4fa744f4/docs/design/windows-workspace/flows/B01.png) | [Actual window](B01.png) | 1536 × 921 | none | 778,827 / 1,414,656 |
| [B02](https://github.com/stokaro/arcforge/blob/042881e01a3f8798afe4cbcb0feeee3a4fa744f4/docs/design/windows-workspace/flows/B02.png) | [Actual window](B02.png) | 1536 × 921 | Alpine lake.png | 515,656 / 1,414,656 |
| [H01](https://github.com/stokaro/arcforge/blob/042881e01a3f8798afe4cbcb0feeee3a4fa744f4/docs/design/windows-workspace/flows/H01.png) | [Actual window](H01.png) | 1536 × 921 | Alpine lake.png | 823,451 / 1,414,656 |
| [C05](https://github.com/stokaro/arcforge/blob/042881e01a3f8798afe4cbcb0feeee3a4fa744f4/docs/design/windows-workspace/flows/C05.png) | [Actual window](C05.png) | 1536 × 921 | Notes.txt | 587,761 / 1,414,656 |
| [D03](https://github.com/stokaro/arcforge/blob/042881e01a3f8798afe4cbcb0feeee3a4fa744f4/docs/design/windows-workspace/flows/D03.png) | [Actual window](D03.png) | 1536 × 936 | Alpine lake.png, Blue hour.png, First light.png | 836,058 / 1,437,696 |

The comparison decodes each reference and corresponding capture to RGBA and counts a pixel once if any channel differs. The measurements include the entire frame, artwork, file data, text rasterisation, system chrome and labels. There is no tolerance, resizing or masking. A nonzero count means these are different images. Region counts use the reference boundaries. The test ZIP contains 17 real entries under five folders and at the root. The PNG files come from the deterministic workspace fixture. Their images, compression ratios and sizes differ from the examples. The Shell provides file icons on this host. The values in the capture are what the application read from this archive.
