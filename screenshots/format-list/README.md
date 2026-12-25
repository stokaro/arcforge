# The list of formats, sorted and searched

**Settings > Formats** lists what ArcForge can do with each format. A click on a
column title sorts by it, and the search looks in all columns (#1055).

## Reproduce the scene

Open Settings, choose Formats, type `image` in the search field and click the
title of the first column until the names go from the last to the first.

## Source and capture

[Run 51736157831](https://github.com/stokaro/arcforge/actions/runs/51736157831) recorded scene 166 at `d8dc723ce`. The
[capture procedure](../../docs/native-captures.md) uses the pinned toolchain
and a debug build of the desktop application. All three PNGs are the original
files, in light appearance at 1×.

I checked the order of the names, the sort mark in the title and the details of
the selected format. **Opens With** depends on the system: the runners of macOS
and Windows open `.img` files with their own programs.

## macOS 26, Apple silicon

`aarch64-apple-darwin`, 800 × 540. The Settings window with an AppKit table.

![The list of formats on macOS 26](aarch64-apple-darwin/01-sorted-formats.png)

## Windows Server 2025, x64

`x86_64-pc-windows-msvc`, 755 × 538. The Settings dialog with a Win32 list view.

![The list of formats on Windows Server 2025](x86_64-pc-windows-msvc/01-sorted-formats.png)

## Ubuntu 24.04, x64

`x86_64-unknown-linux-gnu`, 782 × 585. The Settings window that ArcForge draws. The framebuffer includes the title bar of Openbox.

![The list of formats on Ubuntu 24.04](x86_64-unknown-linux-gnu/01-sorted-formats.png)
