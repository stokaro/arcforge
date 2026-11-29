#!/usr/bin/env python3
"""Capture and cancel ArcForge's GTK portal Save dialog or zenity alert under X11.

The caller supplies the running application's PID and exact dialog title. This
helper never creates a chooser or an archive request. It reads visible pixels
from the X server after checking the portal process, transient parent, focus,
window-manager frame and stable bounds. Only that verified dialog is cancelled.

Requires the distribution's python3-xlib/python3-pil and a real session portal.
Protocol references:
https://flatpak.github.io/xdg-desktop-portal/docs/window-identifiers.html
https://specifications.freedesktop.org/wm/latest-single/
"""

import argparse
import json
import os
from pathlib import Path
import re
import subprocess
import sys
import time


PORTAL_NAME = "org.freedesktop.impl.portal.desktop.gtk"
DISCOVERY_SECONDS = 20.0
CANCEL_SECONDS = 5.0
MAX_WINDOWS = 512
MAX_PIXELS = 16 * 1024 * 1024


class CaptureError(RuntimeError):
    pass


def process_identity(pid):
    directory = Path("/proc") / str(pid)
    if directory.stat().st_uid != os.getuid():
        raise CaptureError(f"process {pid} is not owned by this capture session user")
    executable = str((directory / "exe").resolve(strict=True))
    fields = (directory / "stat").read_text().rsplit(") ", 1)[1].split()
    return {"pid": pid, "parent_pid": int(fields[1]), "executable": executable,
            "start_ticks": fields[19]}


def zenity_identity(pid, app):
    identity = process_identity(pid)
    if (identity["parent_pid"] != app["pid"]
            or Path(identity["executable"]).name != "zenity"):
        raise CaptureError("dialog is not a direct zenity child of the application")
    # Reject a file chooser or another zenity mode even when its caption agrees.
    with (Path("/proc") / str(pid) / "cmdline").open("rb") as source:
        command = source.read(8193)
    if len(command) > 8192 or b"--question" not in command.split(b"\0"):
        raise CaptureError("the owned zenity process is not a bounded question dialog")
    return identity


def portal_identity():
    call = subprocess.run(
        [
            "gdbus", "call", "--session", "--dest", "org.freedesktop.DBus",
            "--object-path", "/org/freedesktop/DBus", "--method",
            "org.freedesktop.DBus.GetConnectionUnixProcessID", PORTAL_NAME,
        ],
        check=True, capture_output=True, text=True, timeout=2,
    )
    match = re.fullmatch(r"\(uint32 ([1-9][0-9]*),?\)\s*", call.stdout)
    if match is None:
        raise CaptureError("session bus did not identify the GTK portal process")
    identity = process_identity(int(match[1]))
    if Path(identity["executable"]).name != "xdg-desktop-portal-gtk":
        raise CaptureError("the GTK portal bus name is not owned by its native backend")
    return identity


