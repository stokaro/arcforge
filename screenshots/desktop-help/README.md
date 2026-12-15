# Desktop Help actions

The native desktop menus opened the user guide and issue form through the configured system handler. That handler received the bundled release notes and notices as local files. The replay read the system clipboard after **Copy Diagnostics**, checked the build and provider information, and checked that the report excluded paths, the archive name, and the host name. The replay opened and dismissed the Desktop Setup dialog and verified that the file manager selected `settings.json`. The fixture ZIP retained its original bytes.

| Desktop | Desktop Setup | Selected settings file | Report |
| --- | --- | --- | --- |
| GNOME Shell 46 Wayland, Ubuntu 24.04.5 x64, light, 1× | [Dialog](gnome/06-desktop-setup.png) | [GNOME Files](gnome/07-settings-in-file-manager.png) | [Replay](gnome/replay.json) |
| Plasma Wayland, Ubuntu 26.04.1 x64, light, 1× | [Dialog](plasma/06-desktop-setup.png) | [Dolphin](plasma/07-settings-in-file-manager.png) | [Replay](plasma/replay.json) |
| Windows Server 2025 x64 desktop, build 26100.33828, light | [Task dialog](windows-x64/02-desktop-setup.png) | [Explorer](windows-x64/03-reveal-settings.png) | [Replay](windows-x64/replay.json) |
| Windows 11 ARM64 desktop, build 26200.9974, light | [Task dialog](windows-arm64/02-desktop-setup.png) | [Explorer](windows-arm64/03-reveal-settings.png) | [Replay](windows-arm64/replay.json) |

The original desktop frames come from the [GNOME artifact](https://github.com/stokaro/arcforge/actions/runs/49452820530/artifacts/16838263660) and [Plasma artifact](https://github.com/stokaro/arcforge/actions/runs/49452820530/artifacts/16839272777). Both used the checksum-verified bundle from main `194b69f10`. The replay ran in disposable Wayland sessions, with a 1440 × 900 compositor window on a 1600 × 1000 capture surface. It used the real default-handler mechanism with a local viewer that acknowledged the URLs and returned focus to ArcForge when closed. The issue form was only opened.

The [Windows replay and original captures](https://github.com/stokaro/arcforge/actions/runs/49458988840) used the same checksum-verified portable bundle from main `194b69f10`. The two hosted desktops ran at 1024 × 768. Captures contain the actual task dialog or Explorer window and its native title bar. The portable setup report correctly marks MSI-only Explorer registration as missing.

The Windows replay checked the guide and new-issue URLs in the foreground browser and verified both bundled documents through a temporary per-user Markdown handler. It restored the association after the run. The issue form opened without a submission. Explorer selected `settings.json`, and the native task dialog returned focus to ArcForge after dismissal. The Help row of [#690](https://github.com/stokaro/arcforge/issues/690) is verified on Windows and both Wayland desktops.
