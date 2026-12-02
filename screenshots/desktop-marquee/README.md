# Archive rectangle selection on native desktops

[#334](https://github.com/stokaro/arcforge/issues/334) and [#180](https://github.com/stokaro/arcforge/issues/180) cover real desktop input. These scenes use an ordinary ArcForge build and X11 XTEST pointer events sent through the desktop. Each PNG shows the complete X11 display with the composited window and its native title bar.

## Build and fixture

The [Linux x64 bundle from CI](https://github.com/stokaro/arcforge/actions/runs/46791940806) identifies source commit `8f2137a718523951e8729aaf91d98ac3134b57de`. Its tree `1974d94e5630c8426426319e78f748c94d6fe3cb` matches [#335](https://github.com/stokaro/arcforge/pull/335) at `7fb67ea45119ed22d4a315fcf5ff73f9d48ce2b1`. Start `arcforge marquee-demo.zip` in a clean desktop session. Create the fixture with Python 3 and zlib.

```python
from zipfile import ZIP_DEFLATED, ZipFile, ZipInfo

with ZipFile("marquee-demo.zip", "w", compression=ZIP_DEFLATED) as archive:
    for number in range(1, 181):
        entry = ZipInfo(f"Note {number:03}.txt", (2026, 1, 15, 10, 30, 0))
        archive.writestr(
            entry,
            f"ArcForge selection fixture, entry {number}.\n",
            compress_type=ZIP_DEFLATED,
        )
```

The fixture used here has SHA-256 `5c1034c4c8e08ac32891404a5a412722e8d58ca7fa1d1174721bef5d6d5fde3f`. The test uses Outline at the default row size, with the Files and Inspector panes open. The archive has 180 entries, and at most 23 rows fit in the viewport at any one time.

## GNOME 46 on X11

Ubuntu 24.04.5 x86-64, GNOME Shell `46.0-0ubuntu6~24.04.18`, Mutter `46.2-1ubuntu0.24.04.18`, Xvfb `21.1.12`, 1600 × 1000 pixels at 1× in the light appearance, with a 1280 × 800 ArcForge client window. The disposable container ran an isolated system D-Bus and logind, then `gnome-session --session=gnome-dummy --disable-acceleration-check` and `gnome-shell --x11 --replace` on the Xvfb display. ArcForge was the active X11 window. The shell's session manager and system bus were required for compositor startup.

| Input and state | Result |
| --- | --- |
| Press in the white space after the first filename and drag down | [17 selected](gnome-x11/02-drag-in-list.png). The drag started inside a populated row. |
| Hold the pressed pointer at the bottom of the list | [40 selected](gnome-x11/03-at-list-edge.png) on the first downward autoscroll. |
| Move below the window while still holding the button | [70 selected](gnome-x11/04-outside-window.png). Scrolling and selection continued outside. |
| Release below the window and wait | [73 selected](gnome-x11/05-after-release.png). A later capture had zero changed pixels inside the ArcForge frame. |
| Start near the bottom, drag up, and move above the window with the button held | [51 selected](gnome-x11/08-outside-top.png). Earlier rows scrolled into the viewport. |
| Release above the window | [55 selected](gnome-x11/09-upward-release.png). |

With the GNOME client origin at `(159, 91)`, use `xdotool mousemove 542 248 mousedown 1`, then move to `(686, 700)`, `(686, 853)`, and `(686, 949)` while holding the button. Hold the pointer at the list edge for about two seconds before moving below the window, then release with `xdotool mouseup 1`. For the upward drag start at `(542, 833)` in the scrolled viewport, move to `(686, 242)`, then `(686, 40)`, and release. Use the same positions relative to the table and desktop if the window sits elsewhere. Capture with `import -window root` while the button is held and again after release.

## KDE KWin 6 on X11

Debian 13 x86-64, KWin `6.3.6-1+deb13u1`, Xvfb `21.1.16`, 1600 × 1000 pixels at 1× in the light appearance, with a 1280 × 800 ArcForge client window. The fixture and binary are the same as for GNOME. The isolated session ran `kwin_x11 --replace`, with the application active and receiving XTEST input. Plasma Shell failed to start because its ELF loader could not apply the libc memory protection. These frames establish behavior under the KWin window manager.

| Input and state | Result |
| --- | --- |
| Press inside the populated first row after the filename and drag down | [17 selected](kwin-x11/02-drag-in-list.png). |
| Hold at the bottom of the list and move below the window | [40 selected at the list edge](kwin-x11/03-at-list-edge.png) and [70 below the window](kwin-x11/04-outside-window.png). |
| Release below the window and wait | [73 selected](kwin-x11/05-after-release.png). A capture two seconds later had zero changed pixels inside the ArcForge frame. |
| Drag from the bottom of the scrolled list to above the window, then release | [57 selected with the button held](kwin-x11/08-outside-top.png) and [60 after release](kwin-x11/09-upward-release.png). |

With the KWin client origin at `(160, 113)`, press at `(542, 268)` and move to `(686, 723)`, `(686, 875)`, then `(686, 967)` before release. For the upward drag start at `(542, 856)`, move to `(686, 261)`, then `(686, 40)`, and release.

The window captions and menu labels remain legible above the command bar on both desktops. File names and metadata remain legible in the active selection, and the inspector stays on archive info for the multi-selection. The app retained window focus during the drag. The KDE title bar uses the generic X11 application icon in this session.

## Windows 11 x64

The [native CI run](https://github.com/stokaro/arcforge/actions/runs/46801590670) opened a separate 100-entry `marquee-demo.zip` from `scripts/generate_ui_fixture.py --long-outline`. The ZIP stayed byte-identical. The Windows build was 26100 at 96 DPI, with a 902 × 572 composed ArcForge window in light appearance. Source commit `bd75ab45d570fcc9aea32fe7610b0bb29a82a03f` has the same tree `c6b2440ec0de206bd42c0305abbe0379bdb3f073` as [#339](https://github.com/stokaro/arcforge/pull/339) at `9137f55`.

| Input and state | Result |
| --- | --- |
| Press inside the populated first row and drag down | [8 selected](windows-x64/down-01-in-list.png). |
| Hold below the full Win32 window bounds | [At least 55 selected](windows-x64/down-02-outside-window.png), with 18 rows fitting the viewport. |
| Release below the window while additional rows are still available | [60 selected](windows-x64/down-03-released.png), with the first visible row and count stable for the following 800 ms. |
| Start near the bottom and drag up | [6 selected](windows-x64/up-01-in-list.png). |
| Hold above the full window bounds, then release | [At least 38 selected while held](windows-x64/up-02-outside-window.png) and [44 after release](windows-x64/up-03-released.png), with the earlier rows still available to scroll. |

The command strip and inspector remain legible at this width. With both panes open, the Name column clips the distinguishing digits from these short file names. The selected rows cannot be identified by name in these frames. Compact table sizing needs a separate correction.

The hosted ARM64 window did not gain a usable foreground frame. The native gesture remains unverified on Windows ARM64 and macOS. Full Plasma Shell and Wayland gesture captures also remain open.
