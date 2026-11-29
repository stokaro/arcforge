#!/usr/bin/env python3
"""A native GTK 4 list that `cargo xtask type-capture` measures ArcForge's
list text against.

It shows three folder names in a Gtk.ColumnView, the widget GNOME Files uses
for its list view, with the given font, reads the window's pixels from the X
server and reports where the first name is drawn, in the image's pixels. The
scale follows GDK_SCALE, as ArcForge's follows WINIT_X11_SCALE_FACTOR.

Usage: python3 native_list_gtk.py OUTPUT.png light|dark "FONT DESCRIPTION"
"""

import json
import os
import sys


def output(value):
    print(json.dumps(value, indent=2, sort_keys=True))


def main(arguments):
    if (len(arguments) != 3 or arguments[1] not in ("light", "dark")
            or not arguments[0].endswith(".png") or not os.path.isabs(arguments[0])):
        output({"status": "unavailable",
                "reason": "expected an absolute OUTPUT.png, light|dark and a font description"})
        return 2
    path, appearance, font = arguments
    if os.path.lexists(path):
        output({"status": "unavailable", "reason": "refusing to overwrite an existing capture path"})
        return 2
    if os.environ.get("GDK_BACKEND") != "x11" or not os.environ.get("DISPLAY"):
        output({"status": "unavailable", "reason": "the reference list reads pixels from an X11 display"})
        return 2

    import gi
    gi.require_version("Gtk", "4.0")
    gi.require_version("GdkX11", "4.0")
    gi.require_version("Graphene", "1.0")
    from gi.repository import GdkX11, GLib, Graphene, Gtk
    from PIL import Image
    from Xlib import X, display

    settings = Gtk.Settings.get_default()
    settings.set_property("gtk-font-name", font)
    settings.set_property("gtk-application-prefer-dark-theme", appearance == "dark")

    labels = {}

    def setup(_factory, item):
        item.set_child(Gtk.Label(xalign=0))

    def bind(_factory, item):
        label = item.get_child()
        name = item.get_item().get_string()
        label.set_label(name)
        labels[name] = label

    factory = Gtk.SignalListItemFactory()
    factory.connect("setup", setup)
    factory.connect("bind", bind)
    model = Gtk.StringList.new(["Documents", "Photos", "Data"])
    view = Gtk.ColumnView(model=Gtk.NoSelection(model=model))
    column = Gtk.ColumnViewColumn(title="Name", factory=factory)
    column.set_expand(True)
    view.append_column(column)
    view.set_show_column_separators(False)
    view.set_show_row_separators(False)
    window = Gtk.Window(title="Native list reference", decorated=False)
    window.set_default_size(360, 140)
    window.set_child(view)
    window.present()

    result = {"code": 1, "value": {"status": "unavailable", "reason": "the list was not drawn in time"}}
    loop = GLib.MainLoop()

    def capture():
        try:
            result["value"] = grab()
            result["code"] = 0
        except Exception as error:  # reported as evidence, never swallowed
            result["value"] = {"status": "unavailable", "reason": str(error)}
        loop.quit()
        return GLib.SOURCE_REMOVE

    def grab():
        label = labels.get("Documents")
        if label is None or not label.get_mapped():
            raise RuntimeError("the list drew no rows")
        native = window.get_native()
        surface = native.get_surface()
        scale = surface.get_scale_factor()
        found, point = label.compute_point(window, Graphene.Point())
        if not found:
            raise RuntimeError("the label is not inside the window")
        offset_x, offset_y = native.get_surface_transform()
        rect = [(point.x + offset_x) * scale, (point.y + offset_y) * scale,
                label.get_width() * scale, label.get_height() * scale]
        connection = display.Display()
        xwindow = connection.create_resource_object("window", GdkX11.X11Surface.get_xid(surface))
        geometry = xwindow.get_geometry()
        pixels = xwindow.get_image(0, 0, geometry.width, geometry.height, X.ZPixmap, 0xFFFFFFFF)
        info = connection.display.info
        if len(pixels.data) != geometry.width * geometry.height * 4:
            raise RuntimeError("XGetImage did not return a 32-bit frame")
        raw_mode = "BGRX" if info.image_byte_order == X.LSBFirst else "XRGB"
        image = Image.frombytes("RGB", (geometry.width, geometry.height), pixels.data,
                                "raw", raw_mode, geometry.width * 4, 1)
        image.save(path)
        connection.close()
        context = label.get_pango_context()
        resolved = context.load_font(context.get_font_description())
        return {
            "status": "captured",
            "toolkit": "GTK %d.%d.%d Gtk.ColumnView" % (
                Gtk.get_major_version(), Gtk.get_minor_version(), Gtk.get_micro_version()),
            "appearance": appearance,
            "label": "Documents",
            "label_rect": rect,
            "scale": scale,
            "font": {
                "requested": font,
                "resolved": resolved.describe().to_string() if resolved else None,
            },
            "renderer": type(native.get_renderer()).__name__,
            "settings": {
                key: settings.get_property(key)
                for key in ("gtk-xft-antialias", "gtk-xft-hinting", "gtk-xft-hintstyle",
                            "gtk-xft-rgba", "gtk-xft-dpi")
            },
            "capture_api": "XGetImage of the GTK window (python3-xlib)",
            "process_id": os.getpid(),
        }

    # Draw for a second before reading pixels, as the other helpers do.
    GLib.timeout_add(1000, capture)
    GLib.timeout_add(15000, loop.quit)
    loop.run()
    window.destroy()
    output(result["value"])
    return result["code"]


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
