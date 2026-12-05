"""Exercise archive history in a disposable Wayland desktop nested under X11."""

import argparse
import csv
import ctypes
import hashlib
import json
import os
from pathlib import Path
import re
import subprocess
import time
import zipfile

from gi.repository import Gio, GLib
import pyatspi


parser = argparse.ArgumentParser(description=__doc__)
parser.add_argument("application", type=Path)
parser.add_argument("output", type=Path)
input_mode = parser.add_mutually_exclusive_group()
input_mode.add_argument("--keys-only", action="store_true", help="Run the menu and keyboard scenes without X11 side buttons.")
input_mode.add_argument("--mutter-side-buttons", action="store_true", help="Use Mutter's virtual pointer in the isolated GNOME test session.")
input_mode.add_argument("--mutter-native-display", action="store_true", help="Use Mutter's virtual monitor and native input backend.")
parser.add_argument("--appearance", choices=("light", "dark"), default="light")
args = parser.parse_args()
uses_mutter = args.mutter_side_buttons or args.mutter_native_display
if os.environ.get("XDG_SESSION_TYPE") != "wayland" or not os.environ.get("WAYLAND_DISPLAY"):
    parser.error("Use a disposable Wayland desktop.")
if not args.mutter_native_display and not os.environ.get("DISPLAY"):
    parser.error("The nested replay also requires an outer X11 display.")
if uses_mutter and os.environ.get("ARCFORGE_TEST_SESSION") != "nested-gnome-history":
    parser.error("The virtual pointer requires the disposable GNOME history test session.")

out = args.output.resolve()
out.mkdir(parents=True, exist_ok=True)
desktop = pyatspi.Registry.getDesktop(0)
settings = out / "portable"
settings.mkdir()
(settings / "settings.json").write_text(json.dumps({
    "appearance": args.appearance,
    "window": {"width": 1280, "height": 780},
    "pane_sizes": {"favorites": 200, "inspector": 310},
}) + "\n")

fixture = out / "Navigation.zip"
members = ("RootMarker.txt", "Alpha/AlphaMarker.txt", "Alpha/Beta/BetaMarker.txt")
if uses_mutter:
    members += ("Alpha/Beta/Gamma/GammaMarker.txt",)
with zipfile.ZipFile(fixture, "x") as archive:
    for name in members:
        record = zipfile.ZipInfo(name, (2026, 1, 15, 10, 30, 0))
        archive.writestr(record, b"ArcForge synthetic navigation marker.\n")
digest = hashlib.sha256(fixture.read_bytes()).digest()

protocol = out / "wayland-client.log"
pointer_events = re.compile(rb"wl_pointer[@#](\d+)\.button\((\d+),\s*(\d+),\s*(\d+),\s*([01])\)")
desktop_name = os.environ["XDG_CURRENT_DESKTOP"]
results = {"status": "failed", "desktop": desktop_name, "appearance": args.appearance, "stages": []}


def walk(node, depth=0):
    yield node
    if depth < 14:
        for index in range(min(node.childCount, 200)):
            try:
                child = node.getChildAtIndex(index)
                if child is not None:
                    yield from walk(child, depth + 1)
            except (RuntimeError, LookupError):
                continue


def find(root, text, roles=()):
    if root is not None:
        return next((node for node in walk(root)
                     if node.name == text and (not roles or node.getRoleName() in roles)), None)


def wait(description, predicate):
    until = time.monotonic() + 15
    while time.monotonic() < until:
        if result := predicate():
            return result
        time.sleep(0.10)
    raise AssertionError(f"Timed out waiting for {description}")


def snapshot(name):
    file = out / (name + ".png")
    if args.mutter_native_display:
        pointer.capture(file)
    else:
        subprocess.run(["import", "-window", "root", str(file)], check=True, timeout=8)
    return file


def keys(*names):
    if args.mutter_native_display:
        for name in names:
            pointer.key(name)
    else:
        subprocess.run(["xdotool", "key", "--clearmodifiers", *names], check=True)


