# Linux file manager study

This is a research fixture for [the Linux preview decision](../../docs/decisions/linux-archive-preview.md).
It does not install a viewer in ArcForge packages. Use an unprivileged user in a
disposable Linux desktop with no personal files. Every archive and the competing
ZIP renderer are generated here. The JAR control contains one text file.

## Run the reader and host checks

Use the repository's Rust toolchain, locked dependencies and
[Linux build prerequisites](../../docs/development.md). Build for the host CPU.
Run from the repository root. Preserve the target directory layout if moving the
reader to a separate test machine. The tests use the debug example binary.

```sh
cargo build --locked -p arcforge-core --example linux_archive_preview
python3 -B research/linux-preview/test_preview.py -v
cargo clippy --locked -p arcforge-core --example linux_archive_preview -- -D warnings
```

The desktop replay uses Ubuntu 26.10, the stock Sushi 51.0 package, English labels
and a private session. Install these packages in the lab image. Include the
distribution's GTK theme, Mesa software renderer and a normal session bus.

```sh
apt-get install gnome-sushi nautilus gjs python3-gi python3-pyatspi at-spi2-core \
  dbus-x11 libglib2.0-bin glib-networking adwaita-icon-theme fonts-cantarell \
  fonts-dejavu-core fonts-noto-core libgl1-mesa-dri shared-mime-info xdg-utils \
  xvfb xauth xdotool openbox imagemagick dolphin kio6 kio-extras \
  kde-cli-tools qt6-qpa-plugins breeze-icon-theme
```

Choose new output directories. Keep the unfiltered logs locally.

```sh
bash research/linux-preview/run.sh sushi-results
cmp sushi-results/stock.png sushi-results/removed.png
grep -hE '^(PASS|Stopped delayed|JAR after|Replaced source)' sushi-results/*.log
LC_ALL=C.UTF-8 dbus-run-session -- python3 -B research/linux-preview/kio_probe.py kio-fixtures
```

[run.sh](run.sh) uses a temporary home and private XDG directories. Each of the
seven sessions starts a new D-Bus service and Xvfb desktop at 1280 × 900, 96 dpi.
The pointer coordinates in [probe.py](probe.py) target a 956 × 634 preview at
(169, 132) with the reference fonts at 1×. The test also checks the accessible
tree, the original ZIP bytes and the default handler. There is no global plugin
installation or MIME association change. The script removes its temporary home
on exit. The output directory retains unedited PNGs, logs, package versions,
input digests and the per-session default MIME handler.

| Session | Required observation |
| --- | --- |
| stock | Press Space in Files. The stock Zip archive card appears. |
| study | Expand Plans and Archive, select the second Tuesday, show hidden rows and preserve that selection. Collapse, expand, then press Right to switch archives. Check names, limits, empty and damaged inputs and a replaced source. |
| other-first, zip-first | Try an inert JAR before and after a ZIP in fresh sessions. Record which renderer wins. Never accept a ZIP listing for the JAR. |
| existing | A separate explicit ZIP mapping wins over the predicate. |
| delay | Pause the direct child before it reads. Reselect, close, remove the source or wait for timeout. Each PID must disappear, with no retired rows. |
| removed | After removing the two study files and restarting the service, the original card returns. |

A passing replay confirms these observations. Check `JAR after ZIP` separately.
The tested host returned the study's refusal instead of the original Java archive
card. That is a **coexistence failure**. A fixed host should return the stock
card in both orders. Pixel equality for the stock and removed frames was observed
in this lab and may depend on the session theme and timestamp formatting.

[kio_probe.py](kio_probe.py) creates six archives under a new directory and
checks the reader against every indexed name. It calls `kioclient ls` on
`zip:` URLs, requires the ordinary control to work and reports the other
outcomes as JSON lines. It compares all files by their original native paths
and bytes after the last request. Run again with a fresh directory to compare
versions. A correct host should refuse an unrepresentable source or return
`Original.txt` for `native-byte`. Returning `Other.txt` loads its neighbor.
The study does not require the stock worker to keep reproducing a defect.

## Wayland cross-check

Use a fresh, disposable account in a stock Wayland session. Start with Sushi
stopped. Use the same binary and GJS file as the X11 replay. The lab used
a new XDG data directory for each session, created before activating Files.
Do not place the study in a user's regular profile.

```sh
python3 -B research/linux-preview/test_preview.py --fixtures examples
plugins="${XDG_DATA_HOME:-$HOME/.local/share}/sushi/plugins-1"
mkdir -p "$(dirname "$plugins")"
mkdir "$plugins" || exit 1
install -m 644 research/linux-preview/arcforge.js "$plugins/arcforge.js"
install -m 755 "${CARGO_TARGET_DIR:-target}/debug/examples/linux_archive_preview" "$plugins/linux_archive_preview"
env -u DISPLAY GDK_BACKEND=wayland nautilus --select "$PWD"/examples/Caf*.zip
```

Press Space. Check the preview service's `Visible` and `ParentHandle` signals
at `/org/gnome/NautilusPreviewer` on `org.gnome.NautilusPreviewer`.
Use the two disclosure buttons for Plans and Archive. Expect Report.pdf,
two Tuesday rows (#2 and #5), six records and one hidden item. For a service-only
check, pass the escaped local file URI, an empty parent handle, false and an
empty activation token to `org.gnome.NautilusPreviewer2.ShowFile`. That
does not exercise the Files shortcut.

For Dolphin, run the KIO probe above, then open both fixture URLs with
`dolphin --new-window`. Use the protocol URL, including its trailing slash.

```sh
python3 -B - <<'PY'
from pathlib import Path
import subprocess
for path in sorted(Path('kio-fixtures').absolute().glob('Ф*.zip')):
    uri = path.as_uri().replace('file:', 'zip:', 1) + '/Plans/'
    subprocess.run(['dolphin', '--new-window', uri], check=True)
PY
```

Close the preview service before changing versions. Discard the lab profile
after the run. The [screenshots and observations](../../screenshots/linux-archive-preview/README.md)
identify the exact display servers and capture methods.
