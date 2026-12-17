# Mac App Store listing references, development packages

These are development references for the store pages of
[#638](https://github.com/stokaro/arcforge/issues/638), not store assets. They
were captured before the signed candidate exists and must not be uploaded as
pictures of it. They are kept because the run's artifacts expire on
22 December 2026.

The [capture run](https://github.com/stokaro/arcforge/actions/runs/49656119867)
on the probe branch `probe/app-store-listing-capture` packaged both ad hoc signed
development apps from `e78f77dca328` and drove them with the observer from
`51177c4f9417`: the paid App Store edition (`com.stokaro.arcforge`) and ArcForge
Unpacker Free (`com.stokaro.arcforge.unpacker`). It ran on macOS 26.7.3 (25G342)
on Apple silicon, with a 1,480 × 960 point display at 2× and a 1,440 × 900 point
window in light appearance. Each PNG is the original window capture at
2,880 × 1,800 pixels, the 16:10 size that App Store Connect accepts for Mac
screenshots. The run also made JPEG upload copies, which are not kept here.
`report.json` beside the pictures is the observer's report, with each scene, the
fixture and its SHA-256, and the checks of the run.

## ArcForge, App Store edition

Fixture: `Design Assets.zip`, made by the observer from synthetic files.

| Scene | Capture |
| --- | --- |
| Browse the ZIP, with Image.png selected and previewed in the Inspector | [01](app-store/01-browse-zip-light.png) |
| Preview a text file | [02](app-store/02-preview-text-light.png) |
| Review the contents of a new ZIP before it is written | [03](app-store/03-create-zip-review-light.png) |
| A staged rename: the window says Edited and 1 pending rename or move | [04](app-store/04-rename-zip-entry-light.png) |
| Extract the selected files | [05](app-store/05-extract-selected-zip-light.png) |
| Test Archive on the revised copy | [06](app-store/06-test-revised-zip-light.png) |

## ArcForge Unpacker Free

Fixtures: `Trip Photos.zip` and `Field Notes.tar.gz`, made by the observer.

| Scene | Capture |
| --- | --- |
| Browse the ZIP | [01](unpacker-free/01-browse-zip-light.png) |
| Preview Captions.txt | [02](unpacker-free/02-preview-text-light.png) |
| The options of Extract Selected | [03](unpacker-free/03-extract-selected-options-light.png) |
| The finished extraction | [04](unpacker-free/04-extract-selected-complete-light.png) |

The final pictures come from the signed candidate, in both appearances, as
[the screenshot plan](../../../appstore/screenshots.md) describes.
