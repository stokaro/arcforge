"""Check archives as Finder volumes.

Run it in a disposable macOS machine, in a folder with the arcforge and afc
programs. With --slow it also reads a file whose decoding takes longer than
macOS waits for an answer. That needs 3 GB on the disk and several minutes.
"""

import bz2
import hashlib
import json
import lzma
import os
import re
import socket
import subprocess
import sys
import tarfile
import threading
import time
import unicodedata
import zipfile
import zlib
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


def images():
    """Disk images that came from ArcForge, with or without a volume."""
    text = subprocess.run(["hdiutil", "info"], capture_output=True, text=True).stdout
    return [line for line in text.splitlines() if "/arcforge-volumes-" in line and "image-path" in line]


def bases():
    temporary = Path(subprocess.run(
        ["getconf", "DARWIN_USER_TEMP_DIR"], capture_output=True, text=True).stdout.strip())
    return list(temporary.glob("arcforge-volumes-*"))


def damaged(helper):
    """A wrong checksum fails the file and nothing else."""
    files = {"Small.txt": b"small" * 100, "Large.bin": noise("large", 20 << 20), "Whole.txt": b"whole"}
    path = Path("Damaged.zip")
    write_zip(path, files, zipfile.ZIP_DEFLATED)
    data = bytearray(path.read_bytes())
    with zipfile.ZipFile(path) as archive:
        for name in ("Small.txt", "Large.bin"):
            # The recorded checksum, in the central directory.
            start = data.rindex(b"PK\x01\x02", 0, data.rindex(name.encode()))
            assert data[start + 16:start + 20] == archive.getinfo(name).CRC.to_bytes(4, "little")
            data[start + 16] ^= 1
    path.write_bytes(data)
    identifier, view, _ = helper.open(path)
    for name in ("Small.txt", "Large.bin"):
        try:
            (view / name).read_bytes()
        except OSError as error:
            event(f"{name} with a wrong checksum: {error.strerror}")
        else:
            raise AssertionError(f"{name} opened with a wrong checksum")
    assert (view / "Whole.txt").read_bytes() == b"whole"
    helper.request(close=identifier)


def many(helper):
    """More files than one level of the catalog holds, in one folder."""
    count = 100_000
    path = Path("Many.zip")
    write_zip(path, {f"many/file-{n:06}.txt": b"%d" % n for n in range(count)}, zipfile.ZIP_STORED)
    start = time.monotonic()
    identifier, view, omitted = helper.open(path)
    opened = time.monotonic()
    names = os.listdir(view / "many")
    listed = time.monotonic()
    assert omitted == 0 and len(names) == count
    for number in range(0, count, 997):
        assert (view / f"many/file-{number:06}.txt").read_bytes() == b"%d" % number
    mounted = next(line for line in mounts() if str(view) in line)
    device = mounted.split()[0].replace("/dev/disk", "/dev/rdisk")
    checked = subprocess.run(["/sbin/fsck_hfs", "-f", "-n", device], capture_output=True, text=True)
    text = checked.stdout + checked.stderr
    assert checked.returncode == 0 and "appears to be OK" in text, text
    helper.request(close=identifier)
    event(f"{count} files in one folder: open {opened - start:.2f} s, list {listed - opened:.2f} s, no faults")


