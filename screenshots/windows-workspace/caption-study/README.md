# System button placement on the Windows 11 desktop

[Win32 run](https://github.com/stokaro/arcforge/actions/runs/52857943109) · [SDK research run](https://github.com/stokaro/arcforge/actions/runs/52858512907) · [Win32 frames and targets](cap43.json) · [SDK hit tests](tall44.json) · [PNG digests](SHA256SUMS)

These are diagnostic builds on Windows 11 ARM64 26200.10251, 150%, light, same Field notes ZIP. The normal PR executable uses Win32. The separate SDK trial uses the existing research configuration, Windows App SDK 2.7.2 and [AppWindowTitleBar.PreferredHeightOption](https://learn.microsoft.com/windows/apps/develop/title-bar) with a light button background. It does not initialize a XAML host. The shipping build and installers have no such dependency. The SDK comparison is excluded from product acceptance.

| 1536 × 921 frame | Height of glyph centres in px | Maximize hit rows at x 1428 |
| --- | ---: | --- |
| [B02](https://github.com/stokaro/arcforge/blob/042881e01a3f8798afe4cbcb0feeee3a4fa744f4/docs/design/windows-workspace/flows/B02.png) | 37 | Reference |
| [Win32](base-idle.png) | 22 | 1–44 |
| [Tall trial](tall-idle.png) | 35 | 5–71 |

The hit rows come from 80 WM_NCHITTEST messages down each column through a visible glyph. The centred glyph measurements are the mean y for pixels with each RGB channel below 130 within 19 px of each button centre, rows 8–65. Expanding DWM glass alone did not lower the glyphs. Insetting the client disrupted rendering and hit tests. [Glass](glass-idle.png) · [Rejected 15 px inset](inset15-idle.png).

The [Win32 driver](https://github.com/stokaro/arcforge/blob/0d753ce04f04f673f0053730e54e0b936a712441/scripts/caption_layout.ps1) found a [maximized window](base-max.png) where the centre of Restore reported HTCLIENT. A physical click left the window maximized. Two DWM variants reproduced the failure. Win+Down [restored the frame](extra-keyrestore.png) and Win+Left [tiled it](extra-left.png) in the extended-glass variant. The run failed. A terminal also interrupted the control replay.

Both orders of attaching the [SDK trial](https://github.com/stokaro/arcforge/blob/1a548ac4cbb1be98bf9e7ca146e02642f340226e/scripts/measure_official_tall.py) passed maximize, restore and Win+Left. The later Win32 control lost focus, so the overall SDK workflow failed. The tall title bar provided hit targets at y 0–71 on the maximized window. Hover changed the area at x 1390–1461 and y 2–71. The delayed hover frame shows no Snap Layouts popup on this hosted desktop. The restored image matches the idle PNG byte for byte.

[Resting](tall-idle.png) · [Hover](tall-hover.png) · [Delayed hover](tall-flyout.png) · [Maximize](tall-max.png) · [Restore](tall-restore.png) · [Win+Left](tall-left.png)
