# Japanese input during inline rename on macOS

ArcForge ran on hosted macOS 26.7.2 (25G332), ARM64, in light appearance. The
900 × 660 point window was captured at 1× on a 1600 × 1200 desktop. The
original frames include the native title bar and the Kotoeri candidate popup.

| Step | Evidence |
| --- | --- |
| Compose `かな` in the name field for `notes.txt` | [Kotoeri shows candidates over the archive window](01-pending-candidate.png) |
| Click the `other.txt` row | [The candidate popup closes and `notes.txt` keeps its name](02-click-away.png) |
| Rename `notes.txt` again, compose `かな`, and press Return | [The field stays open and contains exactly `かな.txt`](03-confirmed-candidate.png) |
| Press Return again | [The Changes state shows one staged rename, with the original ZIP still unchanged](04-staged-name.png) |

The [native replay](https://github.com/stokaro/arcforge/actions/runs/47737835677)
built product commit `779a0aafc21eda93b71690192ec5f0c6da1dd36d`. The two
subsequent commits record the license input hash and these frames. Their
product code matches the captured commit.

The [replay workflow](https://github.com/stokaro/arcforge/blob/aca5ce90a5e5acac371aab2842eb250520946f37/.github/workflows/macos-rename-ime-41.yml)
creates a ZIP containing synthetic `notes.txt` and `other.txt` entries on a
GitHub-hosted desktop. It enables Japanese Romaji, switches to Hiragana, sends
keyboard and mouse input, and reads the field and row names with Accessibility.
The run retains its display record, replay report, and original PNGs under
`macos-rename-ime`. The workflow restores the runner's input source and verifies
the source archive bytes after the two attempts.

This replay covers inline rename with Kotoeri on macOS. Windows and Linux
input-method replays and the other fields are tracked in [#41](https://github.com/stokaro/arcforge/issues/41).
