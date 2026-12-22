# Open a ZIP inside a mounted folder

Press **Ctrl+L**, enter the full path to `Library/Atlas.zip!` and
press **Enter**. **Alt+Left** returns to the parent. Copying `Atlas.zip`
gives you the original ZIP. The [Linux instructions](../../docs/automation.md#read-an-archive-as-a-folder-on-linux)
explain name collisions and limits.

| Step | Files 46.4 | Dolphin 23.08.5 |
| --- | --- | --- |
| Open Library | [![Files shows Atlas.zip as one file](nautilus-01-member.png)](nautilus-01-member.png) | [![Dolphin shows Atlas.zip as one file](dolphin-01-member.png)](dolphin-01-member.png) |
| Enter Atlas.zip! | [![Files shows the CSV and text document](nautilus-02-inside.png)](nautilus-02-inside.png) | [![Dolphin shows the CSV and text document](dolphin-02-inside.png)](dolphin-02-inside.png) |
| Go back | [![Files returns to Library](nautilus-03-back.png)](nautilus-03-back.png) | [![Dolphin returns to Library](dolphin-03-back.png)](dolphin-03-back.png) |
| Paste in a local folder | [![Files selects one copied ZIP of 272 bytes](nautilus-04-copy.png)](nautilus-04-copy.png) | [![Dolphin selects one copied ZIP of 272 bytes](dolphin-04-copy.png)](dolphin-04-copy.png) |

## What the replay checked

[Ubuntu 24.04 x86-64](https://github.com/stokaro/arcforge/actions/runs/50953202673/job/157297416793)
produced these eight frames. [Ubuntu 24.04 Arm64](https://github.com/stokaro/arcforge/actions/runs/50953202673/job/157297416358)
passed the same checks. Both ran FUSE 3.14.0 on X11 with Openbox and
Xvfb. The light desktop is 1300 × 860 at 96 dpi and 100% scale.
The unedited frames include the window controls, the file manager's
location bar, toolbar and file view. The window size request was
1100 × 710. The native labels are readable at full size in both views.
The file manager supplies the sidebar, history and selection. There
is no ArcForge toolbar, inspector or custom file view in this flow.
This replay covers Linux mounts on X11. It does not exercise Wayland,
macOS or Windows.

The source is `b57f89757fde20c89083e971299a4029cf7dad9d`.
The [capture revision](https://github.com/stokaro/arcforge/commit/bd35ae5c2b3cb6d964ebb77f6b1b75bd78283cd5)
adds only the runner workflow. The [desktop script](../../scripts/check_x11_nested_archives.py)
generates `Field Guide.zip`, opens `Library` and verifies the CSV bytes
inside `Atlas.zip!`. It observes one window across Back and checks the
original file URI on the clipboard, the pasted ZIP bytes and the unchanged
outer archive. It closes the window, unmounts and checks that the mount
directory and private files are gone. Closing the window alone leaves
the mount available to other applications.

The [mount tests](../../scripts/verify_linux_archive_mount.py) also cover
duplicate and omitted names, a genuine member ending in `!`, locked
members, depth and capacity limits, and replacing the source while a
reader holds a nested file open.

## Repeat on a disposable Linux desktop

Use the [Linux mount prerequisites](../../docs/development.md#linux-archive-folders)
and the [runner's package list](https://github.com/stokaro/arcforge/blob/bd35ae5c2b3cb6d964ebb77f6b1b75bd78283cd5/.github/workflows/probe-nested-folders.yml).
Run as an ordinary user with access to `/dev/fuse`. The desktop check
needs both file managers, `xclip`, `xdotool`, `xwininfo`, ImageMagick
and Tesseract.

```sh
cargo build --locked -p arcforge-cli
python3 -IBu scripts/verify_linux_archive_mount.py --cli target/debug/afc
root=$(mktemp -d)
ARCFORGE_REPLAY_SCREEN=1300x860 bash scripts/run_linux_desktop_replay.sh \
  x11 "$PWD/target/debug/afc" "$root/replay" "$(git rev-parse HEAD)" \
  check_x11_nested_archives.py
```

Look in `$root/replay/flow` for the PNG files and `replay.json`.