class X11Capture:
    def __init__(self, app_pid, title, kind):
        # Import after argument/output validation so even missing prerequisites
        # produce the same JSON failure contract and cannot replace an output.
        from Xlib import X, Xatom, display, error, protocol

        self.X = X
        self.Xatom = Xatom
        self.error = error
        self.protocol = protocol
        self.display = display.Display()
        self.screen = self.display.screen()
        self.root = self.screen.root
        self.app = process_identity(app_pid)
        self.kind = kind
        self.portal = portal_identity() if kind == "save-panel" else None
        self.backend = self.portal
        self.title = title
        self.atoms = {}

    def atom(self, name):
        if name not in self.atoms:
            self.atoms[name] = self.display.intern_atom(name)
        return self.atoms[name]

    def property(self, window, name, property_type=None):
        prop = window.get_property(
            self.atom(name),
            self.X.AnyPropertyType if property_type is None else property_type,
            0, 4096,
        )
        if prop is not None and prop.bytes_after:
            raise CaptureError(f"excessive X11 property {name}")
        return None if prop is None else prop.value

    def number(self, window, name, property_type):
        value = self.property(window, name, property_type)
        return int(value[0]) if value is not None and len(value) == 1 else None

    def window_title(self, window):
        value = self.property(window, "_NET_WM_NAME", self.atom("UTF8_STRING"))
        if value is None:
            value = self.property(window, "WM_NAME")
        return bytes(value).decode("utf-8", errors="replace").rstrip("\0") if value is not None else ""

    def managed_windows(self):
        ids = self.property(self.root, "_NET_CLIENT_LIST", self.Xatom.WINDOW)
        if ids is None:
            return []
        if len(ids) > MAX_WINDOWS:
            raise CaptureError("capture session has too many managed windows")
        return [self.display.create_resource_object("window", int(wid)) for wid in ids]

    def frame(self, window):
        current = window
        for _ in range(16):
            parent = current.query_tree().parent
            if parent.id == self.root.id:
                return current
            if parent.id in (0, current.id):
                break
            current = parent
        raise CaptureError("native dialog has no bounded window-manager frame ancestry")

    def bounds(self, window):
        geometry = window.get_geometry()
        origin = self.root.translate_coords(window, 0, 0)
        border = geometry.border_width
        return {
            "x": origin.x - border, "y": origin.y - border,
            "width": geometry.width + 2 * border,
            "height": geometry.height + 2 * border,
        }

    def focused(self, window):
        if self.number(self.root, "_NET_ACTIVE_WINDOW", self.Xatom.WINDOW) != window.id:
            return False
        focus = self.display.get_input_focus().focus
        for _ in range(16):
            if not hasattr(focus, "id") or focus.id in (0, self.root.id):
                return False
            if focus.id == window.id:
                return True
            focus = focus.query_tree().parent
        return False

    def unobscured(self, frame, bounds):
        children = self.root.query_tree().children
        if len(children) > MAX_WINDOWS:
            raise CaptureError("capture session has too many root windows")
        above = False
        for other in children:
            if other.id == frame.id:
                above = True
                continue
            if not above or other.get_attributes().map_state != self.X.IsViewable:
                continue
            if other.get_attributes().win_class == self.X.InputOnly:
                continue
            rect = self.bounds(other)
            if (rect["x"] < bounds["x"] + bounds["width"]
                    and bounds["x"] < rect["x"] + rect["width"]
                    and rect["y"] < bounds["y"] + bounds["height"]
                    and bounds["y"] < rect["y"] + rect["height"]):
                return False
        return above

    def verify_owner(self, window, *, allow_exited_zenity=False):
        if self.window_title(window) != self.title:
            raise CaptureError("dialog title changed or does not match the requested title")
        if process_identity(self.app["pid"]) != self.app:
            raise CaptureError("application process identity changed")
        pid = self.number(window, "_NET_WM_PID", self.Xatom.CARDINAL)
        parent = window.get_wm_transient_for()
        transient_parent = parent
        if self.kind == "message-box":
            if pid is None or pid <= 0:
                raise CaptureError("native alert has no process identity")
            try:
                backend = zenity_identity(pid, self.app)
            except (FileNotFoundError, ProcessLookupError):
                # A closing zenity can lose /proc before X11 reports unmap or
                # destruction. Only its previously verified PID may use the
                # retained identity, and only while awaiting that window event.
                # The app, caption, window PID/type and parent are still checked.
                if (not allow_exited_zenity or self.backend is None
                        or pid != self.backend["pid"]):
                    raise
                backend = self.backend
            if self.backend is not None and backend != self.backend:
                raise CaptureError("zenity process identity changed during capture")
            if parent is None:
                parents = [candidate for candidate in self.managed_windows()
                           if self.number(candidate, "_NET_WM_PID", self.Xatom.CARDINAL) == self.app["pid"]
                           and candidate.get_attributes().map_state == self.X.IsViewable]
                if len(parents) != 1:
                    raise CaptureError("zenity's application does not have one visible owner window")
                parent = parents[0]
        else:
            if pid != self.portal["pid"]:
                raise CaptureError("dialog is not owned by the GTK portal backend")
            if process_identity(self.portal["pid"]) != self.portal:
                raise CaptureError("GTK portal process identity changed")
        if parent is None or parent.id in (0, self.root.id, window.id):
            raise CaptureError("native dialog has no verified application window")
        if self.number(parent, "_NET_WM_PID", self.Xatom.CARDINAL) != self.app["pid"]:
            raise CaptureError("dialog parent does not belong to the requested application")
        types = self.property(window, "_NET_WM_WINDOW_TYPE", self.Xatom.ATOM)
        types = list(types) if types is not None else []
        # Zenity 4.0.1 uses an AdwMessageDialog without a transient parent.
        # GTK 4's X11 backend assigns NORMAL until a parent is set, then DIALOG:
        # https://github.com/GNOME/zenity/blob/34366d85f2d408e5f74cb688a392fd85cd22548c/src/zenity.ui
        # https://github.com/GNOME/gtk/blob/4.14.5/gdk/x11/gdksurface-x11.c
        # This exception follows the direct-child/executable/--question and
        # unique visible owner checks above; it does not admit other windows.
        owned_unparented_question = (
            self.kind == "message-box" and transient_parent is None
            and types == [self.atom("_NET_WM_WINDOW_TYPE_NORMAL")]
        )
        if types != [self.atom("_NET_WM_WINDOW_TYPE_DIALOG")] and not owned_unparented_question:
            raise CaptureError("window is not identified as a native dialog")
        if self.atom("WM_DELETE_WINDOW") not in (window.get_wm_protocols() or []):
            raise CaptureError("native dialog does not support targeted close/cancel")
        if parent.get_attributes().map_state != self.X.IsViewable:
            raise CaptureError("application parent is not visible")
        return parent

    def observe(self, window):
        parent = self.verify_owner(window)
        if self.kind == "message-box" and self.backend is None:
            self.backend = zenity_identity(
                self.number(window, "_NET_WM_PID", self.Xatom.CARDINAL), self.app,
            )
        if window.get_attributes().map_state != self.X.IsViewable:
            raise CaptureError("native dialog is not visible")
        frame = self.frame(window)
        if frame.id == window.id or frame.get_attributes().map_state != self.X.IsViewable:
            raise CaptureError("native dialog lacks its visible window-manager frame")
        bounds = self.bounds(frame)
        client_bounds = self.bounds(window)
        width, height = bounds["width"], bounds["height"]
        min_height = 100 if self.kind == "message-box" else 200
        if (width < 240 or height < min_height or width * height > MAX_PIXELS
                or bounds["x"] < 0 or bounds["y"] < 0
                or bounds["x"] + width > self.screen.width_in_pixels
                or bounds["y"] + height > self.screen.height_in_pixels):
            raise CaptureError("native dialog frame is too small, excessive, or clipped by the display")
        wm_extents = self.property(window, "_NET_FRAME_EXTENTS", self.Xatom.CARDINAL)
        gtk_extents = self.property(window, "_GTK_FRAME_EXTENTS", self.Xatom.CARDINAL)
        motif_hints = self.property(window, "_MOTIF_WM_HINTS", self.atom("_MOTIF_WM_HINTS"))
        extents = [int(v) for v in wm_extents] if wm_extents is not None else []
        gtk_extents = [int(v) for v in gtk_extents] if gtk_extents is not None else []
        motif_hints = [int(v) for v in motif_hints] if motif_hints is not None else []
        window_types = list(self.property(window, "_NET_WM_WINDOW_TYPE", self.Xatom.ATOM) or [])
        window_class = window.get_wm_class()
        decoration_mode = "reported-extents"
        if not ((len(extents) == 4 and any(extents))
                or (len(gtk_extents) == 4 and any(gtk_extents))):
            # AdwMessageDialog installs an invisible custom titlebar (CSD),
            # so GTK requests no server decorations through Motif hints.
            # Without client shadows GTK need not set _GTK_FRAME_EXTENTS:
            # https://github.com/GNOME/libadwaita/blob/1.5.0/src/adw-message-dialog.ui
            # https://github.com/GNOME/gtk/blob/4.14.5/gtk/gtkwindow.c
            # https://github.com/GNOME/gtk/blob/4.14.5/gdk/x11/gdksurface-x11.c
            # Accept only the already-owned unparented question, with explicit
            # zero WM extents and actual client/frame geometry agreeing. Read
            # those measured frame pixels unchanged; never add a fake border.
            if (self.kind == "message-box" and window.get_wm_transient_for() is None
                    and window_types == [self.atom("_NET_WM_WINDOW_TYPE_NORMAL")]
                    and extents == [0, 0, 0, 0]
                    and gtk_extents in ([], [0, 0, 0, 0])
                    and len(motif_hints) == 5 and motif_hints[0] & 2
                    and motif_hints[2] == 0 and client_bounds == bounds):
                decoration_mode = "client-side-zero-extents"
            else:
                diagnostic = {
                    "window_id": window.id, "frame_window_id": frame.id,
                    "bounds": bounds, "client_bounds": client_bounds,
                    "frame_extents": extents[:8], "gtk_frame_extents": gtk_extents[:8],
                    "motif_wm_hints": motif_hints[:8], "window_types": window_types[:8],
                    "window_class": [str(value)[:128] for value in (window_class or ())[:2]],
                }
                raise CaptureError("native decoration extents have not been established: "
                                   + json.dumps(diagnostic, sort_keys=True))
        if not self.unobscured(frame, bounds):
            raise CaptureError("another visible window overlaps the native dialog frame")
        if not self.focused(window):
            raise CaptureError("native dialog does not have verified input focus")
        if not window_class:
            raise CaptureError("native dialog has no observed window class")
        return {
            "window_id": window.id, "parent_window_id": parent.id,
            "frame_window_id": frame.id, "bounds": bounds,
            "client_bounds": client_bounds, "decoration_mode": decoration_mode,
            "server_decoration_visible": len(extents) == 4 and any(extents),
            "motif_wm_hints": motif_hints,
            "window_class": " / ".join(window_class), "frame_extents": extents,
            "window_types": [self.display.get_atom_name(int(atom)) for atom in
                             window_types],
            "gtk_frame_extents": gtk_extents,
            "transient_for_verified": window.get_wm_transient_for() is not None,
        }

    def request_focus(self, window):
        self.verify_owner(window)
        event = self.protocol.event.ClientMessage(
            window=window.id, client_type=self.atom("_NET_ACTIVE_WINDOW"),
            data=(32, [2, self.X.CurrentTime, 0, 0, 0]),
        )
        self.root.send_event(
            event, event_mask=self.X.SubstructureRedirectMask | self.X.SubstructureNotifyMask,
        )
        self.display.flush()

    def wait_ready(self):
        deadline = time.monotonic() + DISCOVERY_SECONDS
        previous = None
        stable_since = None
        focus_requested = set()
        last_error = "no dialog with the exact requested title appeared"
        while time.monotonic() < deadline:
            matches = []
            for window in self.managed_windows():
                try:
                    if self.window_title(window) == self.title:
                        self.verify_owner(window)
                        matches.append(window)
                except (CaptureError, self.error.XError, OSError) as error:
                    last_error = str(error)
            if len(matches) > 1:
                raise CaptureError("more than one owned native dialog matches the requested title")
            if matches:
                window = matches[0]
                try:
                    if not self.focused(window) and window.id not in focus_requested:
                        self.request_focus(window)
                        focus_requested.add(window.id)
                    observed = self.observe(window)
                    if observed != previous:
                        previous, stable_since = observed, time.monotonic()
                    elif time.monotonic() - stable_since >= 0.4:
                        return window, observed
                except (CaptureError, self.error.XError, OSError) as error:
                    previous, stable_since = None, None
                    last_error = str(error)
            time.sleep(0.1)
        raise CaptureError(f"native dialog was not ready within 20 seconds: {last_error}")

    def image(self, observed):
        from PIL import Image

        bounds = observed["bounds"]
        width, height = bounds["width"], bounds["height"]
        setup = self.display.display.info
        formats = [item for item in setup.pixmap_formats if item.depth == self.screen.root_depth]
        visuals = [visual for depth in self.screen.allowed_depths for visual in depth.visuals
                   if visual.visual_id == self.screen.root_visual]
        if (self.screen.root_depth != 24 or len(formats) != 1 or len(visuals) != 1
                or formats[0].bits_per_pixel != 32 or formats[0].scanline_pad != 32
                or (visuals[0].red_mask, visuals[0].green_mask, visuals[0].blue_mask)
                != (0xFF0000, 0xFF00, 0xFF)):
            raise CaptureError("capture requires the configured 24-bit TrueColor Xvfb display")
        pixels = self.root.get_image(bounds["x"], bounds["y"], width, height, self.X.ZPixmap, 0xFFFFFFFF)
        if pixels is None or len(pixels.data) != width * height * 4:
            raise CaptureError("XGetImage did not return the complete visible frame")
        raw_mode = "BGRX" if setup.image_byte_order == self.X.LSBFirst else "XRGB"
        image = Image.frombytes("RGB", (width, height), pixels.data, "raw", raw_mode, width * 4, 1)
        if all(low == high for low, high in image.getextrema()):
            raise CaptureError("native frame contains only a uniform color")
        return image

    def revalidate(self, window, observed):
        if ((self.portal is not None and portal_identity() != self.portal)
                or self.observe(window) != observed):
            raise CaptureError("native dialog ownership, focus or bounds changed during capture")

    def cancel(self, window, observed):
        # WM_DELETE_WINDOW is sent only to the revalidated native dialog. It is
        # the normal GTK close/cancel protocol, not a global Escape or process kill.
        self.revalidate(window, observed)
        event = self.protocol.event.ClientMessage(
            window=window.id, client_type=self.atom("WM_PROTOCOLS"),
            data=(32, [self.atom("WM_DELETE_WINDOW"), self.X.CurrentTime, 0, 0, 0]),
        )
        window.send_event(event, event_mask=0, propagate=False)
        self.display.sync()
        deadline = time.monotonic() + CANCEL_SECONDS
        while time.monotonic() < deadline:
            try:
                if window.get_attributes().map_state != self.X.IsViewable:
                    return {"method": "WM_DELETE_WINDOW", "window_closed": True,
                            "closure_observation": "unmapped"}
                self.verify_owner(window, allow_exited_zenity=True)
            except self.error.BadWindow:
                return {"method": "WM_DELETE_WINDOW", "window_closed": True,
                        "closure_observation": "destroyed"}
            time.sleep(0.05)
        raise CaptureError("the owned native dialog did not close within five seconds of cancellation")


