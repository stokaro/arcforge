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

## Source and capture

[Run 51736157831](https://github.com/stokaro/arcforge/actions/runs/51736157831) recorded scene 162 at `d8dc723ce`. The
[capture procedure](../../docs/native-captures.md) uses the pinned toolchain
and a debug build of the desktop application. All three PNGs are the original
files, in light appearance at 1×.

I checked the number of new names in the result and the list at the end of the
report against the table above.

## macOS 26, Apple silicon

`aarch64-apple-darwin`, 720 × 508. The Activity window with an AppKit table.

![The new names in Activity on macOS 26](aarch64-apple-darwin/01-new-names.png)

## Windows Server 2025, x64

`x86_64-pc-windows-msvc`, 825 × 557. The Activity dialog with a Win32 list view.

![The new names in Activity on Windows Server 2025](x86_64-pc-windows-msvc/01-new-names.png)

## Ubuntu 24.04, x64

`x86_64-unknown-linux-gnu`, 862 × 625. The Activity window that ArcForge draws. The framebuffer includes the title bar of Openbox.

![The new names in Activity on Ubuntu 24.04](x86_64-unknown-linux-gnu/01-new-names.png)
