# ZIP filename evidence — native validation pending

No new native screenshot is presented as verified.

## Observed Linux startup failure

Source: `3d699dbd8a10b758d74ae544dd48717b8ee5f0ed`, clean worktree.
The real debug application was built by the successful all-feature workspace gate, then started with its developer-only `--capture-native` entry point against the original UI fixture. The supplied name-evidence fixture matched the committed generator and hexadecimal bytes.

- Target: Linux x86-64.
- Application SHA-256: `bdfb37c1b53af237921ccaea87412d0c4646975b68172a0d8f2de358ec2d4c45`.
- Exit code: **1**.
- Observed cause: neither `WAYLAND_DISPLAY`, `WAYLAND_SOCKET` nor `DISPLAY` was set; winit could not create the native window.
- Evidence: [raw startup output](linux-startup.log) and [command/runtime record](linux-startup.json).

The failed process produced no native image. Headless UI interaction tests and compilation do not establish visual acceptance. No macOS or Windows runtime result is claimed.

The executable path is a shared, mutable build output. Its hash records this startup attempt; a subsequent build can replace that path. The binary was not retained as an immutable native-validation or release artifact.

## Required native follow-up

Run the existing native CI matrix, including macOS 26, after authorized publication. Its `cargo xtask gui-capture` workflow generates the fixture, exercises ordinary worker/controller paths and captures actual rendered frames.

Review both new scenes on macOS, Windows and Linux:

1. `17-filename-conflict`: both validated names are visible; the original entry remains unresolved.
2. `18-filename-selected`: actual radio input selects the local Unicode name; the control remains visible, the entry is resolved, and snapshot/revision/entry IDs remain unchanged.

The integrated harness uses these scene numbers after the listing and CP850
scenes. The earlier source snapshots in the [verification record](../../docs/verification/zip-filename-evidence.md)
used scene numbers 14 and 15; their recorded results retain that historical numbering.

Verify source, process, original fixture and per-scene hashes before copying PNGs here. Label native macOS window images and Windows/Linux client frames according to what the pixels actually include. Compare toolbar, typography, pane proportions, rows, inspector and preview separately with the existing BetterZip reference; this filename feature does not establish full visual parity.
