# Archive folders on Linux

[Commands and lifetime](../../docs/automation.md#read-an-archive-as-a-folder-on-linux)
· [Linux study](../../research/linux-archive-folder/README.md)
· [Earlier prototype](#prototype-in-files-and-dolphin)

## From the ArcForge File menu

![ArcForge and GNOME Files show the same three files and Research folder](09-archive-in-files.png)

Choose **File › Open as Folder** for a saved archive. Compare the four
names in the archive and in Files. The output is read-only. You can
close the ArcForge window and keep reading.

![Mounted Archives lists Field Notes.zip with Open Folder and Unmount](10-mounted-archives.png)

**Open Folder** returns to the same folder. After closing files and leaving
the folder in the file manager, choose **Unmount**. If the manager does
not list the mount in its sidebar, these commands still work.

![A request for the second ZIP opens its two files in GNOME Files](11-open-with-second-window.png)

The second archive has the same two names but different contents. The
test brought the first window forward, requested the second archive via
GIO and checked the bytes of its `Notes.txt`. Both documents kept their
windows. The final mount stayed readable after ArcForge quit and was
released with `afc mount --unmount`.

### Reproduce the File menu and the running application

The [native run](https://github.com/stokaro/arcforge/actions/runs/50744701899/job/156587730269)
used [these product sources](https://github.com/stokaro/arcforge/tree/e2749201136554bdf285e3b5ace9e12a2977cc83)
and the [capture driver](https://github.com/stokaro/arcforge/blob/43a2b05d4719f863289143595732568350b33950/scripts/check_x11_archive_folders.py).
Ubuntu 24.04 x86_64, GNOME Files 46.4, FUSE 3.14.0, GTK light theme,
Xvfb with Openbox at 1400 × 940 and 1×. The complete desktop includes
the ArcForge window frame and the Files header bar. The 980 × 720
workspace has Files and the inspector hidden.

On a disposable Linux desktop with a working `/dev/fuse`, use the
[runner dependencies](https://github.com/stokaro/arcforge/blob/43a2b05d4719f863289143595732568350b33950/.github/workflows/probe-open-folder-linux.yml)
and run as a regular user from the repository root.

```sh
cargo build --locked -p arcforge -p arcforge-cli -p arcforge-alert-gtk
root=$(mktemp -d)
ARCFORGE_REPLAY_SCREEN=1400x940 bash scripts/run_linux_desktop_replay.sh \
  x11 "$PWD/target/debug/arcforge" "$root/replay" "$(git rev-parse HEAD)" \
  check_x11_archive_folders.py
```

The [driver](../../scripts/check_x11_archive_folders.py) creates both ZIPs,
observes `FileManager1.ShowFolders` and checks the names visible in the
Files window. Look in `$root/replay/flow` for frames 02, 03 and 05. On
a machine without the device, the driver checks the unavailable message
instead. macOS and Windows do not offer this Linux command.

### Stop while a folder opens

![Stop beside Opening archive as a folder in the status row, with 150,000 records listed above](22-stop-opening.png)

An archive with 150,000 files takes a few seconds to open as a folder. The
status row shows the work and offers **Stop**. The window keeps responding.

![The status row says that opening the folder was canceled](23-stopped.png)

After **Stop**, the archive is usable again. No folder is mounted, also not
a second later.

These frames come from [run 51099614168](https://github.com/stokaro/arcforge/actions/runs/51099614168)
with the product sources of `a2be2e502`, on the same desktop and with the
same driver as above. They are frames 12 and 13 of the driver.

## From the file manager

| GNOME Files 51.0.1 | Dolphin 26.08.1 |
| --- | --- |
| ![Open With includes ArcForge as Folder in Files](12-nautilus-action.png) | ![Dolphin shows Open as Folder with ArcForge](13-dolphin-action.png) |

| Thunar 4.20.9 | Nemo 6.6.4 |
| --- | --- |
| ![Thunar Open With offers ArcForge as Folder](14-thunar-action.png) | ![Nemo offers ArcForge as Folder](15-nemo-action.png) |

These four desktops used Ubuntu 26.10 ARM64, separate D-Bus sessions
and fresh XDG profiles, light themes, Openbox and Xvfb at 1400 × 940
and 1×. Each PNG includes the whole display. Each manager ran under its
own desktop identifier. These scenes check registration and launch.
They do not exercise a full GNOME, Plasma, Xfce or Cinnamon session.

1. Put the three built executables together on `PATH`. Use both desktop
   files from [the same build](../../assets/brand/) under
   `$XDG_DATA_HOME/applications` and run `update-desktop-database` there.
   Install `org.stokaro.arcforge.folder-action.desktop` under
   `$XDG_DATA_HOME/kio/servicemenus` with mode 0755 for Dolphin.
2. Put `Notes.txt` containing `Folder test` and a newline in
   `Archive Samples/Field Notes.zip`. With ArcForge closed, select the ZIP.
3. On Files, Thunar and Nemo, open **Open With** and select
   **ArcForge (as Folder)**. On Dolphin, use **Open as Folder with
   ArcForge** in the actions menu. Check the name of the document that opens.
4. These sessions lacked `/dev/fuse`. All four showed the member and
   explained that FUSE was unavailable. The scenes above with GNOME
   Files 46.4 check access to the actual mount.

[Registration tests](../../scripts/test_linux_desktop_entry.py) also
exercise the standard application, a user-selected ZIP handler and
paths with spaces, leading hyphens and non-UTF-8 bytes.

## File menu with and without the mount helper

![Open as Folder explains that Flatpak has no mount access](18-flatpak-mount-access.png)

The message is visible without hovering over the disabled item.
The menu still offers **Extract**. A file manager request explains
how to use the AppImage, DEB or RPM for mounting.

| Ordinary launch | Snap environment |
| --- | --- |
| ![Open as Folder and Mounted Archives appear below Open As](16-file-menu.png) | ![Close Archive directly follows Open As](17-package-hints.png) |

These are complete 1400 × 940 X11 frames of
[`5563419c9`](https://github.com/stokaro/arcforge/tree/5563419c9654e1493beafe732b2587aebff9b635)
on Ubuntu 26.10 ARM64 in Xvfb with Openbox, light appearance at 1×.
Open the same four-entry Field Notes ZIP as above in a fresh profile,
hide the side panes and press Alt+F. Repeat with `FLATPAK_ID` set in
the child process. Repeat once more with `SNAP` and `SNAP_NAME` set
instead. AT-SPI found the complete reason on a disabled menu item only
in the Flatpak case. Only the ordinary launch had **Mounted Archives**.
The regular and Snap frames match their earlier captures at
[`ec44997ba`](https://github.com/stokaro/arcforge/tree/ec44997babb84630e26d4ac5213f2daeeac2f573).
These three captures exercise environment detection outside the sandbox.

## Confined build

![The File menu explains why a confined installation cannot mount Field Notes.zip](19-flatpak-installed.png)

This [test installation](https://github.com/stokaro/arcforge/actions/runs/50774059873/job/156683605914) ran in Flatpak 1.14.6 on
Ubuntu 24.04 x86-64. The [replay](https://github.com/stokaro/arcforge/blob/e511f4b212dab0f5a57576f2ada92b64353353e6/scripts/check_flatpak_trial.sh)
builds a disposable bundle from the same application sources as
`5563419c9`. It uses GNOME Platform 50, a fresh user installation and
a private four-file ZIP. The only extra permission is the X11 socket on
the isolated display. The complete 1400 × 940 Xvfb screen includes
Openbox decoration. The workspace uses the light appearance at 1×.

Launch the installed app on Field Notes.zip and press Alt+F.
**Open as Folder** is gray with a reason. **Extract** remains available.
The [package check](../../research/linux-archive-folder/flatpak.md#confined-test-installation)
also compares extracted bytes and checks the original archive.

## Host service for the Flatpak

These frames belong to a [prototype that ArcForge does not ship](../../docs/decisions/flatpak-host-service.md).

| GNOME Shell 51.0, Files 51.0.1 | Plasma 6.7.5, Dolphin 26.08.1 |
| --- | --- |
| ![The File menu of the Flatpak with the reason](30-flatpak-menu-gnome.png) | ![The same menu on Plasma](31-flatpak-menu-plasma.png) |
| ![GNOME asks whether to open Field Notes.zip as a folder](32-host-service-question-gnome.png) | ![Plasma asks the same question](33-host-service-question-plasma.png) |
| ![Files shows the folder in front of the Flatpak](34-host-service-folder-gnome.png) | ![Dolphin shows the folder in front of the Flatpak](35-host-service-folder-plasma.png) |
| ![GNOME asks which program opens the archive](36-portal-handoff-gnome.png) | ![Plasma asks which program opens the archive](37-portal-handoff-plasma.png) |

1. The Flatpak without the service. The disabled command names the reason.
2. The service asks before it mounts. The desktop draws the dialog.
3. The folder after **Open Folder**.
4. The way without a service. The dialog lists the installed ArcForge package.
   The Flatpak is in the list too, without the ArcForge icon, because the test
   package does not contain it.

The application is ArcForge 0.2.0-dev for ARM64 from
[CI run 51480076457](https://github.com/stokaro/arcforge/actions/runs/51480076457)
(`58c6cba71`) in Flatpak 1.18.4 on Ubuntu 26.10. A test client in the same
package sent the requests of rows 2 to 4. The frames are full screens of
1280 × 800 at 1× with the light appearance. GNOME Shell ran headless, and
KWin in an Xvfb window, both as Wayland sessions with software rendering.
[flows.py](../../research/linux-archive-folder/flatpak-host/flows.py) repeats
them in the [lab](../../research/linux-archive-folder/flatpak.md#reproduce).

## Thumbnails in a mounted solid archive

| GNOME Files 46.4 | Dolphin 23.08.5 |
| --- | --- |
| [![Eight PNG previews in the Files grid](20-files-solid.png)](20-files-solid.png) | [![The same eight PNG previews in the Dolphin list](21-dolphin-solid.png)](21-dolphin-solid.png) |

These are complete 1280 × 820 Xvfb displays on Ubuntu 24.04 x86-64 at
1× in the light appearance, with Openbox and separate D-Bus sessions.
Files draws its own window controls. Dolphin uses the window manager's
title bar. The documents and the pangolin are the contents of the PNGs.
These frames do not test file associations. Files scales seven 64 px
images up in its grid, so their edges look softer than the 512 px mark.

The [replay](https://github.com/stokaro/arcforge/blob/17b1f81e195734c30bf7b7308917cb8be26edf71/scripts/check_solid_thumbnails.py)
in the [Ubuntu job](https://github.com/stokaro/arcforge/actions/runs/50776187291/job/156690795437)
used a release build of `afc` from `bab18b3e9` with diagnostic counters.
For each manager, start with a fresh profile. Create `Designs.7z` with
a 128 MiB member followed by the eight PNGs in one solid block.
Mount it with `afc mount` and open **Pictures**. Enable thumbnails in
Files and permit remote previews up to 50 MiB in Dolphin. Wait for
all eight thumbnail cache keys, then compare the mounted files with
the originals. See the [measurements](../../research/linux-archive-folder/README.md#thumbnails-in-a-solid-block).

## RAR in Dolphin and a small display

![Dolphin's menu for Project.rar with Compress, Extract and Test with ArcForge](27-dolphin-rar-menu.png)

Dolphin offers **Extract with ArcForge…** and **Test with ArcForge** for RAR
too. **Open as Folder with ArcForge** is absent, because ArcForge cannot show
a RAR as a folder yet ([#972](https://github.com/stokaro/arcforge/issues/972)).

![ArcForge fills a 1280 × 800 display, with the result of the test in the status bar](28-small-display.png)

**Test with ArcForge** on a display of 1280 × 800. The new window leaves room
for its title bar, so the status bar with the result is visible. Before, the
bar was below the edge of the display ([#974](https://github.com/stokaro/arcforge/issues/974)).

![A desktop with a small monitor on the left, its panel at the bottom, and a larger monitor with the ArcForge window](29-two-monitors.png)

Two monitors, 1368 × 768 and 1920 × 1080, with a panel of 40 pixels at the
bottom of the smaller one. A new window on the larger monitor keeps its 1280 ×
800. Moved to the smaller one, it gets 703 points, which end at the panel.
X11 describes the free space as one rectangle for all monitors, 728 pixels
high here.
[two-monitors.sh](../../research/linux-archive-folder/two-monitors.sh) repeats
this.

Frames 27 and 28 show Dolphin 26.08.1 on Ubuntu 26.10 ARM64 under Openbox and
Xvfb at 1×, with the light Breeze theme and a new profile. Frame 29 is Ubuntu
24.04 x86_64 with Openbox, tint2 and Xorg's dummy driver at 1×, cut to the two
monitors.

Dolphin's own archive folders are compared with ArcForge's in
[the decision about a KIO worker](../../docs/decisions/dolphin-archive-worker.md),
with frames 24 to 26.

## Prototype in Files and Dolphin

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

The prototype did not exercise thumbnails, Wayland sessions, a real Plasma
or GNOME Shell session, HiDPI scales or dark themes. See the [later thumbnail
run](#thumbnails-in-a-mounted-solid-archive) for the installed file managers.
