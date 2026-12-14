# Full-screen archive image browsing

The fixture contains red, blue, and green PNGs with a white position marker,
a text entry, and text named as a PNG. The first frame shows the red image
fitted in full screen. The second shows the green image after navigating past
the filtered-out blue entry and the intervening text row.

| Desktop | Fit | Next visible image | Capture |
| --- | --- | --- | --- |
| macOS 26.7.3 (25G342), ARM64 | [01](macos-26-arm64/01-fullscreen-fit.png) | [02](macos-26-arm64/02-next-visible-image.png) | AppKit window capture, 1024 × 768 pt and px at 1× |
| Windows Server 2025 24H2 (26100.33828), x64 | [01](windows-server-2025-x64/01-fullscreen-fit.png) | [02](windows-server-2025-x64/02-next-visible-image.png) | Isolated Win32 desktop, 1024 × 768 px, display scale unrecorded |
| Ubuntu 24.04, Openbox X11, x64 | [01](linux-openbox-x64/01-fullscreen-fit.png) | [02](linux-openbox-x64/02-next-visible-image.png) | Xvfb desktop at 1600 × 1000 px, display scale unrecorded |

These are unaltered light-appearance frames of the full-screen preview
client area. The source is `8e4af98916494d48ac21b965eecb7a94af5fed67`.
The run also passed on macOS 15 and Windows ARM64.
[Hosted replay and native artifacts](https://github.com/stokaro/arcforge/actions/runs/49274273552)

Generate the archive with
`python3 scripts/generate_image_browser_fixture.py /tmp/Image-Browser.zip`.
Open it, search for `a`, select `01 Gallery Red.png`, and use
**View > Browse Images in Full Screen**. Use **Zoom In**, **Fit**, and Right
Arrow. The green image should appear in the same window. Press Escape to
exit full screen, then Escape again to return focus to the selected archive
row. The replay also opens the text named as a PNG and checks the raw fallback.
[Fixture generator](../../scripts/generate_image_browser_fixture.py) ·
[Replay workflow](../../.github/workflows/probe-native-image-browser.yml)
