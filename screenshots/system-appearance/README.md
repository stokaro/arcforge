# Dark appearance

ArcForge in the dark appearance (#173), switched as View > Appearance > Dark
does but without saving the choice. The window, its native controls and the
platform's own alert and menu follow it.

| Scene | macOS 26 ARM64 | Windows x64 | Linux x64 |
| --- | --- | --- | --- |
| 01 Staged changes with README.txt previewed | [window](macos-26-aarch64-apple-darwin/01-dark-staged-changes-window.png) | [client](x86_64-pc-windows-msvc/01-dark-staged-changes-client.png) | [client](x86_64-unknown-linux-gnu/01-dark-staged-changes-client.png) |
| 02 Unsaved-changes alert | [window with sheet](macos-26-aarch64-apple-darwin/02-dark-unsaved-alert-window.png) | [task dialog](x86_64-pc-windows-msvc/02-dark-unsaved-alert.png) | [libadwaita dialog](x86_64-unknown-linux-gnu/02-dark-unsaved-alert.png) |
| 03 Row context menu | [window](macos-26-aarch64-apple-darwin/03-dark-row-menu-window.png), [menu](macos-26-aarch64-apple-darwin/03-dark-row-menu.png) | [Win32 menu](x86_64-pc-windows-msvc/03-dark-row-menu.png) | [client with drawn menu](x86_64-unknown-linux-gnu/03-dark-row-menu-client.png) |

![The dark window on macOS 26 with its AppKit row menu](macos-26-aarch64-apple-darwin/03-dark-row-menu-window.png)

## Capture details

[Native CI run 46288316596](https://github.com/stokaro/arcforge/actions/runs/46288316596),
merge checkout `3f5836528003ef98b92a0f795905263d6c1f4b6a` of PR #184 head
`8607c0b`, fixture `workspace-demo.zip` from
`scripts/generate_ui_fixture.py --images`, dark appearance, scale 1. Scenes
01 to 03 are scenes 41 to 43 of the full capture sequence. The Linux images
came later, from [native CI run 46318824240](https://github.com/stokaro/arcforge/actions/runs/46318824240),
which built the PR #209 merge commit `b88c20f` (tree `edb91ef`, the tree of PR
head `5001a64`). Each
`capture-provenance.json` records the runtime, build, binary and fixture
hashes, and every image's hash, dimensions, scale and theme.

| Platform | Rendered area | Provenance |
| --- | --- | --- |
| macOS 26.7.2 ARM64 | 1280 × 884 window including the AppKit title bar and toolbar; the menu as its own window | [JSON](macos-26-aarch64-apple-darwin/capture-provenance.json) |
| Windows x64 (10.0.26100) | 1024 × 768 client area; the task dialog and the Win32 menu as their own windows | [JSON](x86_64-pc-windows-msvc/capture-provenance.json) |
| Linux x64 (Ubuntu 24.04, X11) | 1280 × 800 client area; the libadwaita alert as its own window, transient for the ArcForge window | [JSON](x86_64-unknown-linux-gnu/capture-provenance.json) |

The harness rejects a dark scene whose client area, native alert (macOS and
Linux) or native menu has a mean luma of 100 or more out of 255, so a light
rendering cannot pass.

Known differences:

- The Windows task dialog stays light: Windows has no dark task dialog.
- The Windows client area excludes the title bar, so the dark title bar is not
  in the image; the Win32 menu shows the dark menu theme.
- Windows renders with Mesa's software OpenGL in CI.
- The Linux row menu is drawn, since a winit window has no toolkit menus; it
  follows the dark palette.

## Reproduce

Run `cargo xtask gui-capture --directory target/native-gui/appearance` in a
[supported desktop session](../../docs/native-captures.md). Scenes 41 to 43
of the full sequence produce these images.

## Pending recapture for #502 menus

On Windows the row menu is now in sentence case: Open in default app,
Extract selected…, New folder and Delete selected. The Windows image of
scene 03 still shows the title case, until the next Windows capture of scene
43 replaces it. macOS and Linux are unchanged.
