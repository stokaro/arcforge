#!/usr/bin/env python3
"""Observe ArcForge's workspace, GTK portal file chooser or native alert under X11.

The caller supplies the running application's PID and exact dialog title. This
helper never creates a chooser or an archive request. It reads visible pixels
from the X server after checking the portal process, transient parent, focus,
window-manager frame and stable bounds. Native input targets that verified dialog.

Requires the distribution's python3-xlib/python3-pil and a real session portal.
The Add scenario also uses xdotool on the owned X11 dialog.
Protocol references:
https://flatpak.github.io/xdg-desktop-portal/docs/window-identifiers.html
https://specifications.freedesktop.org/wm/latest-single/
"""

import argparse
import json
import os
from pathlib import Path


CREATION_ACTIONS = {
    "ChooseDestination": ("Review New ZIP Archive", "action-0:suggested:Choose _Destination…", "d", "Choose Destination…"),
    "Store": ("Compression Method", "action-1:default:_Store", "s", "Store"),
    "StreamOtherLevels": ("XZ Level", "action-1:default:_Other Levels…", "o", "Other Levels…"),
    "StreamLevel0": ("XZ Level", "action-0:suggested:Level _0", "0", "Level 0"),
    "ChooseStreamDestination": ("Review New Compressed File", "action-0:suggested:Choose _Destination…", "d", "Choose Destination…"),
    "RarSolid": ("Solid Compression", "action-1:default:_Solid", "s", "Solid"),
}
import re
import subprocess
import sys
import time


EXTRACTION_REPORTS = {
    "complete": "Extraction complete",
    "unread": "Some files were not extracted",
}
MEMORY_ACTIONS = {
    "OpenAnyway": (
        "“Long Window.zst” needs 514 MiB of memory to open.",
        "action-0:suggested:Open _Anyway", "Open Anyway",
    ),
    "Continue": (
        "Allow ArcForge to use 514 MiB of memory?",
        "action-0:suggested:_Continue", "Continue",
    ),
}


# The alert before Direct Mode turns on for scene 151's copy.
DIRECT_MODE_HEADING = "Turn on Direct Mode for “workspace-direct.zip”?"


PORTAL_NAME = "org.freedesktop.impl.portal.desktop.gtk"
# ArcForge's GTK alert, installed next to the application executable.
ALERT_HELPER = "arcforge-alert-gtk"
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


def is_helper(identity):
    return Path(identity["executable"]).name == ALERT_HELPER


