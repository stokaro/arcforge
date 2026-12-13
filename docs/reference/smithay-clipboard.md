# Files dropped under Wayland: smithay-clipboard

egui-winit reads and writes the Wayland clipboard through smithay-clipboard,
which creates a `wl_data_device` for each seat on its own thread. winit 0.30
creates none, so a drop from a file manager did nothing under Wayland
([#55](https://github.com/stokaro/arcforge/issues/55)).

A second data device in winit is not enough. Mutter keeps one data device per
client and seat: `data_device_manager_get_data_device` in
[`src/wayland/meta-wayland-data-device.c`](https://github.com/GNOME/mutter/blob/gnome-46/src/wayland/meta-wayland-data-device.c)
removes the client's earlier device from the seat's list before it adds the
new one, and drags and selections go only to the devices in that list. The
clipboard's device is created after winit's, so it would get every drag and
winit's none. A protocol trace of ArcForge in GNOME Shell 46 showed exactly
that. So the clipboard's own device also takes drags of files, and there is
one data device on every compositor.

The local copy under [vendor/smithay-clipboard](../../vendor/smithay-clipboard)
comes from the
[smithay-clipboard 0.7.3 package](https://crates.io/crates/smithay-clipboard/0.7.3)
at upstream revision
[`26c2f53f`](https://github.com/Smithay/smithay-clipboard/tree/26c2f53f15f6bdc4f41a442d0ae2c2d63bbc617c).
The original registry package SHA-256 is
`71704c03f739f7745053bde45fa203a46c58d25bc5c4efba1d9a60e9dba81226`.
ArcForge retains the package source, manifests, provenance and the full
[upstream MIT terms](../../vendor/smithay-clipboard/LICENSE). The package's
changelog, examples, lock file, CI and rustfmt settings and documentation
redirect are left out. The root `Cargo.toml` replaces the crates.io
release through `[patch.crates-io]`.

## Modifications

1. [`src/drag.rs`](../../vendor/smithay-clipboard/src/drag.rs) is new. It
   holds the handler an application sets with `set_file_drop_handler`, the
   events it gets (`Entered`, `Hovered`, `Left`, `Dropped`, each with the
   address of the surface's `wl_surface` proxy), and the decoder of a
   `text/uri-list`, which keeps the local `file:` URIs. Unit tests cover the
   decoder.
2. [`src/state.rs`](../../vendor/smithay-clipboard/src/state.rs): the data
   device handler, which ignored drags, now takes one that offers
   `text/uri-list` when the handler accepts its surface. It reads the list
   through the clipboard's event loop as soon as the drag enters, accepts it
   only as a copy, so the source never deletes the files, and gives the files
   to the handler when they are dropped. A list with no local file, a list
   over 16 MiB and a failed read are refused. Without a handler, drags are
   left alone, as in the release.
3. [`src/lib.rs`](../../vendor/smithay-clipboard/src/lib.rs) exports the
   `drag` module.

`apps/arcforge/src/wayland_drop.rs` sets the handler for the archive
window's surface and hands the files to egui as winit hands over a drop on
X11. Other windows, such as a detached preview, refuse drags.

Drop the copy when winit and egui-winit deliver Wayland drops on one data
device with the clipboard, and `scripts/check_linux_file_transfer.py` passes
its GNOME Shell steps at 1× and 2×.
