#!/usr/bin/env python3
"""Exercise afc mount as an ordinary Linux user on a disposable FUSE 3 host."""

import argparse
import concurrent.futures
import contextlib
import errno
import hashlib
import io
import json
import os
from pathlib import Path
import random
import select
import shutil
import signal
import stat
import struct
import subprocess
import sys
import tarfile
import tempfile
import time
import warnings
import zipfile


PAYLOAD = bytes(range(256)) * 2201 + b"last"
LOCKED = Path(__file__).resolve().parents[1] / "tests/fixtures/7zip-26.04-aes-content.hex"


def require(condition, message):
    if not condition:
        raise RuntimeError(message)


def zip_fixture(path):
    with zipfile.ZipFile(path, "w") as archive:
        archive.writestr("Guide café.txt", PAYLOAD)
        archive.writestr("docs/deflated.txt", PAYLOAD, zipfile.ZIP_DEFLATED)
        archive.writestr("empty/", b"")
        archive.writestr("aliases/Guide.txt", b"first")
        archive.writestr("aliases/Guide (1).txt", b"real suffix")
        with warnings.catch_warnings():
            warnings.filterwarnings("ignore", r"Duplicate name: 'aliases/Guide\.txt'", UserWarning)
            archive.writestr("aliases/Guide.txt", b"second", zipfile.ZIP_DEFLATED)
        for index in range(1200):
            archive.writestr(f"many/{index:04}.txt", str(index).encode())


def tar_fixture(path):
    mode = "w:gz" if path.suffix == ".gz" else "w"
    with tarfile.open(path, mode) as archive:
        member = tarfile.TarInfo("docs/guide.txt")
        member.size, member.mode = len(PAYLOAD), 0o755
        archive.addfile(member, io.BytesIO(PAYLOAD))
        for name, kind, target in [
            ("copy", tarfile.LNKTYPE, "docs/guide.txt"),
            ("shortcut", tarfile.SYMTYPE, "docs/guide.txt"),
            ("unavailable", tarfile.SYMTYPE, "../outside"),
        ]:
            link = tarfile.TarInfo(name)
            link.type, link.linkname = kind, target
            archive.addfile(link)


class Repeated:
    """A block of data repeated for as long as someone reads it."""

    def __init__(self, block):
        self.block, self.at = block, 0

    def read(self, size):
        parts = []
        while size:
            start = self.at % len(self.block)
            parts.append(self.block[start:start + size])
            self.at += len(parts[-1])
            size -= len(parts[-1])
        return b"".join(parts)


def digest(path):
    return hashlib.sha256(path.read_bytes()).digest()


def denied(operation, errors):
    try:
        operation()
    except OSError as error:
        if error.errno in errors:
            return
        raise
    raise RuntimeError("an operation that should have failed succeeded")


def require_exit(child, expected, timeout=15):
    rest, diagnostics = child.communicate(timeout=timeout)
    require(not rest, f"extra output after the ready line: {rest!r}")
    require(child.returncode in expected, f"exit {child.returncode}: {diagnostics!r}")
    return diagnostics


def mount_environment(root):
    return dict(os.environ, XDG_RUNTIME_DIR=str(root / "runtime"), TMPDIR=str(root / "private"),
                ARCFORGE_PORTABLE_HOME=str(root / "settings"))


@contextlib.contextmanager
def mounted(cli, root, source, *, idle=30, omitted=0, plain=False, ready_timeout=30,
            password=None):
    runtime, temp = root / "runtime", root / "private"
    args = [cli, "mount", source, "--idle-seconds", str(idle)]
    if not plain:
        args.append("--json")
    if password is not None:
        args += ["--include-protected", "--password-stdin"]
    child = subprocess.Popen(args, env=mount_environment(root),
                             stdin=subprocess.PIPE if password is not None else subprocess.DEVNULL,
                             stdout=subprocess.PIPE, stderr=subprocess.PIPE,
                             start_new_session=True)
    point = None
    try:
        if password is not None:
            with child.stdin:
                child.stdin.write(password + b"\n")
            child.stdin = None  # communicate() must not try to flush the closed pipe.
        require(select.select([child.stdout], [], [], ready_timeout)[0], "no mount reply")
        line = child.stdout.readline()
        if not line:
            _, err = child.communicate(timeout=5)
            raise RuntimeError(f"mount of {source.name} failed: {err!r}")
        if plain:
            point = Path(os.fsdecode(line.removesuffix(b"\n")))
        else:
            if password is not None:
                require(password not in line, "password in readiness record")
            report = json.loads(line)
            require(report["kind"] == "mount" and report["schema_version"] == 2, report)
            data = report["data"]
            require(data["read_only"] is True and data["omitted"] == omitted, data)
            point = Path(data["path"])
        require(point.parent == runtime / "arcforge" and point.name.startswith("archive-"), point)
        require(point.is_mount(), "reported a folder before mounting")
        require(stat.S_IMODE(point.parent.stat().st_mode) == 0o700, "shared directory")
        flags = os.statvfs(point).f_flag
        for flag in [os.ST_RDONLY, os.ST_NODEV, os.ST_NOSUID, os.ST_NOEXEC]:
            require(flags & flag, f"mount flag {flag} missing from {flags}")
        yield point, child
    finally:
        if child.poll() is None:
            child.terminate()
            try:
                child.wait(timeout=10)
            except subprocess.TimeoutExpired:
                child.kill()
                child.wait(timeout=5)
        child.stdout.close()
        child.stderr.close()
    require(not os.path.lexists(point), "mount directory left after unmount")
    require(not any(f.is_file() for f in temp.rglob("*")), "private copy left after exit")


