"""Exercise the actual Cloud Files provider as a disposable standard user.

Run through check_windows_archive_folders.ps1 on a Windows runner. Python
plays the desktop's parent process. The child gets commands only on its
own stdin and a normal exit is EOF. Tests use synthetic ZIP and TAR files.
Durations go to the log. They come from a debug build.
"""

import ctypes
import errno
import hashlib
import io
import json
from pathlib import Path
import random
import struct
import subprocess
import os
import sys
import tarfile
import time
import zipfile


def event(name):
    print(name, flush=True)


def eventually(label, condition, seconds=15):
    limit = time.monotonic() + seconds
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
        # CPython's CRT-backed open() reports only EACCES.
        if error.winerror in (5, 19) or (
            error.winerror is None and error.errno == errno.EACCES
        ):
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

    def send(self, **args):
        self.process.stdin.write(json.dumps(args) + "\n")
        self.process.stdin.flush()

    def request(self, progress=None, **args):
        self.send(**args)
        while True:
            line = self.process.stdout.readline()
            if not line:
                raise AssertionError(f"No response to {list(args)}. Exit {self.process.poll()}")
            reply = json.loads(line)
            if "progress" not in reply:
                break
            if progress:
                progress(*reply["progress"])
        if "error" in reply:
            raise AssertionError(reply["error"])
        return reply

    def open(self, file, progress=None):
        reply = self.request(progress, open=str(file.resolve()))
        path = Path(reply["path"])
        assert path.is_absolute() and path.is_dir()
        return reply["id"], path

    def stop(self):
        if self.process.poll() is None:
            self.process.stdin.close()
            assert self.process.wait(timeout=45) == 0


def make_zip(path, value):
    with zipfile.ZipFile(path, "w", zipfile.ZIP_DEFLATED) as archive:
        archive.write("sample.png", "Pangolin.png")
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


def check_shell(view):
    # The third-party client runs in the same standard account as the
    # provider. Accept only the window owned by this exact process.
    inspected = subprocess.run(
        ["powershell.exe", "-NoProfile", "-NonInteractive", "-File", "shell.ps1", str(view)],
        timeout=65,
        check=False,
    )
    title = "Choose a projected file"
    script = """
import tkinter as tk
from tkinter import filedialog
from pathlib import Path
import sys
root = tk.Tk()
root.withdraw()
expected = Path(sys.argv[1])
chosen = filedialog.askopenfilename(parent=root, title=sys.argv[2],
                                  initialdir=str(expected.parent), initialfile=expected.name)
if not chosen or Path(chosen) != expected or Path(chosen).read_bytes() != b"unmodified\\n":
    raise ValueError("Unexpected selection in the file dialog")
"""
    welcome = view / "Notes" / "Welcome.txt"
    picker = subprocess.Popen([sys.executable, "-IB", "-c", script, str(welcome), title])
    try:
        user = ctypes.windll.user32
        user.FindWindowW.restype = ctypes.c_void_p
        user.GetWindowThreadProcessId.argtypes = [ctypes.c_void_p, ctypes.POINTER(ctypes.c_ulong)]
        user.PostMessageW.argtypes = [ctypes.c_void_p, ctypes.c_uint, ctypes.c_size_t, ctypes.c_ssize_t]

        user.IsWindowVisible.argtypes = [ctypes.c_void_p]
        user.IsWindowEnabled.argtypes = [ctypes.c_void_p]

        def ready():
            window = user.FindWindowW("#32770", title)
            owner = ctypes.c_ulong()
            if window:
                user.GetWindowThreadProcessId(window, ctypes.byref(owner))
            if owner.value == picker.pid and user.IsWindowVisible(window) and user.IsWindowEnabled(window):
                # The native dialog sets its initial selection asynchronously.
                time.sleep(1)
                user.GetWindowThreadProcessId(window, ctypes.byref(owner))
                return owner.value == picker.pid and user.PostMessageW(window, 0x111, 1, 0)
            return False

        eventually("the standard user's open dialog", ready)
        assert picker.wait(timeout=20) == 0
        event("Python/Tk selected the projected file and verified its bytes")
    finally:
        if picker.poll() is None:
            picker.kill()
            picker.wait()
    inspected.check_returncode()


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
        lambda: (path.parent / "New").mkdir(),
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
    # Explorer's copy keeps the attributes too.
    copied = Path("Copied")
    subprocess.run(["xcopy", str(folder), str(copied), "/E", "/I", "/K", "/Q"],
                   check=True, stdout=subprocess.DEVNULL)
    (copied / file.name).write_bytes(b"edited")
    for name in copied.iterdir():
        name.unlink()
    copied.rmdir()
    event("Read-only file and directory checks passed")


