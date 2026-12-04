# Settings and detached Preview on GNOME Wayland

[PR #490](https://github.com/stokaro/arcforge/pull/490) covers immediate child
windows that fully cover the archive window. These original 1600 × 1000 frames
include native window decorations and the nested desktop. The session ran
GNOME Shell 46.0 and Mutter 46.2 on Ubuntu 24.04.5 ARM64 with Mesa 25.2.8 at
1× display scale. ArcForge uses 2.4× app zoom in every frame.

## Reproduction

1. Generate `workspace-demo.zip` with `python3 scripts/generate_ui_fixture.py
   workspace-demo.zip --images`. Its SHA-256 is
   `eef9fd6de48a3e465ab99dae9cdb5df13353e25056fe9365584d9e722d0da70e`.
2. Open it in a 900 × 660 ArcForge client, expand Photos, and select
   `Color-study.png`. Press Ctrl+= 14 times from 1×.
3. Press Ctrl+, for Settings. Check for one General/Toolbar row, press Tab,
   then Escape. Confirm the archive receives keyboard focus again.
4. From the archive, press Space to open the PNG in a detached window. Check
   the image, press Tab, then Escape. Repeat both scenes in the dark appearance.

The [clean run and capture script](https://github.com/stokaro/arcforge/actions/runs/47365341709)
use clean product commit `689a4c7e02ed9a050f080ddfebaf429e6b76c5ac`. The
[replay driver](https://github.com/stokaro/arcforge/blob/f8f5d5d4b52233ae6c4a97cc85d25d81b9770e9b/scripts/qualify_gnome_child_redraw.py)
checks committed buffer geometry, a new frame after Tab, a returned child frame
callback, and restored workspace focus after Escape. The fixture remained
byte-identical. [Build record](build-info.json) · [Light report](light/replay.json)
· [Dark report](dark/replay.json) · [Original artifact and traces](https://github.com/stokaro/arcforge/actions/runs/47365341709/artifacts/15854469874)

The [instrumented A/B run](https://github.com/stokaro/arcforge/actions/runs/47364448797/artifacts/15856965220)
includes the baseline with parent-scheduled redraw enabled. It starts from
`102bc0e8379da62f3aa1b203e530a0a734474a9a` and retains its diagnostic patch.
The baseline had a stable duplicate header, a 1200 × 1200 buffer for the
1200 × 833 Settings client, and no response to Escape once the archive was
covered. The clean fix passes the visible and keyboard checks in both themes.
Settings settles at 1200 × 833 and Preview at 1440 × 833. Both traces retain
one mismatched buffer during startup resize before the following matching
frame. See the Plasma replay below. Other display scales still need this replay.

## Original frames

| Appearance | Frame | PNG SHA-256 |
| --- | --- | --- |
| Light | [Baseline Settings](light/00-settings-before-fix.png) | `178442d348ea93c07c564d8bb5eb4aae62f03b29e89f7293fd208def50d697b4` |
| Light | [Workspace before opening](light/01-zoomed-workspace.png) | `fa5272a4e8f0546186554c3e423cad70fe8bd297dc4579e66d5a70bd8f849d95` |
| Light | [Settings after opening](light/02-settings-open.png) | `ae8dcfe00458f38bdf146dfbd252a3bbca8b6ec5083a1166d644c8357612056a` |
| Light | [Settings after Tab](light/03-settings-keyboard.png) | `e875caab2ab3ba7903adb07c9641096fa57bc63e39f540b2fd334a2acc305f92` |
| Light | [PNG Preview after opening](light/04-preview-open.png) | `ad259e2ef364d2bf88c914f9bd980d1c062965508a365806e4ee9a086e611d00` |
| Light | [PNG Preview after Tab](light/05-preview-keyboard.png) | `bf2a16557dfbcf038f68cb12d9096657059072b042c182baf54d752537b3b686` |
| Light | [Workspace after Escape](light/06-restored-workspace.png) | `ece9e3d31dbf866dbd9d5373f4c6324ac9789300552c3368214a145b2e197d70` |
| Dark | [Baseline Settings](dark/00-settings-before-fix.png) | `416e7ba54fa6cebf308b72be430e1159433453da44610e3808c3fa9d249141db` |
| Dark | [Workspace before opening](dark/01-zoomed-workspace.png) | `a37c913312d92e778c8d1e15e3aa7e3761869329427edcb97cfac00e50848118` |
| Dark | [Settings after opening](dark/02-settings-open.png) | `6bd63fef53878efae957a4b46c64055112fea803ee88391725f3abe7f7cddd09` |
| Dark | [Settings after Tab](dark/03-settings-keyboard.png) | `0571c7b115bb8ef3b56d6d001e38d17959a13e98cacffdcdd25b8ddd76225b22` |
| Dark | [PNG Preview after opening](dark/04-preview-open.png) | `5df1cf85653d3ed37ad631f58299ba7c9b5896cc0772d446676c73d74807401d` |
| Dark | [PNG Preview after Tab](dark/05-preview-keyboard.png) | `781a368a45e8c9220461e5213e1b61c80578358de5bc40c189eaf2181f7822a0` |
| Dark | [Workspace after Escape](dark/06-restored-workspace.png) | `4b779c83372b51c7c9352963f4334b55f9ca72fa8b3da0cfe381a8d1b1d4c9ba` |

## Debian 13 ARM64 with Plasma Wayland

The [Plasma replay driver](https://github.com/stokaro/arcforge/tree/2081912c237129902a2da55339b800f4da8a8c33/scripts/plasma-compact-ui-475) applies the same keyboard sequence to the
[Linux ARM64 release bundle](https://github.com/stokaro/arcforge/actions/runs/47366272677/artifacts/15857207493)
from clean source `ef05f8b6b59660ae936a6383fc9dacd7f10915ae`. Its tree
`b17863e2d4cd9033c4db66c79768aaabfcbeac54` matches the PR at `0c791eed`.
KWin 6.3.6 with Breeze draws native decorations. The 1440 × 900 output is
1× and the nested composed desktop frames are 1600 × 1000. ArcForge uses
2.4× app zoom and a 900 × 660 parent window.

The [light](plasma/light/replay.json) and [dark](plasma/dark/replay.json)
reports show a new frame after Tab in both children, followed by restored
workspace focus after Escape. The committed buffers match the announced
viewport destinations. The resulting 1200 × 1200 Settings and 1872 × 1296
Preview nevertheless exceed KWin's 1438 × 831 work area. The screenshots
retain that separate layout defect. The fixture remained byte-identical.

| Appearance | Frame | PNG SHA-256 |
| --- | --- | --- |
| Light | [Settings after Tab](plasma/light/03-settings-keyboard.png) | `ce553e0ca394f697f60512629300a56075372836e9dea26cce1c72c4464ac4f8` |
| Light | [PNG Preview after Tab](plasma/light/05-preview-keyboard.png) | `411a38ea37c1592b5ab76b62a72a5c750deb471b541b87022de00bbe8e7e3a5a` |
| Light | [Workspace after Escape](plasma/light/06-restored-workspace.png) | `7f521267a1b5344f50a705e896be943dc8fc736714ed62f93ade8215e57b607c` |
| Dark | [Settings after Tab](plasma/dark/03-settings-keyboard.png) | `cd4c1b05068804c55946694b5d2cd6f64be0e8374573d473d125d6805393e5b8` |
| Dark | [PNG Preview after Tab](plasma/dark/05-preview-keyboard.png) | `4aa967d3425a9b6fd6e1d59f3675bbb7f78e36e7b2a841a479dcb323a552d113` |
| Dark | [Workspace after Escape](plasma/dark/06-restored-workspace.png) | `984aabc231cd3156bc39de9249b8a03b298a2b5a34bdb2486f9e71bfdd6ee726` |
