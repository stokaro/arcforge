# Zoomed child windows fit inside the Wayland work area

## Debian 13 ARM64 with Plasma Wayland

The [Plasma replay driver](https://github.com/stokaro/arcforge/tree/2081912c237129902a2da55339b800f4da8a8c33/scripts/plasma-compact-ui-475) uses KWin 6.3.6 with Breeze on a 1440 × 900
output at 1× and records the original 1600 × 1000 nested desktop. ArcForge
uses 2.4× app zoom and a 900 × 660 archive window. The
[clean ARM64 executable](https://github.com/stokaro/arcforge/actions/runs/47369121138/artifacts/15859615001)
was built from `45a402835c3a8b5d8860c8b6b4f8a05cab5a5883` in debug mode.
The existing release bundle contributed only desktop resources. The
[build record](plasma/build-info.json) identifies the executable.

1. Generate `workspace-demo.zip` with `python3 scripts/generate_ui_fixture.py
   workspace-demo.zip --images`. Its SHA-256 is
   `eef9fd6de48a3e465ab99dae9cdb5df13353e25056fe9365584d9e722d0da70e`.
2. Select `Photos/Color-study.png` in Outline and press Ctrl+= 14 times from
   1×. Open Settings with Ctrl+, then press Tab and Escape.
3. Press Space to open the selected PNG in detached Preview. Press Tab and
   Escape. Repeat with the dark appearance.

| Child | Before | With compositor bounds retained |
| --- | --- | --- |
| Settings | 1200 × 1200 | 1200 × 831 |
| Preview | 1872 × 1296 | 1438 × 831 |

KWin announces 1438 × 831 as the work-area bounds. All committed child
buffers in both candidate traces match their current viewport destination
and fit those bounds. The keyboard still drives a new frame and Escape
returns native focus to the workspace. The fixture remains byte-identical.
[Light report](plasma/light/replay.json) · [Dark report](plasma/dark/replay.json)

| Appearance | Frame | PNG SHA-256 |
| --- | --- | --- |
| Light | [Settings after opening](plasma/light/02-settings-open.png) | `089d711946e4da9e2b0f502a51c4bb7e075f052c336c2b8701c910fbe188d460` |
| Light | [PNG Preview after opening](plasma/light/04-preview-open.png) | `c6500740f09679bad44cc13cbc288869c1d63f298fa867085644392b15e081da` |
| Dark | [Settings after opening](plasma/dark/02-settings-open.png) | `ee9a1fbe827bc88eb78e7a97e1bc6d83c167f2bd77e3f0c43525a87a4cc2a7b6` |
| Dark | [PNG Preview after opening](plasma/dark/04-preview-open.png) | `e041f52070e361fb4c64ad7ae9f278e337e6d8ac9cb42af655eadb9edb4ced42` |
