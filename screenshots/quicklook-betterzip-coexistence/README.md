# Finder Quick Look with ArcForge and BetterZip

A disposable Apple silicon guest on macOS 26.6.2 (25G83) ran BetterZip 6.1 beside the ArcForge free build from [main CI 49239427561](https://github.com/stokaro/arcforge/actions/runs/49239427561) at `26a33795137776149ac0746187a6e46e65616aaa`. Finder installed ArcForge from the unsigned development disk image, the app opened, and `codesign --verify --deep --strict` verified its bundle seal.

| Finder state | ZIP | TAR | 7z | Capture |
| --- | --- | --- | --- | --- |
| BetterZip only | BetterZip | BetterZip | BetterZip | [Original preview panel pixels](01-betterzip-only.png) |
| ArcForge installed at the default election | BetterZip | BetterZip | BetterZip | |
| ArcForge explicitly switched on | BetterZip | BetterZip | BetterZip | [Both switches on](02-both-switches-on.png) |
| BetterZip switched off | ArcForge | ArcForge | ArcForge | [BetterZip switch off](03-betterzip-switch-off.png) · [ArcForge preview](04-arcforge-preview.png) |
| BetterZip switched back on | BetterZip | BetterZip | BetterZip | |
| After a reboot and new graphical login | BetterZip | BetterZip | BetterZip | |
| ArcForge removed through Finder | BetterZip | BetterZip | BetterZip | [BetterZip preview restored](05-betterzip-after-removal.png) |

System Settings recorded ArcForge's election changing from default to off and then to explicitly on. Finder chose BetterZip while both extensions were enabled. After BetterZip was disabled, the ArcForge extension logged a complete render for each archive. The Quick Look extension process and the visible preview identified BetterZip's results. Finder removed ArcForge's registration on uninstall. Finally, restoring BetterZip from explicitly on to its original default-on state returned all 16 registered Quick Look extension IDs, versions, and elections to their starting values. The [verification record](verification.json) includes the observed elections and renders for all 21 archive previews.

The Settings captures are original window captures. The preview images retain unscaled panel pixels from the guest's 1920 × 1080 desktop at 1× in the light appearance. Each archive contains one synthetic `sample.txt` with `Quick Look coexistence fixture` and a trailing newline. The test followed [#669](https://github.com/stokaro/arcforge/issues/669), using Finder's Space preview, General → Login Items & Extensions → Quick Look, `pluginkit`, and the ArcForge extension log. The test rebooted the guest to enter a fresh graphical session. The support instructions for disabling a competing extension match the observed switch behavior. [Installation guide](../../docs/install-macos.md#if-another-apps-preview-appears)
