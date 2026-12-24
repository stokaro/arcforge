# Archive folders in Flatpak

**Decision accepted on December 21, 2026.** ArcForge will keep the Flatpak
sandbox intact. Opening an archive in a host file manager is optional. The
first Flatpak release can ship without it. ArcForge does not currently
distribute a Flatpak.

**A host service was tried and decided against on December 24, 2026.**
[The decision](../../docs/decisions/flatpak-host-service.md) has the reasons.
[The prototype](#prototype-of-a-host-service) and its results are below.

## What users see

ArcForge checks its running environment when the desktop installs its
folder actions. The native Linux packages can use the local `afc` helper.
The current Flatpak integration has no channel for mounting on the host.
The File menu displays **Open as Folder (no mount access in Flatpak)** as
a disabled item and omits the list of mounted archives.
[Compare the menus](../../screenshots/linux-archive-folder/README.md#file-menu-with-and-without-the-mount-helper).

A file manager request explains the limitation even if the open archive
has pending edits. ArcForge keeps the document and its edits. Users can
browse, edit supported formats and extract files as usual. Anyone who needs
a read-only mount can use the [AppImage, DEB or RPM](../../docs/automation.md#read-an-archive-as-a-folder-on-linux)
on a host with FUSE 3.

The [runtime check](../../crates/platform-fs/src/archive_folders.rs) uses
[`/.flatpak-info` and `FLATPAK_ID`](https://docs.flatpak.org/en/latest/flatpak-command-reference.html).
These identify the package environment. They grant no privileges.
Visibility of `/dev/fuse` alone would not demonstrate that a folder can
be published in the user's file manager. The desktop registers folder
actions separately from archive operations. The
[CLI](../../apps/arcforge-cli/src/mount.rs) rejects mount, list and
unmount requests before looking up the archive or any mount.

## Confined test installation

A [temporary package](https://github.com/stokaro/arcforge/actions/runs/50774059873/job/156683605914) opened
a ZIP in the desktop app and displayed the
[disabled command](../../screenshots/linux-archive-folder/README.md#confined-build).
The installed CLI listed the archive, renamed a folder in a new ZIP and
extracted all four files with the expected paths and bytes. The source
remained identical. Both a mount with `FLATPAK_ID` and a list request
with only `/.flatpak-info` returned exit code 4 and explained the
alternatives. The package had no `/dev/fuse` and no extra host file,
device, network or bus permissions.

The [replay](https://github.com/stokaro/arcforge/blob/e511f4b212dab0f5a57576f2ada92b64353353e6/scripts/check_flatpak_trial.sh)
used the app ID `com.stokaro.ArcForge` to match the prefix of the
desktop's per-profile D-Bus name. A [trial with an unrelated ID](https://github.com/stokaro/arcforge/actions/runs/50762072172/job/156643675733)
passed the CLI checks but failed to deliver the desktop open request.
Keep the name within the package's namespace. The test only uses X11
on a disposable display and files in the package's own data directory.
It does not cover the document portal, Wayland or a published package.

## Why this boundary matters

The [current desktop portals](https://flatpak.github.io/xdg-desktop-portal/docs/) let the user
[select a file](https://flatpak.github.io/xdg-desktop-portal/docs/doc-org.freedesktop.portal.FileChooser.html), make authorized files
[available to an application](https://flatpak.github.io/xdg-desktop-portal/docs/doc-org.freedesktop.portal.Documents.html) and
[transfer files](https://flatpak.github.io/xdg-desktop-portal/docs/doc-org.freedesktop.portal.FileTransfer.html) during a drop or paste.
They provide no operation for publishing a new archive filesystem on the
host ([requested in 2022](https://github.com/flatpak/xdg-desktop-portal/issues/695)). Granting access to all devices and allowing general host commands
would widen the permissions of every ArcForge session.
[Flatpak's sandbox guidance](https://docs.flatpak.org/en/latest/sandbox-permissions.html#d-bus-access) and the
[Flathub linter](https://docs.flathub.org/docs/for-app-authors/linter#finish-args-flatpak-spawn-access) explain these permissions.

## Prototype of a host service

The study for [#902](https://github.com/stokaro/arcforge/issues/902) answers
one question first: can a service on the host trust who calls it and which
file is meant, for as long as the folder exists? It can. The descriptor alone
is not enough. The service has to ask the document portal and open the file
itself.

The test Flatpak holds the real application from
[CI run 51480076457](https://github.com/stokaro/arcforge/actions/runs/51480076457)
(`58c6cba71`) and a [small client](flatpak-host/client.py). ArcForge itself
sends no request. Besides the display and shared memory, the package has one
permission, the bus name `com.stokaro.ArcForgeFolders1`. It gets no device, no
host folder and no way to run a program on the host. The [service](flatpak-host/service.py) comes
in a [DEB](flatpak-host/build-deb.sh), starts on demand and runs the unchanged
`afc mount`.

### Who calls

Flatpak puts [xdg-dbus-proxy](https://github.com/flatpak/xdg-dbus-proxy)
between the application and the session bus. The bus reports the process ID
and a pidfd of that proxy, not of the application. Flatpak
[starts the proxy with the application's own `/.flatpak-info`](https://github.com/flatpak/flatpak/blob/1.18.4/common/flatpak-run-dbus.c),
so `/proc/PID/root/.flatpak-info` gives the application ID. The desktop portal
[reads the same file](https://github.com/flatpak/xdg-desktop-portal/blob/1.21.1/src/xdp-app-info-flatpak.c).

| Caller | What the service sees |
| --- | --- |
| Test Flatpak | process `xdg-dbus-proxy`, ID `com.stokaro.ArcForge` |
| Another Flatpak with the same permission | its own ID, refused |
| The test Flatpak without the permission | the bus hides the name, no request arrives |
| Program outside a sandbox | no such file, refused |
| Program outside a sandbox with a forged file | the ID it wrote, accepted |

Both desktops gave [the same answers](flatpak-host/probe.jsonl). The last row
is no hole. A program of the same user outside the sandbox can run `afc mount`
itself. The ID separates sandboxed programs from each other and nothing more.

### Which file

The document portal serves chosen files from its own FUSE file system. The
descriptor that the application passes on belongs to that file system.

| Change on the host | Descriptor of the application | Host path from the portal |
| --- | --- | --- |
| Write, truncate | new times and size at once | the same |
| Replace, delete | old contents, link count 0 | new file, or none |
| Move | old contents, only the change time is new | none at the old path |
| File no longer shared | **still readable** | refused |
| Document portal restarts | **dead**, "Transport endpoint is not connected" | works again |

The name behind the descriptor is no help either. `/proc/self/fd` shows the
path inside the sandbox, soon marked as `(deleted)` although the file exists,
and without its beginning when the application has quit. A folder mounted from
the portal's path ended when the portal restarted.

`Documents.Info` closes the gap. It is
[closed to sandboxed programs](https://flatpak.github.io/xdg-desktop-portal/docs/doc-org.freedesktop.portal.Documents.html)
and returns the host path and the permissions of each application. The path
then comes from the portal, never from the caller. `afc` opens it like any
other file and keeps all its checks. No permission has to be widened for this.

### Checks

Checks 1 to 5 come before the question to the user. Checks 4 and 5 run again
after the answer, and a last time with check 6 just before the folder is shown.

1. The caller is a Flatpak with the ID `com.stokaro.ArcForge`. Its process is
   still alive after the file was read, and its name is still on the bus.
2. The descriptor is read-only and a regular file of the document portal.
3. The document ID in its path leads to the same file under `by-app/ID` of the
   portal. Each application has its own inode numbers there, so another
   application's descriptor does not match.
4. `Info` lists the read permission for this application.
5. The file at the host path has the same size, modification time and change
   time as the descriptor. Its device and inode stay the same until the
   folder is shown.
6. The listing revision of `afc` is the one the application shows.

### Ownership and lifetime

The service runs `afc mount` as its child, with the user's own rights. The
folder is read-only and private, below `$XDG_RUNTIME_DIR/arcforge`, as in a
native installation. It belongs to the application ID and the token of the
request.

- Until the folder is shown, the request ends when the application cancels it
  or leaves the bus. The mount and its process go away.
- After that the folder stays when the application quits.
- It ends with `Close`, after 15 minutes without use, when the archive
  changes, when the file is no longer shared, or when the service stops. `afc`
  watches the archive. For the sharing the service asks `Info` once a second,
  because there is no signal.
- A killed service cannot clean up. The next start would have to detach the
  mounts that nobody serves. The prototype does not.

### Results

GNOME Shell 51.0 with Files 51.0.1, and Plasma 6.7.5 with Dolphin 26.08.1.
Ubuntu 26.10 on ARM64 with Flatpak 1.18.4, xdg-desktop-portal 1.21.1 and
FUSE 3.18.3. Both desktops gave the same results except where noted.
The desktop is called KDE in the records.
[All records](flatpak-host/results.jsonl) ·
[screenshots](../../screenshots/linux-archive-folder/README.md#host-service-for-the-flatpak).

| Case | Result |
| --- | --- |
| Whole flow with the file dialog, the question and the file manager | Folder shown, bytes match, archive unchanged |
| Package absent or removed | Refused at once. The menu shows the reason. List, rename and extract in the sandbox give the same bytes as with the package |
| Service without `afc`, or with another protocol number | `Hello` says so |
| Service hangs | The client gives up after 5 s |
| User denies | No mount, no process |
| Application has no window in front | GNOME refuses to ask, so the request fails. Plasma asks |
| Cancel, or the application quits, while an archive with 150,000 files opens (6 to 7 s) | No mount and no process within 0.1 s |
| The same while the question is on the screen | No mount, also after a late **Open Folder**. GNOME leaves the question on the screen |
| Application quits after the folder is shown | Folder stays readable |
| Archive written with its old time restored, truncated, replaced or deleted | The next read fails, the mount is gone within 0.3 s |
| Archive replaced before the request | Refused |
| Archive moved | Folder stays, as in a native installation |
| File no longer shared (`flatpak document-unexport`) | Folder closed after 1 to 4 s |
| Document portal restarts | Folder stays. A document that was shared only for the session is gone, and its folder closes |
| Service restarts | Folder closed, the old token is refused |
| Service killed | The folder cannot be read. A dead mount stays until `afc mount --unmount`, as with a killed `afc` |
| Another application closes the folder | Refused |
| Descriptor of a file in the package's data, a folder, FIFO, device, memfd or socket, or one that is writable or `O_PATH` | Refused |
| No use for the set time | Unmounted, but not while a file is open. The service ends too |

![The File menu of the Flatpak on GNOME with the reason](../../screenshots/linux-archive-folder/30-flatpak-menu-gnome.png)

![The question on Plasma before the folder opens](../../screenshots/linux-archive-folder/33-host-service-question-plasma.png)

Removing the package leaves a running service and its folders alone until they
end by themselves. A product would have to stop them.

### Cost

Measured on Ubuntu 26.10 ARM64 with DEB packages, without recommended
packages. The ArcForge package is the one from the same CI run. The companion
holds a Python script and a copy of `afc`, which is nearly all of its size.

| | Companion | ArcForge package |
| --- | --- | --- |
| Download | 9.7 MB | 31.7 MB |
| Installed | 29 MB | 105 MB |
| New packages on the lab desktops | 1 | 1 |
| New packages in an empty `ubuntu:26.10` container | 24 | 154 |
| Install | 1 to 3 s | 1 to 4 s |
| Remove | 1 to 2 s | 1 to 2 s |

The companion comes on top of the Flatpak, which takes 93 MB without its
runtime. After the installation the first request works without a new login.

### A smaller service

The host could mount an empty folder and hand its FUSE descriptor to the
application, which then serves the files from the sandbox.
[broker.py](flatpak-host/broker.py) does this for one test file, which a
host program could read in both sessions. It works without `/dev/fuse` in the
sandbox, and no archive reader is needed on the host. The folder is dead once
the application ends, and programs on the host wait while the application is
stopped. Files and Dolphin were not tried. A portal for FUSE could work this
way.

### The way through the portal

With the ArcForge DEB installed, the Flatpak passed the archive to
`OpenURI.OpenFile`. The dialogs of both desktops list the installed ArcForge.
It received the original path, for example
`/home/gnome/Documents/Field Notes.zip`, and **File › Open as Folder** opened
the folder. In the test the client made this call, not ArcForge. The dialogs do
not list **ArcForge (as Folder)**, because that entry is hidden from
application lists.

### Not tested

- x86-64, SELinux, an enforcing AppArmor profile and dbus-broker, which
  Fedora uses. The lab ran `dbus-daemon`.
- An RPM of the companion, and an image-based system.
- A session on real hardware. GNOME Shell ran headless and KWin in an Xvfb
  window, both on Wayland with software rendering.
- Archives in several volumes. A file dialog shares only the chosen file.
- Password entry for a folder. The prototype has none.

### Reproduce

Use a disposable container. It needs privileges for systemd, FUSE and
bubblewrap, and about 5 GB. The lab ran on Linux 7.2. The bundle and the DEB must
match its processor.

```sh
cd research/linux-archive-folder/flatpak-host
docker build -t arcforge-902-lab lab
docker run -d --name arcforge-902-lab --privileged --tmpfs /run --tmpfs /tmp \
  --shm-size 2g arcforge-902-lab
docker cp . arcforge-902-lab:/opt/study
docker cp PORTABLE_BUNDLE arcforge-902-lab:/root/bundle
docker exec -it arcforge-902-lab bash
```

Then as root in the container:

```sh
flatpak remote-add --system flathub https://dl.flathub.org/repo/flathub.flatpakrepo
flatpak install --system -y --no-related flathub org.gnome.Platform//50 \
  org.freedesktop.Platform.GL.default//25.08
cd /opt/study
bash build-apps.sh /root/bundle client.py
bash build-deb.sh /root/bundle/afc /root/folders.deb && apt-get install -y /root/folders.deb
for user in gnome kde; do
  loginctl enable-linger $user && sleep 2
  bash lab/as.sh $user bash /opt/study/lab/session.sh
  bash lab/as.sh $user python3 /opt/study/flows.py /home/$user/shots \
    work menu dialogs question broker native
  bash lab/as.sh $user python3 /opt/study/scenarios.py \
    callers descriptors incompatible lifetime changes cancel restart idle
  bash lab/as.sh $user bash /opt/study/probe.sh
done
bash package.sh /root/folders.deb
```

For `flows.py SHOTS handoff`, install the
[ArcForge DEB](../../docs/release.md#linux-development-deb) as well.
[probe.sh](flatpak-host/probe.sh) replaces the service with
[one that only prints](flatpak-host/probe.py) what it sees of a caller and of
its descriptor.
