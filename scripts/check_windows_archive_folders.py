"""Exercise the actual Cloud Files provider as a disposable standard user.

Run through check_windows_archive_folders.ps1 on a Windows runner. Python
plays the desktop's parent process. The child gets commands only on its
own stdin and a normal exit is EOF. Tests use synthetic ZIP and TAR files.
"""

import ctypes
import io
import json
from pathlib import Path
import subprocess
import sys
import tarfile
import time
import zipfile


def event(name):
    print(name, flush=True)


def eventually(label, condition):
    limit = time.monotonic() + 15
    while not condition():
        if time.monotonic() >= limit:
            raise AssertionError(label)
        time.sleep(0.1)


def refused(action):
    try:
        action()
    except OSError as error:
        # ERROR_ACCESS_DENIED or a read-only volume. Missing files and
        # invalid paths must never make this test pass.
        if error.winerror in (5, 19):
            return
        raise
    raise AssertionError(f"Folder accepted a write from line {action.__code__.co_firstlineno}")


class Helper:
    def __init__(self):
        self.process = subprocess.Popen(
            [str(Path("arcforge.exe").resolve()), "--archive-folder-helper"],
            stdin=subprocess.PIPE, stdout=subprocess.PIPE,
            encoding="utf-8", errors="strict",
        )

    def request(self, **args):
        process = self.process
        process.stdin.write(json.dumps(args) + "\n")
        process.stdin.flush()
        line = process.stdout.readline()
        if not line:
            raise AssertionError(f"No response to {list(args)}. Exit {process.poll()}")
        reply = json.loads(line)
        if "error" in reply:
            raise AssertionError(reply["error"])
        return reply

    def open(self, file):
        reply = self.request(open=str(file.resolve()))
        path = Path(reply["path"])
        assert path.is_absolute() and path.is_dir()
        return reply["id"], path

    def stop(self):
        if self.process.poll() is None:
            self.process.stdin.close()
            assert self.process.wait(timeout=45) == 0


def make_zip(path, value):
    with zipfile.ZipFile(path, "w", zipfile.ZIP_DEFLATED) as archive:
        archive.writestr("Notes/Welcome.txt", value)
        archive.writestr("Notes/Empty.txt", b"")
        archive.writestr("Bytes.bin", bytes(range(256)) * 8193)
        archive.writestr("Read me.txt", b"first")
        archive.writestr("READ ME.txt", b"second")


def make_tar(path):
    data = b"contents of a hard link\n"
    with tarfile.open(path, "w") as archive:
        item = tarfile.TarInfo("Notes.txt")
        item.size = len(data)
        archive.addfile(item, io.BytesIO(data))
        link = tarfile.TarInfo("Copy.txt")
        link.type = tarfile.LNKTYPE
        link.linkname = item.name
        archive.addfile(link)
    return data


def check_locked(path, expected):
    folder = path / "Notes"
    file = folder / "Welcome.txt"
    assert file.read_bytes() == expected
    assert (folder / "Empty.txt").read_bytes() == b""
    text = [p for p in path.iterdir() if p.suffix.lower() == ".txt"]
    assert len(text) == 2, [p.name for p in path.iterdir()]
    assert {p.read_bytes() for p in text} == {b"first", b"second"}
    with (path / "Bytes.bin").open("rb") as stream:
        stream.seek(1_048_579)
        assert stream.read(8192) == (bytes(range(256)) * 33)[3:8195]
        stream.seek(-32, 2)
        assert stream.read() == bytes(range(224, 256))
    event("Names, empty and multi-chunk reads passed")
    for action in [
        lambda: (path / "New").mkdir(),
        lambda: (folder / "New").mkdir(),
        lambda: (folder / "New.txt").write_bytes(b"edited"),
        lambda: file.write_bytes(b"edited"),
        lambda: file.rename(folder / "Renamed.txt"),
        lambda: file.unlink(),
        lambda: folder.rename(path / "Renamed"),
        lambda: path.rename(path.with_name("Renamed")),
    ]:
        refused(action)
    assert file.read_bytes() == expected
    event("Read-only file and directory checks passed")


def main():
    if sys.platform != "win32" or ctypes.windll.shell32.IsUserAnAdmin():
        raise AssertionError("This test must run as a standard Windows user")
    event("Standard user confirmed")
    source = Path("Field Notes.zip")
    other = Path("Linked.tar")
    data = b"unmodified\n"
    make_zip(source, data)
    links = make_tar(other)
    first, second = source.read_bytes(), other.read_bytes()
    helper = Helper()
    try:
        identifier, view = helper.open(source)
        _, linked = helper.open(other)
        assert linked.parent == view.parent and linked != view
        assert len(helper.request(list=True)["folders"]) == 2
        event("Two archives share one root")
        check_locked(view, data)
        assert (linked / "Notes.txt").read_bytes() == (linked / "Copy.txt").read_bytes() == links
        assert source.read_bytes() == first and other.read_bytes() == second
        helper.request(close=identifier)
        assert not view.exists()
        event("Hard links and close passed")
        root = linked.parent
        keep = root.parent / "Unrelated.txt"
        with keep.open("xb") as file:
            file.write(b"sentinel")
        for operation in ["change", "replace", "move", "delete"]:
            make_zip(source, data)
            _, view = helper.open(source)
            assert (view / "Notes" / "Welcome.txt").read_bytes() == data
            if operation == "change":
                with source.open("ab") as file:
                    file.write(b"changed")
            elif operation == "replace":
                new = Path("Replacement.zip")
                make_zip(new, b"wrong")
                new.replace(source)
            elif operation == "move":
                source.rename("Moved.zip")
            else:
                source.unlink()
            eventually(f"Session survived {operation}", lambda: not view.exists())
            assert (linked / "Copy.txt").read_bytes() == links
            assert len(helper.request(list=True)["folders"]) == 1
            event(f"Isolated {operation} passed")
        helper.process.kill()
        helper.process.wait(timeout=20)
        assert linked.exists(), "Did not leave a real interrupted view"
        helper = Helper()
        make_zip(source, data)
        _, reopened = helper.open(source)
        assert reopened.parent == root and not linked.exists()
        assert (reopened / "Notes" / "Welcome.txt").read_bytes() == data
        event("Recovery from an interrupted provider passed")
    finally:
        helper.stop()
    eventually("Root survived provider shutdown", lambda: not root.exists())
    assert keep.read_bytes() == b"sentinel"
    assert other.read_bytes() == second
    keep.unlink()
    event("Clean exit and unrelated file preserved")


if __name__ == "__main__":
    main()
