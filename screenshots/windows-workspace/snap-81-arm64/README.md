# Snap Layouts in ArcForge and Windows Notepad

[Desktop replay](https://github.com/stokaro/arcforge/actions/runs/53216006975) · [Frame and hit records](measurement.json) · [Button actions](../controls-81-arm64/README.md)

Actual application windows on a disposable Windows 11 Enterprise ARM64 desktop at 144 DPI. ArcForge 4619c604 with native capture opened Field notes.zip. Notepad opened an untitled document. The application rectangles measure 1536 × 921. These are native desktop captures limited to each application frame. Part of the Windows flyout extends beyond the right edge.

Earlier SetCursorPos tests established the highlight. This observer also sends absolute mouse movement through SendInput with eight steps ending 110 px from the right edge. Each pass moves away first. The first frame is captured after the initial movement and the second after another 2.6 seconds. No key was sent during the hover. The Win+Z replay is separate.

| Window | y in frame | WM_NCHITTEST | Changed pixels | Original frames |
| --- | ---: | ---: | ---: | --- |
| ArcForge | 22 | 9 | 118,892 | [Early](ArcForge-22-10.png) · [Delayed](ArcForge-22-2600.png) |
| ArcForge | 37 | 9 | 118,892 | [Early](ArcForge-37-10.png) · [Delayed](ArcForge-37-2600.png) |
| ArcForge | 57 | 9 | 0 | [Early](ArcForge-57-10.png) · [Delayed](ArcForge-57-2600.png) |
| Notepad | 22 | 9 | 118,157 | [Early](Notepad-22-10.png) · [Delayed](Notepad-22-2600.png) |
| Notepad | 37 | 9 | 118,157 | [Early](Notepad-37-10.png) · [Delayed](Notepad-37-2600.png) |

The Windows flyout is visible at y 22 and 37 in both applications, including the centre of ArcForge's Maximize glyph. Its upper edge starts at y 45. At y 57 in ArcForge the system still receives HTMAXBUTTON and clicks maximize and restore. The delayed screenshot shows no flyout at that lower position. The Win+Z frame includes keyboard numbers on the same layouts.

![ArcForge mouse on Maximize](ArcForge-37-2600.png)

![Notepad mouse at the same height](Notepad-37-2600.png)

![Win+Z inside ArcForge](keyboard-layouts.png)
