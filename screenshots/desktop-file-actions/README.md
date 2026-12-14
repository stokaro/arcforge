# Desktop file actions

[Issue #56](https://github.com/stokaro/arcforge/issues/56) covers installed archive associations, file manager actions, and setup diagnostics.

## macOS Finder Services

The free, ad hoc signed ARM64 `ArcForge.app` ran on the hosted macOS 15 desktop in light appearance. The frames are unedited 1600 × 1200 desktop PNGs at 1×. The native job built the package from merge checkout `30d6fe1e98bd`, whose tree matches PR head `1f8eb43bb178`. [Native job and artifacts](https://github.com/stokaro/arcforge/actions/runs/49301038355/job/151693687520)

| Scene | Observed behavior |
| --- | --- |
| [Finder Services](macos-arm64/01-finder-archive-services.png) | Finder offers Compress, Extract, and Test for the selected ZIP. |
| [Archive test result](macos-arm64/02-finder-test-result.png) | The cold Test command opens the selected ZIP and verifies its single entry. |
| [Extraction destination](macos-arm64/03-finder-extract-destination.png) | The running app opens the native destination chooser for Extract. The replay cancels the chooser. |
| [Compression selection](macos-arm64/04-finder-compress-selection.png) | Compress starts a separate workspace with both selected text files. The replay cancels before saving. |
| [Desktop Setup](macos-arm64/05-desktop-setup.png) | The native Help dialog reports ZIP Open With, Finder Services, and completion notifications. |

[The Finder replay](../../scripts/check_macos_finder_services.swift) generates the fixtures and invokes the real Finder menu in a disposable desktop session. It checks that an archive name containing a leading hyphen, spaces, and Unicode survives the handoff, that archive-only verbs are unavailable for the two selected text files, and that the source ZIP and its default application remain unchanged.
