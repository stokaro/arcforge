# Archive context menus

The list's context menus come from the platform (#162, #178). On macOS the
menu is an AppKit `NSMenu`, on Windows a Win32 popup menu, and on Linux
ArcForge draws it the way GTK menus look. Three scenes:

- **Row menu.** Right-click the selected `Guide.txt`.
- **Folder menu.** Right-click below the rows. The selection clears and the
  menu acts on the open folder.
- **Row outside the selection.** Select one file and right-click another.
  On macOS the selection stays and the clicked row gets a ring, as Finder
  does. Windows and Linux select the clicked row, as Explorer and GNOME
  Files do.

| Scene | macOS 26 ARM64 | Windows x64 | Linux x64 |
| --- | --- | --- | --- |
| Row menu | [window](macos-26-aarch64-apple-darwin/01-row-menu-window.png), [menu](macos-26-aarch64-apple-darwin/01-row-menu.png) | [client](x86_64-pc-windows-msvc/01-row-menu-client.png), [menu](x86_64-pc-windows-msvc/01-row-menu.png) | [client](x86_64-unknown-linux-gnu/01-row-menu.png) |
| Folder menu | [window](macos-26-aarch64-apple-darwin/02-folder-menu-window.png), [menu](macos-26-aarch64-apple-darwin/02-folder-menu.png) | [client](x86_64-pc-windows-msvc/02-folder-menu-client.png), [menu](x86_64-pc-windows-msvc/02-folder-menu.png) | [client](x86_64-unknown-linux-gnu/02-folder-menu.png) |
| Row outside the selection | [window](macos-26-aarch64-apple-darwin/03-unselected-row-window.png), [menu](macos-26-aarch64-apple-darwin/03-unselected-row-menu.png) | [client](x86_64-pc-windows-msvc/03-unselected-row-client.png), [menu](x86_64-pc-windows-msvc/03-unselected-row-menu.png) | [client](x86_64-unknown-linux-gnu/03-unselected-row-menu.png) |

![The macOS menu for a row outside the selection, with the ring](macos-26-aarch64-apple-darwin/03-unselected-row-window.png)

## Capture details

The images came from
[native CI run 46274737507](https://github.com/stokaro/arcforge/actions/runs/46274737507),
which built the PR #179 merge checkout `33e56bc00f13e1e3e4daa804407fed39989dc972`
of head [`e30ca02`](https://github.com/stokaro/arcforge/tree/e30ca02). The
capture build uses the production Glow renderer with the development-only
`native-capture` feature, in light mode at scale 1.

| Platform | Images | Provenance |
| --- | --- | --- |
| macOS 26.7.2 ARM64 | 1280 × 884 windows with AppKit chrome; each menu alone, cut from the screen at its window bounds | [JSON](macos-26-aarch64-apple-darwin/capture-provenance.json) |
| Windows x64 | 1024 × 768 client areas; each menu alone, copied from the screen at the `#32768` window's bounds, with its items read through UI Automation | [JSON](x86_64-pc-windows-msvc/capture-provenance.json) |
| Linux x64 | 1280 × 800 X11 client areas, the drawn menu included | [JSON](x86_64-unknown-linux-gnu/capture-provenance.json) |

Scenes 11, 39 and 40 of the capture sequence produce these images. Their
validators check:

- the menu items in order, with no stray separators;
- the native menu on macOS and Windows, and the drawn one on Linux;
- on Windows, that UI Automation reports the same items and enabled
  states as the application;
- in scene 40, the selection and the clicked row for each platform.

Known differences:

- The Windows client captures do not show the popup, which is a separate
  window, so its image is next to them.
- Windows hides the access-key underlines until the menu is opened from the
  keyboard, as the system setting asks.
- The macOS menus cover part of the Modified column.
- On Linux the sidebar lists the runner's home folders.

## Reproduce

Run `cargo xtask gui-capture --directory target/native-gui/context-menus` in a
[supported desktop session](../../docs/native-captures.md).
