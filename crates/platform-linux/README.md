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

The crate uses `zbus` with its `async-io` runtime, so it starts no Tokio
runtime; `zbus` and its dependencies were already in the lockfile through
`rfd`'s portal support.

## Plasma document alerts

The optional `arcforge-alert-kde` executable runs the dialog in a separate
Qt process. It uses the Plasma widget style, Cancel as the default for
Discard and Revert, and Qt's expandable Details for reports. It follows
Plasma's palette in System appearance and loads the corresponding Breeze
scheme in ArcForge's Light or Dark appearance.

Build it with CMake, a C++17 compiler, Qt Widgets 6.8 or later,
KColorScheme 6.6 or later, and KWindowSystem 6.0 or later. Wayland needs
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

The portable Linux bundle uses the GTK helper. Plasma installations can
add the optional Qt companion. If the companion cannot present an alert
with the supplied parent, ArcForge uses its existing KDialog, GTK, and
Zenity routes, according to the alert's requirements.
