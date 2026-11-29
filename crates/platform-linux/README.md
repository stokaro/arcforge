# Linux desktop boundary

This crate reads what the Linux desktop tells applications and winit does
not pass on. It imports neither egui nor the archive core, and it has no
unsafe code.

The first value is the light or dark preference (#173). GNOME, KDE Plasma
and other desktops publish it through the XDG Settings portal as
`org.freedesktop.appearance` `color-scheme`: 0 for no preference, 1 for
dark, 2 for light. `watch_color_scheme` starts one thread that subscribes to
the portal's `SettingChanged` signal, then reads the current value with
`ReadOne` (portal version 2) or `Read` (version 1), and reports each value
to its callback. The desktop executable turns it into egui's system theme.
Without a session bus or portal the thread logs the error and stops, and
ArcForge stays light, which is also what "no preference" means.

The crate uses `zbus` with its `async-io` runtime, so it starts no Tokio
runtime; `zbus` and its dependencies were already in the lockfile through
`rfd`'s portal support.
