# Windows document controls on Windows 11 Enterprise ARM64

[Application revision](https://github.com/stokaro/arcforge/commit/c297ec209626e55b593fa25c401c080986568139) · [Desktop replay](https://github.com/stokaro/arcforge/actions/runs/53203280070) · [Window measurements](measurements.json) · [RGBA counts and hashes](differences.json) · [Baseline release](../portable-70-arm64/README.md)

Native arm64, build 26200.10251, 144 DPI at 150%, light theme, original DWM frames. Debug application built separately with native-capture. The release ZIP is a separate check. Driver result **passed**. Same Field notes.zip SHA-256 and same selections as the previous PR. The comparison includes all file content, DWM, Shell icons and text rendering. The first count includes every unequal RGBA tuple. The additional column counts pixels where at least one channel differs by more than two levels. The five 8-bit indexed references vary by one or two RGB levels even on the same plain sidebar.

| Design | #1211 | Current | Change | Over 2, before → after | Dimensions |
| --- | ---: | ---: | ---: | ---: | ---: |
| [B01](https://github.com/stokaro/arcforge/blob/042881e01a3f8798afe4cbcb0feeee3a4fa744f4/docs/design/windows-workspace/flows/B01.png) | [747,264](../portable-70-arm64/B01.png) | [733,588](B01.png) | -13,676 | 166,542 → 163,808 | 1536 × 921 |
| [B02](https://github.com/stokaro/arcforge/blob/042881e01a3f8798afe4cbcb0feeee3a4fa744f4/docs/design/windows-workspace/flows/B02.png) | [397,412](../portable-70-arm64/B02.png) | [356,896](B02.png) | -40,516 | 296,018 → 292,790 | 1536 × 921 |
| [C05](https://github.com/stokaro/arcforge/blob/042881e01a3f8798afe4cbcb0feeee3a4fa744f4/docs/design/windows-workspace/flows/C05.png) | [532,754](../portable-70-arm64/C05.png) | [509,535](C05.png) | -23,219 | 215,176 → 212,490 | 1536 × 921 |
| [H01](https://github.com/stokaro/arcforge/blob/042881e01a3f8798afe4cbcb0feeee3a4fa744f4/docs/design/windows-workspace/flows/H01.png) | [748,267](../portable-70-arm64/H01.png) | [739,287](H01.png) | -8,980 | 189,991 → 187,173 | 1536 × 921 |
| [D03](https://github.com/stokaro/arcforge/blob/042881e01a3f8798afe4cbcb0feeee3a4fa744f4/docs/design/windows-workspace/flows/D03.png) | [678,997](../portable-70-arm64/D03.png) | [670,211](D03.png) | -8,786 | 183,229 → 175,091 | 1536 × 936 |

## B02 by region

| Region | #1211 | Current | Change | Over 2, before → after |
| --- | ---: | ---: | ---: | ---: |
| Title | 78,791 | 50,583 | -28,208 | 14,921 → 14,313 |
| Strip | 20,592 | 20,106 | -486 | 18,561 → 18,088 |
| Sidebar | 36,534 | 26,676 | -9,858 | 24,995 → 24,859 |
| Columns | 7,340 | 5,793 | -1,547 | 5,723 → 4,165 |
| Entries | 77,319 | 77,280 | -39 | 63,915 → 63,865 |
| Inspector | 163,846 | 163,478 | -368 | 155,401 → 155,020 |
| Footer | 12,990 | 12,980 | -10 | 12,502 → 12,480 |

## B02 sampled RGB

Coordinates start at the upper left of the whole DWM frame. See differences.json for the visible glyph centres of the three native buttons. The illustration in this ZIP differs from the one embedded in the design.

| Region | x, y | Design | Before | Current |
| --- | ---: | --- | --- | --- |
| Focused row | 600, 324 | #E5F1FB | #E5F1FB | #E5F1FB |
| Command strip rule | 848, 143 | #E1E3E9 | #E1E3E9 | #E1E3E9 |
| Footer rule | 709, 872 | #E0E2E7 | #E0E2E7 | #E0E2E7 |
| Footer | 709, 897 | #F5F7F9 | #F5F7F9 | #F5F7F9 |
| Search edge | 764, 59 | #A3A5A7 | #A3A5A7 | #A3A5A7 |
| Search fill | 764, 32 | #F9FBFD | #F9FBFD | #F9FBFD |
| Title centre | 727, 9 | #E8EBF6 | #E8EBF6 | #E8EBF6 |
| Title left | 495, 9 | #E9EDF7 | #E8ECF7 | #E9EDF7 |
| Title right | 1242, 9 | #EDEBF7 | #ECEBF7 | #ECEDF7 |
| Extract | 581, 101 | #0066C1 | #0066C1 | #0066C1 |
| Recent archive | 246, 558 | #EBEDF1 | #EAEDF1 | #EBEDF1 |

![B01](B01.png)

![B02](B02.png)

![C05](C05.png)

![H01](H01.png)

![D03](D03.png)

![Full-screen](Full-screen.png)

![View-root](View-root.png)

![View-sort](View-sort.png)

![Restored](Restored.png)

![About-menu](About-menu.png)

![About](About.png)

![From-maximized](From-maximized.png)

![Back-to-maximized](Back-to-maximized.png)

![After-menu](After-menu.png)

![Search-filtered](Search-filtered.png)

![Search-fullscreen](Search-fullscreen.png)

![Search-returned](Search-returned.png)

![Search-about](Search-about.png)

![About-OK](About-OK.png)