def check_zip(cli, root, path):
    before = digest(path)
    with mounted(cli, root, path, plain=True) as (point, child):
        require(sorted(p.name for p in point.iterdir()) ==
                ["Guide café.txt", "aliases", "docs", "empty", "many"], "root listing")
        aliases = {p.name: p.read_bytes() for p in (point / "aliases").iterdir()}
        require(aliases == {"Guide.txt": b"first", "Guide (1).txt": b"real suffix",
                            "Guide (2).txt": b"second"}, "duplicate name hid a real member")
        require(not list((point / "empty").iterdir()), "empty folder")
        names = {p.name for p in (point / "many").iterdir()}
        require(names == {f"{i:04}.txt" for i in range(1200)}, "directory resume")
        files = [point / "Guide café.txt", point / "docs/deflated.txt"]

        def read(index):
            path = files[index % 2]
            with path.open("rb", buffering=0) as opened:
                for offset in [len(PAYLOAD) - 5, 0, 131069, 317, len(PAYLOAD)]:
                    actual = os.pread(opened.fileno(), 276001, offset)
                    require(actual == PAYLOAD[offset:offset+276001], f"read at {offset}")
            require(path.read_bytes() == PAYLOAD, "complete file")

        with concurrent.futures.ThreadPoolExecutor(max_workers=6) as pool:
            list(pool.map(read, range(16)))
        for operation in [lambda: files[0].write_bytes(b"change"),
                          lambda: files[1].unlink(),
                          lambda: (point / "new").mkdir()]:
            denied(operation, {errno.EACCES, errno.EROFS})
        # A copy is an ordinary folder.
        copied = root / "copied"
        subprocess.run(["cp", "-R", point / "docs", copied], check=True, timeout=60)
        (copied / "deflated.txt").write_bytes(b"change")
        subprocess.run(["rm", "-r", copied], check=True, stdin=subprocess.DEVNULL, timeout=60)
        child.send_signal(signal.SIGINT)
        require_exit(child, {-signal.SIGINT, 130})
    require(digest(path) == before, "source changed")
    print("ZIP: 1,200 children, Unicode, parallel range reads, writes refused, SIGINT", flush=True)


def check_management(cli, root, source):
    """List two independent mounts of one archive and unmount one by path."""
    before = digest(source)

    def manage(*args, refuse=False):
        result = subprocess.run(
            [cli, "mount", "--json", *args], env=mount_environment(root),
            stdin=subprocess.DEVNULL, capture_output=True, timeout=15)
        if refuse:
            require(result.returncode > 0, f"expected refusal: {result!r}")
            return
        require(result.returncode == 0, result.stderr)
        reply = json.loads(result.stdout)
        require(reply["kind"] == "mount" and reply["schema_version"] == 2, reply)
        return reply["data"]

    def listed(*points):
        actual = manage("--list")["folders"]
        expected = [{"path": str(p), "archive": source.name, "read_only": True}
                    for p in points]
        if sorted(actual, key=lambda x: x["path"]) != sorted(expected, key=lambda x: x["path"]):
            table = Path("/proc/self/mountinfo").read_text(errors="replace").splitlines()
            mounts = [row for row in table if any(p.name in row for p in points)]
            raise AssertionError(f"listed {actual}, expected {expected}, test mounts {mounts}")

    listed()
    with mounted(cli, root, source) as (first, proc):
        with mounted(cli, root, source) as (other, second):
            require(first != other, "two mounts share a folder")
            listed(first, other)
            manage("--unmount", root, refuse=True)
            with (first / "Guide café.txt").open("rb", buffering=0) as held:
                require(held.read(7) == PAYLOAD[:7], "busy file")
                manage("--unmount", first, refuse=True)
                listed(first, other)
                require(held.read() == PAYLOAD[7:], "busy reader was interrupted")
            require(manage("--unmount", first) == {"unmounted": str(first)}, "first unmount")
            require_exit(proc, {0})
            listed(other)
            manage("--unmount", first, refuse=True)
            require((other / "docs/deflated.txt").read_bytes() == PAYLOAD, "other reader")
            manage("--unmount", other)
            require_exit(second, {0})
    listed()
    require(not list((root / "runtime/arcforge").iterdir()), "mount label left after exit")
    require(digest(source) == before, "mount management changed the archive")
    print("List and unmount: two mounts, busy reader, stale and unrelated paths", flush=True)


