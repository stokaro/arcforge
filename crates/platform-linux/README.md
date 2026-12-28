# Linux desktop boundary

This crate reads what the Linux desktop tells applications and winit does
not pass on. It imports neither egui nor the archive core, and it has no
unsafe code.

GNOME, KDE Plasma, and other desktops publish color scheme and reduced
motion through the [XDG Settings portal](https://flatpak.github.io/xdg-desktop-portal/docs/doc-org.freedesktop.portal.Settings.html).
`watch_appearance` subscribes to `SettingChanged` on a worker thread and
reads the initial values with `ReadOne` (portal version 2) or `Read`
(version 1). The desktop executable applies the system theme and animation
preference on the next frame. Either `reduced-motion` or disabled legacy
GNOME `enable-animations` removes the pane transition. When Plasma's portal
does not supply `reduced-motion`, the worker reads the animation factor from
`kdeglobals` with `kreadconfig6` or `kreadconfig5`. A zero factor makes pane
changes immediate. The worker rereads the value on KConfig notifications,
including while an archive is open. Desktops without an available motion
preference use the default transition. Without a session bus ArcForge uses
its light appearance and default motion.

The second is Open With (#163). `applications_for` reads, with plain
bounded file reads and no toolkit, what GIO reads: the type of a name from
shared-mime-info's `mime/globs2` (heaviest glob, then a literal name, then
the longest pattern) and `mime/aliases`; the types it is a kind of from
`mime/subclasses`, plus `text/plain` for text; the default and added and
removed associations from each `mimeapps.list` in the order of the
mime-apps specification, desktop-specific lists first; and the desktop
entries under each `applications` folder, a user's entry shadowing a
system one with the same ID. Entries that are hidden, have `NoDisplay`, fail
`TryExec`, or are not for the current desktop are left out, and names
follow the locale's fallbacks. `open_with` starts the chosen entry with
`gio launch` (GLib 2.72 or later), so field codes, D-Bus activation and
terminal applications behave as in GNOME Files. `choose_application` asks
the OpenURI portal to open the file with `ask` set, which shows the
desktop's own chooser; the file is passed as a descriptor.

For native file panels, `choose_files` keeps the exported parent alive
through the XDG FileChooser request and the bundled GTK helper fallback.
The worker falls back after a portal call fails. A terminal portal reply
ends the request, including the GTK reply code used for Escape. Both paths
return native path bytes, and the GTK helper delimits paths with NUL bytes
so names can contain newlines.

For native dialogs, a Wayland parent identifier includes the opaque
handle supplied by the compositor. ArcForge preserves every character
in that handle and treats the exact empty identifier `wayland:` as an
unavailable owner.
[Wayland surface export protocol](https://wayland.app/protocols/xdg-foreign-unstable-v2)

`notify` shows a notification (#64) through `org.freedesktop.Notifications`, with
ArcForge's desktop entry for its name and icon. The body is escaped only for a
service that reads tags in it (`body-markup`), so a file name stays text. Each call
waits at most ten seconds. `notifications_unavailable` is true without a session
bus, or when the service neither runs nor can be started by the bus.

The crate uses `zbus` 6 with its own runtime, so it starts no Tokio runtime.
Before version 6.9, one message with an unknown header field ended a
connection for good (RUSTSEC-2026-0724). A bus also closes its connections when
it is started again. So the two parts that listen for as long as the
application runs connect again after that: `watch_appearance` reads the
settings anew, and `desktop_open` takes its name again, without which a file
manager would start a second ArcForge. The pause before that is one second, and
grows to a minute while the bus is away. Every other call opens a connection of
its own.

`accesskit_unix` and `atspi`, which serve screen readers, still use `zbus` 5.
If something cuts that connection off, a screen reader sees ArcForge again only
after it was started again.

## Open an archive as a folder

`archive_folders` runs on a worker. It starts the installed `afc` beside
the desktop executable and reads a single bounded ready line. It checks
the requested archive revision, interpretation and live mount before
handing off to the file manager. Startup remains cancelable. The helper
continues serving the folder after ArcForge exits.

[FileManager1](https://www.freedesktop.org/wiki/Specifications/file-manager-interface/)
defines separate calls for opening a folder and revealing an item in
its parent. Use `ShowFolders` with the mount URI to enter the archive.
If the service is absent or rejects the call, pass the same folder to
`gio open`. A stalled request times out after eight seconds without a
second attempt. Revealing an existing file continues to use `ShowItems`.
See [Archive folders](../../docs/automation.md#read-an-archive-as-a-folder-on-linux)
for the commands, prerequisites and lifetime.

## Request a folder from the file manager

The [folder entry](../../assets/brand/org.stokaro.arcforge.folder.desktop)
and the [Dolphin action](../../assets/brand/org.stokaro.arcforge.folder-action.desktop)
pass `--open-as-folder -- %f`. The desktop entry point accepts exactly
one local path. `OpenAsFolder` sends the original path and the activation
token to a running instance over its session bus. The document window
checks for pending changes before starting the same operation as
**File › Open as Folder**.

In [KService 6.29](https://github.com/KDE/kservice/blob/v6.29.0/src/sycoca/kbuildservicefactory.cpp)
two installed applications can receive equal weight as handlers even
with `InitialPreference=0`. A clean Dolphin profile could start the
folder action on a normal double-click. `NotShowIn=KDE;` leaves Dolphin
its dedicated action and a single general-purpose entry. Other desktops
can choose **ArcForge (as Folder)** as an explicit default. See the
[four managers](../../screenshots/linux-archive-folder/README.md#from-the-file-manager).

## Plasma document alerts

The optional `arcforge-alert-kde` executable runs the dialog in a separate
Qt process. It uses the Plasma widget style, Cancel as the default for
Discard and Revert, and Qt's expandable Details for reports. It follows
Plasma's palette in System appearance and loads the corresponding Breeze
scheme in ArcForge's Light or Dark appearance.

Build it with CMake, a C++17 compiler, Qt Widgets 6.8 or later,
KColorScheme 6.6 or later, KWindowSystem 6.0 or later, and KWidgetsAddons
6.0 or later for the password prompt. Wayland needs
external dialog modality from [KWindowSystem 6.14 or later](https://kde.org/announcements/frameworks/6/6.14.0/)
or [Debian 13's patched 6.13.0 package](https://bugs.debian.org/1107346),
plus the KWindowSystem Wayland plugin. A native Debian build detects
the backport from the package that owns the resolved CMake configuration.
Breeze icons use Qt's SVG plugin.
Install the executable next to
`arcforge` in the same `bin` directory.

```sh
cmake -S crates/platform-linux/kde-alert -B target/kde-alert -DCMAKE_BUILD_TYPE=Release
cmake --build target/kde-alert
cmake --install target/kde-alert --prefix "$ARCFORGE_PREFIX"
```

### Check every alert in a Plasma session

The interface tests raise every kind of alert, and each one passes
`alert_inventory.rs` on its way to the presenter. That module checks the
buttons that Return and Escape choose, and writes the alerts to a file when
`ARCFORGE_ALERT_INVENTORY` names one. `run_plasma_alerts.sh` then shows each
different alert twice in a Plasma session of its own, through the presenter
the application uses:

```sh
ARCFORGE_ALERT_INVENTORY="$PWD/target/alerts.jsonl" cargo test --locked -p arcforge-ui-egui --lib
cargo build --locked -p arcforge --features native-capture
scripts/run_plasma_alerts.sh target/debug/arcforge target/alerts.jsonl target/alerts-x11 x11 dark
scripts/run_plasma_alerts.sh target/debug/arcforge target/alerts.jsonl target/alerts-wayland wayland
```

For each alert the check reads the buttons, the default and the widget style
from the dialog, and the parent and the modality from KWin. It clicks a row
and a tab of the window behind, which must not react, and answers once with
Return and once with Escape. It needs the installed companion, Xvfb, xdotool,
ImageMagick and pyatspi. A container is enough. The
[recorded runs](../../screenshots/kde-alerts/README.md#every-alert-on-x11-and-wayland)
list the result for each alert.

### Debian 13 companion package

The [Debian 13 KDE companion workflow](https://github.com/stokaro/arcforge/actions/workflows/kde-companion.yml)
produces `arcforge-alert-kde` packages for amd64 and arm64. Download the
artifact for your architecture and ArcForge revision, verify its
`SHA256SUMS`, then install the `.deb` with APT. APT resolves the host
Qt and KDE dependencies.

```sh
sha256sum --check SHA256SUMS
sudo apt install ./arcforge-alert-kde_0.1.0~dev_amd64.deb
```

Pass `--reinstall` to replace an installed development build with another
artifact carrying the same Debian version.

The companion installs to `/usr/libexec/arcforge/arcforge-alert-kde`.
On Plasma, ArcForge tries the adjacent companion first and uses the
system companion if the adjacent copy is missing or cannot present the
alert. An unpacked ArcForge development
archive can use the installed companion. To remove it, run
`sudo apt remove arcforge-alert-kde`. ArcForge will use its available
KDialog, GTK, or Zenity routes.

To build the package on Debian 13, install CMake, Ninja, a C++17 compiler,
`dpkg-dev`, `file`, and the Qt/KF6 development dependencies from the workflow.
Run the CMake build with `ARCFORGE_DEBIAN_VERSION` set to the workspace
version in Debian format. For example, `0.1.0-dev` becomes `0.1.0~dev`.

```sh
cmake -S crates/platform-linux/kde-alert -B target/kde-companion/build -G Ninja \
  -DCMAKE_BUILD_TYPE=Release -DARCFORGE_DEBIAN_VERSION=0.1.0~dev
cmake --build target/kde-companion/build
cpack --config target/kde-companion/build/CPackConfig.cmake -B target/kde-companion/out
```

## Archive password prompt

ArcForge asks for an archive password (#49) through the same helpers as a
document alert, in the same order. Under Plasma it tries the KDE companion,
which shows KPasswordDialog, or KNewPasswordDialog for a new password, then
`kdialog --password` or `kdialog --newpassword`. Elsewhere, and when those
fail, the GTK helper shows the libadwaita message dialog with a
`GtkPasswordEntry` under the body, plus a second entry to confirm a new
password. The last fallback is a `zenity --forms` dialog with password
fields. A prompt that ArcForge withdraws, for example because its document
closed, is dismissed: a helper sees end-of-file on its standard input, and
kdialog or zenity is ended.

Both helpers take the alert options plus `--field=LABEL`, which makes the
alert a password prompt. `--confirm=LABEL` adds the confirmation field and
`--retry=yes` marks the field after a wrong password. No password is ever
passed in. After the default response a helper prints the response ID and a
line break, then the password and the confirmation, each followed by a NUL
byte, so a pasted line break stays part of the password. After Cancel it
prints only the ID and a line break. The text goes to standard output, a
private pipe to ArcForge, and never to standard error. ArcForge reads it into
a fixed buffer that is zeroed when dropped, and log lines about a failed
prompt never quote that output. The helper processes keep their own copies
of the text, in GTK or Qt strings, only until they exit, right after
printing.
