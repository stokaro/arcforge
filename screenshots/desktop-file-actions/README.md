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

## Linux Dolphin on KDE

The installed amd64 DEB ran on Debian 13 with Dolphin 25.04.3, KWin 6.3.6 on X11, and Breeze Light. These are unedited 1600 × 1000 desktop PNGs captured at 96 dpi. `cargo xtask package-deb --target x86_64-unknown-linux-gnu --directory BUNDLE_DIR` built and verified the DEB from the CI bundle and its exact checkout `30d6fe1e98bd`, whose tree matches PR head `1f8eb43bb178`. [Linux build and artifact](https://github.com/stokaro/arcforge/actions/runs/49301038355/artifacts/16760433817)

| Scene | Observed behavior |
| --- | --- |
| [Dolphin archive actions](linux-kde/01-dolphin-archive-actions.png) | The **Actions** submenu offers Compress, Extract, and Test for the selected ZIP. |
| [Archive test result](linux-kde/02-dolphin-test-result.png) | With ArcForge closed, Test opens `-Review café.zip` and reports that its entry is intact. |
| [Extraction destination](linux-kde/03-dolphin-extract-destination.png) | Extract finds the already open archive and opens the destination chooser. The frame was captured after raising the chooser, which initially opened behind Dolphin. |
| [Two selected files](linux-kde/04-dolphin-two-files.png) | The context menu offers Compress for the two text files. |
| [Compression selection](linux-kde/05-dolphin-compress-dialog.png) | Compress starts a separate ArcForge workspace and the New Archive dialog reports two selected items. The frame was captured after raising its dialog, which initially opened behind Dolphin. |

To reproduce, install the matching DEB in a disposable KDE session. Make `-Review café.zip` with one `Report.txt` entry, `Draft.txt` containing `draft` and a line break, and `Notes.txt` containing `notes` and a line break. Open their folder in Dolphin, select the ZIP in Details view, and choose **Actions > Test with ArcForge**. Leave the archive open, choose **Extract with ArcForge…** from the same menu, capture the chooser and cancel it. Select the two loose text files, choose **Compress with ArcForge…**, and cancel at New Archive. The source ZIP's bytes matched before and after the two warm actions.

### Foreground activation after the fix

The same KDE/X11 replay used the Linux desktop built with `cargo build --locked -p arcforge` from `61dd4ce9c`. Dolphin supplied an X11 startup timestamp on all three launches. KWin focused the [extraction chooser](linux-kde/06-dolphin-extract-focused.png) for the open archive, then the [two-file compression dialog](linux-kde/07-dolphin-compress-focused.png) in its own workspace. The replay checked each focused window and its owner before capturing it, canceled both dialogs, and confirmed the input ZIP retained its original bytes.
