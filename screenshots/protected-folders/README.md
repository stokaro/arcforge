# Who can read an unlocked folder?

Opening an encrypted archive in ArcForge and opening it as a folder are
two decisions. In the second case the file manager and other apps on the
same account can read files. The [command guide](../../docs/automation.md#choose-whether-to-share-protected-files)
describes the lifetime and the corresponding CLI options.

| Visible names in a ZIP | A mistyped password |
| --- | --- |
| ![Keep Files Locked has the default action.](01-locked.png) | ![Unlock is disabled until a password is entered again.](02-retry.png) |
| The default opens a read-only list and keeps protected contents locked. | The retry field is empty. No folder is published yet. |

| Encrypted names in a 7z | After explicit authorization |
| --- | --- |
| ![The only choices are Cancel and Unlock for This Folder.](03-protected-names.png) | ![Files shows the two decrypted names and the green circle thumbnail.](04-open-in-files.png) |
| Return cancels. The user must explicitly choose to share names. | Both files match their originals. The green circle also shows that a thumbnailer read the SVG. |

## What survives unmounting

Both [x86-64](https://github.com/stokaro/arcforge/actions/runs/50880273925/job/157049761502)
and [ARM64](https://github.com/stokaro/arcforge/actions/runs/50880273925/job/157049763578)
retained **one thumbnail per unlocked mount** under the disposable account's
XDG cache. Neither test found a mounted child URI in `recently-used.xbel`.
Other desktop settings, document viewers and search scopes can give
different results. ArcForge leaves other programs' caches alone.

A [separate indexer run](https://github.com/stokaro/arcforge/actions/runs/50878543067)
used an encrypted 7z, including the names, under the private runtime
directory. Each of Baloo and LocalSearch indexed two control files under
Documents. Neither looked up, listed, opened or read the mounted entry in
90 seconds. Searching for the mounted name found no match. A manual read
then caused one lookup, one open and two reads in each session. See the
[observer](https://github.com/stokaro/arcforge/blob/1c3a7d07b3776c2cc711ecde082df32e756c1f40/scripts/check_runtime_index.py)
and [test environment](https://github.com/stokaro/arcforge/blob/1c3a7d07b3776c2cc711ecde082df32e756c1f40/.github/workflows/probe-protected-index.yml).
The result describes those isolated search configurations only.

## Reproduce the scenes

December 21, 2026. These are the original 1400 × 940 X11 screens
on Ubuntu 24.04 x86-64, Xvfb at 96 dpi and 1×, Openbox, light theme,
ArcForge with GTK 4 prompts and GNOME Files. The full window frame and
the receiver are included. The [workflow](https://github.com/stokaro/arcforge/blob/ff7decb82602b83e526f0f3dac12f62adc316517/.github/workflows/probe-open-folder-linux.yml)
at `ff7decb82` adds test infrastructure to `961537d37`.
The later solid block and unsupported ZIP member tests changed the
provider checks only. They are separate from these images.

In an isolated session with FUSE 3 available, run as an ordinary user.

```sh
cargo build --locked -p arcforge-cli -p arcforge -p arcforge-alert-gtk
root=$(mktemp -d)
ARCFORGE_REPLAY_SCREEN=1400x940 bash scripts/run_linux_desktop_replay.sh x11 \
  "$PWD/target/debug/arcforge" "$root/replay" "$(git rev-parse HEAD)" check_x11_archive_folders.py
python3 -B scripts/verify_linux_archive_mount.py --cli target/debug/afc
```

[The desktop replay](../../scripts/check_x11_archive_folders.py) creates
`Private.zip` and `Private.7z` with `Notes.txt` and `Badge.svg`.
It uses **File › Open as Folder**, dismisses the first alert, checks
the default and a denied read, then chooses **Unlock for This Folder…**.
It exercises a wrong password and a retry, compares both payloads,
unmounts and checks the archive bytes. The GTK caret stays steady in
this disposable profile so the replay can compare entire frames.

All four frames show readable text, separate actions and complete
window borders. The focused retry field has a red outline, an explanation
and a disabled action. The Files window covers part of ArcForge only
after the choice has succeeded. macOS and Windows have no equivalent
shipping encrypted mount action. No Finder or Explorer result is inferred
from these frames.
