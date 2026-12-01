# Desktop preview size and PDF scrolling

- [01 — 25 MiB ZIP entry with verified text](macos-27/01-at-25-mib.png)
- [02 — Oversized notice for an entry one byte over](macos-27/02-one-byte-over.png)
- [03 — Second PDF page with the preview scrollbar](macos-27/03-pdf-second-page.png)

These are original dark client frames from the ArcForge desktop window using
Glow on macOS 27.2.1 ARM64 at 2× and 1280 × 800 pt. AppKit chrome, Inspector
tabs, and the material under the transparent Inspector are outside the
framebuffer capture. The material region appears black in these PNGs.
The screenshots show the preview rendering and placement. Native toolbar
appearance, keyboard behavior in the separate window, and the composite
material are outside this evidence.

The relevant presentation source is `ce949ca18fe24db26559262d6de148d44cf56e2c`. The temporary
`--capture-type` runner chose the test rows and waited for their preview
data. For the third image the runner scrolled to the second row in the
PDF viewport and waited for the page texture. The two limit images were
recorded before the final PDF-only layout adjustment.

Generate the original fixture and build ArcForge from the repository root.

```sh
python3 screenshots/preview-limits/make-fixture.py /tmp/preview-scroll-demo.zip
cargo build --locked -p arcforge --features native-capture
```

Open the fixture with the Inspector visible. Select `At 25 MiB.txt` and
wait for CRC32 verification. Select `Over 25 MiB.txt` to see the file and
limit sizes in bytes. Select `PDF preview.pdf` and scroll over the page
until the green second page is visible. The test
`scrolling_the_pdf_viewport_reaches_the_second_page` injects trackpad
events and checks the second page's position and texture.

macOS passed `cargo xtask check`. The current Linux run was blocked by the
approval reviewer on source transfer to the remote Docker host. The
Windows desktop was unavailable. Linux and Windows captures are unverified.
