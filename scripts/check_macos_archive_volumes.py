"""Check archives as Finder volumes. Run it in a disposable macOS machine,
in a folder with the arcforge and afc programs."""

import hashlib
import json
import os
import re
import socket
import subprocess
import sys
import tarfile
import time
import zipfile
from io import BytesIO
from pathlib import Path

LARGE = 48 << 20


def event(text):
    print(text, flush=True)


def eventually(problem, done, seconds=20):
    end = time.monotonic() + seconds
    while not done():
        assert time.monotonic() < end, problem
        time.sleep(0.05)


class Helper:
    def __init__(self):
        self.process = subprocess.Popen(
            [str(Path("arcforge").resolve()), "--archive-folder-helper"],
            stdin=subprocess.PIPE, stdout=subprocess.PIPE, text=True,
        )

    def send(self, **request):
        self.process.stdin.write(json.dumps(request) + "\n")
        self.process.stdin.flush()

    def request(self, **request):
        self.send(**request)
        reply = json.loads(self.process.stdout.readline())
        assert "error" not in reply, reply
        return reply

    def open(self, path):
        reply = self.request(open=str(path.resolve()))
        return reply["id"], Path(reply["path"]), reply["omitted"]

    def finish(self):
        self.process.stdin.close()
        assert self.process.wait(90) == 0


def noise(seed, size):
    """Bytes that do not compress."""
    return hashlib.shake_256(seed.encode()).digest(size)


