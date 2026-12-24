#!/usr/bin/python3
"""Capture and drive the two lab sessions of the host service study (#902).

    desktop.py shot OUT.png
    desktop.py key alt+f Return text:hello click:640,400

GNOME takes input through Mutter's remote desktop interface and Plasma
through the Xvfb window around KWin. Coordinates are screen pixels."""
import os, subprocess, sys, time

GNOME = os.environ["XDG_CURRENT_DESKTOP"] == "GNOME"
if GNOME:
    import gi
    gi.require_version("Gdk", "4.0")
    from gi.repository import Gdk, Gio, GLib
    bus = Gio.bus_get_sync(Gio.BusType.SESSION)


def shot(out):
    out = os.path.abspath(out)
    if GNOME:
        bus.call_sync("org.gnome.Shell", "/org/gnome/Shell/Screenshot", "org.gnome.Shell.Screenshot", "Screenshot",
                      GLib.Variant("(bbs)", (False, False, out)), None, 0, 20000, None)
    else:
        subprocess.run(["import", "-display", ":77", "-window", "root", out], check=True)


def key(*combos):
    if not GNOME:
        env = dict(os.environ, DISPLAY=":77")
        for combo in combos:
            if combo.startswith("text:"):
                command = ["type", "--delay", "40", combo[5:]]
            elif combo.startswith("click:"):
                command = ["mousemove", *combo[6:].split(","), "sleep", ".2", "click", "1"]
            else:
                command = ["key", combo]
            subprocess.run(["xdotool", *command], env=env, check=True)
            time.sleep(.3)
        return
    name = "org.gnome.Mutter.RemoteDesktop"

    def call(path, interface, method, args=None):
        return bus.call_sync(name, path, interface, method, args, None, 0, 5000, None).unpack()
    session = call("/org/gnome/Mutter/RemoteDesktop", name, "CreateSession")[0]

    def send(method, kind=None, *values):
        call(session, name + ".Session", method, GLib.Variant(kind, values) if kind else None)
        time.sleep(.04)

    def press(symbols):
        for symbol in symbols:
            send("NotifyKeyboardKeysym", "(ub)", symbol, True)
        for symbol in reversed(symbols):
            send("NotifyKeyboardKeysym", "(ub)", symbol, False)
    send("Start")
    time.sleep(.3)
    names = {"alt": "Alt_L", "ctrl": "Control_L", "shift": "Shift_L"}
    for combo in combos:
        if combo.startswith("text:"):
            for letter in combo[5:]:
                press([Gdk.unicode_to_keyval(ord(letter))])
        elif combo.startswith("click:"):
            x, y = map(float, combo[6:].split(","))
            send("NotifyPointerMotionRelative", "(dd)", -5000., -5000.)
            send("NotifyPointerMotionRelative", "(dd)", x, y)
            time.sleep(.2)
            send("NotifyPointerButton", "(ib)", 0x110, True)
            send("NotifyPointerButton", "(ib)", 0x110, False)
        else:
            press([Gdk.keyval_from_name(names.get(part, part)) for part in combo.split("+")])
        time.sleep(.3)
    send("Stop")


if __name__ == "__main__":
    {"shot": shot, "key": key}[sys.argv[1]](*sys.argv[2:])