def check_corrupt(helper):
    damaged = Path("Damaged.zip")
    marker = b"stored file with a known checksum"
    with zipfile.ZipFile(damaged, "w", zipfile.ZIP_STORED) as archive:
        archive.writestr("Wrong.txt", marker)
        archive.writestr("Right.txt", b"good")
    raw = damaged.read_bytes()
    assert raw.count(marker) == 1
    damaged.write_bytes(raw.replace(marker, b"!" + marker[1:]))
    identifier, view = helper.open(damaged)
    assert (view / "Right.txt").read_bytes() == b"good"
    assert (view / "Wrong.txt").is_file()
    try:
        (view / "Wrong.txt").read_bytes()
    except OSError as error:
        assert not isinstance(error, FileNotFoundError)
        event("Rejected stored data with a bad checksum")
    else:
        raise AssertionError("Windows received corrupt stored data")
    assert (view / "Right.txt").read_bytes() == b"good"
    helper.request(close=identifier)


def check_busy(helper, source):
    identifier, view = helper.open(source)
    with (view / "Notes" / "Welcome.txt").open("rb") as held:
        assert held.read(1) == b"u"
        helper.request(close=identifier)
        assert all(row["id"] != identifier for row in helper.request(list=True)["folders"])
    eventually("Busy folder survived release", lambda: not view.exists())
    event("Busy folder retired and cleaned up")


def make_solid(path, late):
    """A late file behind so much data that reaching it takes a while.

    Python writes one XZ block. ArcForge can only start at its beginning,
    while it jumps over most of a gzip stream.
    """
    block = random.Random(910).randbytes(1 << 19).hex().encode()
    with tarfile.open(path, "w:xz", preset=0) as archive:
        for name, size in [("Early.txt", 5), ("Large.bin", 256 << 20), ("Late.txt", len(late))]:
            item = tarfile.TarInfo(name)
            item.size = size
            data = {"Early.txt": b"early", "Late.txt": late}.get(name)
            archive.addfile(item, io.BytesIO(data) if data else Repeated(block))


class Repeated:
    def __init__(self, block):
        self.block, self.at = block, 0

    def read(self, count):
        start = self.at % len(self.block)
        part = self.block[start:start + count]
        self.at += len(part)
        return part + (self.read(count - len(part)) if len(part) < count else b"")


READ = "import pathlib,sys; sys.stdout.buffer.write(pathlib.Path(sys.argv[1]).read_bytes())"


def reader(path):
    return subprocess.Popen(
        [sys.executable, "-IB", "-c", READ, str(path)],
        stdout=subprocess.PIPE, stderr=subprocess.PIPE,
    )


def cancel_read(path):
    """Start an asynchronous read and give up while Windows still waits."""
    kernel = ctypes.WinDLL("kernel32", use_last_error=True)
    kernel.CreateFileW.restype = ctypes.c_void_p
    kernel.CreateFileW.argtypes = [
        ctypes.c_wchar_p, ctypes.c_uint32, ctypes.c_uint32, ctypes.c_void_p,
        ctypes.c_uint32, ctypes.c_uint32, ctypes.c_void_p,
    ]
    for name in ["ReadFile", "CancelIoEx", "GetOverlappedResult", "CloseHandle"]:
        getattr(kernel, name).argtypes = None

    class Overlapped(ctypes.Structure):
        _fields_ = [("status", ctypes.c_size_t), ("done", ctypes.c_size_t),
                    ("offset", ctypes.c_uint64), ("event", ctypes.c_void_p)]

    file = kernel.CreateFileW(str(path), 0x80000000, 7, None, 3, 0x40000000, None)
    assert file != ctypes.c_void_p(-1).value, ctypes.WinError(ctypes.get_last_error())
    file = ctypes.c_void_p(file)
    try:
        state, buffer, count = Overlapped(), ctypes.create_string_buffer(4096), ctypes.c_uint32()
        assert not kernel.ReadFile(file, buffer, 4096, None, ctypes.byref(state))
        assert ctypes.get_last_error() == 997, ctypes.WinError(ctypes.get_last_error())
        time.sleep(1)
        assert kernel.CancelIoEx(file, ctypes.byref(state)), "The read ended before the cancellation"
        assert not kernel.GetOverlappedResult(file, ctypes.byref(state), ctypes.byref(count), True)
        assert ctypes.get_last_error() == 995, ctypes.WinError(ctypes.get_last_error())
    finally:
        kernel.CloseHandle(file)


