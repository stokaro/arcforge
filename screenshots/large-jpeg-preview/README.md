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