def samples():
    files = {
        "Read me.txt": b"hello",
        "Empty.txt": b"",
        "Docs/Case.txt": b"upper",
        "Docs/case.txt": b"lower",
        "Docs/Caf\u00e9 \u4e16\u754c.txt": "grüße".encode(),
        "Docs/One/Two/Three.bin": noise("three", 70_001),
        "Video.bin": noise("video", LARGE // 2) + bytes(LARGE // 2),
    }
    for number in range(300):
        files[f"Many/File {number}.txt"] = f"file {number}".encode() * number
    return files


def write_zip(path, files, method):
    with zipfile.ZipFile(path, "w", method) as archive:
        for name, data in files.items():
            archive.writestr(name, data)


def write_tar(path, files):
    with tarfile.open(path, "w:gz", compresslevel=1) as archive:
        for name, data in files.items():
            row = tarfile.TarInfo(name)
            row.size, row.mode = len(data), 0o644
            archive.addfile(row, BytesIO(data))
        link = tarfile.TarInfo("Link")
        link.type, link.linkname = tarfile.SYMTYPE, "Docs/One"
        archive.addfile(link)


def listing(top):
    found = {}
    for here, folders, names in os.walk(top):
        for name in names:
            path = Path(here, name)
            if not path.is_symlink():
                found[str(path.relative_to(top))] = path.stat().st_size
    return found


def spelled(name):
    import unicodedata
    return unicodedata.normalize("NFD", name)


def check_files(view, files):
    expected = {spelled(name): len(data) for name, data in files.items()}
    expected[".metadata_never_index"] = 0
    found = listing(view)
    assert found == expected, set(found.items()) ^ set(expected.items())
    for name, data in files.items():
        with open(view / name, "rb") as source:
            digest = hashlib.sha256()
            while part := source.read(1 << 20):
                digest.update(part)
        assert digest.digest() == hashlib.sha256(data).digest(), name
    try:
        (view / "New.txt").write_bytes(b"no")
    except OSError:
        pass
    else:
        raise AssertionError("The volume is writable")


def address():
    """Everybody on the Mac can see it, so it is no secret."""
    text = subprocess.run(["hdiutil", "info"], capture_output=True, text=True).stdout
    found = re.findall(r"http://127\.0\.0\.1:(\d+)(/\S+)", text)
    assert found, text
    return int(found[-1][0]), found[-1][1]


def ask(port, path):
    with socket.create_connection(("127.0.0.1", port), 10) as connection:
        connection.settimeout(10)
        head = f"GET {path} HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nRange: bytes=0-9\r\n\r\n"
        try:
            connection.sendall(head.encode())
            return connection.recv(100)
        except ConnectionError:
            return b""


def mounts():
    text = subprocess.run(["mount"], capture_output=True, text=True).stdout
    return [line for line in text.splitlines() if "arcforge-volumes-" in line]


def bases():
    temporary = Path(subprocess.run(
        ["getconf", "DARWIN_USER_TEMP_DIR"], capture_output=True, text=True).stdout.strip())
    return list(temporary.glob("arcforge-volumes-*"))


def main():
    event("macOS " + subprocess.run(
        ["sw_vers", "-productVersion"], capture_output=True, text=True).stdout.strip())
    files = samples()
    # afc writes no two names that differ only in case.
    solid = {name: data for name, data in files.items() if name != "Docs/case.txt"}
    archives = {Path("Stored.zip"): files, Path("Deflated.zip"): files,
                Path("Tape.tar.gz"): files, Path("Solid.7z"): solid}
    stored, deflated, tape, _ = archives
    write_zip(stored, files, zipfile.ZIP_STORED)
    write_zip(deflated, files, zipfile.ZIP_DEFLATED)
    write_tar(tape, files)
    write_zip(Path("Solid.zip"), solid, zipfile.ZIP_STORED)
    subprocess.run(
        [str(Path("afc").resolve()), "convert", "Solid.zip", "-o", "Solid.7z"],
        check=True, stdout=subprocess.DEVNULL)
    helper = Helper()
    for archive, files in archives.items():
        start = time.monotonic()
        identifier, view, omitted = helper.open(archive)
        opened = time.monotonic()
        assert omitted == 0 and view.name == archive.name, (omitted, view)
        assert oct(view.parent.stat().st_mode & 0o777) == "0o700"
        check_files(view, files)
        if archive.suffix == ".gz":
            assert os.readlink(view / "Link") == "Docs/One"
            assert (view / "Link/Two/Three.bin").stat().st_size == 70_001
        port, path = address()
        assert ask(port, path) == b"", "A foreign program could read the image"
        # A jump into a large file.
        with open(view / "Video.bin", "rb") as video:
            video.seek(LARGE // 2 - 5)
            assert video.read(10) == files["Video.bin"][LARGE // 2 - 5:][:10]
        done = time.monotonic()
        helper.request(close=identifier)
        assert not mounts() and not view.exists()
        event(f"{archive.name}: open {opened - start:.2f} s, all files {done - opened:.2f} s, "
              f"eject {time.monotonic() - done:.2f} s")

    # A program holds a file, so the volume stays and goes on working.
    identifier, view, _ = helper.open(deflated)
    with open(view / "Read me.txt", "rb"):
        helper.send(close=identifier)
        reply = json.loads(helper.process.stdout.readline())
        assert "error" in reply, reply
        event(f"Busy: {reply['error']}")
        assert (view / "Docs/Case.txt").read_bytes() == b"upper"
        assert [row["id"] for row in helper.request(list=True)["folders"]] == [identifier]
    # The user ejects it in Finder.
    subprocess.run(["diskutil", "eject", str(view)], check=True, stdout=subprocess.DEVNULL)
    assert helper.request(list=True)["folders"] == []
    event("Finder's eject closed the folder")

    # Finder gives up a volume whose window is open.
    identifier, view, _ = helper.open(tape)
    subprocess.run(["open", str(view)], check=True)
    time.sleep(3)
    helper.request(close=identifier)
    assert not mounts()
    event("Ejected with an open Finder window")

    # Another version of the archive must not answer for the old one.
    identifier, view, _ = helper.open(deflated)
    write_zip(deflated, {"Read me.txt": b"other"}, zipfile.ZIP_DEFLATED)
    try:
        (view / "Docs/One/Two/Three.bin").read_bytes()
    except OSError as error:
        event(f"A changed archive: {error.strerror}")
    else:
        raise AssertionError("A changed archive could be read")
    helper.request(close=identifier)

    # Quitting ejects what is open, even if a program uses it.
    _, view, _ = helper.open(stored)
    held = open(view / "Read me.txt", "rb")
    start = time.monotonic()
    helper.finish()
    assert not mounts() and not bases(), (mounts(), bases())
    held.close()
    event(f"Quit in {time.monotonic() - start:.2f} s")

    # A killed helper leaves a volume, and the next one takes it away.
    helper = Helper()
    _, view, _ = helper.open(stored)
    helper.process.kill()
    helper.process.wait()
    assert len(mounts()) == 1
    helper = Helper()
    identifier, view, _ = helper.open(tape)
    assert len(mounts()) == 1 and len(bases()) == 1, (mounts(), bases())
    helper.finish()
    eventually("A volume survived", lambda: not mounts() and not bases())
    readers = subprocess.run(["pgrep", "-l", "diskimagesiod"], capture_output=True, text=True)
    event(f"Took over after a crash. Readers left: {readers.stdout.split()}")
    event("Clean exit")


if __name__ == "__main__":
    sys.exit(main())
