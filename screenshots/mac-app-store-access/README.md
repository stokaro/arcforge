# ZIP access in the Mac App Store variant

The installed App Store build offers to recover a ZIP when publication of an
edited copy fails. For Extract Beside, the native Allow panel grants access to
the containing folder. The replay verifies that Cancel leaves the folder and
archive unchanged, successful extraction writes both entries, and the saved
grant works after restarting ArcForge.

| System | Recovery offer | Extraction complete |
| --- | --- | --- |
| macOS 15.8.3 (24H241) | [Recovery alert](macos-15/01-save-recovery.png) | [Status and unchanged source](macos-15/02-extracted-beside.png) |
| macOS 26.7.3 (25G342) | [Recovery alert](macos-26/01-save-recovery.png) | [Status and unchanged source](macos-26/02-extracted-beside.png) |

These are original whole-display PNGs, including macOS chrome, from two hosted
Apple silicon runners. The AppKit workspace is about 1,280 × 800 points on a
1,480 × 960 point display at 2× backing scale in light appearance. The recovery
alert stays centered above the dimmed workspace. The extraction result is shown
in the lower-left status bar with the original archive still open.

## Reproduce

1. Build with `cargo xtask package --target aarch64-apple-darwin --variant app-store`
   and check with `cargo xtask verify-package --target aarch64-apple-darwin --variant app-store`.
   Install the ad hoc-signed bundle in Applications and launch it.
2. Create two independent ZIP fixtures named `sample.zip` using Python's
   `zipfile`. Give each `Guide.txt` and `Notes.txt` with the UTF-8 bytes
   `guide\n` and `notes\n`, respectively.
3. Open one fixture using a file grant. Rename `Notes.txt`, deny replacement
   by removing the containing folder's write permission, and save. Restore
   write permission and retry. The report checks source preservation after
   the failure and the renamed entry after retry. The next launch shows the
   native recovery offer for the retained copy from the failed save.
4. Open the other ZIP using a file grant. Run Extract with the Beside preset
   and cancel the containing-folder panel. Start again, choose Allow, and
   accept Extract With Metadata. The completion capture shows two extracted
   files. The replay reads both output payloads, closes ArcForge, and removes
   the fixture's output folder. After a restart it extracts again without
   another grant panel and compares the payloads and original archive again.

The [hosted replay](https://github.com/stokaro/arcforge/actions/runs/49010337046)
packaged source `891923a68ad36d7ea524ddecb5121a1d93652bd6`. This was
`eecc85b36` with the replay-only workflow and driver added. The
[macOS 15 report and captures](https://github.com/stokaro/arcforge/actions/runs/49010337046/artifacts/16633185905)
and
[macOS 26 report and captures](https://github.com/stokaro/arcforge/actions/runs/49010337046/artifacts/16633016166)
record the same clean App Store bundle. The
[capability matrix](../../docs/mac-app-store-capabilities.md) covers the other
App Sandbox operations.

## External editor

The [TextEdit replay](https://github.com/stokaro/arcforge/actions/runs/49524008602/artifacts/16870338026)
used the ad hoc-signed App Store package from clean source `6f7ea9582` and
the driver at `e25e95f48`. It opened a synthetic two-entry ZIP through Launch
Services and used Open in Default App on `Synthetic Editor Notes.txt`.
TextEdit replaced the file in ArcForge's private container session. The source
ZIP stayed byte-identical until ArcForge saved the staged edit, then Python's
`zipfile` confirmed the new text, the untouched entry, and the archive CRCs.

| Scene | Original capture |
| --- | --- |
| Native alert offering to stage the changed copy | [Update watched copy](macos-15/03-editor-update.png) |
| Archive after Save with the updated 56-byte entry and the untouched entry | [Verified ZIP](macos-15/04-editor-saved.png) |

Apple silicon, macOS 15.8.3 (24H241), light appearance. The display is
1,024 × 768 points at 1×. The first capture shows the modal sheet over the
workspace and the second shows the 1,024 × 681 point window with its title bar.
The fixture and input sequence are in `captureAppStoreEditor` in
[`capture_macos_settings_activity.swift`](../../scripts/capture_macos_settings_activity.swift).
