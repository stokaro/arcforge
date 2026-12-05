"""Exercise pin, reorder, unpin, and reload through the Files pane on Wayland."""

import json
import os
import shutil
from pathlib import Path
import subprocess
import sys
import time

import pyatspi

from check_wayland_archive_close import Observation, keys
from check_wayland_archive_go import walk
from check_wayland_window_captions import window_state

application, fixture, output, source = sys.argv[1:]
out = Path(output).resolve()
out.mkdir()
settings = out / "settings"
settings.mkdir()
settings_file = settings / "settings.json"
settings_file.write_text(json.dumps({
    "appearance": "light",
    "favorites_visible": True,
    "inspector_visible": True,
    "window": {"width": 1180, "height": 690},
    "pane_sizes": {"favorites": 220, "inspector": 300},
}))
library = out / "Library"
folders = {name: library / name for name in ("Atlas", "Birch")}
for name, folder in folders.items():
    folder.mkdir(parents=True)
    (folder / "marker.txt").write_bytes(f"ArcForge {name} marker.\n".encode())
private_temp = out / "private-temp"
private_temp.mkdir()
config = Path(os.environ["XDG_CONFIG_HOME"])
# The workspace expands Downloads on startup, or its first root when
# Downloads is missing. Keep Documents collapsed for the first click.
downloads = out / "Downloads"
downloads.mkdir()
(config / "user-dirs.dirs").write_text(
    f'XDG_DOCUMENTS_DIR="{library}"\nXDG_DOWNLOAD_DIR="{downloads}"\n'
)
original = Path(fixture).read_bytes()
env = {**os.environ, "ARCFORGE_PORTABLE_HOME": str(settings), "TMPDIR": str(private_temp),
       "WAYLAND_DEBUG": "client", "RUST_BACKTRACE": "1"}
env.pop("DISPLAY", None)
gate = out / "watch-observer-ready"
desktop = pyatspi.Registry.getDesktop(0)
report = {"status": "failed", "source_commit": source,
          "desktop": os.environ["ARCFORGE_PROBE_DESKTOP"], "frames": [], "order": []}


def wait(description, predicate):
    until = time.monotonic() + 16
    while time.monotonic() < until:
        if result := predicate():
            return result
        time.sleep(0.10)
    raise AssertionError(f"Timed out waiting for {description}")


def nodes(root, name, role=None):
    return [node for node in walk(root)
            if node.name == name and (role is None or node.getRole() == role)]


def visible_order(root):
    visible = [node for node in walk(root) if node.name in folders]
    visible.sort(key=lambda node: node.queryComponent().getExtents(pyatspi.WINDOW_COORDS).y)
    return [node.name for node in visible]


def click(point, button=1):
    subprocess.run(["xdotool", "mousemove", str(point[0]), str(point[1]), "sleep", "0.12",
                    "mousedown", str(button), "sleep", "0.12", "mouseup", str(button)],
                   check=True, timeout=6)


def activate(root, name, role=None):
    item = wait(name, lambda: next((node for node in nodes(root, name, role)
                        if node.getState().contains(pyatspi.STATE_ENABLED)), None))
    assert item.queryAction().doAction(0), name


def saved_order():
    places = json.loads(settings_file.read_text()).get("favorite_places", [])
    for place in places:
        encoded = place["path"]
        assert encoded["encoding"] == "unix-bytes-hex"
        assert Path(os.fsdecode(bytes.fromhex(encoded["value"]))) == folders[place["label"]]
    return [place["label"] for place in places]


def expect_order(root, order, check_visible=True):
    wait(f"persisted order {order}", lambda: saved_order() == order)
    if check_visible:
        wait(f"visible order {order}", lambda: visible_order(root) == order)
    report["order"].append(order)


def snapshot(name):
    subprocess.run(["import", "-window", "root", str(out / name)], check=True, timeout=8)
    report["frames"].append(name)


def launch(index):
    trace = out / f"wayland-{index}.log"
    launch_env = {**env, "ARCFORGE_PROBE_WATCH_GATE": str(gate)} if index == 4 else env
    with trace.open("wb") as stream:
        process = subprocess.Popen([application, fixture], env=launch_env, stdout=stream, stderr=subprocess.STDOUT)
    return process, trace


