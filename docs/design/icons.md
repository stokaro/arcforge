# Application and document icons

This note collects the platform rules, the concept and the image prompts for
the icons of ArcForge, ArcForge Unpacker Free and the archive files they open.
The owner chose the curled orange pangolin on December 20, 2026. See the [brand guide](../../assets/brand/README.md) for the approved first edition, its companion and document family, reusable website assets and generation instructions. Work and acceptance criteria are tracked in
[#863](https://github.com/stokaro/arcforge/issues/863).

Start with [the comparison of all twelve objects in four finishes](icon-comparison.md).
For the earlier explorations see [the four springs](icon-studies.md#spring-studies), compare
[the four working objects](icon-studies.md#four-working-objects) and
[the first four marks](#four-candidates-for-review).
The first brief dates to December 17, 2026. The second pass on December 20
rechecked the platform guidance, inspected the actual competitor artwork
and explored different ways to show compression and extraction together.

## Selected design and production files

The [new sources](../../assets/brand/guide/art/sources.md) record the prompts, transparency and outputs. The Mac app uses a detailed foreground on forest green. Windows and Linux use a transparent relief with a separate cut for small sizes. [Registration maps](../../assets/brand/README.md#source-artwork-and-deliverables) assign document icons independently of application defaults. The initial brief and studies below record the alternatives considered.

[Inspect the native desktops](../../screenshots/icons/README.md) to compare the
two Mac editions, Windows file associations before and after the default app
changes, the GNOME and Plasma themes and the browser favicon.

## Starting point before the December 20 study

- macOS: `assets/brand/macos/ArcForge.icon` and `ArcForgeUnpackerFree.icon`
  hold one raster layer each (`ArcForge-Thaw.png`, `ArcForge-Unpacker.png`)
  with the glass, the paper curl and the highlights painted in. Icon Composer
  therefore has nothing to separate: the dark, clear and tinted appearances
  are derived from a flat picture, and the system draws its own glass over a
  glass that is already there.
- Windows and Linux: `assets/brand/arcforge.svg`, a white mark on a cobalt
  (`#2D46F5`) rounded square. On Windows that is a plated icon; current
  Windows guidance prefers an unplated one (see below).
- Document icons: none. Windows gives every ProgID the app icon as its
  `DefaultIcon` (`xtask/src/package/msi.rs`); macOS declares one document type,
  "Archive", without an icon (`xtask/src/package/quicklook.rs`); Linux installs
  no MIME type icons.

The mark itself is a wide arch shaped like a capital A without a crossbar:
two thick straight legs, a flat top and a pointed opening, with a small
rounded block, an ingot, standing in the opening on the baseline. It is one
candidate for the new icons, not a requirement (see below).

## Platform rules

### macOS 26

From Apple's [app icon guidelines](https://developer.apple.com/design/human-interface-guidelines/app-icons)
(change log: layered icons 2025-06-09, "Refined guidance for Liquid Glass"
2026-06-08, "app icon format options" 2026-10-28) and
[Creating your app icon using Icon Composer](https://developer.apple.com/documentation/xcode/creating-your-app-icon-using-icon-composer):

- The canvas is 1024 × 1024 px, square and layered: "a background layer and
  one or more foreground layers", in at most four groups.
- Layers are square. "The system masks all layer edges to produce an icon's
  final shape"; pre-masked layers spoil the specular highlights.
- The system adds the material. There is "no need to include specular
  highlights, drop shadows between layers, beveled edges, blurs, glows, and
  other effects". Before export, remove blurs, shadows, opacity and
  translucency settings, and background colors and gradients.
- Appearances: default, dark, clear light, clear dark, tinted light and tinted
  dark. Variants that are not supplied are generated, and the core features
  should stay the same in all of them.
- Layers are imported as SVG where possible, PNG otherwise. A background is
  either a color or gradient set in Icon Composer, or a full-bleed opaque
  image. Foreground layers have "clearly defined edges".
- "Embrace simplicity"; "Include text only when it's essential".
- Xcode builds icons for earlier macOS releases from the `.icon` file. Icon
  Composer requires macOS 26.4 or later.

Apple's [document icon guidance](https://developer.apple.com/design/human-interface-guidelines/icons#Document-icons)
describes the default badge and extension on a sheet with a folded corner.
Where ArcForge exports its own type, [`UTTypeIcons`](https://developer.apple.com/documentation/bundleresources/information-property-list/utexportedtypedeclarations/uttypeicons)
can provide a custom background, badge and label. Registering support for
an existing type such as ZIP does not make ArcForge its owner. Check the
resolved icon for the file and the actual Finder view, including the case
where Finder prefers a thumbnail.

### Windows 11

From [app icon design](https://learn.microsoft.com/en-us/windows/apps/design/style/iconography/app-icon-design)
(updated 2026-07-14) and [app icon construction](https://learn.microsoft.com/en-us/windows/apps/design/style/iconography/app-icon-construction)
(updated 2026-08-05):

- At most two metaphors, one if possible, and no typography.
- Straight-on perspective; subtle gradients, 120° by default; ambient light
  from the top left; drop shadows inside the icon separate its layers.
- "Icons look best with a transparent background." A plated icon needs its
  own light and dark theme files.
- At least half of the icon passes 3:1 contrast on both the light and the dark
  theme. High contrast assets are no longer required.
- Sizes: 16, 20, 24, 32, 40, 48 and 64 px (menus, title bar, tray); 24 to
  96 px (taskbar, search); up to 256 px (Start). The minimum set is 16, 24,
  32, 48 and 256. Windows picks an exact size first, then scales the next
  larger one down, so small sizes are drawn, not shrunk.
- File types: a `DefaultIcon` per ProgID ([how to assign a custom icon](https://learn.microsoft.com/en-us/windows/win32/shell/how-to-assign-a-custom-icon-to-a-file-type),
  updated 2025-03-11). The only file icon guidance is the
  [Vista-era guide](https://learn.microsoft.com/en-us/windows/win32/uxguide/vis-icons):
  flat icons for files, light from the upper left.

### Linux

From the [GNOME app icon guidelines](https://developer.gnome.org/hig/guidelines/app-icons.html),
[KDE's icon guidelines](https://develop.kde.org/hig/icons/) and the freedesktop
[icon theme](https://specifications.freedesktop.org/icon-theme-spec/latest/),
[icon naming](https://specifications.freedesktop.org/icon-naming-spec/latest/)
and [shared MIME info](https://specifications.freedesktop.org/shared-mime-info-spec/latest/)
specifications:

- GNOME: "simple and geometric", not flat. A darker front face below the top
  surface gives depth; light points straight down; flat colors on flat
  surfaces and gradients on curved ones; no drop shadows. Drawn in a 128 px
  area that it "shouldn't fill"; viewed at 64 px, down to 32 px. Every app
  also has a symbolic icon.
- KDE Breeze: colorful icons with a lighter top and darker bottom, a 1 px hard
  shadow at 10% black and at most two or three major layers. App icons are
  based on 48 px, MIME type icons on 32 and 64 px; 16 and 22 px are symbolic.
- An app installs into the `hicolor` theme, which every theme falls back to.
  The icon of a MIME type is its name with `/` replaced by `-`
  (`application-x-7z-compressed`), then its `generic-icon`
  (`package-x-generic` for archives). Icons for MIME types go in the
  `mimetypes` context. Adwaita and Breeze draw their own icons for common
  archive types, which win over `hicolor`.

### Trends and other archive managers

See the [comparison of eleven archive managers](icon-studies.md#what-survives-in-other-archive-managers)
and [platform design decisions](icon-studies.md#one-identity-three-drawings).
The original prompts below document the first exploration. They are
options, not restrictions on the next drawing.

## Concept

### The app mark

The existing arch and ingot are a baseline. The new design should make
compression and extraction visible in one gesture. Keep the identity
legible when the system removes color or reduces the icon to a few pixels.
The arc, color and industrial finish are useful points of continuity.
On December 20, 2026 the owner confirmed the orange Curl for ArcForge, the teal Curl for Unpacker Free and document icons by format. The square Breeze icons are an optional KDE theme.

### Windows File Explorer

On December 21 the owner chose zipped folders for Windows after comparing
LZMA and ZZ documents with native ZIP folders in the same Explorer window.
In a grid, the yellow folder tab and continuous silver zipper identify an
archive first. The Curl sits above the teeth, opposite the pull. Larger
sizes have the format name below the zipper in the document family's color.
At 16–30 px the mark grows and the letters disappear. Long names need
at least 44 px. The outline, gradients, slider, teeth and lettering are
original vector artwork. No Windows artwork is redistributed.

**Settings → Formats → File Explorer icons** lets a user of the per-user MSI
choose **Zipped folders** or **Documents**. Both use the same extensions
and open commands. Hover over a style or use the arrow keys to
[preview ZIP, 7z, and TAR](../../screenshots/icons/README.md#live-previews-in-windows-settings).
Escape cancels the preview. Enter applies the highlighted style. At a
narrow width the samples move below the field. The [installer decision](../decisions/windows-installer.md)
explains upgrade handling and the [brand kit](../../assets/brand/README.md#windows-file-explorer)
includes an offline comparison with both styles. This is separate from the
application icon, desktop shortcuts and macOS and Linux document artwork.

A new mark means new store icons and a new DMG background as well; the
production work in #863 covers them. Store screenshots show the app window
and stay valid.

### ArcForge Unpacker Free

Keep the same mechanism but change how far it opens for Unpacker Free.
The editions must remain distinct under a common tint. Color is an
additional cue. The current blue and teal are optional.

### Document icons

ArcForge reads 85 formats. A picture per format cannot be maintained and
cannot be told apart at 16 px anyway, so the icons follow four families, each
with its own glyph and color, and the format name is added as a label where it
stays legible (32 px and up). At 16 px only the page, the glyph and the color
remain.

| Family | Formats (examples) | What it holds |
| --- | --- | --- |
| Archive | ZIP, 7Z, RAR, TAR, CAB, AR, CPIO, XAR, LHA | many files packed together |
| Compressed file | GZ, BZ2, XZ, LZMA, ZST, BR, LZ, Z | one file made smaller |
| Disk image | ISO, DMG, IMG, VHD, VHDX, VMDK, VDI, QCOW2, NRG, file systems | the contents of a whole disk |
| Package | MSI, MSM, PKG, DEB, RPM | software to install |

The glyphs and colors are proposed by the image model (prompt D), drawn in
the shape language of the chosen mark, so a file tells which app it belongs
to without a badge. The archive family uses the mark's main color. Labels ("ZIP", "TAR.GZ", "ISO") are drawn by the build from
text, never by the image model: generated lettering is often misspelled, and
one template serves every format. On macOS the system may draw the page and
the label itself (see above); there only the glyph is needed.

## Prompts

### How to use them

1. Choose the mark first: run M1 a few times, refine the favorites with M2,
   and compare them with the current mark (`assets/brand/arcforge.svg`). The
   other prompts start once the mark is chosen.
2. Open a new ChatGPT chat for each asset, so earlier images do not leak into
   the next one.
3. Paste the shared blocks first, then the asset prompt. Attach the chosen
   mark as an image where a prompt says so.
4. Exploration prompts ask for a grid of variants on a plain background. Final
   prompts ask for one image with a transparent background. If the image shows
   a gray-and-white checkerboard, that is a drawn pattern, not transparency:
   ask again with "the background must be real alpha transparency, not a
   checkerboard pattern".
5. Record each kept image in [the record](#record-of-generations): date,
   prompt, the model ChatGPT names, the settings and the file.

### Shared block: the product

```text
Context: ArcForge is a desktop archive manager for macOS, Windows and Linux.
It opens, browses and extracts ZIP, 7Z, RAR, TAR and disk images. Its name
joins "arc" and "forge". Its icons should be modern, beautiful, uncluttered,
unique and attractive: a well-made tool that people trust with their files.
```

### Shared block: the rules

```text
Rules for every image:
- Square image, 1024 x 1024 pixels.
- One centered subject. No scene, no device, no mockup, no frame, no
  watermark, no signature.
- No text, letters or numbers anywhere.
- Clean vector-like shapes with crisp edges; it must still read at 16 pixels,
  so no thin lines and no small details.
- One light direction as stated in the prompt.
- Do not imitate any existing product's icon, logo or trademark.
```

### M1. New marks, exploration

```text
You are the designer of the app icon for ArcForge (see the product above).
Propose four app marks of your own, as different from each other as you can
make them, and show them in a 2 x 2 grid on a plain light gray background.
Under the image, give each a short name and one sentence on what it means.

Direction:
- Character: modern, beautiful, uncluttered, unique and attractive; a
  well-made tool people trust with their files, not a toy and not generic
  clip art. One idea, drawn with few shapes and generous space.
- Meaning: "arc" and "forge"; opening an archive, looking inside, taking
  things out. Show one idea clearly rather than several at once.
- Inspiration, to use loosely or not at all: forged and machined objects,
  arches and keystones, things that hold layers, the look of the utilities
  macOS and Windows ship.

Requirements:
- A simple silhouette that still reads at 16 pixels and in one flat color.
- None of the usual archive symbols: no box, no zipper, no books bound by a
  strap, no folder, no letters.
- Show the marks flat (one main color, at most one accent, no gradients, no
  shadows) so that the shapes can be judged; the platform styles come later.
```

Continue in the same chat with "four more, different from all before", or
"more in the spirit of number 2", until there are candidates worth refining.
To see how the favorites would look finished, ask: "show these as finished,
modern app icons on a rounded-square tile, with soft depth and a light glassy
material, in the same 2 x 2 grid". Judge the shapes first; colors and
material can change later.

### M2. Refine a mark

Attach the chosen mark.

```text
Using the product and the rules above, refine the attached mark. Keep its
idea and silhouette, and propose four refinements of your own in a 2 x 2 grid
on a plain light gray background: for example cleaner proportions, a weight
that holds at small sizes, a color pair that suits the character. Include one
version in a single flat color (black on light gray) to check that the
silhouette reads alone. Explain each in one sentence.
```

### Shared block: the chosen mark

Once the mark is chosen, describe it here in one or two sentences and paste
the block before the platform prompts, with the mark attached.

```text
The mark (attached): [shapes and proportions, e.g. "a thick arc over a
rounded block, the arc as wide as the image, the block a third of its
width"]. Main color: [hex]. Accent: [hex or none].
```

### P1. macOS layers

The final layers are drawn as SVG from the chosen mark. This prompt shows a
layer before it is redrawn, or gives a raster layer if a shape cannot be
drawn by hand.

```text
Using the chosen mark and the rules above, make the foreground layers of a
macOS 26 Icon Composer app icon. The system adds the rounded mask, the glass,
the highlights, the shadows and the blur, so draw none of them.
- Each shape of the mark as its own flat layer in its own color: no
  gradient, no shadow, no outline. Show the layers side by side in a 2 x 1
  grid if the mark has two shapes.
- Centered, the mark about 62% of the canvas width, in the same position on
  every layer.
- Transparent background (real alpha).
```

Background: set a two-stop gradient in Icon Composer from a light tint of the
main color at the top to a slightly deeper tint at the bottom for light
appearance, and a near-black version of the main color for dark (for cobalt:
`#EEF1FF` to `#C9D2FB`, and `#1B2147` to `#0B0F26`). No image is needed.

### P2. Windows 11 app icon

```text
Using the chosen mark and the rules above, make a Windows 11 Fluent style app
icon of it.
- Unplated: the mark itself is the icon, there is no tile behind it.
- Straight-on front view, no perspective.
- Each shape has a subtle gradient at 120 degrees, a little lighter at the top
  left and a little deeper at the bottom right of its own color.
- Light from the top left. A soft, short drop shadow separates the shapes
  where they overlap, and a faint shadow sits under the whole mark.
- The mark fills about 88% of the canvas width.
- It must keep 3:1 contrast against both a white and a near-black background.
- Transparent background (real alpha).
```

The ICO is made from this image at 64 px and up; the 16, 20, 24, 32, 40 and
48 px images are redrawn from the SVG with the shadows left out.

### P3. Linux app icon (GNOME and KDE)

```text
Using the chosen mark and the rules above, make a GNOME (Adwaita) style app
icon of it.
- Simple geometric shapes, not flat: the mark stands on a baseline and shows
  a darker front face below its top surface, about 3% of the image height.
- Light straight from above. Flat colors on flat surfaces, gradients only on
  curved ones. No drop shadow, no outline, no glow.
- The mark does not fill the canvas: about 80% of the width, its bottom on a
  baseline at about 88% of the height.
- Transparent background (real alpha).
```

The symbolic icon is the mark in one flat color, drawn from the SVG; no image
generation is needed.

### P4. ArcForge Unpacker Free

Repeat P1, P2 and P3 with this line added:

```text
Use teal #30D8C8 in place of the main color, a deeper teal #1FB5A6 where the
main color is darker and #6CE8DC where it is lighter. Everything else stays
the same.
```

### D. Document icons

Use the product and the rules blocks, attach the chosen mark, then:

```text
Design the file-type icons that ArcForge (attached: its app mark) gives the
files it opens. There are four families:
1. Archive: many files packed together (ZIP, 7Z, RAR, TAR).
2. Compressed file: one file made smaller (GZ, XZ, ZST).
3. Disk image: the contents of a whole disk (ISO, DMG, VHD).
4. Package: software to install (MSI, PKG, DEB, RPM).

Propose a glyph and a color for each family yourself, and show the four icons
side by side in a 2 x 2 grid on a plain light gray background. Under the
image, explain each choice in one sentence.

Requirements:
- Each icon is a document page in portrait with a small folded corner, front
  view, light from the top left; the glyph sits in its lower half.
- Leave the top third of the page empty: a format label such as "ZIP" is
  added there later. Do not draw any text.
- The glyphs share the shape language of the attached mark (corner radius,
  weight, character); the archive family uses the mark's main color.
- The four must look like one family and be told apart at 16 pixels by
  glyph and color alone.
- Modern, beautiful and uncluttered, like the app mark: few shapes, no
  decoration that does not help tell the families apart.
- No box for archives, no zipper, no books bound by a strap.
```

Then, for each chosen family:

```text
Make the [archive | compressed file | disk image | package] icon from the set
above as one image: the page and its glyph only, centered, the page about 75%
of the canvas height. Transparent background (real alpha). No text.
```

```text
Make only the glyph of the [archive | compressed file | disk image | package]
icon from the set above, without the page: centered, about 60% of the canvas
width, transparent background (real alpha). It is used as a badge on macOS.
```

## Four candidates for review

![Four blue marks. Top row, Vault and Leaves. Bottom row, Spark and Slice.](../../assets/brand/source/generated/2026-12-20-marks-01.png)

| Number | Mark | Idea | What to check at small sizes |
| --- | --- | --- | --- |
| 1 · top left | Vault | The keystone lifts out to open an arch. | The gap around the stone needs to stay open. |
| 2 · top right | Leaves | Three sheets lift together as an archive opens. | Separate the tips so the sheets still read as layers. |
| 3 · bottom left | Spark | An anvil and a spark refer to the forge. | Check that the spark is large enough to stand on its own. |
| 4 · bottom right | Slice | A curved piece lifts off a solid disk. | Keep the cutout visible against both light and dark backgrounds. |

These are shape studies for [#863](https://github.com/stokaro/arcforge/issues/863).
The shipping icons stay in place until the owner chooses a direction.
The sheet uses the [M1 brief](#m1-new-marks-exploration) with a fixed order
so reviewers can refer to each mark by number. Its only input was the text
below. No third-party artwork was used.

<details>
<summary>Exact generation prompt</summary>

```text
Brand mark exploration sheet for ArcForge, a desktop archive utility for macOS, Windows and Linux. It opens, browses and extracts compressed archives and disk images. The name joins an arc with a forge. Draw FOUR completely different, genuinely fresh and beautifully economical professional symbols on ONE square artboard, in a precise 2 by 2 grid. All four marks are equally prominent, isolated in their quadrants with generous margins and uniform visual weight, on a single solid near-white background #F6F7F9. NO separators, NO color tiles, NO labels, NO descriptions or typography of any kind. Flat vector identity design, solely solid ultramarine blue #2946F4 and negative space. No strokes, fine lines, lighting, texture, gradient, drop shadow, reflections, mockups or perspective scene. Each silhouette must be immediately clear at 16 pixels. Think of a maker of precision instruments with exceptionally careful optical balance, shapely curves and confident masses of ink, refined little radius at corners, memorable deliberate negative space.
Explore one idea per mark, very different silhouettes. Upper left: a solid sculptural arch with a single floating cut keystone lifting out of its crown, an elegant vault opening. Upper right: a sweeping curl of two or three flat stacked sheets peeling up as one in a single flowing gesture, an archive opening. Lower left: a squat confident blacksmith's anvil cut out of positive and negative space with a single bright diamond-shaped spark above its bed. Lower right: a bold circular cutaway, like a round forged ingot with a smooth flat slice sliding free, revealing the layer beneath. Invent precise, distinctive geometry for each. The four should look like four confident original brands. Do not depict letters, numbers, arrows, a cube, a box, zipper, book, strap, folder, keys, devices or a watermark. Do not imitate any existing product logo or trademark. Image aspect ratio 1:1.
```

</details>

## Record of generations

| Date | Prompt | Model shown by ChatGPT | Settings | Kept file | Notes |
| --- | --- | --- | --- | --- | --- |
| 2026-12-20 | [M1, round 1](#four-candidates-for-review) | ChatGPT `gpt-image` (from the embedded provenance) | Square, opaque, 1254 × 1254 output | [Original sheet](../../assets/brand/source/generated/2026-12-20-marks-01.png) | For review. No selection yet. |
| 2026-12-20 | [Compression studies](icon-studies.md#original-art) | ChatGPT `gpt-image` (embedded provenance) | Square, opaque, 1254 × 1254 output | [Original sheet](../../assets/brand/source/generated/2026-12-20-marks-02.png) | Options 5–8 for owner review. |
| 2026-12-20 | [Spring studies](icon-studies.md#spring-study-source) | ChatGPT `gpt-image` (embedded provenance) | Square, opaque, 1254 × 1254 output | [Original sheet](../../assets/brand/source/generated/2026-12-20-marks-03.png) | Options 9–12 for owner review. |
| 2026-12-20 | [Binding and release](icon-comparison.md#sources-and-reproduction) | ChatGPT `gpt-image` | Opaque, 1254 × 1254 | [Original sheet](../../assets/brand/source/generated/2026-12-20-marks-04.png) | Options 13–16. |
| 2026-12-20 | [Simplification studies](icon-comparison.md#sources-and-reproduction) | ChatGPT `gpt-image` | Three opaque 1254 × 1254 sheets | [5–8](../../assets/brand/source/generated/2026-12-20-simplifications-05.png), [9–12](../../assets/brand/source/generated/2026-12-20-simplifications-06.png), [13–16](../../assets/brand/source/generated/2026-12-20-simplifications-07.png) | Three simplifications for each object. |

Kept images go under `assets/brand/source/generated/` with the date in the
name. The owner's choice of mark and document icon system is recorded here
with its date.

## Rights

OpenAI's [terms of use](https://openai.com/policies/eu-terms-of-use/) assign
the output to the user, and note that other users may receive similar output.
The [brand README](../../assets/brand/README.md) names the model and these terms as the origin of each
generated image, and the redrawn SVGs as ArcForge's own work. No third-party
artwork is used.
