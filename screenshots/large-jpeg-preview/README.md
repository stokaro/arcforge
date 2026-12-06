# Large JPEG previews

The old preview path rejected a synthetic 8000 × 6000 JPEG below 4 MiB at
the 24-megapixel source limit. The reduced decoder now selects and budgets
the thumbnail before decoding. The reported original file was unavailable,
so these replays use synthetic JPEGs with the same class of source and entry
sizes.

## Plasma Wayland

The [native replay](https://github.com/stokaro/arcforge/actions/runs/47652737373)
used the clean debug candidate
[`1bb11c84`](https://github.com/stokaro/arcforge/commit/1bb11c841641fdbb18bc52eb491a3db21ec3700f).
The [build record](plasma-x64/application-build.json) identifies the x64
binary built with `cargo build --locked -p arcforge --target x86_64-unknown-linux-gnu`
on the pinned Rust toolchain. The composed 1600 × 1000 PNGs include the
KWin title bar and Plasma panel. The client was 900 × 660 at 1× in Breeze
Light on Debian 13.8 with KWin and Plasma 6.3.6.
See the [package versions](plasma-x64/versions.txt).

| Entry | Source size | Stored bytes | Original native frame |
| --- | ---: | ---: | --- |
| Baseline JPEG | 8000 × 6000 | 816,924 | [Magenta image](plasma-x64/01-baseline.png) |
| Progressive JPEG | 8000 × 6000 | 344,372 | [Green image](plasma-x64/02-progressive.png) |

The [driver](https://github.com/stokaro/arcforge/blob/7090f5ded3b6997a22723f301362c1ce43a172a1/scripts/probe_large_jpeg_wayland.py)
generates the archive through Pillow and zipfile. It clicks each row using
Wayland pointer input. Its readiness checks require exact selection, CRC32
verification, and matching picture pixels inside Inspector. The preview
appears above the file properties, with the metadata section collapsed.
The Compressed row's longer value is truncated in this compact workspace.
The [replay report](plasma-x64/replay.json) records the focused window,
matching pixel counts, and that the archive stayed byte-identical.

## macOS 26 ARM64

The [native replay](https://github.com/stokaro/arcforge/actions/runs/47653758395)
built the same product commit for Apple Silicon with
`cargo build --locked -p arcforge --target aarch64-apple-darwin`.
The [original window frame](macos-arm64/01-large-jpeg.png) shows the
8000 × 6000, 848,723-byte JPEG in Inspector. The debug application ran on
macOS 26.7.2 at 1× with a 1280 × 800 point window in light appearance. See
the [build record](macos-arm64/build.json), [display](macos-arm64/display.json),
and [replay report](macos-arm64/replay.json).

The [Quartz driver](https://github.com/stokaro/arcforge/blob/77a52cc84b011093bf1cc84ba524eafdb757aee2/scripts/probe_macos_large_jpeg.swift)
uses Accessibility to locate the archive row and Quartz to click it.
It verifies the original color in the rendered Inspector, keeps the window
focused, and reads the ZIP again to check that it stayed byte-identical.
The Windows/macOS fixture contains the synthetic baseline gradient used in
the standalone memory probe. ImageMagick generated it at quality 83 with
2 × 2 chroma sampling. The target in this scene is the built-in Inspector.

## Windows Server 2025 x64

The [native replay](https://github.com/stokaro/arcforge/actions/runs/47654459778)
built `1bb11c84` with
`cargo build --locked --release -p arcforge --target x86_64-pc-windows-msvc`.
The [original window frame](windows-x64/01-large-jpeg.png) shows the
8000 × 6000, 848,723-byte JPEG in Inspector. The 900 × 620 client ran at 96 DPI in light appearance on build 26100. The
composed 902 × 621 PNG includes the caption, menus, and window controls.

The [Win32 driver](https://github.com/stokaro/arcforge/blob/8ff44798f26e24c586936fae6be2a1ec39506a92/scripts/probe_windows_large_jpeg.ps1)
clicks the visible archive row through native pointer input, samples the
rendered image in Inspector, and checks the selected entry's CRC32 status.
It measured 643 ms from the pointer action to the frame with the expected
pixels. The [replay report](windows-x64/replay.json) records the source,
render timing, and byte-identical archive. The runner restored its original
input desktop on exit.

## Decoder memory

A standalone Rust release probe on macOS ARM64 read synthetic 8000 × 6000
JPEGs and decoded them through the same pinned Zune source as the product.
The memory figures are maximum resident set size from `/usr/bin/time -l`
for the decoder process. They exclude the ArcForge UI and GPU texture.

| Encoding | Full decode | Reduced output | Reduced decode |
| --- | ---: | ---: | ---: |
| Baseline | 141.9 MiB | 3000 × 2250 (3/8 scale) | 62.6 MiB |
| Progressive | 278.9 MiB | 2000 × 1500 (1/4 scale) | 167.4 MiB |

The progressive decoder still holds full-resolution coefficients. The
planner includes those buffers when choosing a scale. A separate decode
for each encoding stopped at a cancellation checkpoint before publishing
pixels. The original source in these measurements is synthetic.
