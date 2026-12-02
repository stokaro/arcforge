# Integrated Windows caption

[PR #342](https://github.com/stokaro/arcforge/pull/342) lets the system paint the entire integrated caption backdrop. File through Help share the top row with the centered title and the system buttons. The command strip occupies the row below.

Run `cargo xtask gui-capture --directory target/native-gui/windows-integrated-caption` on Windows. The harness launches the native eframe window using the shipping Glow renderer and prepares `workspace-demo.zip` with `scripts/generate_ui_fixture.py --images`. Fixture SHA-256 `eef9fd6de48a3e465ab99dae9cdb5df13353e25056fe9365584d9e722d0da70e`.

The [source run](https://github.com/stokaro/arcforge/actions/runs/46804602479) checked out clean commit `eaf9cb1947b6c22c3539b35d47ba767e174fae1f`. The hosted Windows x64 desktop used build 26100.33828 at 96 DPI. Both captures are 962 × 672 pixels and include the composed system chrome.

| Image | Scene and visible state | PNG SHA-256 |
| --- | --- | --- |
| [Light startup](windows-x64/01-startup-native-window.png) | `03-empty-window`. The empty window shows the menu, title, and native buttons on one white surface. | `761af38d5c5f10ec565f031afa13b8c5657ace93917ad44aa83600213cd3c88d` |
| [Dark archive window](windows-x64/02-dark-native-window.png) | `41-dark-staged-changes`. The title and menu are readable across a continuous black caption. | `ed5250fb91fd005d3fbb6c0ea018c402e12a93a3d12ea1483e2c89463a5f86f3` |

The observer verified `HTMINBUTTON`, `HTMAXBUTTON`, and `HTCLOSE` at the three caption targets in both frames. Samples at x = 600, 800, 822, and 870 on row 25 all measured white in light mode and black in dark mode. The [earlier frames](../desktop-workspace/README.md#windows-x64-native-title-bar) had a visible seam between the app-painted title and the controls.

The Windows ARM64 renderer left the same areas transparent. The hosted desktop held another foreground window, so the ARM64 system-composited frames remain unverified. The Linux x64 CI job and local macOS ARM64 workspace gate passed.
