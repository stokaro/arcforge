# ArcForge identity · Version 1.0

[Read the PDF](ArcForge-Brand-Guide.pdf) · [Open the guide source](guide/index.html) · [Logo files](guide/logos) · [The icon studies](../../docs/design/icon-comparison.md) · [What we learned from eleven archive managers](../../docs/design/icon-studies.md#what-survives-in-other-archive-managers)

![ArcForge](guide/logos/horizontal-color.svg)

The project owner approved this first edition on December 20, 2026. The mark is **15, Curl**. A sleeping orange pangolin curls into a compact ball and a gold pull closes the archive. Keep the nose on the left, the pull at the top and the spaces between the plates clear. The owner also selected the teal pangolin for Unpacker Free and document icons by format on December 20, 2026. Keep square Breeze documents as an optional KDE theme. The guide covers the companion, document system, lettering and website language. Check product claims against the actual release before publication. The previous Thaw, Crystal Clear and Monolith designs remain historical studies.

## Read and use the guide

Open `guide/index.html` in a browser from a checkout. It runs offline. Use Contents, the page selector or the left and right arrow keys. Select a color to copy its value, try the motion study and switch themes on the component page. Browsers can preview a local file in a new tab instead of downloading it. The source remains available beside the guide.

For the site, copy [tokens.css](guide/tokens.css), the [font and its license](guide/fonts), [logos](guide/logos), the needed [illustrations](guide/art) and the [favicons](web). The guide stylesheet belongs to the publication. Use the site variables to build new pages. Serve the font from the same origin. The [JSON](guide/tokens.json) uses the [Design Tokens 2025.10](https://www.w3.org/community/reports/design-tokens/CG-FINAL-format-20251028/) value types. Edit that file, then run `node scripts/icons/sync_tokens.mjs` and `node scripts/icons/sync_tokens.mjs --check`. The basic token colors and the two role mappings live in the same file. Desktop controls keep system type and colors.

Print in a Chromium browser with CSS page size, background graphics, no added headers and no extra margins. For a fixed revision, set the URL query to `?revision=<40 lowercase hex digits>` before printing. PDF asset links go to that GitHub revision. The HTML still uses its offline files. The [social layout](guide/art/social.html) contains two full-size elements. Render `main` at 1200 × 630 and `aside` at 1024 × 1024 CSS pixels at 1× after Onest loads. The [label](guide/art/label.svg) has editable text and uses the same font. Confirm a print proof with the maker.

## Source artwork and deliverables

| Use | Source | Delivery |
| --- | --- | --- |
| App, hero | [Detailed foreground](macos/ArcForge.icon/Assets/Pangolin.png) | Transparent PNG, 1254 × 1254 |
| Separate Unpacker Free app | [Awake companion](macos/ArcForgeUnpackerFree.icon/Assets/Awake.png) | Transparent PNG, 1254 × 1254 |
| Soft relief | [Vector](arcforge.svg) | Scalable paths and gradients |
| Color symbol | [Flat SVG](arcforge-flat.svg) | Site and print |
| One ink | [Symbolic SVG](arcforge-symbolic.svg) | Tinting and stamps |
| Small drawing | [Reduced SVG](arcforge-small.svg) | Below 32 px |
| Associations | [File groups](documents.txt), [macOS](mac-document-types.txt), [Linux](linux-document-types.txt) | Per-type icons, independent of default-app choice |

The export contains 90 extensions in 65 groups. A drawing for a suffix is neither a capability promise nor a registration. Aliases can share a file class. On Windows the MSI references stable negative group IDs in the executable. On Linux the installed desktop theme can supply a MIME icon before `hicolor`. On macOS an existing default app can retain the document icon. See [the release rules](../../docs/release.md).

The new macOS asset catalogs use a system background and one transparent character layer. Finder and the running app take their icon from the same bundle. The [macOS design source](macos/ArcForge.icon/icon.json) and the [companion](macos/ArcForgeUnpackerFree.icon/icon.json) list the active layers. Older art beside them is excluded from the export kit. The artwork appearance sheets in the guide are Icon Composer renders at 256 px and 1×. They are separate from operating system screenshots.

## Rebuild or export

Use Node.js 24 and librsvg's `rsvg-convert`. For a Mac export use Xcode 27.2 with `actool`, Icon Composer, and `iconutil`. The complete Windows resource build uses `llvm-rc`. Regular application builds use the committed files. From the repository root, use a new empty directory for each kit.

```sh
node scripts/generate_app_icons.mjs --kit /path/to/ArcForge-Pangolin
node scripts/generate_app_icons.mjs --llvm-rc /path/to/llvm-rc
```

The first command creates a searchable offline gallery, masters and per-size exports. The second regenerates the shipping files. The kit includes a 17-size Windows ICO from 16 to 256 px, the standard macOS 1× and 2× iconset representations, scalable Linux artwork, favicons, and four SVG drawings for every suffix. Open `index.html` in the kit to inspect the results. The gallery selects the drawing by its width in CSS pixels (small below 32, compact at 32, medium at 48 and full at 96). The browser renders the vector at the display’s pixel density. The PNG files retain their exact pixel dimensions for export. The browser-tab ICO intentionally contains only the small sizes.

## Windows File Explorer

Zipped folders are the Windows default. To switch to the paper artwork on a
per-user installation, choose **Settings → Formats → File Explorer icons →
Documents**. The orange Curl above the zipper identifies the app.
The format label keeps the document palette. Small sizes use a larger Curl
and a simpler zipper.

```sh
node scripts/generate_app_icons.mjs --windows-folders /path/to/ArcForge-Windows-Folders
node --test scripts/icons/windows-folders.test.mjs
```

Open `index.html` in the output directory or `Windows/index.html` in the full
kit. Each extension has its own exports. **Installed in Windows** groups
aliases under the primary extension of the registered file type. For example,
the individual TGZ drawing is available for design work, while Windows shares
the TAR icon across this family. Changing an icon never chooses a default app.

## Optional Linux icon themes

If Files or Dolphin shows the desktop's archive icons, the active theme
found them before it needed `hicolor`. Installing ArcForge, choosing a
default app and selecting an icon theme are independent actions.

The kit includes `Linux/Themes`. Choose **ArcForge Adwaita** or **ArcForge
Breeze** for the document artwork. **ArcForge Breeze Zip** is a comparison
based on [KDE's archive shape](https://develop.kde.org/hig/icons/colorful/mimetype/).
It uses a square with a zipper, monochrome at 16 and 22 px. Each theme
supplies only the archive MIME icons and inherits everything else. The
packages carry the fallback artwork. They do not select a theme for you.

Copy one theme folder to `$XDG_DATA_HOME/icons/` (usually
`~/.local/share/icons/`) and choose it in GNOME Tweaks or Plasma System
Settings. Reopen Files or Dolphin. The override applies to those file
types for the whole desktop, even for files opened with another app.
To undo, choose the previous theme and remove the folder you added.

Rebuild these optional themes alone and check their MIME names and sizes
with Node.js 24.

```sh
node scripts/generate_app_icons.mjs --linux-themes /path/to/Themes
node --test scripts/icons/linux-themes.test.mjs
```

## Provenance

The [production prompts](guide/art/sources.md) record the date, inputs and outputs for the two characters and enamel study. ChatGPT's embedded image provenance identifies `gpt-image`. See OpenAI's [EU terms of use](https://openai.com/policies/eu-terms-of-use/) and [terms of use](https://openai.com/policies/terms-of-use/) for output and similarity provisions. Keep the original rasters for exact reproduction. No competing app's art was incorporated into the new marks. The wordmark, shell motifs, SVG characters, document outlines and pictograms were drawn for ArcForge. The app screenshots belong to the [desktop gallery](../../screenshots/desktop-workspace/README.md).

[Onest](https://github.com/google/fonts/tree/4c1db3aec83c67dd223dd82a68c039cab30917a9/ofl/onest), copyright 2021 The Onest Project Authors, is included under the [SIL Open Font License 1.1](guide/fonts/OFL.txt). The upstream file `ofl/onest/Onest[wght].ttf` at that revision is unchanged apart from the filename. The license travels with the web asset kit. The publication font is independent of the desktop bundles.
