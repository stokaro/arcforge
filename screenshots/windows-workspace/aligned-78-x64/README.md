# Frame controls on Server 2025 x64

[Application revision](https://github.com/stokaro/arcforge/commit/711c85ace45a47e0b8fafabaca1e298542a9513f) · [Interactive run](https://github.com/stokaro/arcforge/actions/runs/53206080151) · [Original B02](https://github.com/stokaro/arcforge/blob/042881e01a3f8798afe4cbcb0feeee3a4fa744f4/docs/design/windows-workspace/flows/B02.png) · [Hit tests and window bounds](measurement.json) · [Positions](positions.json)

Actual debug application with native-capture, opening Field notes.zip on build 26100.34034. This frame observer leaves the root visible for the button test. The idle frame is 1536 × 921 at 150%, light. The design and baseline use a selected image. All PNGs are original DWM captures. x and y are mean coordinates of pixels with each RGB channel below 130 within 19 pixels of each icon centre on rows 8–65. Hit tests cover the first 80 rows independently of the visible glyph.

| Button | B02 x, y | #1211 x, y | New x, y | Hit rows |
| --- | ---: | ---: | ---: | ---: |
| Minimize | 1356.5, 37 | 1359, 22 | 1350, 37.5 | 3–71 at x 1359 |
| Maximize | 1426, 37 | 1428, 22 | 1424, 37 | 3–71 at x 1428 |
| Close | 1498, 37 | 1499, 22 | 1497, 37 | 3–71 at x 1499 |

Dragging from Close to Minimize and releasing left the document active. The click at y 57 maximized it. The next click restored the previous frame. The restored image differs from the original in 0 pixels. The active hover and delayed hover are saved separately. A hover highlight is distinct from a visible Snap layout flyout. Win+Left produced a 1354 × 1128 frame with left edge x 0 on a 1600 px desktop. The driver's width threshold returned false.

[Scale replay](replay.json) result **passed**. Win32 returned HTMINBUTTON, HTMAXBUTTON and HTCLOSE before both maximize and restore at 100%, 150%, 200%. [Customized toolbar and large type replay](routes.json) result **passed**.

![base-root](base-root.png)

![base-cancel](base-cancel.png)

![base-hover](base-hover.png)

![base-flyout](base-flyout.png)

![base-max](base-max.png)

![base-restore](base-restore.png)

![base-left](base-left.png)

![01-original-100-maximize](01-original-100-maximize.png)

![01-original-100-restore](01-original-100-restore.png)

![02-scaled-150-maximize](02-scaled-150-maximize.png)

![02-scaled-150-restore](02-scaled-150-restore.png)

![06-scaled-200-maximize](06-scaled-200-maximize.png)

![06-scaled-200-restore](06-scaled-200-restore.png)
