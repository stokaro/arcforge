# Drop Bar and Collect Mode

[Issue #103](https://github.com/stokaro/arcforge/issues/103) adds drop targets for Test and chosen presets to the empty window, and Collect Mode, which gathers files copied in other apps into one new archive ([decision](../../docs/decisions/drop-bar.md)).

## macOS 26

The full, ad hoc signed ARM64 `ArcForge.app` from `cargo xtask package --release` at `dacdaee7d` ran from /Applications in a disposable Tart VM with macOS 26.6.2 (25G83), light appearance. The frames are unedited 1920 × 1080 desktop PNGs at 1×, with the native menu bar, window and alerts. The script made `~/Samples/Field.zip` with `arcforge-cli create` from `README.md`, `Schedule.html` and `notes.txt`, opened it with `open -a`, and drove the app through System Events: arrow keys in the list, and the File and Edit menus of the menu bar.

| Scene | Observed behavior |
| --- | --- |
| [Empty window](macos-26-arm64/01-empty-window-drop-bar.png) | After File → Close Archive, "Or drop on" shows the Test tile under the drop area. No preset has Show in the Drop Bar on, so Test is the only tile. |
| [Collect Mode on](macos-26-arm64/02-collect-mode-on.png) | File → Collect Copied Files: the window lists what is collected, with Stop Collecting and a disabled Create Archive… while the list is empty. |
| [Two copied files](macos-26-arm64/03-two-copied-files.png) | `README.md` and `notes.txt` copied in Finder with Command-C appear with their folders; the subtitle counts them. |
| [New Archive](macos-26-arm64/04-new-archive-from-collection.png) | File → New Archive from Collection… opens New Archive with "2 items selected"; it was canceled, and the files stayed where they were. |

The drop on a tile itself needs a drag from Finder, which this script does not do; the unit tests cover the drop positions and their actions.

## macOS 15

The same script and package (`dacdaee7d`) in a disposable Tart VM with macOS 15.7.7 (24G720), light appearance; unedited 1920 × 1080 desktop PNGs at 1×. The scenes behave as on macOS 26; the alerts have macOS 15's centered layout with the app icon.

| Scene | Frame |
| --- | --- |
| Empty window | [01-empty-window-drop-bar.png](macos-15-arm64/01-empty-window-drop-bar.png) |
| Collect Mode on | [02-collect-mode-on.png](macos-15-arm64/02-collect-mode-on.png) |
| Two copied files | [03-two-copied-files.png](macos-15-arm64/03-two-copied-files.png) |
| New Archive | [04-new-archive-from-collection.png](macos-15-arm64/04-new-archive-from-collection.png) |

## Windows and Linux

The scenes come from the labeled CI run [50180609073](https://github.com/stokaro/arcforge/actions/runs/50180609073) on `c088df0f2`: Windows Server 2025 x64 (image `windows-2025-vs2026` 20261207.648, Mesa llvmpipe OpenGL) and Ubuntu 24.04.5 x64 (image `ubuntu-24.04` 20261129.29.1, Xvfb with openbox), 100% scale, light theme, the capture fixture `workspace-demo.zip`. Collect Mode is a client-area PNG (Windows 960 × 640, Linux 1280 × 800); New Archive is the whole window, captured from the desktop. The source after it changes only how the winit copy reads a drag position on Windows, which no scene here uses.

| Scene | Windows | Linux |
| --- | --- | --- |
| Two copied files | [153-collect-mode.png](x86_64-pc-windows-msvc/153-collect-mode.png) | [153-collect-mode.png](x86_64-unknown-linux-gnu/153-collect-mode.png) |
| New Archive | [154-archive-from-collection.png](x86_64-pc-windows-msvc/154-archive-from-collection.png) | [154-archive-from-collection.png](x86_64-unknown-linux-gnu/154-archive-from-collection.png) |

The capture controller puts `Agenda.txt` and `Collect inputs/Itinerary.txt` on the platform's file clipboard, as File Explorer and a file manager do, and Collect Mode lists both with their folders. New Archive from Collection… opens the platform's own New Archive with "2 items selected". The empty window's tiles, and the drop on a tile, are not captured on these systems.