def tree(trace):
    root = wait("Files and Guide.txt", lambda: next(
        (program for program in desktop if nodes(program, "Guide.txt") and nodes(program, "Documents")
         and nodes(program, "Downloads")), None
    ))
    click((750, 360))
    wait("foreground Wayland keyboard", lambda: any(
        state["keyboard_focus"] for title, state in window_state(trace).items()
        if "FilesDemo.zip" in title
    ))
    return root


def marker_bytes_unchanged():
    return (Path(fixture).read_bytes() == original and
            all((folder / "marker.txt").read_bytes() == f"ArcForge {name} marker.\n".encode()
                for name, folder in folders.items()))


def restart(process, index):
    # The settings file already contains the expected order at this point.
    process.terminate()
    process.wait(timeout=10)
    return launch(index)


process, trace = launch(1)
try:
    root = tree(trace)
    wait("expanded Files footer", lambda: nodes(root, "Move Location Up"))
    activate(root, "Documents")
    for position, name in enumerate(folders, 1):
        wait(f"nested Files folder {name}", lambda: nodes(root, name))
        screen = Observation(process, out, report)
        lines = screen.wait(f"visible {name}", (name,))
        click(screen.label(name, list(lines), (95, 140, 540, 770)), 3)
        activate(root, "Pin Folder to Sidebar", pyatspi.ROLE_MENU_ITEM)
        snapshot(f"00-pinning-{name}.png")
        expect_order(root, list(folders)[:position], check_visible=False)

    activate(root, "Documents")
    expect_order(root, ["Atlas", "Birch"])
    snapshot("01-pinned.png")
    activate(root, "Birch")
    activate(root, "Move Location Up")
    expect_order(root, ["Birch", "Atlas"])
    activate(root, "Move Location Down")
    expect_order(root, ["Atlas", "Birch"])
    activate(root, "Move Location Up")
    expect_order(root, ["Birch", "Atlas"])
    snapshot("02-reordered.png")

    process, trace = restart(process, 2)
    root = tree(trace)
    expect_order(root, ["Birch", "Atlas"])
    snapshot("03-after-relaunch.png")
    activate(root, "Birch")
    activate(root, "Unpin Folder")
    expect_order(root, ["Atlas"])
    snapshot("04-unpinned.png")

    process, trace = restart(process, 3)
    root = tree(trace)
    expect_order(root, ["Atlas"])
    atlas = folders["Atlas"]
    moved = atlas.with_name("Atlas-temporarily-moved")
    atlas.rename(moved)
    try:
        process, trace = restart(process, 4)
        startup = out / "startup"
        startup.mkdir()
        for frame in range(16):
            subprocess.run(["import", "-window", "root", str(startup / f"{frame:02d}.png")],
                           check=True, timeout=5)
            time.sleep(0.03)
        gate.touch()
        report["watch_gate_released"] = True
        root = tree(trace)
        expect_order(root, ["Atlas"])
        assert not atlas.exists()
        screen = Observation(process, out, report)

        def unavailable_status():
            lines = screen.wait("visible pinned Atlas", ("atlas",))
            x, y = screen.label("atlas", list(lines), (95, 140, 320, 770))
            raster = subprocess.check_output([
                "convert", str(screen.image), "-crop", f"124x23+{x + 25}+{y - 11}",
                "+repage", "-resize", "300%", "png:-",
            ], timeout=5)
            status = subprocess.run(["tesseract", "stdin", "stdout", "--psm", "7"],
                                    input=raster, capture_output=True, check=True, timeout=6)
            text = status.stdout.decode().strip()
            report["observed_status"] = text
            return "location" in text.casefold()

        wait("unavailable status in the Atlas row", unavailable_status)
        shutil.copyfile(screen.image, out / "05-unavailable.png")
        report["frames"].append("05-unavailable.png")
        report["pinned_path_unavailable"] = True
    finally:
        moved.rename(atlas)
    assert marker_bytes_unchanged()
    report["fixture_preserved"] = True
    report["status"] = "passed"
except BaseException as error:
    report["reason"] = str(error)
    snapshot("failure.png")
    raise
finally:
    if process.poll() is None:
        process.terminate()
        process.wait(timeout=10)
    report.pop("last_text", None)
    (out / "replay.json").write_text(json.dumps(report, indent=2))
