"""A visible GTK handler for the isolated help replay's URLs and documents."""

import json
import os
from pathlib import Path
import sys
from urllib.parse import unquote, urlsplit

import gi

gi.require_version("Gtk", "4.0")
from gi.repository import Gio, Gtk

ROOT = Path(os.environ["XDG_RUNTIME_DIR"]).parent / "flow"
TITLE = "ArcForge Help receiver"


def main():
    target = sys.argv[1]
    location = urlsplit(target)
    if location.scheme == "https":
        assert location.netloc == "github.com" and location.path.startswith("/stokaro/arcforge/")
        label = location.path
    else:
        assert location.scheme in {"", "file"}
        document = Path(unquote(location.path)).resolve(strict=True)
        bundle = Path(os.environ["ARCFORGE_HELP_BUNDLE"]).resolve()
        assert document.is_relative_to(bundle)
        assert document.name in {"release-notes.md", "THIRD_PARTY_NOTICES.md"}
        label = document.name
    app = Gtk.Application(application_id="org.stokaro.ArcForge.HelpReplay")

    def show(application):
        quit_action = Gio.SimpleAction.new("quit", None)
        quit_action.connect("activate", lambda *_: application.quit())
        application.add_action(quit_action)
        application.set_accels_for_action("app.quit", ["<Control>q"])
        window = Gtk.ApplicationWindow(application=application, title=TITLE)
        window.set_default_size(420, 120)
        window.set_child(Gtk.Label(label=label))
        window.present()
        temporary = ROOT / "viewer.pending"
        temporary.write_text(json.dumps({"target": target, "visible_label": label}) + "\n")
        temporary.replace(ROOT / "viewer.json")

    app.connect("activate", show)
    return app.run([])


if __name__ == "__main__":
    raise SystemExit(main())
