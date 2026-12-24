# New names for an extraction

An archive can hold names that a folder cannot: two that differ only in case,
a character that Windows does not allow, or the same name twice. ArcForge
lists these items before it writes anything, each with a new name.

## Reproduce the scene

Copy [extraction-names.zip](../../tests/fixtures/extraction-names.zip) as
`New names.zip`, open it and extract all of it into a new folder. The list
depends on the disk:

| Item | macOS | Windows | Linux |
| --- | --- | --- | --- |
| `Field guide/Map.txt`, the second one | `Map 2.txt` | `Map (2).txt` | `Map (2).txt` |
| `Field guide/What's new?.txt` | As it is | `What's new？.txt` | As it is |
| `photos` beside `Photos` | One folder | One folder | Two folders |
| `Readme.txt` beside `README.txt` | `Readme 2.txt` | `Readme (2).txt` | Two files |

The new names follow the file manager of each system. **Use new name** is
chosen for every item, and **Skip** leaves an item out. The fixture contains
test text only.

## Source and capture

[Run 51508932393](https://github.com/stokaro/arcforge/actions/runs/51508932393)
recorded scene 162 at `a0d0b829b`. The
[capture procedure](../../docs/native-captures.md) uses the pinned toolchain
and a debug build of the desktop application. All three PNGs are the original
files, in light appearance at 1×. The folders in the Files list belong to the
capture and can vary.

I checked the rows against the table, the reasons, the chosen actions and the
buttons in each image. In an earlier run the Mac cut off the title of the
**Use new name** button. The buttons are now as wide as their titles need.

## macOS 26, Apple silicon

`aarch64-apple-darwin`, 1280 × 800. An AppKit sheet over the archive window.

![New names on macOS 26](aarch64-apple-darwin/01-new-names.png)

## Windows Server 2025, x64

`x86_64-pc-windows-msvc`, 678 × 512. The Win32 dialog with its native frame.

![New names on Windows Server 2025](x86_64-pc-windows-msvc/01-new-names.png)

## Ubuntu 24.04, x64

`x86_64-unknown-linux-gnu`, 1280 × 800 client area on Xvfb with Openbox and Mesa. The framebuffer excludes the window manager's title bar and frame.

![New names on Ubuntu 24.04](x86_64-unknown-linux-gnu/01-new-names.png)