def check_requests(helper):
    source, late = Path("Solid.tar.xz"), b"behind a large file\n"
    make_solid(source, late)
    identifier, view = helper.open(source)
    cancel_read(view / "Late.txt")
    # The next reader follows at once, while the first decoder still stops.
    # Every one of these readers waits for the same late file.
    readers = [reader(view / "Late.txt") for _ in range(2)]
    try:
        start = time.monotonic()
        assert (view / "Early.txt").read_bytes() == b"early"
        event(f"Read an unrelated file in {time.monotonic() - start:.2f} s during a long decode")
        assert all(one.poll() is None for one in readers), "The archive decoded too fast to test"
        readers[0].kill()
        output, error = readers[1].communicate(timeout=100)
        assert output == late, error
        event(f"A new reader got the late file {time.monotonic() - start:.1f} s after a cancellation")
    finally:
        for one in readers:
            one.kill()
            one.communicate()
    assert (view / "Late.txt").read_bytes() == late
    helper.request(close=identifier)

    # Closing the folder ends a read with an error, not with a hang.
    identifier, view = helper.open(source)
    waiting = reader(view / "Late.txt")
    try:
        time.sleep(1)
        assert waiting.poll() is None
        helper.request(close=identifier)
        output, error = waiting.communicate(timeout=20)
        assert waiting.returncode and not output and b"OSError" in error, (output, error)
    finally:
        waiting.kill()
    eventually("Closed folder survived its reader", lambda: not view.exists())
    source.unlink()
    event("Canceled, shared and interrupted reads passed")


def digest(path):
    with path.open("rb") as file:
        return hashlib.file_digest(file, "sha256").digest()


def check_streaming(helper):
    """Windows gets a file while it is decoded, and programs only a checked one."""
    source = Path("Large files.zip")
    noise = random.Random(949).randbytes(1 << 19).hex().encode()
    files = {
        "Over one gigabyte.bin": [bytes(1 << 20)] * 1100 + [b"end"],
        "Interrupted.bin": [noise] * 400 + [b"end"],
        "Damaged.bin": [noise] * 24,
    }
    expected = {}
    with zipfile.ZipFile(source, "w", zipfile.ZIP_DEFLATED, compresslevel=1) as archive:
        for name, parts in files.items():
            hashed = hashlib.sha256()
            with archive.open(name, "w") as file:
                for part in parts:
                    file.write(part)
                    hashed.update(part)
            expected[name] = hashed.digest()
        crc = struct.pack("<I", archive.getinfo("Damaged.bin").CRC)
    raw = source.read_bytes()
    assert raw.count(crc) == 2
    source.write_bytes(raw.replace(crc, bytes([crc[0] ^ 1]) + crc[1:]))
    identifier, view = helper.open(source)

    name = "Over one gigabyte.bin"
    start = time.monotonic()
    assert digest(view / name) == expected[name]
    event(f"Read a file of 1.1 GiB in {time.monotonic() - start:.1f} s")

    # Windows keeps the first part of a canceled read. The next one must
    # still get a file from a single, checked decode.
    name = "Interrupted.bin"
    cancel_read(view / name)
    start = time.monotonic()
    assert digest(view / name) == expected[name]
    event(f"Read an interrupted file of 400 MiB in {time.monotonic() - start:.1f} s")

    def head():
        with (view / "Damaged.bin").open("rb", buffering=0) as file:
            return file.read(4096)

    # The first bytes are right and the checksum is not. No read may
    # succeed, also not after Windows already has most of the file.
    for attempt in [head, lambda: digest(view / "Damaged.bin"), head]:
        try:
            attempt()
        except OSError as error:
            assert not isinstance(error, FileNotFoundError)
        else:
            raise AssertionError("A program read a file with a bad checksum")
    helper.request(close=identifier)
    eventually("Large files survived", lambda: not view.exists(), 60)
    source.unlink()
    event("Files that arrive while they are decoded passed")