def check_tar(cli, root, path):
    before = digest(path)
    with mounted(cli, root, path, omitted=1) as (point, child):
        require(not os.path.lexists(point / "unavailable"), "outside link")
        require(os.readlink(point / "shortcut") == "docs/guide.txt", "link target")
        for name in ["docs/guide.txt", "copy", "shortcut"]:
            target = point / name
            require(not (target.stat().st_mode & 0o111), "unexpected executable bits")
            require(target.read_bytes() == PAYLOAD, name)
        subprocess.run(["fusermount3", "-u", point], check=True, timeout=10)
        require_exit(child, {0})
    require(digest(path) == before, "source changed")
    print(f"{path.name}: internal links, omitted link, external unmount", flush=True)


@contextlib.contextmanager
def viewer_across_detach(path, child):
    # This descriptor deliberately outlives the daemon. If it is the first
    # file closed on this volume, Linux can issue FUSE_FLUSH at close(2).
    # No server remains to answer. A disconnect is only expected here.
    opened = path.open("rb", buffering=0)
    try:
        yield opened
        require(child.poll() is not None, "viewer did not outlive afc")
        denied(lambda: os.pread(opened.fileno(), 1, 0), {errno.ENOTCONN, errno.EIO})
    finally:
        try:
            opened.close()
        except OSError as error:
            if error.errno != errno.ENOTCONN or child.poll() is None:
                raise
            print("Viewer close after afc exited: ENOTCONN", flush=True)


def check_rename(cli, root, source):
    before = digest(source)
    renamed = root / "Renamed guide.zip"
    with mounted(cli, root, source, omitted=0) as (point, child):
        direct = point / "Guide café.txt"
        decoded = point / "docs/deflated.txt"
        with direct.open("rb", buffering=0) as first, decoded.open("rb", buffering=0) as other:
            directory = os.open(point / "docs", os.O_DIRECTORY | os.O_RDONLY)
            try:
                require(first.read(7) == other.read(7) == PAYLOAD[:7], "pre-move reads")
                source.rename(renamed)
                require(first.read(512) == other.read(512) == PAYLOAD[7:519], "held handles")
                require(os.listdir(directory) == ["deflated.txt"], "held directory")
                listing = subprocess.check_output([cli, "mount", "--json", "--list"],
                                                  env=mount_environment(root), timeout=15)
                labels = {row["path"]: row["archive"] for row in json.loads(listing)["data"]["folders"]}
                require(labels.get(str(point)) == renamed.name, "stale mount name after move")
                require(direct.read_bytes() == decoded.read_bytes() == PAYLOAD, "new handles")
                busy = subprocess.run([cli, "mount", "--json", "--unmount", point],
                                      env=mount_environment(root), capture_output=True, timeout=15)
                require(busy.returncode > 0 and point.is_mount(), "busy after a move")
                renamed.rename(source)
                require(first.read() == other.read() == PAYLOAD[519:], "return to old name")
            finally:
                os.close(directory)
        subprocess.run(["fusermount3", "-u", point], check=True, timeout=15)
        require_exit(child, {0})
    require(digest(source) == before, "rename changed the archive")
    print("Renamed ZIP: held directory, stored and compressed handles, fresh lookup, busy unmount",
          flush=True)

    for event in ("removed", "modified", "old name reused"):
        current = root / f"{event}.zip"
        shutil.copyfile(source, current)
        with mounted(cli, root, current) as (point, child):
            with viewer_across_detach(point / "docs/deflated.txt", child) as held:
                require(held.read(7) == PAYLOAD[:7], "cached before change")
                if event == "removed":
                    current.unlink()
                elif event == "modified":
                    stamp = current.stat()
                    with current.open("r+b") as output:
                        output.seek(1024)
                        output.write(b"altered")
                    os.utime(current, ns=(stamp.st_atime_ns, stamp.st_mtime_ns))
                else:
                    current.rename(renamed)
                    require(held.read(7) == PAYLOAD[7:14], "reopened source")
                    shutil.copyfile(renamed, current)
                data = json.loads(require_exit(child, {4}))["data"]
                require(data["error"]["kind"] == "source_changed", (event, data))
    print("Deletion, in-place write with restored time and reuse of the initial name detach",
          flush=True)


