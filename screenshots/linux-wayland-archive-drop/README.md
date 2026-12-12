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

The ZIP also matched byte for byte after each gesture.

## Update after editing a dragged-out file

[Mousepad save and ArcForge's update question](02-editor-update.png) ·
[native artifact](https://github.com/stokaro/arcforge/actions/runs/49035936856/artifacts/16642333807)

The opt-in workspace at `5e8d8757` handed the same file to Mousepad under
Wayland. The observer checked the text in the editor through accessibility,
typed a replacement, and saved it with Mousepad's Save command. ArcForge
detected the resulting private file edit and showed its native GTK update
question. Choosing Update Archive staged a replacement while the ZIP on
disk stayed byte for byte unchanged.

Folder delivery, saving the staged edit, recovery after closing, other
Wayland desktops, and X11 remain in
[#540](https://github.com/stokaro/arcforge/issues/540).
