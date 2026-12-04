# Scroll position when opening another archive

In the original archive, scroll until `Original-119.txt` is visible. Open the GTK file chooser with Ctrl+O and press Escape. The same part of the list stays visible. Open the chooser again, select `Second.zip`, and press Return. The same window shows the new archive from `Replacement-000`.

1. [Original archive after scrolling](linux-x11/01-scrolled-original.png)
2. [Original scroll position after Escape](linux-x11/02-canceled-open-keeps-position.png)
3. [Replacement archive starting at its first row](linux-x11/03-replacement-starts-at-first-entry.png)

## Linux X11 capture

These unaltered images include the Openbox caption and window controls. They show ArcForge in light appearance on Debian 13 ARM64 at 96 DPI, with a 1600 × 1000 Xvfb display and a 1140 × 720 client area. The bundle from [CI run 47282431384](https://github.com/stokaro/arcforge/actions/runs/47282431384) reports clean source commit `58e68524a35418985972eff9d7ad2db32aa6b23c`. Its source tree matches PR head `d2a97724`. [Evidence summary](linux-x11/replay.json)

The native caption and menu remain visible, the three pane widths stay steady, and the archive title and path bar change together. Name, Modified, Size, Kind, and Ratio are readable at this width. The name column shortens `Replacement-000.txt` while leaving the first entry recognizable. The inspector shows Archive Info throughout because neither archive has a selected row. The Outline row pixels in the first two frames are identical with the scrollbar outside the compared region.

The [replay script](../../scripts/check_x11_archive_open_scroll.py) generates two synthetic ZIPs of 120 files each, uses XTEST to scroll and operate the owned GTK 4.18.6 chooser, and compares both archives' bytes before and after the replay. Run it as a disposable user in an isolated English X11 desktop with Openbox, session D-Bus, the bundled GTK helper, Python 3, xdotool, xprop, ImageMagick, and Tesseract English data. Set the display to 1600 × 1000 at 96 DPI and pass the unpacked executable, a new output directory, and the source revision.

```sh
export XDG_SESSION_TYPE=x11 XDG_CURRENT_DESKTOP=OPENBOX LC_ALL=C.UTF-8
export LIBGL_ALWAYS_SOFTWARE=1 OMP_THREAD_LIMIT=1
xvfb-run -a -s '-screen 0 1600x1000x24 -dpi 96 -nolisten tcp' \
    dbus-run-session -- sh -ec '
        openbox &
        wm=$!
        trap "kill $wm 2>/dev/null || true" EXIT
        for attempt in $(seq 1 50); do
            if xprop -root _NET_SUPPORTING_WM_CHECK | grep -q "window id"; then break; fi
            sleep .1
        done
        xprop -root _NET_SUPPORTING_WM_CHECK | grep -q "window id"
        python3 scripts/check_x11_archive_open_scroll.py "$1" "$2" --source "$3"
    ' sh /path/to/arcforge /path/to/new-output 58e68524a35418985972eff9d7ad2db32aa6b23c
```

## Windows replay

The [Windows replay](../../scripts/check_windows_archive_open_scroll.ps1) runs on the hosted Windows desktop in CI. It uses a real wheel gesture and clicks the Open toolbar button. The owned system picker receives Cancel or an Open command with the synthetic filename set through UI Automation. The replay compares the first visible row and its screen position after Cancel and requires the new archive to start at row zero in the same window. It records workspace and picker captures under `archive-open-scroll` in the `native-marquee` artifact.

This evidence gallery covers Outline on Linux X11. Verified output from the Windows replay and the native replacement sequence on GNOME Wayland, Plasma Wayland, and macOS are pending.