def one_block_xz(out, pieces):
    """An XZ file with a single block, as `xz -T1` writes it, so a decoder
    cannot start in the middle. Each piece is (data, how many times)."""
    def number(value):
        found = bytearray()
        while value > 127:
            found.append(value & 127 | 128)
            value >>= 7
        return bytes(found) + bytes([value])

    def checked(data):
        data += bytes(-len(data) % 4)
        return data + zlib.crc32(data).to_bytes(4, "little")

    flags = b"\0\0"
    out.write(b"\xfd7zXZ\0" + flags + zlib.crc32(flags).to_bytes(4, "little"))
    # One filter, LZMA2, with a dictionary of 256 KiB.
    header = checked(b"\x02\0\x21\x01\x0c")
    out.write(header)
    filters = [{"id": lzma.FILTER_LZMA2, "preset": 0}]
    unpadded, size = len(header), 0
    for data, count in pieces:
        # Without the byte that ends the data.
        packed = lzma.compress(data, lzma.FORMAT_RAW, filters=filters)[:-1]
        for _ in range(count):
            out.write(packed)
        unpadded += count * len(packed)
        size += count * len(data)
    unpadded += 1
    out.write(b"\0" + bytes(-unpadded % 4))
    index = checked(b"\0\x01" + number(unpadded) + number(size))
    out.write(index)
    footer = (len(index) // 4 - 1).to_bytes(4, "little") + flags
    out.write(zlib.crc32(footer).to_bytes(4, "little") + footer + b"YZ")


def tar_pieces(chunk, count):
    """A TAR with a small file, one of `count` chunks, and a small file."""
    def rows(*files):
        tape = BytesIO()
        with tarfile.open(fileobj=tape, mode="w", format=tarfile.GNU_FORMAT) as archive:
            for name, data in files:
                row = tarfile.TarInfo(name)
                row.size = len(data)
                archive.addfile(row, BytesIO(data))
        return tape.getvalue()

    header = tarfile.TarInfo("Front.bin")
    header.size = count * len(chunk)
    # An archive ends with two empty blocks, which only the last one keeps.
    early = rows(("Early.txt", b"early"))[:1024]
    return [
        (early + header.tobuf(tarfile.GNU_FORMAT), 1),
        (chunk, count),
        (bytes(-header.size % 512) + rows(("Late.txt", b"late")), 1),
    ]


def late(helper):
    """The last file of a TAR.BZ2 needs only the blocks around it."""
    path = Path("Late.tar.bz2")
    with open(path, "wb") as out:
        for data, count in tar_pieces(noise("late", 50_000_000), 20):
            packed = bz2.compress(data, 1)
            for _ in range(count):
                out.write(packed)
    start = time.monotonic()
    identifier, view, _ = helper.open(path)
    opening = time.monotonic() - start
    start = time.monotonic()
    assert (view / "Late.txt").read_bytes() == b"late"
    took = time.monotonic() - start
    event(f"Late file of a TAR.BZ2: open {opening:.1f} s, read {took:.2f} s")
    assert took < 2 and took < opening / 4, (opening, took)
    helper.request(close=identifier)
    path.unlink()


def slow(helper):
    """The last file of a TAR.XZ with one block comes after everything else
    is decoded."""
    # Sixteen different bytes in random order decode slowly.
    chunk = noise("slow", 25_000_000).hex().encode()
    path = Path("Slow.tar.xz")
    with open(path, "wb") as out:
        one_block_xz(out, tar_pieces(chunk, 80))
    start = time.monotonic()
    identifier, view, _ = helper.open(path)
    opening = time.monotonic() - start
    attempts = []

    def late():
        while True:
            begun = time.monotonic()
            try:
                data = (view / "Late.txt").read_bytes()
            except OSError as error:
                attempts.append((error.strerror, time.monotonic() - begun))
                continue
            attempts.append((data, time.monotonic() - begun))
            return

    reader = threading.Thread(target=late)
    start = time.monotonic()
    reader.start()
    time.sleep(3)
    before = time.monotonic()
    assert (view / "Early.txt").read_bytes() == b"early"
    with open(view / "Front.bin", "rb") as source:
        assert source.read(1 << 20) == chunk[:1 << 20]
    others = time.monotonic() - before
    assert reader.is_alive() and others < 5, others
    reader.join()
    total = time.monotonic() - start
    event(f"Slow file: open {opening:.0f} s, attempts "
          + ", ".join(f"{result!r} after {took:.0f} s" for result, took in attempts)
          + f", other files meanwhile {others:.2f} s")
    # macOS waits a minute for one answer. A program sees none of that.
    assert len(attempts) == 1 and total > 65, attempts
    # Every new start would add a whole decode.
    assert total < 1.7 * opening + 10, total
    helper.request(close=identifier)

    # A reader that waits keeps its volume, but does not hold up a forced
    # eject.
    identifier, view, _ = helper.open(path)
    results = []

    def wait():
        try:
            results.append((view / "Late.txt").read_bytes())
        except OSError as error:
            results.append(error.strerror)

    reader = threading.Thread(target=wait)
    reader.start()
    time.sleep(3)
    start = time.monotonic()
    helper.send(close=identifier)
    reply = json.loads(helper.process.stdout.readline())
    assert "error" in reply and time.monotonic() - start < 5 and reader.is_alive(), reply
    start = time.monotonic()
    helper.request(close=identifier, force=True)
    took = time.monotonic() - start
    reader.join(10)
    assert not mounts() and took < 15 and not reader.is_alive(), (mounts(), took)
    event(f"Ejected in {took:.1f} s while a program waited: {results}")
    path.unlink()


def private_copies():
    folder = Path(subprocess.run(
        ["getconf", "DARWIN_USER_TEMP_DIR"], capture_output=True, text=True).stdout.strip())
    return [str(path) for path in folder.glob("arcforge-[0-9]*/*/*") if path.is_dir()]


def number_reused():
    """The number of an ejected disk goes to the next one."""
    subprocess.run(["hdiutil", "create", "-quiet", "-size", "10m", "-fs", "HFS+", "-volname", "Foreign",
                    "Foreign.dmg"], check=True)
    helper = Helper()
    first, one, _ = helper.open(Path("Stored.zip"))
    second, two, _ = helper.open(Path("Deflated.zip"))
    device = next(line for line in mounts() if str(one) in line).split()[0]
    subprocess.run(["diskutil", "eject", str(one)], check=True, stdout=subprocess.DEVNULL)
    subprocess.run(["hdiutil", "attach", "-quiet", "Foreign.dmg"], check=True)
    text = subprocess.run(["mount"], capture_output=True, text=True).stdout
    foreign = next(line for line in text.splitlines() if "/Volumes/Foreign" in line)
    same = re.match(device + r"(s\d+)? ", foreign) is not None
    with open("/Volumes/Foreign/Open.txt", "w") as held:
        helper.request(close=first)
        assert os.path.ismount("/Volumes/Foreign"), "A foreign disk was ejected"
        # The first close leaves the other volume alone.
        assert (two / "Read me.txt").read_bytes() == b"hello"
        helper.finish()
        held.write("still there")
    assert not mounts() and not images() and not bases(), (mounts(), images(), bases())
    subprocess.run(["diskutil", "eject", "/Volumes/Foreign"], check=True, stdout=subprocess.DEVNULL)
    event(f"A disk {'with the same number' if same else 'with another number'} stayed")


def busy_copy(helper):
    """An eject that is refused does not break the copy that is in its way."""
    files = {f"{n}.bin": noise(f"copy {n}", 24 << 20) for n in range(8)}
    path = Path("Copy.zip")
    write_zip(path, files, zipfile.ZIP_DEFLATED)
    identifier, view, _ = helper.open(path)
    copy = subprocess.Popen(["cp", "-R", str(view), "Copied"], stderr=subprocess.PIPE, text=True)
    refused = []
    while copy.poll() is None:
        time.sleep(0.05)
        helper.send(close=identifier)
        reply = json.loads(helper.process.stdout.readline())
        if "error" not in reply:
            break
        refused.append(reply["error"])
    assert copy.wait(60) == 0 and refused, (copy.stderr.read(), refused)
    for name, data in files.items():
        assert Path("Copied", name).read_bytes() == data, name
    # A copy is an ordinary folder.
    Path("Copied/0.bin").write_bytes(b"changed")
    if mounts():
        helper.request(close=identifier)
    event(f"A copy survived {len(refused)} refused ejects: {refused[0]}")

    # On quit there is no way back. The next file must not start another read.
    helper = Helper()
    identifier, view, _ = helper.open(path)
    subprocess.run(["rm", "-rf", "Copied"], check=True)
    copy = subprocess.Popen(["cp", "-R", str(view), "Copied"], stderr=subprocess.DEVNULL)
    time.sleep(0.5)
    start = time.monotonic()
    helper.finish()
    took = time.monotonic() - start
    copy.wait(60)
    left = private_copies()
    assert not mounts() and not images() and took < 15 and not left, (mounts(), took, left)
    event(f"Quit in {took:.1f} s during a copy, no private copies left")
    subprocess.run(["rm", "-rf", "Copied"], check=True)
    path.unlink()


def moved(helper):
    """The volume stays with its archive, as with the file of a disk image."""
    files = {"Large.bin": noise("moved", 20 << 20), "Small.txt": b"small", "Late.txt": b"late"}
    folder = Path("Later")
    for path, write in ((Path("Moved.zip"), None), (Path("Moved.tar.gz"), write_tar)):
        if write:
            write(path, files)
        else:
            write_zip(path, files, zipfile.ZIP_DEFLATED)
        identifier, view, _ = helper.open(path)
        with open(view / "Large.bin", "rb") as reader:
            half = reader.read(10 << 20)
            other = path.with_name("Another name")
            path.rename(other)
            path.write_bytes(b"another file")
            assert half + reader.read() == files["Large.bin"], path
        assert (view / "Small.txt").read_bytes() == b"small"
        folder.mkdir()
        other = other.rename(folder / path.name)
        assert (view / "Late.txt").read_bytes() == b"late"
        time.sleep(15)
        assert [row["id"] for row in helper.request(list=True)["folders"]] == [identifier]
        # A volume without its archive is of no use, but nobody loses a file
        # that is open.
        with open(view / "Small.txt", "rb"):
            other.unlink()
            time.sleep(15)
            assert [row["id"] for row in helper.request(list=True)["folders"]] == [identifier]
        start = time.monotonic()
        eventually("A volume survived its archive", lambda: not mounts() and not images(), 30)
        took = time.monotonic() - start
        assert helper.request(list=True)["folders"] == [] and not view.exists()
        path.unlink()
        folder.rmdir()
        event(f"{path.name}: read after two moves, ejected {took:.0f} s after its last reader")


def canceled(helper):
    """Cancel at any moment. macOS keeps an image whose tool was stopped."""
    path = Path("Cancel.zip")
    write_zip(path, {f"{n}/{n}.txt": b"x" * n for n in range(2000)}, zipfile.ZIP_DEFLATED)
    completed = stopped = 0
    slowest = 0
    for number in range(60):
        helper.send(open=str(path.resolve()))
        time.sleep(number * 0.01)
        begun = time.monotonic()
        helper.send(cancel=True)
        reply = json.loads(helper.process.stdout.readline())
        slowest = max(slowest, time.monotonic() - begun)
        if "error" in reply:
            stopped += 1
        else:
            completed += 1
            helper.request(close=reply["id"])
        assert not images() and not mounts(), (number, reply, images(), mounts())
    event(f"Canceled {stopped} of {completed + stopped} openings, {slowest:.1f} s at most, nothing left")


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
        # Another account of the Mac cannot read the device either.
        device = next(line for line in mounts() if str(view) in line).split()[0]
        for node in (device, device.replace("/dev/", "/dev/r")):
            assert os.stat(node).st_mode & 0o077 == 0, node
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

    damaged(helper)
    many(helper)
    moved(helper)
    canceled(helper)
    busy_copy(helper)
    number_reused()
    late(helper)
    if "--slow" in sys.argv:
        slow(helper)

    # A program holds a file, so the volume stays and goes on working.
    identifier, view, _ = helper.open(deflated)
    with open(view / "Read me.txt", "rb"):
        helper.send(close=identifier)
        reply = json.loads(helper.process.stdout.readline())
        assert "error" in reply, reply
        event(f"Busy: {reply['error']}")
        assert (view / "Docs/Case.txt").read_bytes() == b"upper"
        assert [row["id"] for row in helper.request(list=True)["folders"]] == [identifier]
    # The user ejects it in Finder, or another tool only unmounts it.
    for way in ("eject", "unmount"):
        subprocess.run(["diskutil", way, str(view)], check=True, stdout=subprocess.DEVNULL)
        assert helper.request(list=True)["folders"] == []
        assert not images() and not view.exists()
        identifier, view, _ = helper.open(deflated)
    helper.request(close=identifier)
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
    assert not private_copies(), private_copies()
    event(f"Quit in {time.monotonic() - start:.2f} s")

    # A killed helper leaves a volume, and the next one takes it away.
    helper = Helper()
    _, view, _ = helper.open(stored)
    helper.process.kill()
    helper.process.wait()
    assert len(mounts()) == 1
    helper = Helper()
    identifier, view, _ = helper.open(tape)
    assert len(mounts()) == len(images()) == len(bases()) == 1, (mounts(), images(), bases())
    helper.finish()
    eventually("A volume survived", lambda: not mounts() and not images() and not bases())
    eventually("Private copies of a killed helper", lambda: not private_copies())
    readers = subprocess.run(["pgrep", "-l", "diskimagesiod"], capture_output=True, text=True)
    event(f"Took over after a crash. Readers left: {readers.stdout.split()}")
    event("Clean exit")


if __name__ == "__main__":
    sys.exit(main())
