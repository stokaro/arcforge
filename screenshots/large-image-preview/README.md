# Large PNG and TIFF previews

A PNG or TIFF of more than 24 megapixels, or over 16,384 pixels a side,
showed only Hex in the Inspector.
It now shows a picture decoded at a reduced size (#547). JPEG files did
this already ([large JPEG previews](../large-jpeg-preview/README.md)).

The file in the owner's report was not available, so the scenes use
generated pictures. `Large Scans.zip` holds `Map.png` (8000 × 6000,
195,116 bytes) and `Scan.tif` (8000 × 6000, 181,002 bytes, Deflate
strips). Each has a blue gradient, a white square in the top left corner
and a disc, gold in the PNG and green in the TIFF, so a wrong decoder, a
mirrored picture or a wrong aspect ratio would show.

## Run and source

Run [48713259852](https://github.com/stokaro/arcforge/actions/runs/48713259852)
used the product at `2154c421`, built with Rust 1.100.1. The macOS jobs run
the packaged application, the Windows and Linux jobs the release build that
goes into their packages. The fixture and the
drivers are the `probe_large_images` scripts of the run's commit
([12d10354](https://github.com/stokaro/arcforge/tree/12d103543e35306042f840dc08c29ce200592948/scripts)).

Each driver clicks the row of the file in the archive list, waits until the
picture's own disc color shows in the Inspector, and captures the window.
It also compares the archive's bytes before and after.

| System | PNG | TIFF |
| --- | --- | --- |
| macOS 26 on Apple silicon | [Map.png](macos-arm64/01-map-png.png) | [Scan.tif](macos-arm64/02-scan-tif.png) |
| macOS 15 on Intel | [Map.png](macos-x64/01-map-png.png) | [Scan.tif](macos-x64/02-scan-tif.png) |
| Windows Server 2025 x64 | [Map.png](windows-x64/01-map-png.png) | [Scan.tif](windows-x64/02-scan-tif.png) |
| Windows 11 ARM64 | [Map.png](windows-arm64/01-map-png.png) | [Scan.tif](windows-arm64/02-scan-tif.png) |
| Debian 13, Plasma Wayland | [Map.png](plasma-x64/01-map-png.png) | [Scan.tif](plasma-x64/02-scan-tif.png) |

The macOS and Windows captures are the application window with the system's
title bar. The Plasma captures are the whole composed screen.

## Memory and cancellation

Measured with a release build on macOS ARM64, with an 8000 × 6000 RGB
picture. The memory is the largest resident size of a process that only
decodes.

| Format | Whole picture | Reduced |
| --- | --- | --- |
| PNG | 160,940,032 bytes, 252 ms | 70,418,432 bytes, 229 ms |
| TIFF | 448,036,864 bytes, 224 ms | 215,482,368 bytes, 208 ms |

A cancellation 20 ms after the start ended the PNG decode after 25.8 ms.

## Not verified

- The original picture from the report. These scenes are equivalents.
- A choice between the built-in viewer and Quick Look on macOS. #547 asked
  for captures of both, but there is no such setting yet, so the second one
  belongs to #542, which adds it. The captures show the built-in Inspector.
