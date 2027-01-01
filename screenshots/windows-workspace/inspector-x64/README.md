# Checking the original window dimensions

[Run 53116017440](https://github.com/stokaro/arcforge/actions/runs/53116017440) · [desktop driver](https://github.com/stokaro/arcforge/blob/9630ad346e6afee4c04d306da41f6b5478c1177b/scripts/design_capture.ps1) · [archive inputs](https://github.com/stokaro/arcforge/blob/9630ad346e6afee4c04d306da41f6b5478c1177b/scripts/design_fixture.py) · [capture report](measurements.json) · [pixel counts](counts.json) · [file hashes](SHA256SUMS)

Windows Server 2025 Datacenter X64 26100.34034, Windows display scale 150%, light theme and default text size. Debug build with the native-capture feature from a clean checkout at [faad7dc](https://github.com/stokaro/arcforge/commit/faad7dcc95af510d8a84d1b97fcef8de3570d34c). The driver changes the display mode, sets the Windows scaling preference and adjusts the actual window with SetWindowPos until its DWM dimensions equal the example. Screenshots include native chrome. Every source PNG is unchanged.

The replay reached all five states and confirmed the input digest was unchanged after cancelling extraction.

| Design | Capture | Frame | Selected rows | Different RGBA pixels / total |
| --- | --- | --- | --- | ---: |
| [B01](https://github.com/stokaro/arcforge/blob/042881e01a3f8798afe4cbcb0feeee3a4fa744f4/docs/design/windows-workspace/flows/B01.png) | [Actual window](B01.png) | 1536 × 921 | none | 747,263 / 1,414,656 |
| [B02](https://github.com/stokaro/arcforge/blob/042881e01a3f8798afe4cbcb0feeee3a4fa744f4/docs/design/windows-workspace/flows/B02.png) | [Actual window](B02.png) | 1536 × 921 | Alpine lake.png | 425,176 / 1,414,656 |
| [H01](https://github.com/stokaro/arcforge/blob/042881e01a3f8798afe4cbcb0feeee3a4fa744f4/docs/design/windows-workspace/flows/H01.png) | [Actual window](H01.png) | 1536 × 921 | Alpine lake.png | 778,823 / 1,414,656 |
| [C05](https://github.com/stokaro/arcforge/blob/042881e01a3f8798afe4cbcb0feeee3a4fa744f4/docs/design/windows-workspace/flows/C05.png) | [Actual window](C05.png) | 1536 × 921 | Notes.txt | 532,761 / 1,414,656 |
| [D03](https://github.com/stokaro/arcforge/blob/042881e01a3f8798afe4cbcb0feeee3a4fa744f4/docs/design/windows-workspace/flows/D03.png) | [Actual window](D03.png) | 1536 × 936 | Alpine lake.png, Blue hour.png, First light.png | 770,262 / 1,437,696 |

The comparison decodes each reference and corresponding capture to RGBA and counts a pixel once if any channel differs. The measurements include the entire frame, artwork, file data, text rasterisation, system chrome and labels. There is no tolerance, resizing or masking. A nonzero count means these are different images. Region counts use the reference boundaries. The test ZIP contains 17 real entries under five folders and at the root. The PNG files come from the deterministic workspace fixture. Their images, compression ratios and sizes differ from the examples. The Shell provides file icons on this host. The values in the capture are what the application read from this archive.

The five Windows 7z tests passed after this replay. The job then failed in the separate Shell icon test when the call for an unassociated extension returned no bitmap. [Native test log](https://github.com/stokaro/arcforge/actions/runs/53116017440/job/164480338977).

## B02 detail

The heading spans x 1099–1264 in this build. B02 spans x 1099–1263. The close glyph is at x 1492–1503 against x 1492–1504. These are inclusive bounds of pixels with all three colour channels below 130 within the heading and close rectangles. The blue split action extends from (353, 86) to (593, 131) in both images, measuring pixels with red below 48, green below 155 and blue above 158 in the action. The light title, field and status samples at (727, 9), (700, 20) and (709, 897) matched #E8EBF6, #F9FBFD and #F5F7F9. The bottom edge of the command bar at (779, 143) was #E0E2E7 against #E1E3E9. The Windows caption controls remain centred on row 22 against row 37 in B02.
