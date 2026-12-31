# Desktop typography and native macOS window

## Actual regular and semibold faces

The default egui proportional font is Ubuntu Light. ArcForge replaces that
primary face with an upright regular font and a separate, genuine semibold
face. `typography::regular(size)` uses the proportional family;
`typography::semibold(size)` uses the named `ArcForge Semibold` family. The latter
is an internal egui family identifier, not a renamed font asset or a synthetic
stroke applied to a regular face.

The desktop calls `typography::prepare()` before starting the native event loop.
It reads a fixed, small list of platform font locations. `install()` applies the
prepared definitions without filesystem work in a UI frame. Library-only callers
that do not prepare system fonts use the embedded pair.

| Platform | Preferred installed family | Selection |
| --- | --- | --- |
| macOS | San Francisco from `SFNS.ttf`, `SFNS.ttc`, `SFNSText.ttf`, or `SFNSDisplay.ttf` in `/System/Library/Fonts` | AppKit-equivalent variable weights 400/590 for regular/semibold; actual TTC face indices are preserved |
| Windows | Segoe UI Variable from `SegUIVar.ttf`, then Segoe UI from `segoeui.ttf` and `seguisb.ttf` in the system Fonts directory | Upright weights 400 and 600 |
| Linux and other desktop targets | Noto Sans, Open Sans, or Cantarell from the recorded common locations in `typography.rs` | A complete upright regular/semibold pair; this is a bounded candidate list, not a fontconfig preference resolver |
| Any platform with unavailable or unusable candidates | Embedded Open Sans Regular and Semibold | Verified static weights 400 and 600, including Cyrillic coverage |

System files are read on the user's machine; Apple and Microsoft font files are
not embedded, copied into this repository, or redistributed. The loader requires
both weights from the same candidate family before replacing the embedded pair.
It rejects italic/condensed candidates and incorrect static weights. It inspects
at most 64 faces per file and 256 named instances, and bounds each file read to
32 MiB, including a file that grows while being read. Missing, malformed, or
oversized files fall back to the embedded pair.

For a variable font, the loader normally uses supported `wght` values 400 and
600. The macOS renderer uses 400 and 590: CoreText reports 590 for
`NSFont.Weight.semibold`. The earlier 350 regular coordinate only compensated
for the obsolete gamma curve and became visibly too light once raw coverage was
restored. If the font uses a different coordinate range, the loader looks for
named Regular/Semibold instances instead of guessing a face index or weight.
For the 11–17 pt workspace sizes, `CTFontCopyVariation` reports `opsz=17`
for the regular and semibold AppKit system font on macOS 27. ArcForge uses
that coordinate on macOS and keeps 14 on the other platforms, clamping it
to the loaded face's range. The macOS workspace also resolves the primary
file-list color from `NSColor.textColor` in the window's appearance. This is
the full-contrast ink used by the AppKit list reference. Egui continues to
shape and rasterize the workspace glyphs.

`typography::selection()` exposes each primary font's source path, embedded/system
status, own full-name record, collection index, selected weight, and variation
coordinates for native-capture metadata. A variable font can retain a Regular
full-name record while its selected semibold instance is established by its
weight coordinates. Existing egui symbol fallbacks and the regular monospace
font remain available for their original roles.

The primary font loader uses `skrifa 0.44.0`. Regression tests check the
embedded weights and Cyrillic glyphs, reject malformed or wrong-weight inputs,
and select a semibold face at a nonzero TTC index without copying the
collection's bytes.