def position(word, min_x=220, min_y=105, max_y=800):
    # The pointer can cover the next folder name after a navigation step.
    pointer.move((720, 675))

    def locate():
        image = snapshot("pointer-target")
        data = subprocess.check_output(
            ["tesseract", str(image), "stdout", "--psm", "11", "tsv"],
            text=True, stderr=subprocess.DEVNULL, timeout=8,
        )
        for token in csv.DictReader(data.splitlines(), delimiter="\t"):
            if token["text"].casefold() == word.casefold():
                x, y = int(token["left"]), int(token["top"])
                if min_x < x < 1110 and min_y < y < max_y:
                    return (x + int(token["width"]) // 2, y + int(token["height"]) // 2)
        return None

    return wait(f"{word} in the composed archive outline", locate)


class Xtest:
    def __init__(self):
        self.x11 = ctypes.CDLL("libX11.so.6")
        self.test = ctypes.CDLL("libXtst.so.6")
        self.x11.XOpenDisplay.argtypes = [ctypes.c_char_p]
        self.x11.XOpenDisplay.restype = ctypes.c_void_p
        self.x11.XSync.argtypes = [ctypes.c_void_p, ctypes.c_int]
        self.x11.XCloseDisplay.argtypes = [ctypes.c_void_p]
        self.test.XTestFakeMotionEvent.argtypes = [
            ctypes.c_void_p, ctypes.c_int, ctypes.c_int, ctypes.c_int, ctypes.c_ulong,
        ]
        self.test.XTestFakeButtonEvent.argtypes = [
            ctypes.c_void_p, ctypes.c_uint, ctypes.c_int, ctypes.c_ulong,
        ]
        self.display = self.x11.XOpenDisplay(None)
        assert self.display, "Unable to open the outer X11 test display"

    def move(self, point):
        assert self.test.XTestFakeMotionEvent(self.display, -1, *point, 0)
        self.x11.XSync(self.display, False)
        time.sleep(0.10)

    def button(self, number, down):
        assert self.test.XTestFakeButtonEvent(self.display, number, down, 0)
        self.x11.XSync(self.display, False)

    def double_click(self, word):
        self.move(position(word))
        for _ in range(2):
            self.button(1, True)
            time.sleep(0.055)
            self.button(1, False)
            time.sleep(0.095)

    def close(self):
        self.x11.XCloseDisplay(self.display)


class MutterPointer:
    service = "org.gnome.Mutter.RemoteDesktop"

    def __init__(self, native_display=False):
        self.bus = Gio.bus_get_sync(Gio.BusType.SESSION)
        self.session = self.call("/org/gnome/Mutter/RemoteDesktop", self.service, "CreateSession").unpack()[0]
        self.session_interface = f"{self.service}.Session"
        self.pipewire_node = None
        if native_display:
            self.xkb = ctypes.CDLL("libxkbcommon.so.0")
            self.xkb.xkb_keysym_from_name.argtypes = [ctypes.c_char_p, ctypes.c_int]
            self.xkb.xkb_keysym_from_name.restype = ctypes.c_uint32
            self.connect_capture()
        else:
            self.call(self.session, self.session_interface, "Start")

    def call(self, path, interface, method, parameters=None, service=None):
        return self.bus.call_sync(service or self.service, path, interface, method, parameters,
                                  None, Gio.DBusCallFlags.NONE, 5000)

    def button(self, code, pressed):
        self.call(self.session, self.session_interface, "NotifyPointerButton", GLib.Variant("(ib)", (code, pressed)))

    def connect_capture(self):
        session_id = self.call(self.session, "org.freedesktop.DBus.Properties", "Get",
                               GLib.Variant("(ss)", (self.session_interface, "SessionId"))).unpack()[0]
        service = "org.gnome.Mutter.ScreenCast"
        capture_session = self.call("/org/gnome/Mutter/ScreenCast", service, "CreateSession", GLib.Variant(
            "(a{sv})", ({"remote-desktop-session-id": GLib.Variant("s", session_id)},)), service).unpack()[0]
        self.stream = self.call(capture_session, f"{service}.Session", "RecordMonitor", GLib.Variant(
            "(sa{sv})", ("", {"cursor-mode": GLib.Variant("u", 1)})), service).unpack()[0]

        def stream_ready(_connection, _sender, _path, _interface, _signal, payload):
            self.pipewire_node = payload.unpack()[0]

        subscription = self.bus.signal_subscribe(service, f"{service}.Stream", "PipeWireStreamAdded",
                                                 self.stream, None, Gio.DBusSignalFlags.NONE, stream_ready)
        try:
            self.call(self.session, self.session_interface, "Start")
            context = GLib.MainContext.default()

            def observed_node():
                while context.pending():
                    context.iteration(False)
                return self.pipewire_node

            wait("Mutter's PipeWire monitor stream", observed_node)
        finally:
            self.bus.signal_unsubscribe(subscription)

    def capture(self, file):
        subprocess.run([
            "gst-launch-1.0", "-q", "pipewiresrc", f"path={self.pipewire_node}", "num-buffers=1",
            "!", "videoconvert", "!", "pngenc", "!", "filesink", f"location={file}",
        ], check=True, timeout=12)

    def move(self, point):
        self.call(self.session, self.session_interface, "NotifyPointerMotionAbsolute",
                  GLib.Variant("(sdd)", (self.stream, float(point[0]), float(point[1]))))
        time.sleep(0.10)

    def primary(self, pressed):
        self.button(272, pressed)

    def double_click(self, word):
        self.move(position(word))
        for _ in range(2):
            self.primary(True)
            time.sleep(0.055)
            self.primary(False)
            time.sleep(0.095)

    def key(self, combination):
        modifiers = {"alt": "Alt_L", "ctrl": "Control_L"}
        symbols = [self.xkb.xkb_keysym_from_name(modifiers.get(name, name).encode(), 0)
                   for name in combination.split("+")]
        assert all(symbols), combination
        for pressed, ordered in ((True, symbols), (False, reversed(symbols))):
            for symbol in ordered:
                self.call(self.session, self.session_interface, "NotifyKeyboardKeysym",
                          GLib.Variant("(ub)", (symbol, pressed)))

    def close(self):
        self.call(self.session, self.session_interface, "Stop")


def pointer_observation(offset, codes, down):
    with protocol.open("rb") as trace:
        trace.seek(offset)
        return next((int(button) for _, _, _, button, state in pointer_events.findall(trace.read())
                     if int(button) in codes and int(state) == down), None)


def archive_root():
    return next((app for app in desktop if find(app, "RootMarker.txt", ("table row",))), None)


def locations(root):
    return [name.rsplit("/", 1)[-1] for name in members
            if find(root, name.rsplit("/", 1)[-1], ("table row",))]


def at_location(root, name):
    return locations(root) == [name + "Marker.txt"]


def require_location(root, location, capture=None):
    wait(f"the {location} contents without other folders' markers", lambda: at_location(root, location))
    if capture:
        snapshot(capture)
        results["stages"].append({"capture": capture + ".png", "only_visible_marker": location + "Marker.txt"})


def observe_location(root, location, duration=0.6):
    until = time.monotonic() + duration
    while time.monotonic() < until:
        assert at_location(root, location), f"Expected to stay in {location}, observed {locations(root)}"
        time.sleep(0.05)


def replay_side_button(root, send, button, codes, origin, destination, frame):
    offset = protocol.stat().st_size
    send(button, True)
    observed = wait(f"Wayland press for injected button {button}", lambda: pointer_observation(offset, codes, True))
    observe_location(root, origin)
    send(button, False)
    wait(f"Wayland release for injected button {button}", lambda: pointer_observation(offset, {observed}, False))
    require_location(root, destination)
    observe_location(root, destination)
    require_location(root, destination, frame)
    with protocol.open("rb") as trace:
        trace.seek(offset)
        notifications = [tuple(map(int, match)) for match in pointer_events.findall(trace.read())]
    # One seat event can be announced on multiple wl_pointer objects. Check
    # for duplicates within each object, then compare distinct seat events.
    assert len(notifications) == len(set(notifications)), notifications
    event_identities = list(dict.fromkeys(event[1:] for event in notifications))
    assert [event[2:] for event in event_identities] == [(observed, 1), (observed, 0)], notifications
    resource_count = len({event[0] for event in notifications})
    results["stages"][-1].update({"input_button": button, "wl_pointer_button": observed,
                                  "origin_preserved_on_press": True, "observed_stable_seconds": 0.6,
                                  "wayland_events": len(event_identities), "pointer_resources": resource_count})


def go_items(anchor):
    image = snapshot("go-observation")
    x, y = anchor
    left, top = x - 30, y + 4
    crop = out / "go-ocr.png"
    subprocess.run(
        ["convert", str(image), "-crop", f"240x65+{left}+{top}", "+repage", "-resize", "300%", str(crop)],
        check=True, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL,
    )
    data = subprocess.check_output(
        ["tesseract", str(crop), "stdout", "--psm", "6", "tsv"],
        text=True, stderr=subprocess.DEVNULL, timeout=8,
    )
    found = {}
    for token in csv.DictReader(data.splitlines(), delimiter="\t"):
        word = token["text"].casefold()
        if word in ("back", "forward"):
            found[word] = (
                left + (int(token["left"]) + int(token["width"]) // 2) // 3,
                top + (int(token["top"]) + int(token["height"]) // 2) // 3,
            )
    return found if len(found) == 2 else None


def focused_search(root):
    for node in walk(root):
        if node.getState().contains(pyatspi.STATE_FOCUSED) and node.getRoleName() in ("text", "entry"):
            try:
                editor = node.queryText()
                return editor.getText(0, -1)
            except NotImplementedError:
                continue
    return None


home = out / "fixture-home"
for location in ("Desktop", "Documents", "Downloads"):
    (home / location).mkdir(parents=True)
env = dict(os.environ, HOME=str(home), ARCFORGE_PORTABLE_HOME=str(settings), WAYLAND_DEBUG="client")
env.pop("DISPLAY", None)
pointer = MutterPointer(native_display=True) if args.mutter_native_display else Xtest()
if args.mutter_native_display:
    pointer.key("Escape")
with protocol.open("w") as log:
    app = subprocess.Popen(
        [str(args.application.resolve()), str(fixture)], env=env, stdout=log, stderr=subprocess.STDOUT,
    )
    try:
        root = wait("the root marker in the ArcForge archive table", archive_root)
        pointer.double_click("Alpha")
        require_location(root, "Alpha")
        pointer.double_click("Beta")
        require_location(root, "Beta")
        if uses_mutter:
            pointer.double_click("Gamma")
            require_location(root, "Gamma")
            keys("alt+Left")
            require_location(root, "Beta")

        # Leave the pointer in the same archive-table cell in both folders.
        archive_point = position("BetaMarker.txt")
        pointer.move(archive_point)
        if uses_mutter:
            results["side_button_source"] = "Mutter virtual pointer over D-Bus"
            results["display_backend"] = "Mutter native virtual monitor" if args.mutter_native_display else "Mutter nested on X11"
            virtual = pointer if args.mutter_native_display else MutterPointer()
            try:
                # The history has a neighbor beyond both destinations, so a second
                # step from either release would show a different marker.
                for back, forward, suffix in ((275, 276, "side-extra"), (278, 277, "back-forward")):
                    replay_side_button(root, virtual.button, back, {275, 278},
                                       "Beta", "Alpha", f"01-mutter-{suffix}-back")
                    replay_side_button(root, virtual.button, forward, {276, 277},
                                       "Alpha", "Beta", f"02-mutter-{suffix}-forward")
            finally:
                if virtual is not pointer:
                    virtual.close()
        elif not args.keys_only:
            results["side_button_source"] = "XTEST through the nested compositor"
            for number, codes, origin, destination, frame in (
                (8, {275, 278}, "Beta", "Alpha", "01-mouse-back"),
                (9, {276, 277}, "Alpha", "Beta", "02-mouse-forward"),
            ):
                offset = protocol.stat().st_size
                pointer.button(number, True)
                button = wait(f"native press for injected button {number}",
                              lambda: pointer_observation(offset, codes, True))
                assert at_location(root, origin), "History moved before the side button was released"
                pointer.button(number, False)
                wait(f"native release for injected button {number}",
                     lambda: pointer_observation(offset, {button}, False))
                require_location(root, destination, frame)
                results["stages"][-1].update({
                    "input_button": number, "wl_pointer_button": button, "origin_preserved_on_press": True,
                })
        anchor = position("Go", 20, 45, 205)
        keys("alt+g")
        items = wait("Back and Forward rendered in the Go popup", lambda: go_items(anchor))
        snapshot("03-go-menu")
        results["stages"].append({"capture": "03-go-menu.png", "opened_by": "Alt+G"})
        pointer.move(items["back"])
        primary = pointer.primary if args.mutter_native_display else lambda pressed: pointer.button(1, pressed)
        primary(True)
        time.sleep(0.055)
        primary(False)
        require_location(root, "Alpha", "04-go-back")
        keys("alt+Right")
        require_location(root, "Beta")
        keys("alt+Left")
        require_location(root, "Alpha")
        keys("alt+Right")
        require_location(root, "Beta", "05-keyboard-forward")

        # Gamma is a forward-history sentinel. Keep it out of the focused
        # search results so this assertion observes navigation, not filtering.
        query = "betamarker" if uses_mutter else "marker"
        keys("ctrl+f")
        if args.mutter_native_display:
            keys(*query)
        else:
            subprocess.run(["xdotool", "type", query], check=True)
        wait("focused archive search", lambda: focused_search(root) == query)
        keys("alt+Left")
        require_location(root, "Beta")
        assert focused_search(root) == query, "Back shortcut changed the search field"
        # Keep the host pointer away from the Go entries during optical checks.
        pointer.move(archive_point)
        keys("alt+g")
        wait("Go opened over archive search", lambda: go_items(anchor))
        keys("Escape")
        wait("unchanged archive search focus after closing Go", lambda: focused_search(root) == query)
        require_location(root, "Beta", "06-focused-search")
        results["stages"][-1]["focused_query"] = query

        assert hashlib.sha256(fixture.read_bytes()).digest() == digest, "The replay changed its fixture"
        wayland = protocol.read_bytes()
        assert b"get_xdg_surface" in wayland and b"wl_keyboard" in wayland
        results.update(status="passed", fixture_unchanged=True, native_wayland=True)
    except Exception as error:
        results["failure"] = str(error)
        snapshot("failure")
        print(error, flush=True)
        raise
    finally:
        (out / "history.json").write_text(json.dumps(results, indent=2) + "\n")
        pointer.close()
        if app.poll() is None:
            app.terminate()
            try:
                app.wait(5)
            except subprocess.TimeoutExpired:
                app.kill()
                app.wait(5)
