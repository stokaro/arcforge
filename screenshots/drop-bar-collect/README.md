# Drop Bar and Collect Mode

[Issue #103](https://github.com/stokaro/arcforge/issues/103) adds drop targets for Test and chosen presets to the empty window, and Collect Mode, which gathers files copied in other apps into one new archive ([decision](../../docs/decisions/drop-bar.md)).

## Dragging from a file manager

In the Full edition, start with an empty workspace and two saved presets in
the Drop Bar. Drag `Review.zip` from the file manager to **Test**, keep the
pointer still and release. Acknowledge the report. Drag `Checklist.txt` to
**Make ZIP**, cancel the review, then drag `Review.zip` to **Unpack** and
cancel the destination panel. All the captures below show actual desktops
and include their window frames. Each pair shows the pointer held over the
target, then the window that opened on release.

| File manager | Empty window | Test | Make ZIP | Unpack |
| --- | --- | --- | --- | --- |
| Finder | [Targets](finder/01-ready.png) | [Hover](finder/02-test-hover.png) · [Report](finder/03-test-result.png) | [Hover](finder/04-create-hover.png) · [Review](finder/05-create-review.png) | [Hover](finder/06-extract-hover.png) · [Destination](finder/07-extract-destination.png) |
| File Explorer | [Targets](explorer/01-ready.png) | [Hover](explorer/02-test-hover.png) · [Report](explorer/03-test-result.png) | [Hover](explorer/04-create-hover.png) · [Review](explorer/05-create-review.png) | [Hover](explorer/06-extract-hover.png) · [Destination](explorer/07-extract-destination.png) |
| Files | [Targets](gnome-wayland/01-ready.png) | [Hover](gnome-wayland/02-test-hover.png) · [Report](gnome-wayland/03-test-result.png) | [Hover](gnome-wayland/04-create-hover.png) · [Review](gnome-wayland/05-create-review.png) | [Hover](gnome-wayland/06-extract-hover.png) · [Destination](gnome-wayland/07-extract-destination.png) |
| Dolphin | [Targets](plasma-wayland/01-ready.png) | [Hover](plasma-wayland/02-test-hover.png) · [Report](plasma-wayland/03-test-result.png) | [Hover](plasma-wayland/04-create-hover.png) · [Review](plasma-wayland/05-create-review.png) | [Hover](plasma-wayland/06-extract-hover.png) · [Destination](plasma-wayland/07-extract-destination.png) |

**Mac.** An ad hoc Full release at `275fecfd4` ran on macOS 26.6.2 ARM64
in a fresh VM at 1920 × 1080, 1×, light appearance. Finder was in icon view.
Test reported success. Make ZIP presented the creation review. Unpack
presented the system folder picker. Both inputs matched their original bytes
after the two cancellations.

**Windows.** The [desktop replay](https://github.com/stokaro/arcforge/actions/runs/50653011913/job/156298596984)
used the [Full MSI](https://github.com/stokaro/arcforge/actions/runs/50647268433)
at `c8c55d0c7` on Windows 11 Enterprise 25H2 ARM64, build 26200.10251, at
1024 × 768 and 96 DPI, light appearance. File Explorer was in Details view.
Test reported both entries intact and offered only **OK**. Make ZIP opened
the review for one file. Unpack opened the destination picker. Both files
matched their original hashes after canceling the review and the picker.

**Linux.** Ubuntu 26.10 ARM64 at 100% in nested Wayland sessions. GNOME Shell
51 with Files ran at 1500 × 900. Plasma 6.7.5 with Dolphin ran at 1600 × 1000.
Each session used a light ArcForge window and a dark file manager. The debug
binaries were built with `cargo build --locked -p arcforge -p arcforge-cli`
from the product code at `255f6b0f7`. The two desktops received
pointer presses, motion and releases. An initial capture on GNOME at
`457f8d1e9` showed the central drop area lit until the pointer moved again.
The pointer can now stop on the tile before Files sends the paths. The
completed test presents one **OK** button on both desktops. No action
remains for a Cancel button.

### Reproduce the drops

Create the [small review archive](../desktop-control-review/fixtures.py)
with `python3 screenshots/desktop-control-review/fixtures.py samples`.
Copy `samples/Review.zip` and a new `Checklist.txt` with the line
“Update the survey schedule.” into an otherwise empty folder. Use a fresh
settings directory. The following `settings.json` makes the workspace and
targets reproducible with `ARCFORGE_PORTABLE_HOME` pointing to that directory.

```json
{
  "appearance": "light",
  "window": {
    "width": 950,
    "height": 700
  },
  "pane_sizes": {
    "favorites": 175,
    "inspector": 250
  },
  "favorites_visible": false,
  "inspector_visible": false,
  "presets": [
    {
      "id": "desk-zip",
      "name": "Make ZIP",
      "value": {
        "version": 1,
        "kind": "create",
        "format": "zip"
      }
    },
    {
      "id": "desk-extract",
      "name": "Unpack",
      "value": {
        "version": 1,
        "kind": "extract"
      }
    }
  ],
  "drop_bar_presets": {
    "desk-zip": true,
    "desk-extract": true
  }
}
```

Check the ZIP and the text file against their original bytes after canceling.
The test reads the ZIP in place. The creation review has one item and uses
the ZIP preset. The extraction preset asks for a destination. Neither canceled
operation creates output.

## macOS 26

The full, ad hoc signed ARM64 `ArcForge.app` from `cargo xtask package --release` at `dacdaee7d` ran from /Applications in a disposable Tart VM with macOS 26.6.2 (25G83), light appearance. The frames are unedited 1920 × 1080 desktop PNGs at 1×, with the native menu bar, window and alerts. The script made `~/Samples/Field.zip` with `arcforge-cli create` from `README.md`, `Schedule.html` and `notes.txt`, opened it with `open -a`, and drove the app through System Events: arrow keys in the list, and the File and Edit menus of the menu bar.

| Scene | Observed behavior |
| --- | --- |
| [Empty window](macos-26-arm64/01-empty-window-drop-bar.png) | After File → Close Archive, "Or drop on" shows the Test tile under the drop area. No preset has Show in the Drop Bar on, so Test is the only tile. |
| [Collect Mode on](macos-26-arm64/02-collect-mode-on.png) | File → Collect Copied Files: the window lists what is collected, with Stop Collecting and a disabled Create Archive… while the list is empty. |
| [Two copied files](macos-26-arm64/03-two-copied-files.png) | `README.md` and `notes.txt` copied in Finder with Command-C appear with their folders; the subtitle counts them. |
| [New Archive](macos-26-arm64/04-new-archive-from-collection.png) | File → New Archive from Collection… opens New Archive with "2 items selected"; it was canceled, and the files stayed where they were. |

See [the Finder replay](#dragging-from-a-file-manager) for the corresponding drops.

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

The capture controller puts `Agenda.txt` and `Collect inputs/Itinerary.txt` on the platform's file clipboard, as File Explorer and a file manager do, and Collect Mode lists both with their folders. New Archive from Collection… opens the platform's own New Archive with "2 items selected". This earlier run covered Collect Mode. See [the file manager captures](#dragging-from-a-file-manager) for the Drop Bar.
