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
that. So the clipboard's own device also takes drags of files.

eframe also creates a clipboard for each window it opens, such as a detached
preview, and with it another data device. Mutter gives a drag to one device
of the client, the newest. A device created while ArcForge does not have the
keyboard focus also takes the earlier one out of the seat's list, so closing
that window left none: no drop and no paste from another app until ArcForge
started again. wlroots sends a drag to every device of a client, so each
would have reported the same drop. The copy therefore gives every clipboard of one
display the same thread and data device.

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
   events it gets (`Entered`, `Hovered`, `Moved`, `Left`, `Dropped`, each
   with the address of the surface's `wl_surface` proxy), and the decoder of a
   `text/uri-list`, which keeps the local `file:` URIs. The decoder is
   public so that the tests in `apps/arcforge/src/wayland_drop.rs` cover it;
   this crate is not a workspace member, and its own tests would not run.
2. [`src/state.rs`](../../vendor/smithay-clipboard/src/state.rs): the data
   device handler, which ignored drags, now takes one that offers
   `text/uri-list` when the handler accepts its surface. It reads the list
   through the clipboard's event loop as soon as the drag enters, accepts it
   only as a copy, so the source never deletes the files, and gives the files
   to the handler when they are dropped. A list with no local file, a list
   over 16 MiB and a failed read are refused. Without a handler, drags are
   left alone, as in the release. While it has a drag, it reports where the
   drag is over the surface (`Moved`), from the enter and motion events, so
   the application can tell which of its drop targets is under the files.
3. [`src/lib.rs`](../../vendor/smithay-clipboard/src/lib.rs) exports the
   `drag` module, and `Clipboard::new` gives a display's existing worker
   thread to every later clipboard of that display. The last clipboard to
   drop ends the thread. A load sends its request and takes its reply under
   one lock, so clipboards of two threads do not take each other's replies.
4. The outbound drag worker borrows the clipboard's existing data device
   for the initiating pointer seat. It owns the drag source and its event
   queue. The clipboard worker keeps ownership of the device, so the inbound
   handlers and selection stay registered after the drag. With several
   pointer seats, an ambiguous origin is refused. The outbound lease keeps
   the worker alive and rejects file offers that return to ArcForge on that
   seat before the drag ends.

`apps/arcforge/src/wayland_drop.rs` sets the handler for the archive
window's surface and hands the files to egui as winit hands over a drop on
X11. Other windows, such as a detached preview, refuse drags.

Drop the copy when winit and egui-winit deliver Wayland drops on one data
device with the clipboard, and `scripts/check_linux_file_transfer.py` passes
its GNOME Shell steps at 1× and 2×.

The Wayland archive drag workflow also runs the GNOME replay with
`ARCFORGE_REPLAY_ROUND_TRIP_DRAG=1`. It observes a file entering the
archive, a file copied out to Files, the refusal of an outbound drag dropped
back into ArcForge, and another file entering the same archive. The Wayland
trace must show exactly one data device issuing both drag requests.
