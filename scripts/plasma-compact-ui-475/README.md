# Plasma Wayland compact workspace and child windows

The replay uses Debian 13 ARM64, Plasma/KWin 6.3.6, Breeze, and Weston
14.0.2. Run it in an isolated desktop or disposable container. The scripts
start a 1600 × 1000 Xvfb desktop, run a nested Weston X11/Pixman compositor,
and run KWin's QPainter path with a 1440 × 900 output at 1×. The included
window screenshots are taken from the composed Xvfb desktop.

1. Install `kwin-wayland`, `plasma-desktop`, `plasma-workspace`, `breeze`,
   `weston`, `wayland-utils`, `xvfb`, `xdotool`, `python3-pyatspi`,
   `at-spi2-core`, `dbus-x11`, `imagemagick`, `libegl-mesa0`, and the Mesa
   DRI drivers. Create a non-root replay account and put an unprivileged copy
   of the packaged `/usr/bin/kwin_wayland` at `/opt/kwin-wayland-unprivileged`
   so the nested test does not require `CAP_SYS_NICE`.
2. Copy the three Python files and `session.sh` from this directory into
   `/opt/replay`. Copy `check_wayland_archive_close.py`,
   `check_wayland_archive_go.py`, `check_wayland_window_captions.py`,
   `check_x11_archive_open_scroll.py`, and `probe_gnome_settings_buffer.py`
   from the parent `scripts` directory into `/opt/replay`.
3. Generate `/opt/fixtures/workspace-demo.zip` from the repository with
   `python3 scripts/generate_ui_fixture.py /opt/fixtures/workspace-demo.zip --images`.
   Provide the clean Linux ARM64 bundle under
   `/opt/<mode>/arcforge-0.1.0-dev-aarch64-unknown-linux-gnu/`, including
   `arcforge`, `BUILD-INFO.json`, and the bundle's `share` tree.
4. From the non-root replay account run `bash /opt/replay/session.sh footer 213`
   for the compact Files controls and status, or `bash /opt/replay/session.sh
   children 217` for child windows and focus. To require that every child
   buffer fit inside KWin's configured work area in the latter replay, set
   `ARCFORGE_CHECK_WORKAREA=1`. Use an unused X display number for the run.
   Composed PNGs, JSON reports, and raw Wayland logs are written to
   `evidence-<display>` in the replay account's home directory.