The desktop enables eframe's system font provider for glyphs missing from the
configured faces. It finds installed fonts through CoreText on macOS,
DirectWrite on Windows, and Fontconfig on Linux and FreeBSD. It appends the
discovered face after the configured faces, so names such as `日本語.txt`
can use locally installed glyphs while text already covered by the primary
faces keeps its metrics. The provider starts enumerating fonts on a background
thread. The first lookup can wait for enumeration to finish. If the
system has no usable face for a glyph, the renderer displays a missing-glyph
box. [System font provider source](https://github.com/emilk/egui/blob/3c6eb8261c3293ad9c7ea1ed58487e038860ebef/crates/egui_system_font_provider/src/lib.rs) ·
[Filename rendering issue](https://github.com/stokaro/arcforge/issues/534)

## Sizes and list metrics

egui font sizes are em sizes, as AppKit, Win32 and GTK sizes are, so
`typography::METRICS` provides the platform defaults. On Windows, the application
reads the current user’s Accessibility text percentage at process startup.
At 101–225% the font definitions multiply the existing scale of each primary,
monospace and fallback face. The same setting affects measurement and rendering.
The row metrics, list headers and strip allow room for taller lines. When Search
outgrows the system caption it moves into the client. The caption label stays
within the physical height of the Windows buttons. Changing the system text
setting requires restarting ArcForge. Application zoom and monitor DPI continue
to be applied independently. Native capture
metadata records them under `type_metrics`.

| | macOS | Windows | Linux (GNOME) |
| --- | --- | --- | --- |
| Body: lists, labels, controls | 13 | 14 | 14.67 (11 pt) |
| Small: hints, status bar | 11 | 13 | 12 (9 pt) |
| Section heading, semibold | 13 | 14 | 14.67 |
| Item name and sheet title, semibold | 15 | 16 | 18 |
| Column headers (Name semibold) | 11 | 13 | 14.67 |
| Text and hex previews, monospace | 12 SF Mono | 13 Consolas | 13.33 (10 pt) |
| List row / icon | 24 / 16 | 31 / 16 | 28 / 16 |
| Sidebar row / icon | 24 / 16 | 33 / 16 | 32 / 16 |
| Outline indent per level | 13 | 20 | 16 |

The macOS values were read from AppKit on macOS 26.7 (ARM64):
`NSFont.systemFontSize` 13, `smallSystemFontSize` 11, the body and headline
text styles 13 pt, title 3 15 pt, an `NSTableColumn` header 11 pt, an
`NSTableView` row 24 pt in every row size style, `NSOutlineView` indentation
13 pt and a medium source-list row 32 pt. Finder's list view shows 16-point
icons. BetterZip's active Favorites rows measure about 24 points at 2x, so the
macOS sidebar uses the compact 24-point row with the same 16-point icon.

The macOS Inspector uses the 11-point small system font for property labels
and values, guidance, comments, and metadata disclosures. Its title uses
13-point semibold, with 11-point semibold available for narrow section
headings. The property cards measure and render with the same font size so
a value that fits at the current width stays visible. The archive contents
list and the monospace file and hex previews keep their own scales.

Windows uses the [Body size](https://learn.microsoft.com/windows/apps/design/signature-experiences/typography)
of 14 logical pixels (10.5 pt), including for file names. Both weights come from
the same family. The variable face uses its text design at optical size 14.
The workspace gives archive rows 31 logical pixels when space permits, with
a 25-pixel compact minimum. Both grow with the text. GNOME's interface
font is 11 pt, which GTK draws at 14.67 px at 96 DPI; captions are 9 pt and
libadwaita's title 4 is 18 px. Linux uses the GNOME defaults and does not read
a changed font size from the desktop settings yet.

Previews use the platform's monospace face. On macOS it is SF Mono (Menlo if
it is missing) at 12 pt, the size of Xcode's default theme; AppKit's user
fixed-pitch default is Menlo 11 and its monospaced system font defaults to the
13-point body size. Windows uses Consolas at 13 px, close to Visual Studio's
10-point editor default. Linux uses the first installed of Noto Sans Mono,
DejaVu Sans Mono and Ubuntu Mono at 10 pt, GNOME's monospace default before
GNOME 48 (11 pt since). egui's bundled Hack stays ahead of on-demand
system fallback in the monospace family. The fixed list columns (Modified, Size,
Kind, Ratio) grow with the body size, so a date fits at 14.67 px on Linux.

On a Retina macOS display, text keeps `subpixel_binning` on and font hinting
off. CoreText keeps fractional glyph origins and does not grid-fit the
13-point San Francisco outlines there. Whole-pixel origins plus hinting made
ArcForge's text harder, wider and less evenly spaced than BetterZip's. Windows
and Linux retain their platform-calibrated egui defaults.

egui turns glyph coverage into opacity through a transfer function, chosen
here per platform and appearance from the type comparison below
(`typography::color_transfer`). The first capital's stem strength at 1x, out
of 1, before the choice:

| Platform | Native light | egui raw coverage | Native dark | egui dark curve | Chosen light / dark |
| --- | --- | --- | --- | --- | --- |
| macOS 15 and 26 | 0.91 | 0.83 | 1.0 | 0.97 | raw / dark curve |
| Windows Server 2025 and Windows 11 ARM64, 14 DIP Body | 0.56 | 0.72 | 0.65 | 0.92 | gamma 1.2 / raw |
| Linux, GTK 4.8 | 0.72 | 0.72 | 0.72 | 0.92 | raw / raw |

On Windows, the [14 DIP comparison](https://github.com/stokaro/arcforge/actions/runs/52869192097)
measured the same `Documents` label in a Win32 ListView and the archive
window. At 96 DPI, gamma 1.2 in light mode brought the stem from 0.72 to
0.67. Raw coverage in dark mode brought it from 0.92 to 0.72. Both lists
measured 68 pixels across the word. At 144 DPI both measured 103 pixels.
At 120 DPI the nominal 17.5 pixel em yielded different whole-pixel heights
on the two hosts. The archive rounds the name size to the nearest physical
pixel when fitting, shortening and painting file names. The native ListView
independently rounds the 14 DIP Body size and reports its actual em. Both
now measure 88 pixels for `Documents` at 125%. The platform comparisons
include [Windows 11 ARM64](https://github.com/stokaro/arcforge/blob/9a799af729912395d499ef089adf2f0705b51a62/screenshots/windows-workspace/design-type-arm64/README.md)
and [Windows Server 2025 x64](https://github.com/stokaro/arcforge/blob/9a799af729912395d499ef089adf2f0705b51a62/screenshots/windows-workspace/design-type-x64/README.md).

The first macOS strength-only calibration hid an edge-shape regression. Gamma below
one made partially covered pixels too opaque, so ArcForge looked heavier than
BetterZip despite matching the peak stem value. The macOS light appearance
therefore keeps raw glyph coverage. This agrees with the independent
[GridCraft macOS comparison](https://github.com/storytold/gridcraft/issues/2099),
which found unhinted raw coverage closest to native text, and with egui's
[CoreText comparison workbench](https://github.com/emilk/text_render_compare).
GTK draws dark text no heavier than light text, so egui's dark curve made it
bolder than GNOME's. The dark curve is `2c - c²`. Windows draws its list with
ClearType, which egui cannot: egui anti-aliases in gray. The measurements after
the choice are in the
[screenshot evidence](../../screenshots/native-type-metrics/README.md#comparison-with-the-native-list).

At a native macOS backing scale of 2x, the light appearance uses raw coverage
and the dark appearance retains the dark coverage curve. The workspace chooses
the curve and rasterization options again when the window moves between display
scales. ArcForge's UI zoom uses the window's native backing scale. The earlier
gamma 0.2 result at `6d649f8` matched only cap height, peak stem strength and a
coarse edge-width threshold; it did not match the visible edge opacity and is
retained as superseded evidence rather than a design target.
The [capture gallery](../../screenshots/native-type-metrics/README.md#comparison-with-the-native-list)
records the 1x and Retina measurements side by side.

| Appearance | Cap height, ArcForge / AppKit (px) | Stem edge, ArcForge / AppKit (px) | Stem strength, ArcForge / AppKit | Word width, ArcForge / AppKit (px) |
| --- | ---: | ---: | ---: | ---: |
| Light | 18.31 / 18.80 | 1.00 / 0.00 | 1.00 / 1.00 | 136 / 135 |
| Dark | 18.53 / 18.97 | 1.00 / 0.00 | 1.00 / 1.00 | 136 / 135 |

The hosted comparison on macOS 26.7.3 ARM64 passed at both 1× and 2×
in light and dark. It used the real AppKit window at each display's
backing scale. On the virtual Retina display, the width remained 136 px
in ArcForge and 135 px in AppKit, and both applications measured a stem
strength of 1.00. The dark stem edge differed by one pixel, and the light
stem edges matched. The hosted and local captures use the same tolerances.
[Hosted 1× and 2× measurements and frames](../../screenshots/native-type-metrics/README.md#hosted-macos-26-at-1-and-2)

`cargo xtask type-capture` compares the list text with an AppKit, Win32 or
GTK 4 list on the same display and fails when the cap height, stem-edge width,
stem strength (weaker or heavier), or complete word width differ beyond set
tolerances, in the light and dark appearances and, on Linux, at 1x and 2x.
A one-pixel edge difference is accepted only while the whole word stays within
one pixel, avoiding a false failure from a fractional glyph origin without
allowing repeated width drift. The method is in
[Native GUI captures](../native-captures.md#type-comparison-with-the-native-list).

The following historical Windows comparisons used the earlier 12-pixel
message font. At 120 DPI on Windows Server 2025 x64 and Windows 11 ARM64,
the light word width was 74 px in ArcForge and 72 px in the Win32 list.
Cap height, stem edge, and stem strength passed their tolerances. The
dark comparison passed all measures, including word widths of 74 and
73 px.
[125% captures and measurements](../../screenshots/native-type-metrics/README.md#windows-at-a-measured-125-scale)

At 2x the strokes are wide enough to reach full coverage, so the transfer
function no longer decides the stem strength, and ArcForge and the native list
agree on every platform:

| Platform at 2x | Native light | ArcForge light | Native dark | ArcForge dark |
| --- | --- | --- | --- | --- |
| macOS 26 and 27, AppKit | 1.00 | 1.00 | 1.00 | 1.00 |
| Windows Server 2025 at 192 DPI, Win32 | 0.98 | 1.00 | 0.99 | 1.00 |
| Linux, GTK 4.8 | 1.00 | 1.00 | 1.00 | 1.00 |

At 192 DPI the cap height is 17.00 px against 16.92 px in light and 16.95 px
in dark. The Win32 word is 119 px wide and ArcForge's 117 px, because GDI
rounds each letter's advance to a whole pixel.
[200% captures and measurements](../../screenshots/native-type-metrics/README.md#windows-at-200)

The 120 DPI label layout widths were 75.43 px in ArcForge and 75 px in the
Win32 list. On the same Win32 control, ClearType and grayscale changed
the measured ink width while the layout width stayed fixed. The tested
hinting and placement changes did not address the light comparison.
[Controlled Windows measurements](../../screenshots/native-type-metrics/README.md#rasterization-and-layout-at-120-dpi)

## Native macOS titlebar

`apps/arcforge/src/platform.rs` uses the pinned egui/eframe 0.38 viewport API
for a titled, decorated window. AppKit owns the titlebar, window buttons, and
customizable `NSToolbar` (#211). The content view starts below the toolbar.
Favorites and the inspector slide horizontally inside the content view while
ordinary content gestures retain their own meaning.

Windows and Linux use their own window decorations. The client-area frames
measure workspace text and icons. Full-window native captures record the
titlebar, toolbar, and top edge of the panes together.

References:

- [Apple typography guidance](https://developer.apple.com/design/human-interface-guidelines/typography): system fonts and readable regular/semibold weights.
- [egui 0.38 ViewportBuilder](https://docs.rs/egui/0.38.1/egui/struct.ViewportBuilder.html): the native titlebar/full-size-content settings.
- [egui 0.38 FontData](https://docs.rs/egui/0.38.1/egui/struct.FontData.html): collection indices and variable font data.
- [Design reference](betterzip-6.md): the workspace hierarchy and open design gaps.

## Embedded Open Sans provenance

These two unmodified files are the legacy **Open Sans Version 1.10**, distributed
in Debian source package **fonts-open-sans 1.11-2**. The package version and the
font's internal version are different. The font files' own name records identify
their copyright and **Apache License 2.0** terms. A modern Open Sans release's
different license is not used to establish the terms of these files.

Source retrieved and verified on 2026-11-28:
[fixed source package](https://sources.debian.org/src/fonts-open-sans/1.11-2/).
The downloaded font bytes were compared byte-for-byte with the local runtime
copies before inclusion. The original complete license was downloaded from the
same fixed source package. No font outlines, metadata, names, or glyph coverage
were changed.

| Repository file | Original source | Bytes | SHA-256 |
| --- | --- | ---: | --- |
| `crates/ui-egui/assets/fonts/OpenSans-Regular.ttf` | [OpenSans-Regular.ttf](https://sources.debian.org/data/main/f/fonts-open-sans/1.11-2/OpenSans-Regular.ttf) | 217360 | `e64e508b2aa2880f907e470c4550980ec4c0694d103a43f36150ac3f93189bee` |
| `crates/ui-egui/assets/fonts/OpenSans-Semibold.ttf` | [OpenSans-Semibold.ttf](https://sources.debian.org/data/main/f/fonts-open-sans/1.11-2/OpenSans-Semibold.ttf) | 221328 | `aa3b0ef53db12e3d45094030cac0e69d384e44cc5978643dd4390041cad546e2` |
| `licenses/fonts/OpenSans-Apache-2.0.txt` | [Apache License.txt](https://sources.debian.org/data/main/f/fonts-open-sans/1.11-2/Apache%20License.txt) | 11323 | `283ea6cc2997a1a70da0049e09adf9317bb60ca1b51279b65196b83a69e1996b` |

Original copyright records:

- Regular: Digitized data copyright © 2010-2011, Google Corporation.
- Semibold: Digitized data copyright © 2011, Google Corporation.

The full license and original copyright notice accompany source and binary
distributions in [licenses/fonts/OpenSans-Apache-2.0.txt](../../licenses/fonts/OpenSans-Apache-2.0.txt)
and [licenses/fonts/OpenSans-NOTICE.txt](../../licenses/fonts/OpenSans-NOTICE.txt).
The font assets retain their Apache-2.0 terms; ArcForge's own code remains MIT.
