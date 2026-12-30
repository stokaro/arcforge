# Checking the original window dimensions

[Run 52819700707](https://github.com/stokaro/arcforge/actions/runs/52819700707) · [desktop driver](https://github.com/stokaro/arcforge/blob/693ec1b4f9ca002b3e47d865adea1261e70c9636/scripts/design_capture.ps1) · [archive inputs](https://github.com/stokaro/arcforge/blob/693ec1b4f9ca002b3e47d865adea1261e70c9636/scripts/design_fixture.py) · [capture report](measurements.json) · [pixel counts](counts.json) · [file hashes](SHA256SUMS)

Windows Server 2025 Datacenter x64 26100.34034, Windows display scale 150%, light theme and default text size. Debug application built on the verification branch at [693ec1b](https://github.com/stokaro/arcforge/commit/693ec1b4f9ca002b3e47d865adea1261e70c9636). The driver changes the display mode, sets the Windows scaling preference and adjusts the actual window with SetWindowPos until its DWM dimensions equal the example. Screenshots include native chrome. Every source PNG is unchanged.

The run stopped at the C05 text check. [The last frame](failure.png) shows the original unwrapped display. The long sample exceeded the 256-line threshold and never entered the reading layout. This run did not reach extraction.

| Design | Capture | Frame | Selected rows | Different RGBA pixels / total |
| --- | --- | --- | --- | ---: |
| [B01](https://github.com/stokaro/arcforge/blob/042881e01a3f8798afe4cbcb0feeee3a4fa744f4/docs/design/windows-workspace/flows/B01.png) | [Actual window](B01.png) | 1536 × 921 | none | 917,060 / 1,414,656 |
| [B02](https://github.com/stokaro/arcforge/blob/042881e01a3f8798afe4cbcb0feeee3a4fa744f4/docs/design/windows-workspace/flows/B02.png) | [Actual window](B02.png) | 1536 × 921 | Alpine lake.png | 827,434 / 1,414,656 |
| [H01](https://github.com/stokaro/arcforge/blob/042881e01a3f8798afe4cbcb0feeee3a4fa744f4/docs/design/windows-workspace/flows/H01.png) | [Actual window](H01.png) | 1536 × 921 | Alpine lake.png | 951,856 / 1,414,656 |

The comparison decodes each reference and corresponding capture to RGBA and counts a pixel once if any channel differs. The measurements include the entire frame, artwork, file data, text rasterisation, system chrome and labels. There is no tolerance, resizing or masking. A nonzero count means these are different images. Region counts use the reference boundaries. The test ZIP contains 17 real entries under five folders and at the root. The PNG files come from the deterministic workspace fixture. Their images, compression ratios and sizes differ from the examples. The Shell provides file icons on this host. The values in the capture are what the application read from this archive.
