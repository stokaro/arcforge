# Copy archive entries to Finder

The active Finder window contains the selected `Bundle Notes` folder and
`Guide.txt` file. The ZIP remains open in ArcForge behind it. `Unused.txt`
is visible in the archive and absent from the drop destination.

| macOS | Capture | Native artifact |
| --- | --- | --- |
| 15.8.3 (24H241) | [Finder received the selection](01-macos-15-finder-copy.png) | [ARM64 replay](https://github.com/stokaro/arcforge/actions/runs/49021525521/artifacts/16637615452) |
| 26.7.3 (25G342) | [Finder received the selection](02-macos-26-finder-copy.png) | [ARM64 replay](https://github.com/stokaro/arcforge/actions/runs/49021525521/artifacts/16636957455) |

These are original 1024 × 768 whole-display captures of a light, 1×
GitHub-hosted desktop. They include native window chrome. The
[native replay](https://github.com/stokaro/arcforge/actions/runs/49021525521)
built and ran the debug ArcForge executable with `native-capture` at
`5dca73c32d0a76b2637e3a7a4df5a681b1104dd3`. The artifacts include that source
identity, OS build, executable digest, original ZIP, extracted files and
replay log. The replay verifies the empty directory on the runner. GitHub's
artifact bundle retains files and omits the empty directory.

The [fixture recipe](https://github.com/stokaro/arcforge/blob/3587480bf21255d13c0008aae67d0ab9f9d9bbf0/.github/workflows/probe-macos-archive-drop.yml)
writes original synthetic ZIP entries using Python's standard library. The
[native replay](../../scripts/probe_macos_archive_outbound_drop.swift) uses
Quartz mouse and keyboard events on an isolated hosted desktop. It selects
`Guide.txt` and `Bundle Notes` in a clean ZIP's Outline view and checks three
Finder gestures.

1. Hold the selection over Finder. The destination stays empty. Release and
   compare the list of outputs, file bytes, empty subfolder and source ZIP.
2. Clear the isolated destination. Drag again, press Escape, and check that
   the destination is empty.
3. Drag again in the same window and verify the same outputs and the source
   ZIP byte for byte.

The Finder pass covers one regular file and a folder with a nested file and
an empty directory. Core regressions also cover occupied names and a replaced
output folder. See the [File Explorer replay](../windows-explorer-archive-drop/README.md)
for Windows, and [drops onto apps](../archive-app-drop/README.md) for
delivery to editors and the Dock.

## Name conflict

| macOS | Scene | Native artifact |
| --- | --- | --- |
| 15.8.3 (24H241) | [ArcForge asks before fulfilling the promise](03-macos-15-finder-conflict.png) | [ARM64 replay](https://github.com/stokaro/arcforge/actions/runs/49345470247/artifacts/16788862341) |
| 26.7.3 (25G342) | [Finder shows both Guide files](04-macos-26-finder-kept-both.png) | [ARM64 replay](https://github.com/stokaro/arcforge/actions/runs/49345470247/artifacts/16788742415) |

The [follow-up replay](https://github.com/stokaro/arcforge/actions/runs/49345470247)
built the debug ArcForge executable with `native-capture` at
`283693cbbc9f6f85f3fadcad60af41a59134c98b`. Both captures are original
1024 × 768 whole-display frames from the light 1× desktop with native chrome.
The synthetic target starts with a 27-byte `Guide.txt`. After the first drop,
the replay invokes Cancel and verifies that the target still contains only
the original file. It repeats the gesture, invokes Keep Both, and verifies
the original alongside the extracted 12-byte `Guide 2.txt`. Both runners
check that the source ZIP is unchanged and that no recovery copy remains.

See the [File Explorer replay](../windows-explorer-archive-drop/README.md)
and [Linux Wayland drop replay](../wayland-archive-drop/README.md) for the
receiving file manager's interaction on those platforms.

## Reviewed replacement

| macOS | Scene | Native artifact |
| --- | --- | --- |
| 15.8.3 (24H241) | [Replace confirmation with Cancel as the default](05-macos-15-finder-replace-confirm.png) | [ARM64 replay](https://github.com/stokaro/arcforge/actions/runs/49350962669/artifacts/16791536331) |
| 26.7.3 (25G342) | [Finder shows the replaced file](06-macos-26-finder-replaced-file.png) | [ARM64 replay](https://github.com/stokaro/arcforge/actions/runs/49350962669/artifacts/16789777033) |

The [native replay](https://github.com/stokaro/arcforge/actions/runs/49350962669)
built the debug ArcForge executable with `native-capture` at
`cf6e19ddc6631ad85cebad35389eb58dd72cbc1f`. Both captures are original
1024 × 768 whole-display frames from the light 1× desktop with native chrome.
On both systems, **Review Replacement…** leads to a separate confirmation
while Finder still shows the original 27-byte file. Cancel preserves those
bytes. Replace leaves just the 12-byte `Guide.txt` from the ZIP. The replay
compares the ZIP byte for byte and waits for recovery copies to be cleared.

## Conflicts in a selection

| macOS | Scene | Native artifact |
| --- | --- | --- |
| 15.8.3 (24H241) | [Replace one file after keeping both copies of the other](07-macos-15-finder-mixed-batch.png) | [ARM64 replay](https://github.com/stokaro/arcforge/actions/runs/49354939014/artifacts/16791334536) |
| 26.7.3 (25G342) | [Review the later conflict before writing the first file](08-macos-26-finder-later-name-review.png) | [ARM64 replay](https://github.com/stokaro/arcforge/actions/runs/49354939014/artifacts/16790624681) |

The [native replay](https://github.com/stokaro/arcforge/actions/runs/49354939014)
built the debug ArcForge executable with `native-capture` at
`85a9a8f3bb14e42427d31dd7d94c0c2777d73b8a`. Both captures are original
1024 × 768 whole-display frames from the light 1× desktop with native chrome.
On both systems, the test chose Keep Both for one conflict and confirmed
a replacement for the other. It checked the filename shown in each native
question and inspected each result. A separate replay changed the
reviewed destination after the confirmation appeared and confirmed the
remaining promise did not write. The source ZIP was unchanged.

## App Store folder access

| macOS | Scene | Native artifact |
| --- | --- | --- |
| 15.8.3 (24H241) | [Finder shows the replaced file](09-macos-15-app-store-finder-replaced-file.png) | [App Store replay](https://github.com/stokaro/arcforge/actions/runs/49357204124/artifacts/16794616678) |
| 26.7.3 (25G342) | [Keep Both after the folder grant](10-macos-26-app-store-finder-keep-both.png) | [App Store replay](https://github.com/stokaro/arcforge/actions/runs/49357204124/artifacts/16794142787) |

The [ad hoc signed App Store bundle replay](https://github.com/stokaro/arcforge/actions/runs/49357204124)
at `09927799b8916191a32ad4610651840e2ccfe923` opened the synthetic ZIP
through Launch Services on both releases. Canceling the folder grant left
the destination intact. With a grant, the replay accepted the separate
replacement confirmation, kept both files in a second conflict, and dropped
a file without a name conflict. The ZIP was unchanged. Both captures are
original 1024 × 768 whole-display frames from the light 1× desktop with
native chrome. The artifacts also contain the folder panels and decision frames.

The [follow-up replay](https://github.com/stokaro/arcforge/actions/runs/49358616618)
passed on both releases at `53860fcf6`. It also exercised Keep Both with the
first folder grant in a fresh destination and verified that canceling a
folder-access request preserved the existing destination and source ZIP.
