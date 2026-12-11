"""A GTK 3 entry that logs its input method preedit and text.

check_linux_ime_search.py runs it with GTK_IM_MODULE=ibus and with
GTK_IM_MODULE=xim as a native reference for the keys it sends ArcForge.
Usage: linux_ime_reference_entry.py LOG.json
"""

import json
import os
import sys
import time

import gi

gi.require_version("Gtk", "3.0")
from gi.repository import Gtk  # noqa: E402


def main(log_path):
    events = []
    started = time.monotonic()

    def record(kind, value):
        events.append({"t": round(time.monotonic() - started, 3), "event": kind, "value": value})
        with open(log_path, "w", encoding="utf-8") as stream:
            json.dump({"im_module": os.environ.get("GTK_IM_MODULE"), "events": events},
                      stream, ensure_ascii=False, indent=1)

    window = Gtk.Window(title="Input method reference")
    window.set_default_size(420, 60)
    entry = Gtk.Entry()
    entry.connect("preedit-changed", lambda _entry, preedit: record("preedit", preedit))
    entry.connect("changed", lambda field: record("text", field.get_text()))
    window.add(entry)
    window.connect("destroy", Gtk.main_quit)
    window.show_all()
    entry.grab_focus()
    record("ready", "")
    Gtk.main()


if __name__ == "__main__":
    main(sys.argv[1])