def check_lifetime(cli, root, source):
    before = digest(source)
    with mounted(cli, root, source, idle=2) as (point, child):
        with (point / "docs/deflated.txt").open("rb") as held:
            time.sleep(3)
            require(child.poll() is None and point.is_mount(), "idle while open")
            require(held.read() == PAYLOAD, "held reader")
        require_exit(child, {0}, timeout=10)
    print("Idle timeout waits for open readers", flush=True)
    with mounted(cli, root, source) as (point, child):
        with (point / "Guide café.txt").open("rb", buffering=0) as held:
            require(held.read(7) == PAYLOAD[:7], "first source")
            replacement = root / "replacement.zip"
            shutil.copyfile(source, replacement)
            os.replace(replacement, source)
            denied(lambda: held.read(7), {errno.ESTALE})
        error = require_exit(child, set(range(1, 128)))
        require(b"source_changed" in error, error)
    require(digest(source) == before, "replacement bytes")
    print("Same-byte replacement: stale handle and automatic unmount", flush=True)

    for event in ["replace", "interrupt"]:
        with mounted(cli, root, source) as (point, child):
            with viewer_across_detach(point / "docs/deflated.txt", child) as viewer:
                require(viewer.read(40) == PAYLOAD[:40], "viewer read")
                if event == "replace":
                    shutil.copyfile(source, replacement)
                    os.replace(replacement, source)
                    data = json.loads(require_exit(child, {4}))["data"]
                    require(data["error"]["kind"] == "source_changed", data)
                    require(data["exit_code"] == 4, data)
                else:
                    child.send_signal(signal.SIGINT)
                    data = json.loads(require_exit(child, {-signal.SIGINT, 130}))["data"]
                    require(data["error"]["kind"] == "cancelled", data)
                    require(data["exit_code"] == 130, data)
    print("Busy reader: source change and SIGINT keep their original diagnostics", flush=True)

    with mounted(cli, root, source) as (point, child):
        with viewer_across_detach(point / "Guide café.txt", child):
            child.send_signal(signal.SIGINT)
            time.sleep(0.02)
            if child.poll() is None:
                child.send_signal(signal.SIGINT)
            require_exit(child, {-signal.SIGINT, 130})
    print("Repeated SIGINT: folder detached and mount point removed", flush=True)


def check_abandoned_reader(cli, root, source):
    """The kernel must release both handles when a reader dies without closing them."""
    reader = """
import os
from pathlib import Path
import signal
import sys
point = Path(sys.argv[1])
folder = os.scandir(point / "many")
next(folder)
member = (point / "docs/deflated.txt").open("rb", buffering=0)
print(member.read(4).hex(), flush=True)
signal.pause()
"""
    before = digest(source)
    with mounted(cli, root, source, idle=2) as (point, child):
        with subprocess.Popen([sys.executable, "-IBc", reader, point],
                              stdin=subprocess.DEVNULL, stdout=subprocess.PIPE) as held:
            try:
                require(select.select([held.stdout], [], [], 10)[0], "reader did not start")
                require(held.stdout.readline().strip() == PAYLOAD[:4].hex().encode(), "partial read")
                time.sleep(3)
                require(child.poll() is None and point.is_mount(), "live reader lost its mount")
            finally:
                if held.poll() is None:
                    held.kill()
                held.wait(timeout=5)
            require(held.returncode == -signal.SIGKILL, "reader exited before the test")
        require_exit(child, {0}, timeout=10)
    require(digest(source) == before, "abandoned reader changed the source")
    print("Reader exited without closing a file or directory, idle unmount completed", flush=True)


def check_long_read(cli, root):
    """A late file of a compressed stream must not hold up the other files."""
    source = root / "Expedition.tar.gz"
    late = b"Written after the recording.\n"
    block = random.Random(944).randbytes(1 << 19).hex().encode()
    with tarfile.open(source, "w:gz", compresslevel=1) as archive:
        for name, size, data in [("Contents.txt", 9, io.BytesIO(b"One page\n")),
                                 ("Recording.wav", 384 << 20, Repeated(block)),
                                 ("Field notes.txt", len(late), io.BytesIO(late))]:
            member = tarfile.TarInfo(name)
            member.size = size
            archive.addfile(member, data)
    before = digest(source)
    with mounted(cli, root, source) as (point, _):
        def reader():
            return subprocess.Popen(["cat", "Field notes.txt"], cwd=point,
                                    stdin=subprocess.DEVNULL, stdout=subprocess.PIPE)

        started = time.monotonic()
        gone, kept = reader(), reader()
        try:
            time.sleep(0.3)
            require((point / "Contents.txt").read_bytes() == b"One page\n", "early file")
            early = time.monotonic() - started - 0.3
            gone.kill()
            gone.wait(timeout=5)
            # The remaining reader must survive a move of the archive too.
            source.rename(root / "Renamed.tar.gz")
            require(len(os.listdir(point)) == 3, "listing after a move")
            data, _ = kept.communicate(timeout=600)
            require(kept.returncode == 0 and data == late, "late file")
        finally:
            for child in [gone, kept]:
                if child.poll() is None:
                    child.kill()
                child.wait(timeout=30)
                child.stdout.close()
        total = time.monotonic() - started
    require(early < total / 4, f"the early file took {early:.1f} s of {total:.1f} s")
    require(digest(root / "Renamed.tar.gz") == before, "a long read changed the archive")
    print(f"Long read: another file in {early:.2f} s, late file in {total:.1f} s "
          "after a move and one interrupted reader", flush=True)


