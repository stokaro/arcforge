# CJK filenames with system fallback

Generate `Scoped.zip` from the [original listing fixture](https://github.com/stokaro/arcforge/blob/5d8d2808648ddc2867e812f06cf63bbbd7e07792/screenshots/scoped-listing/fixture.py).
Open it in Outline and select `Guide 02 日本語.txt`. The Outline, Inspector
title, and archive path should show the original name. Repeat at wide and compact
widths in light and dark appearances.

| Desktop | Baseline | Fixed evidence |
| --- | --- | --- |
| macOS 27.2.1 (26B131), ARM64, Metal, Retina 2× | [Compact light](macos-arm64/01-before-compact-light.png) | [Compact light](macos-arm64/02-after-compact-light.png) · [Compact dark](macos-arm64/03-after-compact-dark.png) · [Wide light](macos-arm64/04-after-wide-light.png) · [AppKit path](macos-arm64/05-appkit-path.png) |
| Ubuntu 24.04.5, GNOME Shell 46.0 on Wayland, ARM64, 1× | [Compact light](gnome-wayland-arm64/01-before-compact-light.png) | [Compact light](gnome-wayland-arm64/02-after-compact-light.png) · [Wide light](gnome-wayland-arm64/03-after-wide-light.png) · [Compact dark](gnome-wayland-arm64/04-after-compact-dark.png) |
| Windows 11 Enterprise (26200), ARM64, 96 DPI | [Baseline and fixed client frames](https://github.com/stokaro/arcforge/actions/runs/47530767008/job/145707220922) | [Compact light](windows-11-arm64/01-after-compact-light.png) |
| Windows Server 2025 Datacenter (26100), x64, 96 DPI | [Baseline and fixed client frames](https://github.com/stokaro/arcforge/actions/runs/47530767008/job/145707220942) | [Wide dark](windows-server-2025-x64/01-after-wide-dark.png) |

Product source `9b80f52423baa1a99550fff8ab66a7e75346be25` was compared with
`4a6142b5556d4f19c4e411d891d4ccbf6ce57ce2`. The Mac capture used the same
[developer instrumentation](https://github.com/stokaro/arcforge/commit/9341f734)
in both builds. Build with `cargo build --locked -p arcforge --features native-capture`
and run `python3 scripts/replay_cjk_fonts.py capture BINARY ZIP OUTPUT` from the
instrumented checkout. The harness selects the file, waits for its text preview
to pass CRC32, and captures both appearances at 1280 × 660 and 900 × 660
logical points. The list images are crops from the live client frame. The path
image is a separate capture of the actual AppKit path control. These images do
not include system window chrome.

[The Mac replay report](macos-arm64/replay.json) records all four width and theme
pairs before and after the change. The two rendered name text spans in the Outline
and Inspector fit at both widths. The native path control already rendered the
original filename and continued to show it. The fixed client selected an installed
Heiti SC face for the missing glyphs. The primary San Francisco face and measured
Latin sample width stayed identical. The fixture SHA-256 stayed identical.

The [GNOME replay](https://github.com/stokaro/arcforge/actions/runs/47530126127/job/145705205585)
compared the same product and baseline Cargo inputs with
[client instrumentation](https://github.com/stokaro/arcforge/commit/597a158d).
Noto Sans CJK JP supplied the missing glyphs. All three painted name spans fit at
both 1280 × 660 and 900 × 660, with the original archive bytes and the same
Latin sample width in both themes. The compact dark capture includes the filename
tooltip. The [comparison report](gnome-wayland-arm64/replay.json) records all four
pairs. These are native client frames excluding compositor decorations.
The [missing-font replay](https://github.com/stokaro/arcforge/actions/runs/47530767008/job/145707220720)
used an isolated Fontconfig configuration with no installed face covering the
Japanese character 日. The fallback name remained absent and the three locations
showed the expected missing-glyph boxes. The client stayed usable and the original
name text, Latin sample width, and archive bytes were preserved.
[Compact light](gnome-wayland-arm64/05-no-cjk-font-compact-light.png) ·
[Report](gnome-wayland-arm64/without-fallback.json)

Both Windows replays selected Yu Gothic UI for the missing glyphs. All three
name locations stayed visible in light and dark at the measured 1024 × 660 and
900 × 660 client sizes. The test requested 1280 × 660 for the wide case and
the host limited it to 1024. The primary Segoe UI face, Latin sample width, and
archive bytes matched the baseline. The Windows frames are client crops below the
native caption. [Windows 11 report](windows-11-arm64/replay.json) ·
[Server x64 report](windows-server-2025-x64/replay.json)

The baseline and fixed CLIs also exported the same ZIP in CSV and text, both for
the whole archive and for Japanese entry 3. The four pairs matched every field
except `listing.snapshot_id`, which is generated on each open. The paths in
each pair matched the original ZIP independently. The GUI scoped export
workflow has its own [native evidence](https://github.com/stokaro/arcforge/pull/535).
[CLI comparison](listing-comparison.json)
