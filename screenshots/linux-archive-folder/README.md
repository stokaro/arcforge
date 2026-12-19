# Archives as folders in Files and Dolphin

[Study and recommendation](../../research/linux-archive-folder/README.md) ·
[Probe source](https://github.com/stokaro/arcforge/tree/probe/linux-archive-folder/research/linux-archive-folder/mount)

![names.zip mounted by the probe in GNOME Files](01-files-names.png)

These frames show the read-only FUSE probe of #881, not ArcForge. It is on the
`probe/linux-archive-folder` branch and is not part of a release. Each frame is
an unedited full-screen PNG of Xvfb 21.1.22 at 1280 × 800, 96 dpi, 1×, taken
with `import -window root` under Openbox 3.6.1, so it includes the window
frame: Files draws its own header bar, and Openbox draws Dolphin's title bar.
Both apps use their default light themes (Adwaita, Breeze) and software
rendering.

The lab is a disposable Ubuntu 26.04.1 x86_64 container with Files 50.2.2 and
Dolphin 25.12.3, set up by
[lab-setup.sh](../../research/linux-archive-folder/lab-setup.sh). The probe
was built at `9bfebc6ef` of the probe branch. The archives come from
[make_fixtures.py](../../research/linux-archive-folder/make_fixtures.py), and
[gui.sh](../../research/linux-archive-folder/gui.sh) mounted them below a fresh
home folder, opened each scene, took the frame and recorded which program
listed folders and opened files
([gui-observations.txt](../../research/linux-archive-folder/gui-observations.txt)).
The times in the Modified column are the times of the capture day.

| Scene | What it shows |
| --- | --- |
| [01-files-names](01-files-names.png) | The root of `names.zip` in Files list view. `Müller.txt` is a CP437 name without the UTF-8 flag. `../outside.txt` is missing, `/absolute.txt` sits at the root. Both mounts appear in the sidebar with an Unmount button. Files listed every subfolder to count its items. |
| [02-files-duplicates](02-files-duplicates.png) | Two members named `Docs/readme.txt`: the second is shown as `readme.txt (2)`. `Readme.TXT` stays a separate file. |
| [03-files-pictures](03-files-pictures.png) | Two PNG members. Files opened both from its own worker threads, which decoded the compressed one. The thumbnailer could not run, because bubblewrap gets no user namespace in the container, so the icons are generic. |
| [04-files-tree](04-files-tree.png) | The ZIP with 100,000 entries in 1,000 folders. Files read all 1,000 folders to show "100 items". |
| [05-dolphin-names](05-dolphin-names.png) | The same root in Dolphin. The mount is not under Places, because Solid lists only known FUSE types. |
| [06-dolphin-duplicates](06-dolphin-duplicates.png) | The duplicate names in Dolphin. |
| [07-dolphin-pictures](07-dolphin-pictures.png) | Dolphin shows generic icons and opened no file: KIO treats the mount as remote storage, and previews of remote files are off by default. |
| [08-dolphin-tree](08-dolphin-tree.png) | The 100,000-entry ZIP in Dolphin, which listed only the folder on screen. |

The container has no system bus, so Files used GLib's own mount monitor
instead of the GVfs UDisks2 monitor; both show a FUSE mount below the home
folder. The Dolphin Places panel shows the container's root file system as an
unnamed device.

Not covered: thumbnails (see above), Wayland sessions, a real Plasma or GNOME
Shell session, HiDPI scales and dark themes.