def check_streams(cli, root):
    """A large file read in order needs no copy. A jump makes one."""
    disk = Path("/var/tmp") / f"arcforge-{os.getuid()}"
    source = root / "Large.zip"
    noise = random.Random(949).randbytes(1 << 19).hex().encode()
    files = {
        "Over.bin": [bytes(1 << 20)] * 1100 + [b"end"],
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
    require(raw.count(crc) == 2, "the checksum is not unique")
    source.write_bytes(raw.replace(crc, bytes([crc[0] ^ 1]) + crc[1:]))

    def copied():
        sizes = [p.stat().st_blocks * 512 for p in disk.rglob("*") if p.is_file()]
        return sum(sizes) - before

    env = mount_environment(root)
    del env["TMPDIR"]
    before = 0
    before = copied()
    child = subprocess.Popen([cli, "mount", "--json", source], env=env, text=True,
                             stdin=subprocess.DEVNULL, stdout=subprocess.PIPE)
    try:
        point = Path(json.loads(child.stdout.readline())["data"]["path"])
        hashed, most = hashlib.sha256(), 0
        with (point / "Over.bin").open("rb", buffering=0) as file:
            while part := file.read(16 << 20):
                hashed.update(part)
                most = max(most, copied())
        require(hashed.digest() == expected["Over.bin"], "contents of a streamed file")
        require(most < 1 << 20, f"a stream left {most} bytes on the disk")
        output = root / "Damaged copy.bin"
        copy = subprocess.run(["cp", point / "Damaged.bin", output], capture_output=True)
        require(copy.returncode != 0, "cp accepted a file with a bad checksum")
        output.unlink(missing_ok=True)
        with (point / "Over.bin").open("rb", buffering=0) as file:
            require(file.read(4096) == bytes(4096), "the start of a file")
            file.seek(-3, os.SEEK_END)
            require(file.read(4096) == b"end", "the end of a file")
            require(copied() > 1 << 30, "a jump left no copy")
        child.terminate()
        child.wait(timeout=15)
        require(copied() <= 0, "private copy left after a jump")
    finally:
        if child.poll() is None:
            child.terminate()
            child.wait(timeout=15)
        child.stdout.close()
        source.unlink()
    print("Large files: streamed, checked at the end, copied after a jump", flush=True)


def check_paused_reader(cli, root):
    """A program that pauses in a large file holds up no other one."""
    source = root / "Paused.zip"
    large = {name: random.Random(name).randbytes(1 << 19).hex().encode() * 24 for name in "abc"}
    inner = io.BytesIO()
    with zipfile.ZipFile(inner, "w", zipfile.ZIP_DEFLATED, compresslevel=1) as archive:
        # The same place in the inner archive as "a" has in the outer one.
        archive.writestr("a", large["b"])
    small = {f"{n}.txt": bytes([65 + n]) * 100_000 for n in range(6)}
    with zipfile.ZipFile(source, "w", zipfile.ZIP_DEFLATED, compresslevel=1) as archive:
        for name, data in [("a", large["a"]), ("c", large["c"]), *small.items(),
                           ("Inner.zip", inner.getvalue())]:
            archive.writestr(name, data)
    with mounted(cli, root, source) as (point, _):
        for name, data in small.items():
            require((point / name).read_bytes() == data, name)
        with (point / "a").open("rb", buffering=0) as paused:
            start = paused.read(8 << 20)
            require(start == large["a"][:len(start)] and start, "the start of a file")
            time.sleep(1.5)
            others = ["Inner.zip!/a", "c", *small]
            started = time.monotonic()
            children = [subprocess.Popen(["sha256sum", point / name], stdout=subprocess.PIPE)
                        for name in others]
            found = [child.communicate(timeout=60)[0].split()[0].decode() for child in children]
            took = time.monotonic() - started
            expected = [large["b"], large["c"], *small.values()]
            require(found == [hashlib.sha256(data).hexdigest() for data in expected],
                    "files beside a paused program")
            rest = b"".join(iter(lambda: paused.read(1 << 20), b""))
            require(start + rest == large["a"], "a file after a pause")
    source.unlink()
    print(f"Paused reader: eight other files in {took:.1f} s, also from a nested archive",
          flush=True)


def check_copies_on_disk(cli, root):
    """Without TMPDIR, unpacked copies must not go to a /tmp in memory."""
    disk = Path("/var/tmp") / f"arcforge-{os.getuid()}"
    source = root / "Atlas.zip"
    page = b"Coast and rivers\n" * 200_000
    with zipfile.ZipFile(source, "w", zipfile.ZIP_DEFLATED) as archive:
        archive.writestr("Map.txt", page)

    def copies(folder):
        return {p for p in folder.rglob("*") if p.is_file() and p.stat().st_size == len(page)}

    usual = Path(tempfile.gettempdir()) / f"arcforge-{os.getuid()}"
    before = copies(disk), copies(usual)
    env = mount_environment(root)
    del env["TMPDIR"]

    def start():
        child = subprocess.Popen([cli, "mount", "--json", source], env=env, text=True,
                                 stdin=subprocess.DEVNULL, stdout=subprocess.PIPE)
        point = Path(json.loads(child.stdout.readline())["data"]["path"])
        require((point / "Map.txt").read_bytes() == page, "file from a copy on the disk")
        return child, point

    children = []
    try:
        child, point = start()
        children.append(child)
        ours = copies(disk) - before[0]
        require(len(ours) == 1 and copies(usual) == before[1], f"copies: {ours}")
        require(stat.S_IMODE(disk.stat().st_mode) == 0o700, "the folder on the disk is shared")
        child.kill()
        child.wait(timeout=10)
        subprocess.run(["fusermount3", "-u", point], timeout=15, capture_output=True)
        require(copies(disk) - before[0] == ours, "a killed mount cannot clean up")
        child, point = start()
        children.append(child)
        end = time.monotonic() + 10
        while copies(disk) & ours and time.monotonic() < end:
            time.sleep(0.05)
        require(not copies(disk) & ours, "the next mount left an abandoned copy")
        child.terminate()
        child.wait(timeout=15)
        require(copies(disk) == before[0], "private copy left on the disk after exit")
    finally:
        for child in children:
            if child.poll() is None:
                child.terminate()
                child.wait(timeout=15)
            child.stdout.close()
    print("Copies on the disk: used, removed after exit and after a killed mount", flush=True)


def check_wide_folder(cli, root):
    """Repeat an entire directory walk on the mounted index in parallel."""
    source = root / "wide.zip"
    count = 100_000
    rng = random.Random(881)
    symbols = ("A", "a", "straße", "日本語", "Κρήτη", "café", "-name", "a b", "012")
    entries = [f"{i:05}-{rng.choice(symbols)}.txt" for i in range(count)]
    rng.shuffle(entries)
    expected = set(entries)
    with zipfile.ZipFile(source, "x") as archive:
        for name in entries:
            archive.writestr("wide/" + name, name.encode())
        archive.writestr("../outside.txt", b"omit")
        archive.writestr("/absolute.txt", b"omit")
    before = digest(source)
    started = time.monotonic()
    with mounted(cli, root, source, idle=120, omitted=2, ready_timeout=160) as (point, child):
        elapsed = time.monotonic() - started
        require(os.listdir(point) == ["wide"], "unexpected top-level name")
        folder = point / "wide"

        def walk():
            names = os.listdir(folder)
            require(len(names) == count and set(names) == expected, "incomplete directory walk")

        def read(name):
            require((folder / name).read_bytes() == name.encode(), "wrong data for " + name)

        with concurrent.futures.ThreadPoolExecutor(max_workers=6) as pool:
            walks = [pool.submit(walk) for _ in range(2)]
            list(pool.map(read, entries[:16] + entries[-16:] + rng.sample(entries, 96)))
            for task in walks:
                task.result()
        renamed = root / "wide renamed.zip"
        name = entries[count // 2]
        with (folder / name).open("rb", buffering=0) as held:
            require(held.read(1) == name.encode()[:1], "held before rename")
            start = time.monotonic()
            source.rename(renamed)
            require(held.read() == name.encode()[1:], "wide held handle after rename")
            read(name)
            moved = time.monotonic() - start
        walk()
        subprocess.run(["fusermount3", "-u", point], check=True, timeout=15)
        require_exit(child, {0})
    require(digest(renamed) == before, "wide archive changed")
    print(f"ZIP: {count:,} names, three full walks, ready after {elapsed:.3f} s, "
          f"rename plus held and fresh reads {moved:.3f} s", flush=True)


def check_nested(cli, root):
    """Only an explicit lookup may decode a member into a browsable tree."""
    def wrapped(data, name):
        buffer = io.BytesIO()
        with zipfile.ZipFile(buffer, "w", zipfile.ZIP_DEFLATED) as archive:
            archive.writestr(name, data)
        return buffer.getvalue()

    inner = wrapped(PAYLOAD, "Guides/Map.txt")
    source = root / "Children.zip"
    with zipfile.ZipFile(source, "x", zipfile.ZIP_DEFLATED) as archive:
        archive.writestr("Maps.zip", inner)
        for index in range(3):
            archive.writestr(f"Extra{index}.zip", inner)
        archive.writestr("Other.zip", inner)
        archive.writestr("Other.zip!", b"ordinary file")
        archive.writestr("Link.zip", inner)
        reserved = zipfile.ZipInfo("Link.zip!")
        reserved.create_system = 3
        reserved.external_attr = 0o120777 << 16
        archive.writestr(reserved, b"Link.zip")
        with warnings.catch_warnings():
            warnings.simplefilter("ignore", UserWarning)
            archive.writestr("Twin.zip", inner)
            archive.writestr("Twin.zip", inner)
        archive.writestr("Locked.7z", bytes.fromhex(LOCKED.read_text("ascii")))
        deep = inner
        for _ in range(4):
            deep = wrapped(deep, "Next.zip")
        archive.writestr("Deep.zip", deep)

    before = digest(source)
    with mounted(cli, root, source, omitted=1) as (point, child):
        names = sorted(p.name for p in point.iterdir())
        require("Maps.zip!" not in names and "Maps.zip" in names, names)
        require(not any(p.is_file() for p in (root / "private").rglob("*")),
                "readdir created a temporary file")
        require((point / "Other.zip!").read_bytes() == b"ordinary file", "shadowed member")
        require("Link.zip!" not in names and (point / "Link.zip").read_bytes() == inner,
                "omitted symlink hid the ordinary member")
        for ambiguous in ["Twin.zip!", "Twin (1).zip!", "Link.zip!"]:
            denied(lambda: (point / ambiguous).stat(), {errno.ENOENT, errno.ENOTSUP})
        nested = point / "Maps.zip!"
        sample = nested / "Guides" / "Map.txt"
        require(sample.read_bytes() == PAYLOAD, "wrong nested data")
        require(sorted(p.name for p in point.iterdir()) == names, "parent changed")
        require((point / "Maps.zip").read_bytes() == inner, "lost original member")
        require((nested / "..").samefile(point), "wrong containing folder")
        locked = point / "Locked.7z!"
        require((locked / "README.txt").is_file(), "encrypted name lost")
        denied(lambda: (locked / "README.txt").read_bytes(), {errno.EACCES})
        require((locked / "Blank.txt").read_bytes() == b"", "public sibling")
        deep = point / "Deep.zip!"
        for _ in range(3):
            deep = deep / "Next.zip!"
        require((deep / "Next.zip").read_bytes() == inner, "depth boundary lost the file")
        denied(lambda: (deep / "Next.zip!").stat(), {errno.EFBIG})
        # Maps and Locked plus four levels under Deep occupy six slots.
        for index in range(2):
            require((point / f"Extra{index}.zip!/Guides/Map.txt").read_bytes() == PAYLOAD,
                    "nested member missing before the limit")
        denied(lambda: (point / "Extra2.zip!").stat(), {errno.ENOSPC})
        require((point / "Extra2.zip").read_bytes() == inner, "lost member at capacity")
        require(sample.read_bytes() == PAYLOAD, "another child displaced the first")
        subprocess.run(["fusermount3", "-u", point], check=True, timeout=15)
        require_exit(child, {0})
    require(digest(source) == before, "nested access changed the parent")
    with mounted(cli, root, source, omitted=1) as (point, child):
        with viewer_across_detach(point / "Maps.zip!/Guides/Map.txt", child) as held:
            require(held.read(7) == PAYLOAD[:7], "nested file did not open")
            replacement = root / "replacement.zip"
            shutil.copyfile(source, replacement)
            replacement.replace(source)
            data = json.loads(require_exit(child, {4}))["data"]
            require(data["error"]["kind"] == "source_changed", data)
    require(digest(source) == before, "nested access changed the replacement")
    print("Nested ZIP: address, original, collision, duplicate, encryption, depth, capacity, close and replacement",
          flush=True)


def check_locked(cli, root):
    source = root / "locked.7z"
    source.write_bytes(bytes.fromhex(LOCKED.read_text("ascii")))
    with mounted(cli, root, source) as (point, child):
        require((point / "README.txt").is_file(), "missing encrypted file")
        denied(lambda: (point / "README.txt").read_bytes(), {errno.EACCES})
        require((point / "Blank.txt").read_bytes() == b"", "empty unencrypted file")
        child.terminate()
        require_exit(child, {-signal.SIGTERM, 143})
    print("7z: encrypted file listed, read denied, SIGTERM", flush=True)


def check_protected(cli, root):
    """Authorize a single reader session. Never send credentials in argv."""
    secret = os.urandom(18).hex().encode()
    name = "Hidden text.txt"
    entry = root / name
    body = b"Inside the mount only.\n" * 8000
    entry.write_bytes(body)
    env = mount_environment(root)

    def rejected(source, supplied, code, kind):
        args = [cli, "mount", "--json", source]
        if supplied:
            args += ["--include-protected", "--password-stdin"]
        result = subprocess.run(args, input=supplied, capture_output=True, timeout=30, env=env)
        require(result.returncode == code, f"expected {code}, got {result.returncode}")
        require(not result.stdout, "a refusal returned a mount record")
        require(json.loads(result.stderr)["data"]["error"]["kind"] == kind, kind)
        for part in (secret, supplied.strip(), name.encode()):
            if part:
                require(part not in result.stderr + result.stdout, "private data in a refusal")
        require(not any(p.is_mount() for p in (root / "runtime/arcforge").glob("archive-*")),
                "failed password left a mounted view")

    for suffix in ("zip", "7z"):
        source = root / ("protected." + suffix)
        args = [cli, "create", source, entry, "--format", suffix, "--password-stdin"]
        if suffix == "7z":
            args.append("--encrypt-names")
        subprocess.run(args, input=secret + b"\n", env=env, capture_output=True, timeout=45,
                       check=True)
        before = digest(source)

        def keep_private():
            if suffix == "7z":
                rejected(source, b"", 15, "password_required")
            else:
                with mounted(cli, root, source) as (point, _child):
                    require((point / name).is_file(), "public name missing")
                    for _ in range(3):
                        denied(lambda: (point / name).read_bytes(), {errno.EACCES})

        keep_private()
        rejected(source, b"declined-value\n", 14, "wrong_password")
        stale = subprocess.run(
            [cli, "mount", "--json", "--include-protected", "--password-stdin",
             "--workspace-view-stdin", source],
            env=env, input=secret + b'\n["old",null]', timeout=30, capture_output=True)
        require(stale.returncode == 4 and not stale.stdout, "stale view was not refused")
        require(json.loads(stale.stderr)["data"]["error"]["kind"] == "source_changed",
                "view mismatch was not reported")
        require(secret not in stale.stderr, "password in the mismatch diagnostic")
        with mounted(cli, root, source, password=secret) as (point, child):
            proc = Path("/proc") / str(child.pid)
            for path in ["cmdline", "environ", "mountinfo"]:
                require(secret not in (proc / path).read_bytes(), "credential visible to system tools")
            with (point / name).open("rb") as stream:
                stream.seek(len(body) - 33)
                require(stream.read() == body[-33:], "wrong tail of encrypted file")
                stream.seek(0)
                require(stream.read() == body, "wrong protected file")
            require(not any(p.is_file() for p in (root / "private").rglob("*")),
                    "protected bytes were spooled")
            listing = subprocess.run([cli, "mount", "--list", "--json"], env=env, check=True,
                                     timeout=15, capture_output=True)
            data = json.loads(listing.stdout)["data"]["folders"]
            require(len(data) == 1 and data[0]["path"] == str(point), "missing authorized mount")
            require(name.encode() not in listing.stdout and secret not in listing.stdout,
                    "session list disclosed protected data")
            subprocess.run([cli, "mount", "--unmount", point], env=env, timeout=15,
                           check=True, capture_output=True)
            require(secret not in require_exit(child, {0}), "password in output")
        keep_private()
        require(digest(source) == before, "mount changed a protected archive")
        print(f"{suffix}: default privacy, rejected password, retry, reads, unmount and relock",
              flush=True)
    source = root / "locked.7z"
    with mounted(cli, root, source, password="ArcForge-78-пароль".encode()) as (point, _child):
        require((point / "Blank.txt").read_bytes() == b"", "empty public file")
        require(digest(point / "Docs/Guide.txt").hex() ==
                "318477710948919817deead903b09eae1a7c20bcb99f2b8d9cd920dbb67c02e7",
                "the independent 7z fixture did not unlock")
    print("7z: protected and ordinary files in one authorized folder", flush=True)


def verify(cli, *, stress):
    require(os.geteuid() != 0, "run without sudo")
    require(Path("/dev/fuse").is_char_device(), "a FUSE device is required")
    require(shutil.which("fusermount3"), "install fuse3")
    root = Path(tempfile.mkdtemp(prefix="afc folder ")).resolve()
    try:
        (root / "runtime").mkdir(mode=0o700)
        (root / "private").mkdir(mode=0o700)
        source = root / "files.zip"
        zip_fixture(source)
        check_zip(cli, root, source)
        check_nested(cli, root)
        check_management(cli, root, source)
        for name in ["guide.tar", "guide.tar.gz"]:
            path = root / name
            tar_fixture(path)
            check_tar(cli, root, path)
        check_locked(cli, root)
        check_protected(cli, root)
        check_rename(cli, root, source)
        check_lifetime(cli, root, source)
        check_abandoned_reader(cli, root, source)
        check_long_read(cli, root)
        check_copies_on_disk(cli, root)
        check_streams(cli, root)
        check_paused_reader(cli, root)
        if stress:
            check_wide_folder(cli, root)
    finally:
        # Never recursively clean up through a mount, even on a failed test.
        if not any(path.is_mount() for path in (root / "runtime/arcforge").glob("archive-*")):
            shutil.rmtree(root)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--cli", type=Path, required=True)
    parser.add_argument("--stress", action="store_true", help="Also walk 100,000 names in parallel")
    args = parser.parse_args()
    verify(args.cli.resolve(strict=True), stress=args.stress)
