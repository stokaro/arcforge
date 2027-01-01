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
| 3 | Create an archive in one window / Новый архив в одном окне | [Short form](../screenshots/p1-desktop/README.md#short-and-full-forms-on-macos-26) | New Archive with the selected file count, name, folder, format and Create visible together |
| 4 | Inspect files before extracting / Просмотр перед распаковкой | [Archive views](../screenshots/archive-views/README.md) | A supported preview of synthetic content, with the selected file visible in the archive |
| 5 | Rename, undo and save a copy / Переименуйте и сохраните копию | [ZIP editing](../screenshots/zip-editing/README.md), [ZIP rename](../screenshots/zip-rename/README.md) | A staged rename with a clear edited state; verified Save As behavior in the submitted edition |
| 6 | Open password-protected archives / Архивы с паролем | [RAR password scenes](../screenshots/rar-support/README.md) | Native password sheet of an encrypted ZIP, 7z or RAR with the password hidden |

Use the image fixture for both apps. Expand Photos and select Color-study.png
to show the inspector. The icon comparison fixture includes an unknown file
type reserved for tests. In New Archive, check the selected inputs and
collapse the list to its one-line summary before capturing the short form.

Identify any feature that requires a purchase in the screenshot that shows
it ([guideline 2.3.2](https://developer.apple.com/app-store/review/guidelines/#2.3.2)).
For example, the staged rename requires Pro or Ultimate. Opening an encrypted
ZIP is available without a purchase. Check each caption against the
[levels](../docs/levels.md) of the signed candidate.

The automated rehearsal uses **Check the saved copy** / **Проверьте
сохранённую копию** as an alternative sixth scene. It shows the native
Test Archive result for a two-entry ZIP. Choose one sixth scene for the
signed build and verify that exact operation.

Captions are suggestions for optional surrounding artwork, not required overlays.
Use the final application's actual UI language; Russian product-page text does
not authorize a translated mockup of an English interface.

## ArcForge Unpacker

Use the scenes from [the free listing](free-listing.json) with the
[Unpacker development gallery](../screenshots/unpacker-free/README.md) as
the reference. Start with the [empty window](../screenshots/p1-desktop/README.md#unpacker-listing-at-2)
and verify that the single ArcForge link and its icon are visible.
Capture the free candidate browsing `Trip Photos.zip`, previewing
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

The [rehearsal of December 27, 2026](https://github.com/stokaro/arcforge/actions/runs/52101424273)
used the packages of source `3da56dbad` on macOS 26 and captured every scene of
both apps with the six-step New Archive window. The text below describes the
first rehearsal, whose scenes are the same apart from that window.

The current replay includes a 2× capture of Unpacker before any file opens.
It verifies the accessible name of the single ArcForge link without following
it. A pull request that triggers this workflow with the `ci-screenshots` label
runs the same capture as the manual option below.

Run **Mac App Store development candidates** with `capture_listing_reference`
enabled to capture both products from the verified ARM64 packages built in that
same workflow. Jobs use separate hosted macOS desktops and verify the bundle
variant, source revision, signature, and App Sandbox entitlement before launch.

The replay sets a neutral wallpaper on an isolated virtual display. It checks
all four corners of each image for that background under the native window
shadow. The original is an OS-composited PNG. The companion JPEG has the same
2880 × 1800 pixels and no alpha channel. The workflow records both sizes, sampled
corner colors, window geometry, backing scale, fixture, and product in
`report.json`.

The rehearsal used development packages from `e78f77dca328` and observer
`51177c4f9` on macOS 26.7.3 (25G342) ARM64. Each edition browsed a ZIP with an
expanded Documents folder and an image in the inspector, then opened a separate
text preview.

Paid ArcForge picked `Overview.txt` and `Palette.txt` in the system open
panel, showed both entries in the ZIP review, and created `Design Brief.zip`
through the system Save panel. The destination stayed empty until Save. The
replay renamed `Overview.txt` to `Exhibition Notes.txt`, captured the edited
state, checked Undo and Redo, and saved `Design Brief Revised.zip` through
Save As. An independent ZIP reader verified entry names, CRCs, and payloads
after each write. The original ZIP, sample archive, and input files kept their
bytes. The replay captured the selected extraction options and verified
that only `Exhibition Notes.txt` was extracted with the exact source bytes.
It then ran Test Archive on the edited ZIP. The [result sheet](../screenshots/mac-app-store-access/README.md#test-archive-after-save-as)
reported both entries intact. Both ZIPs were byte-identical to their
respective states before extraction.

Unpacker previewed `Captions.txt`, selected `Route.txt` from
`Field Notes.tar.gz`, used the system destination panel, and captured the
extraction options and completion. Before confirming extraction, the output
folder was empty. Afterward, it contained only `Route.txt` with the original
bytes. Unpacker preserved its ZIP and TAR.GZ. The workspace stayed at
1440 × 900 points on a 2× display.
[Paid ArcForge originals and exports](https://github.com/stokaro/arcforge/actions/runs/49656119867/artifacts/16933109398) ·
[Unpacker originals and exports](https://github.com/stokaro/arcforge/actions/runs/49656119867/artifacts/16934982698).

Before submission, repeat the selected scenes with the signed candidates.
The password-protected archive option remains uncaptured.
