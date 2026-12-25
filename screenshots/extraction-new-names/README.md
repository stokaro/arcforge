# New names in an extraction

An archive can hold names that a folder cannot: two that differ only in case,
a character that Windows does not allow, or the same name twice. ArcForge
extracts such items under new names without a question (#1059). The result
says how many names are new, and Activity lists them.

## Reproduce the scene

Copy [extraction-names.zip](../../tests/fixtures/extraction-names.zip) as
`New names.zip`, open it and extract all of it into a new folder. Then open
Activity, select the extraction and scroll its report to the end. The names
depend on the disk:

| Item | macOS | Windows | Linux |
| --- | --- | --- | --- |
| `Field guide/Map.txt`, the second one | `Map (1).txt` | `Map (1).txt` | `Map (1).txt` |
| `Field guide/What's new?.txt` | As it is | `What's new_.txt` | As it is |
| `photos` beside `Photos` | One folder | One folder | Two folders |
| `Readme.txt` beside `README.txt` | `Readme (1).txt` | `Readme (1).txt` | Two files |

The fixture contains test text only.

## Earlier pictures

The PNGs in this folder show the list of new names that ArcForge had before
#1059. The list is gone. The next run of the
[capture procedure](../../docs/native-captures.md) records Activity in scene
162, and its pictures replace these.

[Run 51508932393](https://github.com/stokaro/arcforge/actions/runs/51508932393)
recorded them at `a0d0b829b`, with the pinned toolchain and a debug build of
the desktop application. All three are the original files, in light appearance
at 1×.

### macOS 26, Apple silicon

`aarch64-apple-darwin`, 1280 × 800. An AppKit sheet over the archive window.

![The former list on macOS 26](aarch64-apple-darwin/01-new-names.png)

### Windows Server 2025, x64

`x86_64-pc-windows-msvc`, 678 × 512. The Win32 dialog with its native frame.

![The former list on Windows Server 2025](x86_64-pc-windows-msvc/01-new-names.png)

### Ubuntu 24.04, x64

`x86_64-unknown-linux-gnu`, 1280 × 800 client area on Xvfb with Openbox and Mesa. The framebuffer excludes the window manager's title bar and frame.

![The former list on Ubuntu 24.04](x86_64-unknown-linux-gnu/01-new-names.png)
