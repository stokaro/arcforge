# ArcForge application icon

| Platform | Evidence | Scope |
| --- | --- | --- |
| GNOME Shell 46.0 and Mutter 46.2 on Ubuntu 24.04 ARM64 | [Overview capture](gnome-dash.png) and [GTK and Wayland report](gnome-lookup.json) | A 1440 × 900 GNOME display at scale 1 inside the 1600 × 1000 capture. The unaltered Overview shows the ArcForge favorite. GTK resolved both the color and symbolic names through hicolor. GIO launched the desktop entry and ArcForge published the matching Wayland app ID. |
| Windows Server 2025 x64, build 26100 | [Executable icon](windows-shell-icon.png), [Shell lookup report](windows-shell.json), and [native probe](https://github.com/stokaro/arcforge/actions/runs/47061681742) | Windows extracted the 32-pixel icon from the linked EXE before launch. The output is the Shell bitmap. Composed workspace capture hit an 800-pixel window on a 768-pixel screen and remains unverified. |
| macOS 27.2.1 ARM64 | [AppKit icon](macos-appkit-icon.png) and [bundle instructions](../../docs/release.md#application-icon) | AppKit rendered Thaw from the packaged asset catalog at 512 × 512 without the legacy icon's gray backing. The unpacked app launched and became frontmost. This is the system-rendered icon, separate from a Dock capture. |

The probe used binary source `3f13848fbd93811c2e835270bd1f0aea9d0096c7`.
The GNOME session installed the matching desktop entry, color SVG, and the
symbolic SVG from `172043a774933036f00e519f6c6f561205356a09` on a fresh
isolated desktop. These scenes use an empty workspace.

## Thaw on macOS

The ARM64 package was built from `b4eb4ff9b196735118488b2238a1dbc08510121f`
with `cargo xtask package --target aarch64-apple-darwin`. The workspace
checks and `cargo xtask verify-package --target aarch64-apple-darwin`
passed. The archive contained the catalog and the multi-resolution ICNS
declared by the bundle. The ICNS includes standard and Retina sizes;
the largest layer matches the [Thaw source](../../assets/brand/macos/ArcForge.icon/Assets/ArcForge-Thaw.png).

On macOS 27.2.1 build 26B131, `NSWorkspace.icon(forFile:)` read the
unpacked real app bundle. The previous ICNS-only package at `a0ca851`
put the art inside a gray tile. The verified catalog render fills the
normal macOS enclosure with the chosen artwork. Mac launcher appearance
variants and older macOS releases still require direct visual checks.
The [Monolith alternate](../../assets/brand/macos/ArcForge-Monolith.png)
is stored with the artwork sources.

## Thaw in Finder and Crystal Clear while running

| Capture | Observed artwork |
| --- | --- |
| [Finder bundle icon](macos-running/01-finder-bundle-icon.png) | Thaw D7 from the installed bundle, rendered at 512 × 512 through `NSWorkspace.icon(forFile:)`. |
| [Running Dock tile](macos-running/02-running-dock.png) | Crystal Clear appears to the right of System Settings in the composed Dock. The glass shell shows the background. |
| [Application switcher](macos-running/03-app-switcher.png) | Crystal Clear appears next to Finder in the composed Cmd+Tab switcher. |

The replay used one packaged copy on macOS 26.7.2 ARM64 (25G332) at 1×.
The Finder PNG is the system-rendered bundle icon. The Dock and switcher
PNGs are original screen-region captures at 1024 × 112 and 1024 × 300.
The package includes the original 1024 × 1024 RGBA Crystal Clear image.
The Finder catalog and ICNS both encode Thaw.

Product source was `ea1c09f6294150946687624097fb3f90a6eeadbe`. The hosted
checkout `fd3b0bd0565dbe17b383b90dd6682a6490674426` adds the probe script and
workflow. The job built and verified the package before launching it. The
owner also verified the pair on a separate local macOS 27.2.1 launch.
[Hosted run](https://github.com/stokaro/arcforge/actions/runs/47101979630)
