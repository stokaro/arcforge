# ArcForge application icon

| Platform | Evidence | Scope |
| --- | --- | --- |
| GNOME Shell 46.0 and Mutter 46.2 on Ubuntu 24.04 ARM64 | [Overview capture](gnome-dash.png) and [GTK and Wayland report](gnome-lookup.json) | A 1440 × 900 GNOME display at scale 1 inside the 1600 × 1000 capture. The unaltered Overview shows the ArcForge favorite. GTK resolved both the color and symbolic names through hicolor. GIO launched the desktop entry and ArcForge published the matching Wayland app ID. |
| Windows Server 2025 x64, build 26100 | [Executable icon](windows-shell-icon.png), [Shell lookup report](windows-shell.json), and [native probe](https://github.com/stokaro/arcforge/actions/runs/47061681742) | Windows extracted the 32-pixel icon from the linked EXE before launch. The output is the Shell bitmap. Composed workspace capture hit an 800-pixel window on a 768-pixel screen and remains unverified. |
| macOS | [Bundle instructions](../../docs/release.md#application-icon) | The macOS ARM64 package and native-command smoke passed. Candidate artwork and comparison in the Dock are in review. |

The probe used binary source `3f13848fbd93811c2e835270bd1f0aea9d0096c7`.
The GNOME session installed the matching desktop entry, color SVG, and the
symbolic SVG from `172043a774933036f00e519f6c6f561205356a09` on a fresh
isolated desktop. These scenes use an empty workspace.
