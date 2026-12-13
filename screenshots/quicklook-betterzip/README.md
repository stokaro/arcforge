# Finder Quick Look with ArcForge and BetterZip

Finder's Space key opened the synthetic ZIP, 7z, and TAR fixtures at each
step. BetterZip 6.2 (build 261207.1) was installed and opened first. ArcForge
was installed from its [Free development disk image](https://github.com/stokaro/arcforge/actions/runs/49114960390),
built at `4e613aa0eeb97e415788cbb81ccbdaa89e76f446`. The
[pinned replay](https://github.com/stokaro/arcforge/blob/a13fb2b224fa042114540776151907fd0919b199/scripts/probe_macos_quicklook_betterzip.py)
used disposable Apple silicon desktops running macOS 15.8.3 (24H241) and
26.7.3 (25G342) in light appearance. The ArcForge panels were captured at
770 × 523 pixels and points. The captures are original window captures with
their native chrome.

| Scene | macOS 15.8.3 | macOS 26.7.3 |
| --- | --- | --- |
| Both archive extensions enabled explicitly. BetterZip supplies the ZIP preview. | [Finder](macos-15/03-arcforge-on-zip.png) | [Finder](macos-26/03-arcforge-on-zip.png) |
| The archive switch turns off. BetterZip's comic-book and disk-image switches stay on. | [System Settings](macos-15/04-betterzip-off-settings-after.png) | [System Settings](macos-26/04-betterzip-off-settings-after.png) |
| ArcForge supplies the ZIP outline after the switch. | [Finder](macos-15/04-betterzip-off-zip.png) | [Finder](macos-26/04-betterzip-off-zip.png) |
| After reenabling BetterZip and uninstalling ArcForge, Finder uses BetterZip. | [Finder](macos-15/06-arcforge-uninstalled-zip.png) | [Finder](macos-26/06-arcforge-uninstalled-zip.png) |

Both runs checked the same sequence for TAR and 7z. BetterZip's
**Extract with Preset** control identified its panel. On the macOS 15
runner its ZIP and 7z panels had no visible members during the capture;
TAR showed members. On the macOS 26 runner all three BetterZip previews
showed members. ArcForge displayed members for all three formats once
BetterZip's archive extension was off. The unrelated registrations
recorded after initial BetterZip setup matched after ArcForge was removed.

The full reports and captures are in the macOS 15 and macOS 26 artifacts.
Checking the election after logging out and back in still requires a
disposable Mac or VM.
[macOS 15 replay](https://github.com/stokaro/arcforge/actions/runs/49132177548/job/151137602257) ·
[macOS 26 replay](https://github.com/stokaro/arcforge/actions/runs/49132177548/job/151137602589).