def capture(arguments):
    if arguments.app_pid <= 0 or not arguments.title or len(arguments.title) > 1024:
        raise CaptureError("a positive application PID and a bounded exact title are required")
    output = Path(arguments.output)
    if output.exists() or output.is_symlink():
        raise CaptureError("native capture output must be a new file")
    if not output.parent.is_dir():
        raise CaptureError("native capture output parent must already exist")
    if sys.platform != "linux" or not os.environ.get("DISPLAY"):
        raise CaptureError("native capture requires Linux X11")
    if arguments.kind == "save-panel" and not os.environ.get("DBUS_SESSION_BUS_ADDRESS"):
        raise CaptureError("portal capture requires the matching session D-Bus")
    session = X11Capture(arguments.app_pid, arguments.title, arguments.kind)
    try:
        window, observed = session.wait_ready()
        session.revalidate(window, observed)
        image = session.image(observed)
        session.revalidate(window, observed)
        with output.open("xb") as destination:
            image.save(destination, format="PNG")
        cancellation = session.cancel(window, observed)
        if process_identity(arguments.app_pid) != session.app:
            raise CaptureError("application did not remain open after dialog cancellation")
        return {
            "status": "captured", "os": "linux", "capture_kind": "native-window",
            "capture_api": "X11 XGetImage of visible Openbox frame bounds; Pillow PNG encoding",
            "native_window_chrome": True,
            "window_role": "alert" if arguments.kind == "message-box" else "save-panel",
            "dialog_backend": "zenity" if arguments.kind == "message-box" else "xdg-desktop-portal-gtk",
            "portal_bus_name": PORTAL_NAME if session.portal else None,
            "backend_executable": session.backend["executable"],
            "process_id": session.backend["pid"], "parent_process_id": arguments.app_pid,
            "app_process_id": arguments.app_pid, "app_executable": session.app["executable"],
            "ownership_verified": True,
            "parent_process_verified": arguments.kind == "message-box",
            "title": arguments.title, "pixel_dimensions": list(image.size),
            "focused": True, "bounds_stable_ms": 400,
            "display": session.display.get_display_name(),
            "cancellation": cancellation, **observed,
        }
    finally:
        session.display.close()


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--app-pid", type=int, required=True)
    parser.add_argument("--title", required=True)
    parser.add_argument("--kind", choices=("save-panel", "message-box"), default="save-panel")
    parser.add_argument("--output", required=True)
    arguments = parser.parse_args()
    try:
        result = capture(arguments)
    except Exception as error:
        print(f"native Linux dialog capture: {error}", file=sys.stderr)
        result = {"status": "unavailable", "os": "linux", "reason": str(error)}
    print(json.dumps(result, ensure_ascii=False, indent=2, sort_keys=True))
    return 0 if result["status"] == "captured" else 1


if __name__ == "__main__":
    sys.exit(main())
