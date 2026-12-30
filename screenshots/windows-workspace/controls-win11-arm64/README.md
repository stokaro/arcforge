# Windows 11 desktop comparison

[Run 52835346137](https://github.com/stokaro/arcforge/actions/runs/52835346137) · [Driver for the installed applications](https://github.com/stokaro/arcforge/blob/8069742270a7b9a738765165e8a509e0c1a4fbe0/scripts/compare_windows_controls.ps1) · [ArcForge replay](https://github.com/stokaro/arcforge/blob/8069742270a7b9a738765165e8a509e0c1a4fbe0/scripts/design_capture.ps1) · [UI Automation data](applications.json) · [Frame sizes and hit tests](measurements.json) · [Pixel samples](samples.json) · [SHA-256](SHA256SUMS)

These are original PNGs of separate windows captured on the same hosted Windows 11 ARM64 desktop, build 26200.10251. Each compared window has a DWM frame of 1536 × 921 physical pixels at 144 DPI. ArcForge uses a debug build at [8069742](https://github.com/stokaro/arcforge/commit/8069742270a7b9a738765165e8a509e0c1a4fbe0). No resampling, overlay or cropping is applied to the saved captures. The reference comes from the preserved design branch.

| Frame | Version or commit | Minimize, maximize and close centres in px | (727, 9) | (709, 897) |
| --- | --- | --- | --- | --- |
| [Design](https://github.com/stokaro/arcforge/blob/042881e01a3f8798afe4cbcb0feeee3a4fa744f4/docs/design/windows-workspace/flows/B02.png) | 042881e | (1356.5, 37) · (1426, 37) · (1498, 37) | #e8ebf6 | #f5f7f9 |
| [B02](B02.png) | 8069742 | (1359, 22) · (1428, 22) · (1499, 22) | #e8ebf6 | #f5f7f9 |
| [Paint](Paint.png) | 11.2609.441.0 | (1359, 22) · (1428, 22) · (1499, 22) | #f3f3f3 | #f3f3f3 |
| [Notepad](Notepad.png) | 11.2609.11.0 | (1359, 22) · (1428, 22) · (1499, 22) | #e8e8e8 | #f8f8f8 |
| [Explorer](Explorer.png) | 10.0.26100.10068 | (1359, 22) · (1428, 22) · (1499, 22) | #e8e8e8 | #ffffff |
| [Settings](Settings.png) | 10.0.26100.9818 | (1360, 24) · (1429, 24) · (1498, 24) | #f3f3f3 | #fbfbfb |
| [Colors](Colors.png) | 10.0.26100.9818 | (1360, 24) · (1429, 24) · (1498, 24) | #f3f3f3 | #fbfbfb |

The centres are the mean coordinates of pixels with red, green and blue all below 130 in rows 8–44 and horizontal ranges 1337–1377, 1407–1447 and 1479–1518, inclusive. Sampling stops before the next row of Paint controls. The app hit tests independently returned HTMINBUTTON, HTMAXBUTTON and HTCLOSE. Color samples describe two points only. Windows composition, theme and the wallpaper can change them.

[No selection](B01.png) · [Selected image](B02.png) · [Reading](C05.png)

The system terminal took foreground focus during the later keyboard replay. The driver stopped before sending a keystroke to a different process. This run failed overall. Only completed frames before that point are included. [Earlier completed five-frame replay](https://github.com/stokaro/arcforge/actions/runs/52832026115).

## What the controls show

- Settings shows the 150% display setting and a 1920 × 1080 desktop. Its Colors page documents the light theme, manual accent and enabled transparency. Settings exposes a 774 × 49 px search at (381, 13). Its centre is near y 37, with the caption symbols at y 24. Its magnifier is on the left. ArcForge uses B02's shorter search with a magnifier on the right, a smaller corner radius and a darker bottom rule.
- The difference between the title content and the Windows glyphs depends on the application. In B02 the search and glyphs are centred at the same height. On this desktop, ArcForge's glyphs are 15 px above that reference and 2 px above the Settings glyphs. Windows still handles them.
- Paint's title, document icon and system buttons share one horizontal line. Save and Undo each expose a 48 × 48 px target. In ArcForge the title and search sit in a taller band. Paint separates status groups vertically. ArcForge follows the B02 breadcrumb and selection layout.
- Notepad reserves a taller area for its tabs. Its first tab spans y 14–61 and its menu row spans y 62–109. ArcForge keeps the inspector tabs local to a document.
- Explorer's search box is 344 × 49 px. Its command hit targets are 67 px tall. The visible Documents, Maps and Photos rows start 43 px apart. These are UI Automation bounding rectangles. The painted fill of a button can be smaller than its target.
- The ArcForge selection marker and outline, breadcrumbs, document preview and compressed size are specific to the archive workflow. The reference B02 determines their layout. The selected file's image, size and Shell icon depend on the input ZIP and installed applications.
- [WinUI Gallery](https://github.com/microsoft/WinUI-Gallery/blob/v3.1.0/.github/assets/Screenshot-light.png) illustrates the alignment of the search and system controls inside a tall title bar. That linked Microsoft screenshot uses a separate display and is excluded from the pixel measurements.