def check_large(helper):
    folders, files, flat = 100, 200, 6000
    source = Path("Many folders.zip")
    with zipfile.ZipFile(source, "w") as archive:
        for folder in range(folders):
            for file in range(files):
                archive.writestr(f"Project/Folder {folder}/File {file}.txt", b"")
    start = time.monotonic()
    identifier, view = helper.open(source)
    opened = time.monotonic()
    assert len(list((view / "Project").iterdir())) == folders
    # A folder has no rows until Windows asks, and then all of them.
    names = {path.name for path in (view / "Project" / "Folder 7").iterdir()}
    assert names == {f"File {file}.txt" for file in range(files)}
    listed = time.monotonic()
    refused(lambda: (view / "Project" / "Folder 7" / "New.txt").write_bytes(b"edited"))
    refused(lambda: (view / "Project" / "Folder 7").rename(view / "Project" / "Renamed"))
    everything = sum(1 for path in view.rglob("*.txt"))
    assert everything == folders * files, everything
    walked = time.monotonic()
    helper.request(close=identifier)
    eventually("Large folder survived", lambda: not view.exists(), 90)
    event(f"{folders * files} files in {folders} folders: open {opened - start:.1f} s, "
          f"one folder {listed - opened:.2f} s, all {walked - listed:.1f} s, "
          f"removal {time.monotonic() - walked:.1f} s")
    source.unlink()

    source = Path("One folder.zip")
    with zipfile.ZipFile(source, "w") as archive:
        for file in range(flat):
            archive.writestr(f"File {file}.txt", b"")
    seen = []
    start = time.monotonic()
    identifier, view = helper.open(source, lambda done, total: seen.append((done, total)))
    event(f"{flat} files in one folder: open {time.monotonic() - start:.1f} s, progress {seen}")
    assert seen == sorted(seen) and seen[0] == (0, flat) and len(seen) > 2
    assert len(list(view.iterdir())) == flat
    helper.request(close=identifier)
    eventually("Flat folder survived", lambda: not view.exists(), 90)
    canceled = []

    def stop(done, total):
        if done and not canceled:
            canceled.append(time.monotonic())
            helper.send(cancel=True)

    try:
        helper.open(source, stop)
    except AssertionError as error:
        assert canceled and "canceled" in str(error), error
        event(f"Canceled a listing in {time.monotonic() - canceled[0]:.2f} s")
    else:
        raise AssertionError("Opening ignored the cancellation")
    assert all(row["label"] != source.name for row in helper.request(list=True)["folders"])
    # The rest of the canceled folder goes in the background.
    eventually("Canceled folder survived", lambda: not view.exists(), 90)
    source.unlink()


LIST = "import os,sys; print(len(os.listdir(sys.argv[1])))"


def cancel_listing(folder, delay):
    """List a folder in another program and end that program."""
    program = subprocess.Popen(
        [sys.executable, "-IBS", "-c", LIST, str(folder)],
        stdout=subprocess.PIPE, stderr=subprocess.PIPE, text=True,
    )
    time.sleep(delay)
    ended = program.poll() is not None
    program.kill()
    output, error = program.communicate(timeout=30)
    # Nobody may see a part of the folder as the whole, or an error.
    assert not error, error
    return int(output) if ended else None


def check_canceled_listing(helper):
    """Programs give up on a folder that Windows still fills."""
    files = 12000
    source = Path("Deep folder.zip")
    with zipfile.ZipFile(source, "w") as archive:
        archive.writestr("Read me.txt", b"early")
        for file in range(files):
            archive.writestr(f"Listing/File {file}.txt", b"")
            archive.writestr(f"Unread/File {file}.txt", b"")
    identifier, view = helper.open(source)
    folder = view / "Listing"
    results = [cancel_listing(folder, delay) for delay in (0.2, 0.25, 0.3, 0.35, 0.4, 0.5, 0.6, 0.8)]
    event(f"Interrupted listings of {files} files: {results}")
    assert None in results, "No listing was interrupted"
    assert set(results) <= {None, files}
    # Several requests of the ended programs still wait. The next program
    # may not wait for the timeout of one that got lost.
    start = time.monotonic()
    following = subprocess.run(
        [sys.executable, "-IBS", "-c", LIST, str(folder)], capture_output=True, text=True, timeout=45,
    )
    assert following.stdout.strip() == str(files), following
    event(f"The next listing was complete after {time.monotonic() - start:.1f} s")
    # The helper closes a view that it could not fill within 250 ms.
    time.sleep(1)
    assert any(row["id"] == identifier for row in helper.request(list=True)["folders"])
    assert (view / "Read me.txt").read_bytes() == b"early"
    event("An interrupted listing left the folder open")
    # Nobody lists this one again, so its request still waits at the end.
    for delay in (0.25, 0.3, 0.35):
        cancel_listing(view / "Unread", delay)
    start = time.monotonic()
    helper.request(close=identifier)
    eventually("Interrupted folder survived", lambda: not view.exists(), 90)
    source.unlink()
    event(f"Removed it {time.monotonic() - start:.1f} s after another interruption")


