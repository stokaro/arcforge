# Direct Mode

[Issue #102](https://github.com/stokaro/arcforge/issues/102) saves each supported edit over the archive at once, through the same verified save as Save.

## macOS 26

The full, ad hoc signed ARM64 `ArcForge.app` from `cargo xtask package --release` at `dacdaee7d` ran from /Applications in a disposable Tart VM with macOS 26.6.2 (25G83), light appearance. The frames are unedited 1920 × 1080 desktop PNGs at 1×, with the native menu bar, window and alerts. The script made `~/Samples/Field.zip` with `arcforge-cli create` from `README.md`, `Schedule.html` and `notes.txt`, opened it with `open -a`, and drove the app through System Events: arrow keys in the list, and the File and Edit menus of the menu bar.

| Scene | Observed behavior |
| --- | --- |
| [Turn on](macos-26-arm64/01-turn-on-alert.png) | File → Direct Mode asks with a native alert, which says each change is saved at once and Undo is not available. |
| [Rename saved at once](macos-26-arm64/02-rename-saved-at-once.png) | After Turn On, Edit → Rename… renamed `Schedule.html` to `Plan.html`. The subtitle reads "Direct Mode: each change is saved at once"; `arcforge-cli list` read `Plan.html` from the file on disk right after. The renamed file stays selected and previewed. |

In the first run the selection was lost after each save, as a normal Save starts with none; `02eb86700` keeps the changed items selected, and this frame is from after it.

## macOS 15

The same script and package (`dacdaee7d`) in a disposable Tart VM with macOS 15.7.7 (24G720), light appearance; unedited 1920 × 1080 desktop PNGs at 1×. The scenes behave as on macOS 26; the alerts have macOS 15's centered layout with the app icon. `arcforge-cli list` read `Plan.html` from the file on disk here too.

| Scene | Frame |
| --- | --- |
| Turn on | [01-turn-on-alert.png](macos-15-arm64/01-turn-on-alert.png) |
| Rename saved at once | [02-rename-saved-at-once.png](macos-15-arm64/02-rename-saved-at-once.png) |

## Other systems

The alert is the platform's own on Windows and Linux; their captures are not taken yet and are listed as open in epic #1.
