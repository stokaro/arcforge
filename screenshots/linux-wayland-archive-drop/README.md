# Copy an archive entry to Nautilus over Wayland

Nautilus shows the copied `Guide café.txt` while ArcForge keeps the source
ZIP open. The original 1024 × 768 image shows both windows in a light, 1×
nested Sway 1.9 session on Ubuntu 24.04 with Nautilus 46.4.

[Completed copy](01-nautilus-copy.png) ·
[native artifact](https://github.com/stokaro/arcforge/actions/runs/49035559759/artifacts/16642801808)

The [native replay](https://github.com/stokaro/arcforge/blob/90cf9f7476a7b3c611d54020a412f184eea5059b/probe/check-arcforge-wayland-drop.sh)
used the debug ArcForge workspace with its experimental Wayland source
enabled. It created a one-entry ZIP using Python's standard library. The
runner kept the same ArcForge and Nautilus windows for all three gestures.

1. Hold the selected entry over Nautilus. Verify that no private copy folder
   or destination file exists. Release and compare the copied bytes.
2. Hold the next drag over Nautilus, move back into the compositor gap and
   release. Verify that the private copy count and destination are unchanged.
3. Repeat Copy, compare the copied bytes, and wait until Nautilus exposes
   the file in its accessibility tree before capturing the screen.

The ZIP also matched byte for byte after each gesture. The captured source
is the opt-in workspace experiment. Folder and editor delivery, recovery,
other Wayland desktops, and X11 are tracked in
[#540](https://github.com/stokaro/arcforge/issues/540).