def check_handover(source):
    """Quit during a long removal. The next helper takes over at once."""
    large = Path("Leftover.zip")
    with zipfile.ZipFile(large, "w") as archive:
        for file in range(20000):
            archive.writestr(f"File {file}.txt", b"")
    first = Helper()
    second = None
    try:
        _, left = first.open(large)
        first.process.stdin.close()
        time.sleep(1)
        assert first.process.poll() is None and left.exists(), "Removal was too fast to test"
        second = Helper()
        start = time.monotonic()
        _, view = second.open(source)
        event(f"The next helper opened a folder after {time.monotonic() - start:.1f} s")
        assert view.parent == left.parent and view.exists()
        assert first.process.wait(timeout=5) is not None
        assert left.exists(), "The first helper removed everything"
        eventually("The leftover folder survived", lambda: not left.exists(), 120)
        assert (view / "Notes" / "Welcome.txt").is_file()
    finally:
        if first.process.poll() is None:
            first.process.kill()
        if second:
            second.stop()
    large.unlink()
    event("A new helper finished an interrupted removal")


def check_changed(helper, source):
    """The owner can open the folder for writing. An edit then outlives it."""
    identifier, view = helper.open(source)
    changed = view / "Notes" / "Welcome.txt"
    assert (view / "Read me.txt").read_bytes()
    subprocess.run(["icacls", str(changed), "/grant", f"{os.environ['USERNAME']}:M"],
                   check=True, stdout=subprocess.DEVNULL)
    changed.write_bytes(b"edited")
    try:
        helper.request(close=identifier)
    except AssertionError as error:
        assert changed.name in str(error) and str(changed.parent) in str(error), error
    else:
        raise AssertionError("Closing did not mention the changed file")
    left = sorted(path.relative_to(view) for path in view.rglob("*"))
    assert left == [Path("Notes"), Path("Notes/Welcome.txt")], left
    assert changed.read_bytes() == b"edited"
    changed.unlink()
    eventually("The folder of a removed edit stayed", lambda: not view.exists(), 30)
    event("A changed file was kept, and nothing else")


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
        check_shell(view)
        assert (linked / "Notes.txt").read_bytes() == (linked / "Copy.txt").read_bytes() == links
        assert source.read_bytes() == first and other.read_bytes() == second
        helper.request(close=identifier)
        assert not view.exists()
        event("Hard links and close passed")
        check_changed(helper, source)
        check_busy(helper, source)
        check_corrupt(helper)
        check_requests(helper)
        check_streaming(helper)
        check_large(helper)
        check_canceled_listing(helper)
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
                # MoveFileEx (Path.replace) refuses to overwrite a name
                # with open readers. Use the Windows editor save operation,
                # retaining the original bytes under their backup name.
                backup = Path("Previous.zip")
                replace = ctypes.WinDLL("kernel32", use_last_error=True).ReplaceFileW
                replace.argtypes = [ctypes.c_wchar_p] * 3 + [
                    ctypes.c_uint32, ctypes.c_void_p, ctypes.c_void_p,
                ]
                before = source.read_bytes()
                replacement = new.read_bytes()
                if not replace(str(source), str(new), str(backup), 0, None, None):
                    raise ctypes.WinError(ctypes.get_last_error())
                assert backup.read_bytes() == before and source.read_bytes() == replacement
                assert not new.exists()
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
        assert reopened.parent == root
        eventually("The interrupted view survived a restart", lambda: not linked.exists())
        assert (reopened / "Notes" / "Welcome.txt").read_bytes() == data
        event("Recovery from an interrupted provider passed")
    finally:
        helper.stop()
    eventually("Root survived provider shutdown", lambda: not root.exists())
    assert keep.read_bytes() == b"sentinel"
    assert other.read_bytes() == second
    root.mkdir()
    sentinel = root / "Unowned.txt"
    sentinel.write_bytes(b"untouched")
    helper = Helper()
    try:
        _, reopened = helper.open(source)
        assert reopened.parent != root
        assert (reopened / "Notes" / "Welcome.txt").read_bytes() == data
    finally:
        helper.stop()
    assert not reopened.parent.exists()
    assert sentinel.read_bytes() == b"untouched"
    sentinel.unlink()
    root.rmdir()
    keep.unlink()
    check_handover(source)
    event("Clean exit and unrelated file preserved")


if __name__ == "__main__":
    main()
