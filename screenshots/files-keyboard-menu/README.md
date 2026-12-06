# Files keyboard context menus

Focus a folder or archive in Files, then press Shift+F10 or the Menu key to open its context menu. Escape dismisses the menu and restores focus to that row. The selected archive entry stays selected until an action changes the selection.

## macOS 26 ARM64

In a 1280 × 800 point light-theme workspace at 1× on macOS 26.7.2, the driver found the named Replay Library folder in AppKit accessibility and focused it. Quartz Shift+F10 opened the app-owned menu. Quartz Escape returned focus to the same folder and the ZIP bytes stayed unchanged.

| Original frame | Observed state |
| --- | --- |
| [Folder menu](macos/01-files-keyboard-menu.png) | AppKit pop-up menu shows Finder and pinned-folder actions |
| [Workspace after Escape](macos/02-focus-restored.png) | The focus ring surrounds Replay Library |

## Windows Server 2025 x64

The light-theme run used Windows build 26100 at 96 DPI. UI Automation focused Documents in a 902 × 601 pixel ArcForge window with native chrome. The driver sent Win32 keyboard input and verified that the pop-up menu belonged to ArcForge's process. After each dismissal, UI Automation reported focus on Documents and one selected archive entry. The ZIP bytes were unchanged.

| Original frame | Observed state |
| --- | --- |
| [Shift+F10 and Menu key](windows/01-folder-menu.png) | Win32 pop-up menu for Documents, including the checked Show archive count item. The two captures are identical. |
| [Workspace after Escape](windows/02-focus-restored.png) | The focus ring surrounds Documents. `Guide.txt` is still selected and its preview is visible. |

## Linux Wayland

GNOME Shell 46 on Ubuntu 24.04 ARM64 and Plasma 6.6.7 on Ubuntu 26.04 x64 ran in light appearance at 1×. Both compositors reported a Wayland buffer scale of 1 and a fractional-scale factor of 120/120. The driver requested a 1180 × 690 point workspace. The 1600 × 1000 pixel desktop captures include the compositor-owned window chrome and the Files popup.

AT-SPI focused Documents, then the open `FilesDemo.zip`. Shift+F10 opened the folder menu, and Escape returned focus to Documents. The Menu key opened the archive row menu while leaving `Guide.txt` selected. Choosing Show Archive Info with the arrow and Return keys cleared that selection and showed the archive summary. Both runs verified unchanged ZIP bytes.

| Desktop | Folder after Shift+F10 | Archive after the Menu key |
| --- | --- | --- |
| GNOME | [Folder menu](gnome/01-folder-keyboard-menu.png) | [Archive menu](gnome/02-archive-keyboard-menu.png) |
| Plasma | [Folder menu](plasma/01-folder-keyboard-menu.png) | [Archive menu](plasma/02-archive-keyboard-menu.png) |

## Reproduce

The macOS [job](https://github.com/stokaro/arcforge/actions/runs/47682148394/job/146185434218) built product commit `3c59b8c72a07caae99b34f75ecec716e5b552da4` with `cargo build --locked --target aarch64-apple-darwin -p arcforge` and launched it from a signed test bundle. The [original macOS artifact](https://github.com/stokaro/arcforge/actions/runs/47682148394/artifacts/16001810515) includes the observed menu surface, workspace, scale, and focus result.

The Windows [job](https://github.com/stokaro/arcforge/actions/runs/47679547162/job/146177142969) built product commit `9a8623efeec9f06443e2491465cd8ebf94acf9a3` with `cargo build --locked --target x86_64-pc-windows-msvc -p arcforge`. The [replay workflow](https://github.com/stokaro/arcforge/blob/0bea6096d5612c6bcdafa148bb93fa2538d44456/.github/workflows/files-keyboard-menu-replay.yml) generates `FilesDemo.zip` with `Guide.txt` and `Notes.txt` and launches ArcForge with an isolated settings directory. The [original artifact](https://github.com/stokaro/arcforge/actions/runs/47679547162/artifacts/16000552409) includes the fixture, capture records, and result.

The [Linux replay](https://github.com/stokaro/arcforge/actions/runs/47680350270) built the same source with `cargo build --locked --target "$TARGET" -p arcforge` for `aarch64-unknown-linux-gnu` on GNOME and `x86_64-unknown-linux-gnu` on Plasma. The [GNOME artifact](https://github.com/stokaro/arcforge/actions/runs/47680350270/artifacts/16000871651) and [Plasma artifact](https://github.com/stokaro/arcforge/actions/runs/47680350270/artifacts/16000494099) include the original captures and Wayland traces.
