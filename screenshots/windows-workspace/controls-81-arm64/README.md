# Frame controls on Windows 11 ARM64

[Application revision](https://github.com/stokaro/arcforge/commit/4619c60410b7717a4dfdb14373023061bee558f7) · [Interactive run](https://github.com/stokaro/arcforge/actions/runs/53218699076) · [Original B02](https://github.com/stokaro/arcforge/blob/042881e01a3f8798afe4cbcb0feeee3a4fa744f4/docs/design/windows-workspace/flows/B02.png) · [Hit tests and window bounds](measurement.json) · [Positions](positions.json)

Actual debug application with native-capture, opening Field notes.zip on build 26200.10251. This frame observer leaves the root visible for the button test. The idle frame is 1536 × 921 at 150%, light. The design and baseline use a selected image. All PNGs are original DWM captures. x and y are mean coordinates of pixels with each RGB channel below 130 within 19 pixels of each icon centre on rows 8–65. Hit tests cover the first 80 rows independently of the visible glyph.

| Button | B02 x, y | #1211 x, y | New x, y | Hit rows |
| --- | ---: | ---: | ---: | ---: |
| Minimize | 1356.5, 37 | 1359, 22 | 1356.5, 37 | 3–71 at x 1359 |
| Maximize | 1426, 37 | 1428, 22 | 1426, 37 | 3–71 at x 1428 |
| Close | 1498, 37 | 1499, 22 | 1498, 37 | 3–71 at x 1499 |

Dragging from Close to Minimize and releasing left the document active. The click at y 57 maximized it. The next click restored the previous frame. The restored image differs from the original in 0 pixels. The active hover and delayed hover are saved separately. A hover highlight is distinct from a visible Snap layout flyout. Win+Left produced a 800 × 1128 frame with left edge x 0 on a 1600 px desktop. The driver's width threshold returned true.

[Scale replay](replay.json) result **passed**. Win32 returned HTMINBUTTON, HTMAXBUTTON and HTCLOSE before both maximize and restore at 100%, 150%, 200%. [Customized toolbar and large type replay](routes.json) result **passed**.

## Caption masks and pointer input

For each glyph the mask includes all pixels with every RGB channel below 130 in a 39 × 58 rectangle starting at y 8. This compares the footprint independently from colour and edge coverage. Counts in the final column include all unequal RGB tuples at the dark design coordinates.

| Region centre x | Design pixels | App pixels | Mask XOR | RGB changes on design glyph |
| ---: | ---: | ---: | ---: | ---: |
| 1358 | 12 | 12 | 0 | 12 |
| 1427 | 56 | 56 | 0 | 56 |
| 1498 | 69 | 69 | 0 | 69 |

WM_GETTITLEBARINFOEX reported the Maximize state as HOTTRACKED (128), PRESSED (8) and clear on drag out. Releasing outside cancelled Maximize and Close. Minimize and restore also passed. The system returned HTTOP (12) for the sizing edge and HTCAPTION (2) for the drag region. The immediate and delayed hover captures differ at 0 pixels. This check does not confirm the Snap Layouts flyout.

## Second document

[Native document replay](documents.json). The secondary window responds to actual hover and press on Close. Returning outside before release restored the window. Closing the staged document opened Windows' owned confirmation, and cancelling kept the pending edit available.

Against the idle second window, hover changed 2,303 pixels, press changed 2,303 and cancellation changed 0. Press and hover differ by 2,286.

![00-second-idle](00-second-idle.png)

![00-second-hover](00-second-hover.png)

![00-second-press](00-second-press.png)

![00-second-cancel](00-second-cancel.png)

![01-first-document-staged](01-first-document-staged.png)

![03a-owned-close-question](03a-owned-close-question.png)

![03b-minimized-close-question](03b-minimized-close-question.png)

## Window states

![base-root](base-root.png)

![base-held](base-held.png)

![base-outside](base-outside.png)

![base-cancel](base-cancel.png)

![base-hover](base-hover.png)

![base-flyout](base-flyout.png)

![base-max](base-max.png)

![base-restore](base-restore.png)

![base-from-min](base-from-min.png)

![base-left](base-left.png)

![01-original-100-maximize](01-original-100-maximize.png)

![01-original-100-restore](01-original-100-restore.png)

![02-scaled-150-maximize](02-scaled-150-maximize.png)

![02-scaled-150-restore](02-scaled-150-restore.png)

![06-scaled-200-maximize](06-scaled-200-maximize.png)

![06-scaled-200-restore](06-scaled-200-restore.png)

## Display and native menu

The same Live display scale.zip document was kept open throughout the display changes. These original frames include the File popup at 100%, 150%, 125% and 200%, the narrow layout and the high-contrast fallback at 100%. Windows paints the standard shorter controls in contrast mode. This test finishes by renaming Guide.txt, undoing the edit and saving a new file.

![01-original-100](01-original-100.png)

![01-original-100-file-menu](01-original-100-file-menu.png)

![02-scaled-150](02-scaled-150.png)

![02-scaled-150-file-menu](02-scaled-150-file-menu.png)

![04-scaled-125](04-scaled-125.png)

![04-scaled-125-file-menu](04-scaled-125-file-menu.png)

![06-scaled-200](06-scaled-200.png)

![06-scaled-200-file-menu](06-scaled-200-file-menu.png)

![06-narrow](06-narrow.png)

![06-narrow-file-menu](06-narrow-file-menu.png)

![07-contrast](07-contrast.png)

![07-contrast-file-menu](07-contrast-file-menu.png)

## Save As after the display changes

The driver pasted the path with Ctrl+V after checking the exact owned Save ZIP As dialog. [Earlier foreground loss](https://github.com/stokaro/arcforge/actions/runs/53216781126) occurred while Windows Terminal was active. The initial rename was undone. A second rename was saved into a separate archive. An independent Python read verified the two archive hashes in replay.json and identical file contents. The original contains only Guide.txt and the copy contains only Notes.txt.

![08-pending](08-pending.png)

![09-undone](09-undone.png)

![10-save-as](10-save-as.png)

![11-saved](11-saved.png)
