# Store screenshot plan

Capture the actual Mac App Store candidate after sandbox verification. Target
**2880 × 1800 pixels**, 16:10, PNG. Apple also accepts 1280 × 800,
1440 × 900 and 2560 × 1600 for Mac screenshots. Use six images; Apple's accepted
range is 1–10 screenshots. Preserve readable native controls and complete dialogs.

The following references are real existing application captures. They establish
useful scenes and fixtures, but come from earlier development builds. They are
not final App Store assets and must not be relabeled as store-build evidence.

| Order | Scene and proposed caption | Source/reference | What the final shot must show |
| --- | --- | --- | --- |
| 1 | Browse archives like folders / Архивы как папки | [Desktop workspace](../screenshots/desktop-workspace/README.md) | One ZIP open, folders expanded, readable filenames, selected sample image or text and the inspector |
| 2 | Extract only what you need / Распакуйте нужные файлы | [Native archive workflow](../screenshots/native-archive-workflow/README.md) | A small selection and the actual native destination/operation UI, without a permission error |
| 3 | Create an archive in a few steps / Создайте новый архив | [Creation contract](../docs/zip-browser.md#creating-an-archive), [RAR scenes](../screenshots/rar-support/README.md) | The reviewed inputs and chosen ZIP format; every action button fits in the frame |
| 4 | Inspect files before extracting / Просмотр перед распаковкой | [Archive views](../screenshots/archive-views/README.md) | A supported preview of synthetic content, with the selected file visible in the archive |
| 5 | Rename, undo and save a copy / Переименуйте и сохраните копию | [ZIP editing](../screenshots/zip-editing/README.md), [ZIP rename](../screenshots/zip-rename/README.md) | A staged rename with a clear edited state; verified Save As behavior in the submitted edition |
| 6 | Open password-protected RARs / Открывайте RAR с паролем | [RAR password scenes](../screenshots/rar-support/README.md) | Native RAR password sheet with the password hidden; do not imply encrypted ZIP or 7z support |

Captions are suggestions for optional surrounding artwork, not required overlays.
Use the final application's actual UI language; Russian product-page text does
not authorize a translated mockup of an English interface.

## ArcForge Unpacker Free

Use the scenes from [the free listing](free-listing.json) with the
[Unpacker Free development gallery](../screenshots/unpacker-free/README.md) as
the reference. Capture the free candidate browsing `Trip Photos.zip`, previewing
`Captions.txt`, and extracting only `Route.txt` from `Field Notes.tar.gz`. The
native replay draws both test archives from synthetic fixtures. On the final
candidate, reproduce the selected scope, destination choice, and completion,
then choose a frame where the scope and the result are legible. Retain the
original capture and record the candidate source, macOS version, display scale,
appearance, and fixture with each export.

## Repeatable capture

1. Use synthetic sample files and repository-owned artwork. Avoid personal paths,
   real customer data, account information and third-party documents without
   redistribution rights.
2. Start with a clean store-edition profile. Select its sample folder through the
   system panel. Keep access prompts out of unrelated screenshots.
3. Reuse the repository's [native capture workflow](../docs/native-captures.md)
   where applicable, recording the exact candidate commit/build and its sandbox
   configuration. A capture-only debug build is a reference unless it is proven
   representative of the submitted candidate.
4. Save originals under a new `screenshots/app-store/<version>-<build>/` directory
   with source SHA, macOS version, architecture, appearance, scale, fixture and
   per-shot reproduction notes. Do not overwrite historical evidence.
5. Inspect all six images at full size for clipping, text readability, state
   consistency and features absent from the store edition. Export upload copies
   at an accepted size without stretching the application UI.

Source: [Apple screenshot specifications](https://developer.apple.com/help/app-store-connect/reference/app-information/screenshot-specifications/).

## Retina capture rehearsal

Run **Mac App Store development candidates** with `capture_listing_reference`
enabled to capture both products from the verified ARM64 packages built in that
same workflow. Jobs use separate hosted macOS desktops and verify the bundle
variant, source revision, signature, and App Sandbox entitlement before launch.
The original is an OS-composited PNG. The companion JPEG has the same 2880 × 1800
pixels and no alpha channel. The workflow checks both sizes and records the
window geometry, backing scale, fixture and product in `report.json`.

The first successful rehearsal used development packages from `c3f4ffbd2ddf`
and observer `36095cecbb9f` on macOS 26.7.3 (25G342) ARM64. Each product browsed
a synthetic ZIP with an expanded Documents folder and an image in the inspector,
then opened its text preview in a separate window. Both windows were 1440 × 900
points on a 2× display. The source archives retained their bytes.
[Paid ArcForge originals and exports](https://github.com/stokaro/arcforge/actions/runs/49612019745/artifacts/16912339745) ·
[Unpacker Free originals and exports](https://github.com/stokaro/arcforge/actions/runs/49612019745/artifacts/16914032576).

These two scenes per edition are development references. Before submission,
complete the remaining product scenes, use a neutral desktop background around
the rounded window corners, and repeat capture from the signed candidates.
