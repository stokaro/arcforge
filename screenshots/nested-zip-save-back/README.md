# Saving an edited nested ZIP

The captures use the synthetic `Project files.zip` built for the native GUI
replay at `ee2543c0775cf3924fef6de5083f329a87e4673c`. ArcForge renames
`Notes/Station log.txt` to `Notes/Survey log.txt` in
`Releases/Field Notes 1.0.zip`.

| Desktop | Child staged | Parent saved | Capture |
|---|---|---|---|
| macOS 26 ARM64 | [Replacement staged](macos-26/01-child-staged.png) | [Separate parent copy saved](macos-26/02-parent-saved.png) | Native window, 1280 × 800 |
| Windows Server 2025 x64 | [Replacement staged](windows-x64/01-child-staged.png) | [Separate parent copy saved](windows-x64/02-parent-saved.png) | Native window, 962 × 641 |
| Linux x64 and Openbox X11 | [Replacement staged](linux-x11-x64/01-child-staged.png) | [Separate parent copy saved](linux-x11-x64/02-parent-saved.png) | Client area, 1280 × 800 |

All captures use the light appearance, 1× native scale, and 100% ArcForge
zoom. The first state shows the selected enclosing entry and the staged
replacement in the Inspector while the original parent is still open. In
the second state the title and status show the separately saved parent.
The staged paths in the images refer to synthetic files on the hosted
runners.

Python's ZIP reader independently verified the unchanged original archive,
the exact enclosing entry replaced by the separately saved child, and every
file's content through the rename on each desktop. Other entries in the
parent retained their payloads. The capture drives the desktop's save
commands with predetermined destinations.

To reproduce the scenes, run the unsigned CI capture workflow on the source
commit and inspect scenes `130-nested-child-staged` and
`131-nested-parent-saved`. The [capture notes](../../docs/native-captures.md)
describe the fixture.
[macOS artifact](https://github.com/stokaro/arcforge/actions/runs/49177959019/artifacts/16703466544) ·
[Windows artifact](https://github.com/stokaro/arcforge/actions/runs/49177959019/artifacts/16704208331) ·
[Linux artifact](https://github.com/stokaro/arcforge/actions/runs/49177959019/artifacts/16703784182)
