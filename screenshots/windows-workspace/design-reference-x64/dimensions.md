## B02 sampled geometry and colors

These checks use the decoded PNG files at 1536 × 921. Coordinates are physical pixels from the top left, inclusive. The color samples, glyph centroids and geometry describe individual locations. A match at a sample does not imply a matching region. The [full counts](counts.json) include everything.

| Measurement | Reference | Previous pass | This pass |
| --- | ---: | ---: | ---: |
| Caption fill at (750, 8) | #e8ebf6 | #ffffff | #e8ebf6 |
| Caption glyph centres, y (min, max, close) | 37, 37, 37 | 22, 22, 22 | 22, 22, 22 |
| Search fill at (700, 20) | #f9fbfd | #ffffff | #f9fbfd |
| Extract extent, x | 353–593 | 355–590 | 353–594 |
| Extract extent, y | 86–131 | 86–129 | 86–131 |
| Command fill at (315, 80) | #f5f7f9 | #f5f7f9 | #f5f7f9 |
| First divider at (277, 206) | #f0f2f4 | #e0e2e7 | #e0e2e7 |
| Sidebar fill at (46, 206) | #f3f6fa | #f3f6fa | #f3f6fa |
| Inspector fill at (1334, 206) | #fbfbfd | #fbfbfd | #fbfbfd |
| Image content, x | 1098–1511 | 1097–1509 | 1097–1509 |
| Image content, first y | 225 | 229 | 224 |
| Status edge, y at x = 743 | 872–872 | 872–873 | 872–872 |
| Status fill at (722, 891) | #f5f7f9 | #f5f7f9 | #f5f7f9 |

The previous pass is [run 52822264555](https://github.com/stokaro/arcforge/actions/runs/52822264555). The glyph y positions average the dark pixels where each channel is below 130 in a 40-pixel strip centered on each button, from y 8 through 64. The Extract extent includes the first and last blue pixels (R < 56, G < 160, B > 155) inside its area. The image extent measures the first 28 rows starting at y = 217 where the red and blue channels differ by more than 45. The status rule reports pixels with a channel below 235 within four pixels of the target y.
