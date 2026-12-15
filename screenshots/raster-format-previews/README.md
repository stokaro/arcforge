# Raster previews across native desktops

The Inspector rendered every enabled raster format on Windows x64, Windows
ARM64, GNOME Wayland, and Plasma Wayland. The generated ZIP also contains a
48-megapixel JPEG that exercises the resized preview path and a valid AVIF
that opens the unsupported-format message. **View in Hex** showed the
original AVIF signature and `Data verified`. Each run checked that the source
ZIP remained byte-identical.

The [baseline package replay](https://github.com/stokaro/arcforge/actions/runs/49430010167)
reproduced the DDS eligibility defect on the same fixture. The
[decoder fix](https://github.com/stokaro/arcforge/commit/306bdcd99fefef006a90895fdd222cc794eff106)
restores block-compressed DDS previews and thumbnails with the existing input
and allocation bounds. Its thumbnail regression passed on macOS ARM64. The
native frames in this gallery cover the Windows and Wayland variants in
[#690](https://github.com/stokaro/arcforge/issues/690).

| Inspector case | Windows x64 | Windows ARM64 | GNOME | Plasma |
| --- | --- | --- | --- | --- |
| PNG color study | [Windows x64](windows-x64/01-png.png) | [Windows ARM64](windows-arm64/01-png.png) | [GNOME](gnome/01-png.png) | [Plasma](plasma/01-png.png) |
| BMP | [Windows x64](windows-x64/02-bmp.png) | [Windows ARM64](windows-arm64/02-bmp.png) | [GNOME](gnome/02-bmp.png) | [Plasma](plasma/02-bmp.png) |
| DDS BC1 | [Windows x64](windows-x64/03-dds.png) | [Windows ARM64](windows-arm64/03-dds.png) | [GNOME](gnome/03-dds.png) | [Plasma](plasma/03-dds.png) |
| OpenEXR | [Windows x64](windows-x64/04-exr.png) | [Windows ARM64](windows-arm64/04-exr.png) | [GNOME](gnome/04-exr.png) | [Plasma](plasma/04-exr.png) |
| Farbfeld | [Windows x64](windows-x64/05-ff.png) | [Windows ARM64](windows-arm64/05-ff.png) | [GNOME](gnome/05-ff.png) | [Plasma](plasma/05-ff.png) |
| GIF | [Windows x64](windows-x64/06-gif.png) | [Windows ARM64](windows-arm64/06-gif.png) | [GNOME](gnome/06-gif.png) | [Plasma](plasma/06-gif.png) |
| Radiance HDR | [Windows x64](windows-x64/07-hdr.png) | [Windows ARM64](windows-arm64/07-hdr.png) | [GNOME](gnome/07-hdr.png) | [Plasma](plasma/07-hdr.png) |
| ICO | [Windows x64](windows-x64/08-ico.png) | [Windows ARM64](windows-arm64/08-ico.png) | [GNOME](gnome/08-ico.png) | [Plasma](plasma/08-ico.png) |
| JPEG | [Windows x64](windows-x64/09-jpg.png) | [Windows ARM64](windows-arm64/09-jpg.png) | [GNOME](gnome/09-jpg.png) | [Plasma](plasma/09-jpg.png) |
| PNM | [Windows x64](windows-x64/10-pnm.png) | [Windows ARM64](windows-arm64/10-pnm.png) | [GNOME](gnome/10-pnm.png) | [Plasma](plasma/10-pnm.png) |
| QOI | [Windows x64](windows-x64/11-qoi.png) | [Windows ARM64](windows-arm64/11-qoi.png) | [GNOME](gnome/11-qoi.png) | [Plasma](plasma/11-qoi.png) |
| TGA | [Windows x64](windows-x64/12-tga.png) | [Windows ARM64](windows-arm64/12-tga.png) | [GNOME](gnome/12-tga.png) | [Plasma](plasma/12-tga.png) |
| TIFF | [Windows x64](windows-x64/13-tiff.png) | [Windows ARM64](windows-arm64/13-tiff.png) | [GNOME](gnome/13-tiff.png) | [Plasma](plasma/13-tiff.png) |
| WebP | [Windows x64](windows-x64/14-webp.png) | [Windows ARM64](windows-arm64/14-webp.png) | [GNOME](gnome/14-webp.png) | [Plasma](plasma/14-webp.png) |
| 48-megapixel JPEG | [Windows x64](windows-x64/15-large-jpeg.png) | [Windows ARM64](windows-arm64/15-large-jpeg.png) | [GNOME](gnome/15-large-jpeg.png) | [Plasma](plasma/15-large-jpeg.png) |
| AVIF fallback | [Windows x64](windows-x64/16-avif-fallback.png) | [Windows ARM64](windows-arm64/16-avif-fallback.png) | [GNOME](gnome/16-avif-fallback.png) | [Plasma](plasma/16-avif-fallback.png) |
| AVIF in Hex | [Windows x64](windows-x64/17-avif-hex.png) | [Windows ARM64](windows-arm64/17-avif-hex.png) | [GNOME](gnome/17-avif-hex.png) | [Plasma](plasma/17-avif-hex.png) |

## Capture details

All captures use the light appearance at 1×. The Windows frames include the
native window border and caption. The Linux frames include the composited
Wayland desktop and the window decoration. The Windows ARM64 guest package
identity reports build 26200.9974, with a Windows 11 ARM64 runner image.

| Desktop | Exact replay source | Frame | Large JPEG observed after selection | Evidence |
| --- | --- | --- | --- | --- |
| Windows Server 2025 x64, build 26100.33828 | `a5500aa5fd96ba94316b3fd9dc65d2b8ff500664` | 932 × 711 | Within 8 s | [Report](windows-x64/replay.json) · [Job](https://github.com/stokaro/arcforge/actions/runs/49430584505/job/152154571828) |
| Windows 11 ARM64, build 26200.9974 | `e6d904c23e6626dc07ed786f34ec658d3346cbf1` | 932 × 711 | 9.127 s | [Report](windows-arm64/replay.json) · [Job](https://github.com/stokaro/arcforge/actions/runs/49432047421/job/152159639561) |
| GNOME Shell 46.0, Ubuntu 24.04.5 x64 | `08cae858d446b6ed419391bc29a2f36683eb50a1` | 1600 × 1000 | 11.358 s | [Report](gnome/replay.json) · [Job](https://github.com/stokaro/arcforge/actions/runs/49433137801/job/152163356376) |
| Plasma 6.6.7, Ubuntu 26.04.1 x64 | `08cae858d446b6ed419391bc29a2f36683eb50a1` | 1600 × 1000 | 5.436 s | [Report](plasma/replay.json) · [Job](https://github.com/stokaro/arcforge/actions/runs/49433137801/job/152163356386) |

These times are observer measurements in debug builds on hosted runners,
including polling and capture. The timing varies with runner load. The
replay allows 30 seconds for the large JPEG and 8 seconds for the other
formats. The intermediate Windows ARM64 and Wayland attempts recorded a
still-loading JPEG at the original 8-second bound.

## Reproduce

The [manifest](raster-manifest.json) records the generated ZIP digest, the
entry names, and the expected swatches. Use the `raster-fixture` artifact from
the baseline run, or generate a fresh fixture with
[`generate_native_raster_fixture.py`](../../scripts/generate_native_raster_fixture.py).
The test uses ImageMagick, with FFmpeg as a fallback for encoding AVIF.

The drivers select each member, verify that its two colors render in the
expected left-to-right order, and capture only after those image pixels are
present. Different pairs for adjacent specimens keep the previous image from
satisfying the next check. They verify the AVIF message and then read the
signature through the Hex action. The replay reports retain the exact
build and fixture hashes.

```sh
export ARCFORGE_RASTER_FIXTURES=/path/to/raster-fixtures
bash scripts/run_linux_desktop_replay.sh gnome "$ARCFORGE_APP" \
    "$NEW_OUTPUT" "$PRODUCT_COMMIT" check_wayland_raster_formats.py
```

Substitute `plasma` for the KDE replay. On native Windows, set
`ARCFORGE_RASTER_FIXTURES` and `ARCFORGE_PRODUCT_COMMIT`, then run
[`run_windows_native_desktop.ps1`](../../scripts/run_windows_native_desktop.ps1)
with `-Check RasterFormats` from the exact candidate checkout.
