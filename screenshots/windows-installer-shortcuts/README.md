# Shortcut choices and Windows defaults

The [x64](https://github.com/stokaro/arcforge/actions/runs/53287439068/job/165024002660)
and [ARM64](https://github.com/stokaro/arcforge/actions/runs/53287439068/job/165024003002)
jobs ran [ed4bcebe](https://github.com/stokaro/arcforge/tree/ed4bcebe8510a423031339460fb5941c86d25ff1).
The probe adds a test entry point to build two versions of the shipping WiX package.
It builds real debug binaries using Rust 1.100.1, with no release signing.

```sh
cargo build --locked --target $TARGET -p arcforge -p arcforge-cli -p arcforge-preview-windows
cargo test --locked -p xtask build_smoke_installer -- --nocapture
```

The workflow stages arcforge.exe, afc.exe and arcforge_preview.dll in payload.
Use the matching native target on each Windows runner. Run msiexec with full UI
on a fresh profile, cancel once and check neither shortcut exists. Reopen setup,
clear Start menu, check Desktop and choose Install. Only the desktop shortcut appears.

| Windows Installer, 100%, light | First install | First completion | Upgrade | Upgrade completion |
| --- | --- | --- | --- | --- |
| Server 2025 x64 | ![Initial choices](install.png) | ![Choose file types](install-complete.png) | ![Remembered choices](upgrade.png) | ![Close](upgrade-complete.png) |
| Windows 11 ARM64 | ![Initial choices](arm64/install.png) | ![Choose file types](arm64/install-complete.png) | ![Remembered choices](arm64/upgrade.png) | ![Close](arm64/upgrade-complete.png) |

PrintWindow captures the native dialog including chrome after the controls appear.
On x64 the dialogs measure 412 × 235 and 412 × 186. On ARM64 they measure
422 × 245 and 422 × 196 including the transparent frame. The labels fit the
controls. On upgrade from 0.4.0 to 0.4.1 only Desktop remains checked.
The upgrade completion offers only Close. Uninstall removes the shortcut.

## First install on x64

Select **Choose file types…**. Windows Settings shows Apps → Default apps →
ArcForge. The system still opens .7z in Explorer. Unassigned formats such as
.a and .aar still offer a choice. The capture uses the visible DWM window bounds
including chrome, 802 × 634 pixels. No choice was confirmed during this run.

![Windows Settings for ArcForge on x64](windows-defaults.png)

The [x64](defaults.json) and [ARM64](arm64/defaults.json) results list every
registered extension, its effective Windows ProgID and whether the shell offers
ArcForge in Open with. Both jobs checked all 84 extensions, confirmed none used
ArcForge as the default and verified msiexec still handles .msi.
The ARM64 runner's first-login privacy prompt obscured Settings, so the exact
destination on ARM64 is visually unverified. macOS and Linux have no MSI UI.
