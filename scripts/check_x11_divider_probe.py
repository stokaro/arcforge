"""Exercise both divider handles in a disposable X11 desktop using XTEST."""

import json
import os
from pathlib import Path
import subprocess
import sys
import time

from PIL import Image
from Xlib import X, display
from Xlib.ext import xtest


def probe(application, output):
    output.mkdir()
    settings = output / "settings"
    settings.mkdir()
    home = output / "home"
    (home / "Sample folders" / "Nested sample").mkdir(parents=True)
    (home / "Example archives").mkdir()
    (settings / "settings.json").write_text(json.dumps({
        "appearance": "light", "window": {"width": 944, "height": 590},
        "pane_sizes": {"favorites": 220, "inspector": 330},
    }))
    wm = subprocess.Popen(["openbox"], stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
    app = None
    session = None
    held = False
    trace = []
    report = {"status": "failed", "harness_commit": os.environ["GITHUB_SHA"], "stages": trace}
    try:
        time.sleep(0.35)
        app = subprocess.Popen([application], env={**os.environ, "HOME": str(home), "ARCFORGE_PORTABLE_HOME": str(settings)})
        identity = subprocess.check_output([
            "xdotool", "search", "--sync", "--onlyvisible", "--pid", str(app.pid), "--name", "^ArcForge$",
        ], timeout=15, text=True).splitlines()
        assert len(identity) == 1, identity
        wid = int(identity[0])
        subprocess.run(["xdotool", "windowmove", str(wid), "320", "185"], check=True)
        subprocess.run(["xdotool", "windowactivate", "--sync", str(wid)], check=True, timeout=5)
        time.sleep(0.3)
        session = display.Display()
        root = session.screen().root
        desktop = root.get_geometry()
        window = session.create_resource_object("window", wid)
        location = root.translate_coords(window, 0, 0)
        origin = (location.x, location.y)
        geometry = window.get_geometry()
        width, height = geometry.width, geometry.height
        assert width == 944 and height == 590, (width, height)
        active = session.intern_atom("_NET_ACTIVE_WINDOW")
        report.update(client_points=[width, height], desktop_pixels=[desktop.width, desktop.height],
                      window_origin=list(origin), dpi_scale=1, window_manager="Openbox X11",
                      input="X11 XTEST", sampling="two rendered divider pixels in the client")

        def verify_window():
            assert window.get_geometry().width == width
            coords = root.translate_coords(window, 0, 0)
            assert (coords.x, coords.y) == origin
            assert root.get_full_property(active, X.AnyPropertyType).value[0] == wid

        def sizes():
            verify_window()
            strip = window.get_image(0, height * 4 // 5, width, 15, X.ZPixmap, 0xffffffff).data
            second = 14 * 4 * width
            candidates = [i for i in range(1, width - 1)
                          if strip[4*i:4*i+3] == strip[second+4*i:second+4*i+3] == b"\xbe\xbe\xbe"]
            return (next((i for i in candidates if i < width // 3), 0),
                    width - next((i + 1 for i in candidates if i > width // 2), width))

        def move(x, y):
            verify_window()
            assert 0 < x < width and 0 < y < height
            xtest.fake_input(session, X.MotionNotify, x=origin[0] + x, y=origin[1] + y)
            session.sync()

        def button(down):
            nonlocal held
            xtest.fake_input(session, X.ButtonPress if down else X.ButtonRelease, 1)
            session.sync()
            held = down

        def capture(name):
            verify_window()
            pixels = root.get_image(0, 0, desktop.width, desktop.height, X.ZPixmap, 0xffffffff).data
            Image.frombytes("RGB", (desktop.width, desktop.height), pixels, "raw", "BGRX").save(output / f"{name}.png")

        def observe(name, predicate, pointer=None):
            deadline = time.monotonic() + 3.5
            stable = 0
            while time.monotonic() < deadline:
                reading = sizes()
                stable = stable + 1 if predicate(reading) else 0
                if stable >= 4:
                    if pointer is not None:
                        p = root.query_pointer()
                        assert (p.root_x - origin[0], p.root_y - origin[1]) == pointer
                        assert p.mask & X.Button1Mask
                    trace.append({"stage": name, "widths_pt": reading, "pointer_held_at": pointer})
                    return
                time.sleep(0.04)
            capture(name + "-unexpected")
            raise RuntimeError(f"{name} did not settle. Last widths {reading}")

        observe("initial", lambda w: abs(w[0] - 220) <= 3 and abs(w[1] - 330) <= 3)
        capture("01-open")
        for pane, name in enumerate(("files", "inspector")):
            opened = sizes()
            other, old = opened[1 - pane], opened[pane]
            y = height * 3 // 5
            start = old if pane == 0 else width - old - 1
            usable = 190 if pane == 0 else width - 305
            past = 120 if pane == 0 else width - 225
            still_open, restored = (190, 160) if pane == 0 else (305, 280)
            move(start, y)
            time.sleep(0.1)
            button(True)
            try:
                time.sleep(0.06)
                move(usable, y)
                observe(name + "-narrow-while-held", lambda w: w[1-pane] == other and abs(w[pane] - still_open) <= 3, (usable, y))
                move(past, y)
                observe(name + "-closed-while-held", lambda w: w[1-pane] == other and w[pane] == 0, (past, y))
                capture(f"0{2+pane}-{name}-closed-while-held")
            finally:
                button(False)
            observe(name + "-released", lambda w: w[1-pane] == other and w[pane] == 0)
            move(42 if pane == 0 else width - 61, 45)
            time.sleep(0.12)
            button(True)
            time.sleep(0.05)
            button(False)
            observe(name + "-restored", lambda w: w[1-pane] == other and abs(w[pane] - restored) <= 3)
        capture("04-restored")
        report["status"] = "captured"
    finally:
        (output / "divider.json").write_text(json.dumps(report, indent=2) + "\n")
        if session is not None:
            if held:
                xtest.fake_input(session, X.ButtonRelease, 1)
                session.sync()
            session.close()
        for process in [app, wm]:
            if process is not None and process.poll() is None:
                process.terminate()
                try:
                    process.wait(timeout=3)
                except subprocess.TimeoutExpired:
                    process.kill()
                    process.wait(timeout=3)


if __name__ == "__main__":
    assert os.environ.get("GITHUB_ACTIONS") == "true" and os.environ.get("RUNNER_ENVIRONMENT") == "github-hosted"
    probe(sys.argv[1], Path(sys.argv[2]))
