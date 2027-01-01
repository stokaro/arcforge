# Focused entry and command strip on Windows 11 Enterprise ARM64

[Application revision](https://github.com/stokaro/arcforge/commit/ad583b8a78bf6143a186f933117dba4bf4035cb2) · [Desktop replay](https://github.com/stokaro/arcforge/actions/runs/53190140149) · [Window measurements](measurements.json) · [RGBA counts and hashes](differences.json) · [Baseline release](../portable-62-arm64/README.md)

Native arm64, build 26200.10251, 144 DPI at 150%, light theme, original DWM frames. This run used the full release ZIP from [PR CI](https://github.com/stokaro/arcforge/actions/runs/53180676270) without capture features, the Mesa test driver and Field notes.zip. The separate observer checked the same input hash and selection as the merged release. The images here are unmodified. The comparison counts every unequal RGBA tuple, including illustration, file data, type rendering, system icons and the frame.

| Design | Before | Current | Change | Dimensions |
| --- | ---: | ---: | ---: | ---: |
| [B01](https://github.com/stokaro/arcforge/blob/042881e01a3f8798afe4cbcb0feeee3a4fa744f4/docs/design/windows-workspace/flows/B01.png) | [747,264](../portable-62-arm64/B01.png) | [747,264](B01.png) | +0 | 1536 × 921 |
| [B02](https://github.com/stokaro/arcforge/blob/042881e01a3f8798afe4cbcb0feeee3a4fa744f4/docs/design/windows-workspace/flows/B02.png) | [424,089](../portable-62-arm64/B02.png) | [397,412](B02.png) | -26,677 | 1536 × 921 |
| [C05](https://github.com/stokaro/arcforge/blob/042881e01a3f8798afe4cbcb0feeee3a4fa744f4/docs/design/windows-workspace/flows/C05.png) | [532,755](../portable-62-arm64/C05.png) | [532,754](C05.png) | -1 | 1536 × 921 |
| [H01](https://github.com/stokaro/arcforge/blob/042881e01a3f8798afe4cbcb0feeee3a4fa744f4/docs/design/windows-workspace/flows/H01.png) | [778,823](../portable-62-arm64/H01.png) | [748,267](H01.png) | -30,556 | 1536 × 921 |
| [D03](https://github.com/stokaro/arcforge/blob/042881e01a3f8798afe4cbcb0feeee3a4fa744f4/docs/design/windows-workspace/flows/D03.png) | [767,652](../portable-62-arm64/D03.png) | [678,997](D03.png) | -88,655 | 1536 × 936 |

The [package SHA-256](package.json) came from the downloaded archive after verifying the digest and source revision. The View popup showed Folders first under Sort by and kept F11 at the root. The application returned from F11, from View while maximized, and from its owned About dialog. In a separate round trip, Ctrl+F and notes produced one Notes.txt row. That same row and the focused query survived F11 twice and accepting the About dialog with Enter.

## B02 sampled RGB

Coordinates start at the upper left of the whole DWM frame. The first two samples measure the active row and the single physical pixel below the toolbar. Changing the command rule leaves the footer divider alone.

| Region | x, y | Design | Before | Current |
| --- | ---: | --- | --- | --- |
| Focused row | 600, 324 | #E5F1FB | #E4F1FC | #E5F1FB |
| Command strip rule | 848, 143 | #E1E3E9 | #E0E2E7 | #E1E3E9 |
| Footer rule | 709, 872 | #E0E2E7 | #E0E2E7 | #E0E2E7 |
| Footer | 709, 897 | #F5F7F9 | #F5F7F9 | #F5F7F9 |
| Search edge | 764, 59 | #A3A5A7 | #A3A5A7 | #A3A5A7 |
| Search fill | 764, 32 | #F9FBFD | #F9FBFD | #F9FBFD |
| Title | 727, 9 | #E8EBF6 | #E8EBF6 | #E8EBF6 |
| Extract | 581, 101 | #0066C1 | #0066C1 | #0066C1 |

The samples establish the colors at these points. They do not establish a pixel-perfect match. The application still uses system caption controls, Shell icons and real archive data. The capture and the design have different thumbnail artwork.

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
