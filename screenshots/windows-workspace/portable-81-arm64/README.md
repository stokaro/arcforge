# Windows document controls on Windows 11 Enterprise ARM64

[Application revision](https://github.com/stokaro/arcforge/commit/06ab8dcb4f3886b6e086b2872eb3156d0af6d3ba) · [Desktop replay](https://github.com/stokaro/arcforge/actions/runs/53221956492) · [Window measurements](measurements.json) · [RGBA counts and hashes](differences.json) · [Baseline release](../portable-70-arm64/README.md)

Native arm64, build 26200.10251, 144 DPI at 150%, light theme, original DWM frames. Release ZIP from [PR CI](https://github.com/stokaro/arcforge/actions/runs/53211837987), [package SHA-256](package.json), no capture features. Driver result **passed**. Same Field notes.zip SHA-256 and same selections as the previous PR. The comparison includes all file content, DWM, Shell icons and text rendering. The first count includes every unequal RGBA tuple. The additional column counts pixels where at least one channel differs by more than two levels. The five 8-bit indexed references vary by one or two RGB levels even on the same plain sidebar.

| Design | #1211 | Current | Change | Over 2, before → after | Dimensions |
| --- | ---: | ---: | ---: | ---: | ---: |
| [B01](https://github.com/stokaro/arcforge/blob/042881e01a3f8798afe4cbcb0feeee3a4fa744f4/docs/design/windows-workspace/flows/B01.png) | [747,264](../portable-70-arm64/B01.png) | [737,653](B01.png) | -9,611 | 166,542 → 163,879 | 1536 × 921 |
| [B02](https://github.com/stokaro/arcforge/blob/042881e01a3f8798afe4cbcb0feeee3a4fa744f4/docs/design/windows-workspace/flows/B02.png) | [397,412](../portable-70-arm64/B02.png) | [342,598](B02.png) | -54,814 | 296,018 → 292,608 | 1536 × 921 |
| [C05](https://github.com/stokaro/arcforge/blob/042881e01a3f8798afe4cbcb0feeee3a4fa744f4/docs/design/windows-workspace/flows/C05.png) | [532,754](../portable-70-arm64/C05.png) | [497,056](C05.png) | -35,698 | 215,176 → 212,056 | 1536 × 921 |
| [H01](https://github.com/stokaro/arcforge/blob/042881e01a3f8798afe4cbcb0feeee3a4fa744f4/docs/design/windows-workspace/flows/H01.png) | [748,267](../portable-70-arm64/H01.png) | [726,701](H01.png) | -21,566 | 189,991 → 186,914 | 1536 × 921 |
| [D03](https://github.com/stokaro/arcforge/blob/042881e01a3f8798afe4cbcb0feeee3a4fa744f4/docs/design/windows-workspace/flows/D03.png) | [678,997](../portable-70-arm64/D03.png) | [670,980](D03.png) | -8,017 | 183,229 → 174,793 | 1536 × 936 |

## B02 by region

| Region | #1211 | Current | Change | Over 2, before → after |
| --- | ---: | ---: | ---: | ---: |
| Title | 78,791 | 36,298 | -42,493 | 14,921 → 14,134 |
| Strip | 20,592 | 20,067 | -525 | 18,561 → 18,056 |
| Sidebar | 36,534 | 26,676 | -9,858 | 24,995 → 24,859 |
| Columns | 7,340 | 5,793 | -1,547 | 5,723 → 4,165 |
| Entries | 77,319 | 77,306 | -13 | 63,915 → 63,894 |
| Inspector | 163,846 | 163,478 | -368 | 155,401 → 155,020 |
| Footer | 12,990 | 12,980 | -10 | 12,502 → 12,480 |

## B02 sampled RGB

Coordinates start at the upper left of the whole DWM frame. See differences.json for the visible glyph centres of the three caption glyphs. The illustration in this ZIP differs from the one embedded in the design.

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
| Title right | 1242, 9 | #EDEBF7 | #ECEBF7 | #ECECF7 |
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

## B02 caption and preview

The three glyph masks match the reference at 150% using [the same threshold as the button replay](../controls-81-arm64/README.md). Their RGB values still differ. The image rectangle from x 1098 through 1511 and y 225 through 535 accounts for 128,747 unequal pixels, including content and corner pixels. All are included in the counts above.

## Return to search from native menus

The root and all menu frames below come from the same package replay. Alt and F10 opened the File menu from a typed search, followed by Edit, View and Left. Escape restored keyboard focus and the query. Typing one extra letter produced no rows and disabled Extract results. Deleting it restored Notes.txt and re-enabled extraction. See measurements.json for the native popup labels, keyboard focus and results.

![root](root.png)

![Alt-start](Alt-start.png)

![Alt-File](Alt-File.png)

![Alt-Edit](Alt-Edit.png)

![Alt-View](Alt-View.png)

![Alt-Left](Alt-Left.png)

![Alt-escape](Alt-escape.png)

![Alt-empty](Alt-empty.png)

![Alt-returned](Alt-returned.png)

![F10-start](F10-start.png)

![F10-File](F10-File.png)

![F10-Edit](F10-Edit.png)

![F10-View](F10-View.png)

![F10-Left](F10-Left.png)

![F10-escape](F10-escape.png)

![F10-empty](F10-empty.png)

![F10-returned](F10-returned.png)
