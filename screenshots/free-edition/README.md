# Free macOS edition

These pictures are from before the [three levels](../../docs/levels.md)
([#1161](https://github.com/stokaro/arcforge/issues/1161)). The edition opens fewer
formats now and does not change archives, so the toolbar, the menus, New Archive and
the RAR archive look different. New pictures have not been taken yet.

The free edition of the macOS application
([#784](https://github.com/stokaro/arcforge/issues/784)), which leaves out [a list
of features](../../docs/decisions/build-variants.md#what-the-free-edition-has). The
pictures show that a command it does not have is absent and not dimmed. Windows
and Linux have no free edition, so there are no pictures of them.

macOS 26.6.2 (25G83) and 15.7.7 (24G720) on ARM64, each in a new copy of a virtual
machine of [`scripts/macos_test_vm.py`](../../docs/development.md#macos-test-vms)
that was deleted afterward. These are not GitHub-hosted runners. The application is
the one in the ZIP that `cargo xtask package --target aarch64-apple-darwin --variant
free` made from a clean checkout of `dec53962` with the macOS 27.2 SDK;
`BUILD-INFO.json` names the commit and the variant.

The display is a virtual one of 1480 × 960 points at 2×, with a plain desktop color.
The archive window is 1280 × 800 points, Settings 800 × 540. The pictures of the
archive window, Settings and About have the title bar of the system and no shadow;
the others are parts of the desktop. The appearance of the system was light or dark,
and ArcForge followed it. Notification Center was off, so that no banner covers a
window.

| Scene | macOS 26 | macOS 15 |
| --- | --- | --- |
| The archive window with its toolbar | [light](macos/26/light/01-archive-window.png), [dark](macos/26/dark/01-archive-window.png) | [light](macos/15/light/01-archive-window.png), [dark](macos/15/dark/01-archive-window.png) |
| File menu: no New Archive with Preset and no Update from Disk | [light](macos/26/light/02-menu-file.png), [dark](macos/26/dark/02-menu-file.png) | [light](macos/15/light/02-menu-file.png), [dark](macos/15/dark/02-menu-file.png) |
| Edit menu: no Rename and no Select by Filter | [light](macos/26/light/03-menu-edit.png), [dark](macos/26/dark/03-menu-edit.png) | [light](macos/15/light/03-menu-edit.png), [dark](macos/15/dark/03-menu-edit.png) |
| View menu | [light](macos/26/light/04-menu-view.png), [dark](macos/26/dark/04-menu-view.png) | [light](macos/15/light/04-menu-view.png), [dark](macos/15/dark/04-menu-view.png) |
| Go menu | [light](macos/26/light/05-menu-go.png), [dark](macos/26/dark/05-menu-go.png) | [light](macos/15/light/05-menu-go.png), [dark](macos/15/dark/05-menu-go.png) |
| Window menu | [light](macos/26/light/06-menu-window.png), [dark](macos/26/dark/06-menu-window.png) | [light](macos/15/light/06-menu-window.png), [dark](macos/15/dark/06-menu-window.png) |
| Help menu: "extract" in AppKit's search field finds no preset | [light](macos/26/light/07-menu-help.png), [dark](macos/26/dark/07-menu-help.png) | [light](macos/15/light/07-menu-help.png), [dark](macos/15/dark/07-menu-help.png) |
| Context menu of a file: no Cut, no Rename and no automatic saves from an editor. Preferred App is what the full edition calls Preferred Editor | [light](macos/26/light/08-context-menu.png), [dark](macos/26/dark/08-context-menu.png) | [light](macos/15/light/08-context-menu.png), [dark](macos/15/dark/08-context-menu.png) |
| The Extract menu of the toolbar: no presets | [light](macos/26/light/09-toolbar-extract-menu.png), [dark](macos/26/dark/09-toolbar-extract-menu.png) | [light](macos/15/light/09-toolbar-extract-menu.png), [dark](macos/15/dark/09-toolbar-extract-menu.png) |
| Settings: no Filters and no Presets page | [light](macos/26/light/10-settings-pages.png), [dark](macos/26/dark/10-settings-pages.png) | [light](macos/15/light/10-settings-pages.png), [dark](macos/15/dark/10-settings-pages.png) |
| Settings > Formats: RAR has no "create" and no "edit" | [light](macos/26/light/11-settings-formats.png), [dark](macos/26/dark/11-settings-formats.png) | [light](macos/15/light/11-settings-formats.png), [dark](macos/15/dark/11-settings-formats.png) |
| New Archive, the review: nothing about encryption | [light](macos/26/light/12-new-archive-review.png), [dark](macos/26/dark/12-new-archive-review.png) | [light](macos/15/light/12-new-archive-review.png), [dark](macos/15/dark/12-new-archive-review.png) |
| New Archive, the formats: ZIP, the TARs and one file on its own. The saved default preset for 7z is not used | [light](macos/26/light/13-new-archive-formats.png), [dark](macos/26/dark/13-new-archive-formats.png) | [light](macos/15/light/13-new-archive-formats.png), [dark](macos/15/dark/13-new-archive-formats.png) |
| About ArcForge | [light](macos/26/light/14-about-arcforge.png), [dark](macos/26/dark/14-about-arcforge.png) | [light](macos/15/light/14-about-arcforge.png), [dark](macos/15/dark/14-about-arcforge.png) |
| A RAR archive: Add, Delete and New Folder are off, and the Information page says why | [light](macos/26/light/15-rar-read-only.png), [dark](macos/26/dark/15-rar-read-only.png) | [light](macos/15/light/15-rar-read-only.png), [dark](macos/15/dark/15-rar-read-only.png) |

[`capture_macos_settings_activity.swift`](../../scripts/capture_macos_settings_activity.swift)
makes them when its third argument is `free-edition`. It runs only where
`GITHUB_ACTIONS` and `RUNNER_ENVIRONMENT` say that the desktop is a disposable one,
from the root of a checkout, and uses the keyboard. A step of `report.json` says
where it used a right click or the accessibility action, and a click after the
Extract menu returns the keyboard to the list. The PNG files were recompressed
without a change to a pixel. `Trip Photos.zip` is written by
the script, and `Field Data.rar` is a copy of
[`multifile.rar`](../../tests/fixtures/rars/rar50/multifile.rar).

`report.json` of [macOS 26](macos/26/report.json) and [macOS
15](macos/15/report.json) has the items of each menu with its submenus. The script
stops with an error when one of them names a command, a page or a format that the
edition does not have.

- Before the run, `arcforge-cli` of the package saved a preset for 7z and made it
  the default, and the settings file got a filter, as the full edition leaves them.
  New Archive started with ZIP, and afterward the presets, the default and the
  filters in the file were the same (`settings_of_the_full_edition` and
  `settings_after_the_free_edition` in the report).
- The review of New Archive still offers Options…, which opens the ZIP and TAR
  options.
- On macOS 26 the accessibility tree has a separator after the last item of the
  Extract menu that is not drawn. ArcForge does not add it.

File > Rename… and Move To… are for the archive's own file, not for files in it.
The toolbar has every button of the full edition, because none of them is for
something on the list.

These menu captures cover Apple silicon. They do not measure VoiceOver or
macOS 11 to 14.

## Checking the shipped variants

The [Apple silicon](https://github.com/stokaro/arcforge/actions/runs/49661228156/artifacts/16938382481)
and [Intel](https://github.com/stokaro/arcforge/actions/runs/49661228156/artifacts/16942050134)
development packages at `3fe946241d6c` both identify the GitHub build as
`free` in the ZIP and inside the application. Each disk image report identifies
the same build and records an ad hoc signature. The ZIP and disk image
checksums match their reports. Each architecture passed 24 package checks
and 113 CLI cases. The separate [full build](https://github.com/stokaro/arcforge/actions/runs/49661228156/artifacts/16938391654)
passed those checks on Apple silicon.

The [command table](../../crates/ui-egui/src/tests/commands.rs) lists the
commands of each edition. The [settings test](../../crates/ui-egui/src/tests/preset_use.rs)
writes a filter and a default preset with a post action in the full edition,
then uses Free to change a shared preference and reset it. It compares all
saved values after each write.
