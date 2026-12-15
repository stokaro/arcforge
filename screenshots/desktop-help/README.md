# Desktop Help actions

The native Wayland menu opened the user guide and issue form in the configured GTK handler. That handler received the bundled release notes and notices as local files. The replay read the system clipboard after **Copy Diagnostics**, checked the build and provider information, and checked that the report excluded paths, the archive name, and the host name. It opened and dismissed the Desktop Setup dialog and verified that the file manager selected `settings.json`. The fixture ZIP retained its original bytes.

| Desktop | Desktop Setup | Selected settings file | Report |
| --- | --- | --- | --- |
| GNOME Shell 46 Wayland, Ubuntu 24.04.5 x64, light, 1× | [Dialog](gnome/06-desktop-setup.png) | [GNOME Files](gnome/07-settings-in-file-manager.png) | [Replay](gnome/replay.json) |
| Plasma Wayland, Ubuntu 26.04.1 x64, light, 1× | [Dialog](plasma/06-desktop-setup.png) | [Dolphin](plasma/07-settings-in-file-manager.png) | [Replay](plasma/replay.json) |

The original desktop frames come from the [GNOME artifact](https://github.com/stokaro/arcforge/actions/runs/49452820530/artifacts/16838263660) and [Plasma artifact](https://github.com/stokaro/arcforge/actions/runs/49452820530/artifacts/16839272777). Both used the checksum-verified bundle from main `194b69f10`. The replay ran in disposable Wayland sessions, with a 1440 × 900 compositor window on a 1600 × 1000 capture surface. It used the real default-handler mechanism with a local viewer that acknowledged the URLs and returned focus to ArcForge when closed. The issue form was only opened. Windows is pending for this row of [#690](https://github.com/stokaro/arcforge/issues/690).
