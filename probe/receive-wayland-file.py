"""Receive a local file through GTK's native Wayland drop target."""

from pathlib import Path
import sys

import gi

gi.require_version("Gtk", "4.0")
from gi.repository import Gdk, Gtk

expected_source, received_file = map(Path, sys.argv[1:])
application = Gtk.Application(application_id="org.arcforge.DragReceiver")


def activate(app):
    window = Gtk.ApplicationWindow(
        application=app, title="ArcForge drag receiver", decorated=False
    )
    label = Gtk.Label(label="Drop a file here")
    window.set_child(label)
    target = Gtk.DropTarget.new(Gdk.FileList, Gdk.DragAction.COPY)

    def enter(_target, _x, _y):
        print("target-enter", flush=True)
        return Gdk.DragAction.COPY

    def leave(_target):
        print("target-leave", flush=True)

    def receive(_target, value, _x, _y):
        sources = [file.get_path() for file in value.get_files()]
        if sources != [str(expected_source)]:
            print(f"unexpected dropped paths {sources!r}", file=sys.stderr, flush=True)
            return False
        received_file.write_bytes(expected_source.read_bytes())
        print("target-read-file", flush=True)
        return True

    target.connect("enter", enter)
    target.connect("leave", leave)
    target.connect("drop", receive)
    window.add_controller(target)
    window.present()


application.connect("activate", activate)
sys.exit(application.run([]))