def alert_identity(pid, app, progress_pid=None):
    """The process showing ArcForge's alert: the GTK helper installed next to
    the application, or zenity's question when the helper could not start."""
    identity = process_identity(pid)
    executable = Path(identity["executable"])
    helper = (executable.name == ALERT_HELPER
              and executable.parent == Path(app["executable"]).parent)
    if identity["parent_pid"] != app["pid"] or not (helper or executable.name == "zenity"):
        raise CaptureError("dialog is not a direct alert child of the application")
    # Reject a file chooser or another zenity mode even when its caption agrees.
    with (Path("/proc") / str(pid) / "cmdline").open("rb") as source:
        command = source.read(8193)
    arguments = command.split(b"\0")
    asks = (any(argument.startswith(b"--heading=") for argument in arguments) if helper
            else b"--question" in arguments)
    if progress_pid is not None:
        asks = pid == progress_pid and helper and b"--extraction-progress" in arguments
    else:
        asks = asks and b"--extraction-progress" not in arguments
    if len(command) > 8192 or not asks:
        raise CaptureError("the owned alert process is not a bounded question dialog")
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
    def __init__(self, app_pid, title, kind, progress_pid=None):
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
        self.progress_pid = progress_pid
        self.portal = None if kind in {"message-box", "workspace"} else portal_identity()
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

    def undecorated(self, window):
        """Whether the window asks the window manager for no decorations."""
        hints = self.property(window, "_MOTIF_WM_HINTS")
        # flags, functions, decorations, input mode, status
        return (hints is not None and len(hints) >= 3
                and int(hints[0]) & 2 != 0 and int(hints[2]) == 0)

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

    def verify_owner(self, window, *, closing=False):
        if self.window_title(window) != self.title:
            raise CaptureError("dialog title changed or does not match the requested title")
        if process_identity(self.app["pid"]) != self.app:
            raise CaptureError("application process identity changed")
        pid = self.number(window, "_NET_WM_PID", self.Xatom.CARDINAL)
        parent = window.get_wm_transient_for()
        if self.kind == "workspace":
            if pid != self.app["pid"] or parent is not None:
                raise CaptureError("the workspace must be the application's own top-level window")
            return self.frame(window)
        if self.kind == "message-box":
            if pid is None or pid <= 0:
                raise CaptureError("native alert has no process identity")
            if closing and self.backend is not None and pid == self.backend["pid"]:
                # The verified helper can lose its arguments before it unmaps
                # or its /proc entry disappears. Check the process identity
                # while it exists. Only the X11 event establishes closure.
                try:
                    backend = process_identity(pid)
                except (FileNotFoundError, ProcessLookupError):
                    backend = self.backend
            else:
                backend = alert_identity(pid, self.app, self.progress_pid)
            if self.backend is not None and backend != self.backend:
                raise CaptureError("alert process identity changed during capture")
            if parent is None and is_helper(backend):
                raise CaptureError("the GTK alert is not transient for the application window")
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
        # GTK 4 marks a window as a dialog only when it has a transient
        # parent, which zenity's question does not set; its process identity
        # and parent process are verified above instead. The GTK helper sets
        # both itself.
        allowed = ["_NET_WM_WINDOW_TYPE_DIALOG"]
        if self.kind == "message-box" and not is_helper(backend):
            allowed.append("_NET_WM_WINDOW_TYPE_NORMAL")
        if types is None or not any(self.atom(name) in types for name in allowed):
            raise CaptureError("window is not identified as a native dialog")
        # A responding GTK dialog can clear modal state before the window
        # manager reports its unmap. The caller still waits for closure.
        if self.kind == "message-box" and is_helper(backend) and not closing:
            state = self.property(window, "_NET_WM_STATE", self.Xatom.ATOM)
            if state is None or self.atom("_NET_WM_STATE_MODAL") not in state:
                raise CaptureError("the GTK alert is not modal")
        if self.atom("WM_DELETE_WINDOW") not in (window.get_wm_protocols() or []):
            raise CaptureError("native dialog does not support targeted close/cancel")
        if parent.get_attributes().map_state != self.X.IsViewable:
            raise CaptureError("application parent is not visible")
        return parent

    def observe(self, window):
        parent = self.verify_owner(window)
        if self.kind == "message-box" and self.backend is None:
            self.backend = alert_identity(
                self.number(window, "_NET_WM_PID", self.Xatom.CARDINAL), self.app,
                self.progress_pid,
            )
        if window.get_attributes().map_state != self.X.IsViewable:
            raise CaptureError("native dialog is not visible")
        frame = self.frame(window)
        if frame.id == window.id or frame.get_attributes().map_state != self.X.IsViewable:
            raise CaptureError("native dialog lacks its visible window-manager frame")
        bounds = self.bounds(frame)
        width, height = bounds["width"], bounds["height"]
        min_height = 100 if self.kind == "message-box" else 200
        if (width < 240 or height < min_height or width * height > MAX_PIXELS
                or bounds["x"] < 0 or bounds["y"] < 0
                or bounds["x"] + width > self.screen.width_in_pixels
                or bounds["y"] + height > self.screen.height_in_pixels):
            raise CaptureError("native dialog frame is too small, excessive, or clipped by the display")
        wm_extents = self.property(window, "_NET_FRAME_EXTENTS", self.Xatom.CARDINAL)
        gtk_extents = self.property(window, "_GTK_FRAME_EXTENTS", self.Xatom.CARDINAL)
        extents = [int(v) for v in wm_extents] if wm_extents is not None else []
        gtk_extents = [int(v) for v in gtk_extents] if gtk_extents is not None else []
        # zenity 4 draws its own decorations and asks the window manager for
        # none, so the manager publishes zero extents; without a compositor
        # GTK 4 draws no shadow either. Zero extents prove nothing about
        # placement: client-list membership, reparenting, viewability, focus
        # and stable bounds do.
        client_side = self.kind == "message-box" and self.undecorated(window)
        if not ((len(extents) == 4 and (any(extents) or client_side))
                or (len(gtk_extents) == 4 and any(gtk_extents))):
            raise CaptureError("native decoration extents have not been established")
        if not self.unobscured(frame, bounds):
            raise CaptureError("another visible window overlaps the native dialog frame")
        if not self.focused(window):
            raise CaptureError("native dialog does not have verified input focus")
        window_class = window.get_wm_class()
        if not window_class:
            raise CaptureError("native dialog has no observed window class")
        return {
            "window_id": window.id, "parent_window_id": parent.id,
            "frame_window_id": frame.id, "bounds": bounds, "client_bounds": self.bounds(window),
            "window_class": " / ".join(window_class), "frame_extents": extents,
            "gtk_frame_extents": gtk_extents,
            "decorations": "client-side" if client_side else "window-manager",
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

    def press(self, window, observed, *arguments):
        # The native GUI runner has its own X11 display. Recheck the exact
        # dialog, process, and keyboard focus immediately before each input.
        if self.portal is not None and portal_identity() != self.portal:
            raise CaptureError("the native picker backend changed before input")
        parent = self.verify_owner(window)
        if parent.id != observed["parent_window_id"] or not self.focused(window):
            raise CaptureError("the captured dialog lost its verified input target")
        subprocess.run(["xdotool", *arguments], check=True, timeout=5,
                       stdout=subprocess.DEVNULL, stderr=subprocess.PIPE)

    def open_agenda(self, window, observed, path):
        self.press(window, observed, "key", "--clearmodifiers", "ctrl+l")
        self.press(window, observed, "type", "--clearmodifiers", "--", str(path))
        self.press(window, observed, "key", "--clearmodifiers", "Return")
        return self.wait_for_close(window, CANCEL_SECONDS, "GTK FileChooser Open")

    def stage_changes(self, window, observed):
        return self.activate_alert_action(
            window, observed, "Add and Replace", "action-0:suggested:_Stage Changes",
            "s", "GTK Stage Changes mnemonic",
        )

    def verify_password_prompt(self):
        """ArcForge's GTK alert with one password entry and no confirmation
        field. The helper reads no password from its arguments; they hold
        the heading, the body and the field labels only."""
        if not is_helper(self.backend):
            raise CaptureError("the password prompt requires ArcForge's GTK alert")
        with (Path("/proc") / str(self.backend["pid"]) / "cmdline").open("rb") as source:
            command = source.read(8193)
        arguments = command.split(b"\0")
        if (len(command) > 8192 or b"--field=Password" not in arguments
                or any(argument.startswith(b"--confirm=") for argument in arguments)):
            raise CaptureError("the owned GTK alert is not a password prompt with one field")

    def activate_alert_action(self, window, observed, heading, response, key, method, default=None):
        if not is_helper(self.backend):
            raise CaptureError("the native action requires ArcForge's GTK alert")
        with (Path("/proc") / str(self.backend["pid"]) / "cmdline").open("rb") as source:
            command = source.read(8193)
        arguments = command.split(b"\0")
        if (len(command) > 8192 or f"--heading={heading}".encode() not in arguments
                or f"--response={response}".encode() not in arguments
                or (default is not None and f"--default={default}".encode() not in arguments)):
            raise CaptureError("the owned GTK alert does not have the requested heading and action")
        if key is None:
            if default is None:
                raise CaptureError("Return requires a verified default response")
            # Continue and Cancel can share a mnemonic. Activate the default.
            shortcut = "Return"
        else:
            shortcut = f"alt+{key}"
        self.press(window, observed, "key", "--clearmodifiers", shortcut)
        return self.wait_for_close(window, CANCEL_SECONDS, method)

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
        return self.wait_for_close(window, CANCEL_SECONDS, "WM_DELETE_WINDOW")

    def wait_for_close(self, window, seconds, method):
        deadline = time.monotonic() + seconds
        while time.monotonic() < deadline:
            try:
                if window.get_attributes().map_state != self.X.IsViewable:
                    return {"method": method, "window_closed": True,
                            "closure_observation": "unmapped"}
                self.verify_owner(window, closing=True)
            except self.error.BadWindow:
                return {"method": method, "window_closed": True,
                        "closure_observation": "destroyed"}
            time.sleep(0.05)
        raise CaptureError(f"the owned native dialog did not close within {seconds} seconds ({method})")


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
    if ((arguments.open_agenda or arguments.stage_changes or arguments.update_archive
         or arguments.creation_action or arguments.extract_with_metadata or arguments.extraction_report
         or arguments.extraction_progress or arguments.memory_action
         or arguments.turn_on_direct_mode)
            and os.environ.get("ARCFORGE_CAPTURE_ISOLATED_X11") != "1"):
        raise CaptureError("native input requires scripts/run_linux_gui_capture.sh")
    if arguments.kind == "workspace" and os.environ.get("ARCFORGE_CAPTURE_ISOLATED_X11") != "1":
        raise CaptureError("workspace capture requires the isolated X11 desktop")
    if arguments.kind not in {"message-box", "workspace"} and not os.environ.get("DBUS_SESSION_BUS_ADDRESS"):
        raise CaptureError("portal capture requires the matching session D-Bus")
    agenda = None
    if arguments.open_agenda:
        agenda = output.parent / "Agenda.txt"
        expected = b"Synthetic meeting agenda.\n"
        if not agenda.is_absolute() or agenda.is_symlink() or not agenda.is_file():
            raise CaptureError("the native Add chooser requires its own Agenda.txt fixture")
        with agenda.open("rb") as source:
            if source.read(len(expected) + 1) != expected:
                raise CaptureError("Agenda.txt does not have the capture fixture content")
    session = X11Capture(
        arguments.app_pid, arguments.title, arguments.kind, arguments.expected_helper_pid
    )
    try:
        window, observed = session.wait_ready()
        if arguments.password_prompt:
            session.verify_password_prompt()
        session.revalidate(window, observed)
        image = session.image(observed)
        session.revalidate(window, observed)
        with output.open("xb") as destination:
            image.save(destination, format="PNG")
        if arguments.kind == "workspace":
            return {
                "status": "captured", "os": "linux", "capture_kind": "native-window",
                "capture_api": "X11 XGetImage of visible Openbox frame bounds",
                "native_window_chrome": True, "window_role": "workspace",
                "ownership_verified": True, "app_process_id": arguments.app_pid,
                "window_title": session.title, "pixel_dimensions": list(image.size),
                **observed,
            }
        if arguments.wait_for_expiry:
            cancellation = session.wait_for_close(window, 22, "observed application dismissal")
        elif agenda is not None:
            cancellation = session.open_agenda(window, observed, agenda)
        elif arguments.stage_changes:
            cancellation = session.stage_changes(window, observed)
        elif arguments.update_archive:
            cancellation = session.activate_alert_action(
                window, observed, "Do you want to update “Guide.txt” in “workspace-editor-source.zip”?",
                "action-0:suggested:_Update", "u", "GTK Update", default="action-0")
        elif arguments.extract_with_metadata:
            cancellation = session.activate_alert_action(
                window, observed, "Review Extraction Metadata",
                "action-0:suggested:_Extract with Metadata", "e", "GTK Extract with Metadata",
                default="action-0")
        elif arguments.extraction_report:
            cancellation = session.activate_alert_action(
                window, observed, EXTRACTION_REPORTS[arguments.extraction_report], "dismiss:default:_Done",
                "d", "GTK Done", default="dismiss")
        elif arguments.extraction_progress == "background":
            session.press(window, observed, "key", "--clearmodifiers", "alt+c")
            cancellation = session.wait_for_close(window, CANCEL_SECONDS, "GTK Continue in Background")
        elif arguments.turn_on_direct_mode:
            cancellation = session.activate_alert_action(
                window, observed, DIRECT_MODE_HEADING, "action-0:suggested:_Turn On", "t",
                "GTK Turn On", default="action-0")
        elif arguments.memory_action:
            heading, response, label = MEMORY_ACTIONS[arguments.memory_action]
            cancellation = session.activate_alert_action(
                window, observed, heading, response, None, f"GTK {label}", default="action-0")
        elif arguments.creation_action:
            heading, response, key, label = CREATION_ACTIONS[arguments.creation_action]
            cancellation = session.activate_alert_action(window, observed, heading, response, key, f"GTK {label}")
        else:
            cancellation = session.cancel(window, observed)
        if process_identity(arguments.app_pid) != session.app:
            raise CaptureError("application did not remain open after dialog cancellation")
        return {
            "status": "captured", "os": "linux", "capture_kind": "native-window",
            "capture_api": "X11 XGetImage of visible Openbox frame bounds; Pillow PNG encoding",
            "native_window_chrome": True,
            "window_role": ("password-prompt" if arguments.password_prompt
                            else "extraction-progress" if arguments.extraction_progress
                            else "alert" if arguments.kind == "message-box" else arguments.kind),
            "password_field_verified": arguments.password_prompt,
            "selected_fixture": agenda.name if agenda is not None else None,
            "dialog_backend": ("xdg-desktop-portal-gtk" if arguments.kind != "message-box"
                               else ALERT_HELPER if is_helper(session.backend) else "zenity"),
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
    parser.add_argument("--kind", choices=("save-panel", "open-panel", "message-box", "workspace"), default="save-panel")
    parser.add_argument("--output", required=True)
    completion = parser.add_mutually_exclusive_group()
    completion.add_argument("--wait-for-expiry", action="store_true")
    completion.add_argument("--open-agenda", action="store_true")
    completion.add_argument("--stage-changes", action="store_true")
    completion.add_argument("--update-archive", action="store_true")
    completion.add_argument("--extract-with-metadata", action="store_true")
    completion.add_argument("--extraction-report", choices=EXTRACTION_REPORTS)
    completion.add_argument("--creation-action", choices=CREATION_ACTIONS)
    completion.add_argument("--memory-action", choices=MEMORY_ACTIONS)
    completion.add_argument("--turn-on-direct-mode", action="store_true")
    completion.add_argument("--extraction-progress", choices=("cancel", "background"))
    parser.add_argument("--expected-helper-pid", type=int)
    # Observe ArcForge's password prompt and cancel it; nothing is typed.
    completion.add_argument("--password-prompt", action="store_true")
    arguments = parser.parse_args()
    if arguments.extraction_progress:
        if (arguments.kind != "message-box" or arguments.title != "Extract Archive"
                or not arguments.expected_helper_pid or arguments.expected_helper_pid <= 0):
            parser.error("extraction progress requires the owned GTK window and its exact PID")
    elif arguments.expected_helper_pid is not None:
        parser.error("the helper PID applies only to extraction progress")
    if (arguments.wait_for_expiry or arguments.stage_changes or arguments.creation_action
            or arguments.update_archive
            or arguments.extract_with_metadata or arguments.extraction_report) and arguments.kind != "message-box":
        parser.error("expiry observation and native review actions require a native alert")
    if arguments.open_agenda != (arguments.kind == "open-panel"):
        parser.error("the Open action is reserved for the native Add Files picker")
    if arguments.open_agenda and arguments.title != "Add Files":
        parser.error("the Add Files picker title must match exactly")
    if (arguments.stage_changes or arguments.creation_action or arguments.update_archive
            or arguments.extract_with_metadata or arguments.extraction_report) and arguments.title != "ArcForge":
        parser.error("native mnemonics require the shipped ArcForge alert")
    if arguments.memory_action and (arguments.kind != "message-box" or arguments.title != "ArcForge"):
        parser.error("memory consent requires the shipped ArcForge alert")
    if arguments.turn_on_direct_mode and (arguments.kind != "message-box" or arguments.title != "ArcForge"):
        parser.error("Turn On requires the shipped ArcForge alert")
    if arguments.password_prompt and (arguments.kind != "message-box" or arguments.title != "ArcForge"):
        parser.error("the password prompt is the shipped ArcForge alert")
    try:
        result = capture(arguments)
    except Exception as error:
        print(f"native Linux dialog capture: {error}", file=sys.stderr)
        result = {"status": "unavailable", "os": "linux", "reason": str(error)}
    print(json.dumps(result, ensure_ascii=False, indent=2, sort_keys=True))
    return 0 if result["status"] == "captured" else 1


if __name__ == "__main__":
    sys.exit(main())
