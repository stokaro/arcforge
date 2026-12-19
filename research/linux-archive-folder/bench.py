#!/usr/bin/env python3
"""Timings of the folder study (#881).

    dbus-run-session -- python3 -I bench.py FIXTURES RESULTS.jsonl

Run as an unprivileged user in the lab described in README.md, with the
output of make_fixtures.py and the 7z and RAR forms in FIXTURES. Every
reader is started fresh for each run; the archives are in the page cache
(they were just written or read). Each line of RESULTS is one run.

More arguments name the readers to run, for example "fuse-archive". The
environment can set BENCH_RUNS (runs per case), BENCH_SKIP and BENCH_ONCE
(comma-separated "reader:archive" pairs to leave out or to run once).
"""

import json
import os
import subprocess
import sys
import tempfile
import time
import urllib.parse
from pathlib import Path

RUNS = int(os.environ.get("BENCH_RUNS", "3"))
MOUNT_TIMEOUT = 600
STEP_TIMEOUT = 600
# "tool:archive" pairs to leave out, for a reader that already timed out.
SKIP = set(filter(None, os.environ.get("BENCH_SKIP", "").split(",")))
# "tool:archive" pairs to measure once, for a reader that takes minutes.
ONCE = set(filter(None, os.environ.get("BENCH_ONCE", "").split(",")))

LISTINGS = {
    # archive: (folder of 100 entries or of 100,000 entries)
    "tree.zip": "d0500",
    "tree.tar": "d0500",
    "tree.tar.gz": "d0500",
    "flat.zip": "d0000",
    "flat.tar": "d0000",
}
READS = ["payload.tar.gz", "payload.7z", "payload.rar", "payload.zip"]
MEMBER = "zz/last.txt"

FUSE = {
    "arcforge-probe": lambda a, m: ["arcforge-mount-probe", a, m],
    # notrim keeps a lone top folder, as the other readers do.
    "fuse-archive": lambda a, m: ["fuse-archive", "-f", "-q", "-o", "notrim", a, m],
    "fuse-archive lazycache": lambda a, m: [
        "fuse-archive", "-f", "-q", "-o", "notrim,lazycache", a, m
    ],
    "archivemount": lambda a, m: ["archivemount", "-f", "-o", "readonly", a, m],
    "ratarmount": lambda a, m: ["ratarmount", "-f", a, m],
}


def ms(seconds):
    return round(seconds * 1000)


def timed(argv, env=None, capture=False):
    start = time.monotonic()
    done = subprocess.run(
        argv,
        stdout=subprocess.PIPE if capture else subprocess.DEVNULL,
        stderr=subprocess.PIPE,
        timeout=STEP_TIMEOUT,
        env=env,
    )
    elapsed = time.monotonic() - start
    if done.returncode != 0:
        raise RuntimeError(f"{argv[0]} exited {done.returncode}: {done.stderr.decode(errors='replace')[-300:]}")
    return elapsed, done.stdout


def high_water_mib(pid):
    try:
        for line in Path(f"/proc/{pid}/status").read_text().splitlines():
            if line.startswith("VmHWM:"):
                return round(int(line.split()[1]) / 1024, 1)
    except OSError:
        pass
    return None


def held_bytes(pid, skip):
    """Bytes on disk of the regular files a process holds open, other than
    the archive: decoded copies, also unlinked ones."""
    total = 0
    try:
        fds = os.listdir(f"/proc/{pid}/fd")
    except OSError:
        return None
    for fd in fds:
        path = f"/proc/{pid}/fd/{fd}"
        try:
            target = os.readlink(path)
            info = os.stat(path)
        except OSError:
            continue
        if (
            not target.startswith("/")
            or target.startswith((skip, "/dev/"))
            or ".index.sqlite" in target
        ):
            continue
        if not os.path.isdir(path) and (info.st_mode & 0o170000) == 0o100000:
            total += info.st_blocks * 512
    return total


def descendants(pid):
    pids = [pid]
    try:
        children = Path(f"/proc/{pid}/task/{pid}/children").read_text().split()
    except OSError:
        children = []
    for child in children:
        pids.extend(descendants(int(child)))
    return pids


def mount(argv, mnt):
    start = time.monotonic()
    log = tempfile.TemporaryFile()
    proc = subprocess.Popen(argv, stdout=subprocess.DEVNULL, stderr=log)
    while not os.path.ismount(mnt):
        if proc.poll() is not None:
            log.seek(0)
            raise RuntimeError(f"exited {proc.returncode}: {log.read().decode(errors='replace')[-300:]}")
        if time.monotonic() - start > MOUNT_TIMEOUT:
            proc.kill()
            raise RuntimeError("mount timed out")
        time.sleep(0.002)
    return proc, time.monotonic() - start


def unmount(proc, mnt):
    subprocess.run(["fusermount3", "-u", mnt], check=False, stderr=subprocess.DEVNULL)
    try:
        proc.wait(timeout=60)
    except subprocess.TimeoutExpired:
        proc.kill()
        subprocess.run(["fusermount3", "-uz", mnt], check=False, stderr=subprocess.DEVNULL)


def read_file(path):
    start = time.monotonic()
    with open(path, "rb") as handle:
        data = handle.read()
    return time.monotonic() - start, data


def fuse_listing(tool, argv, archive, folder, mnt):
    proc, t_mount = mount(argv(str(archive), mnt), mnt)
    try:
        t_root, _ = timed(["ls", "-l", mnt])
        t_folder, _ = timed(["ls", "-l", f"{mnt}/{folder}"])
        t_again, _ = timed(["ls", "-l", f"{mnt}/{folder}"])
        count = len(os.listdir(f"{mnt}/{folder}"))
        rss = max(filter(None, (high_water_mib(p) for p in descendants(proc.pid))), default=None)
        return {
            "mount_ms": ms(t_mount),
            "root_ms": ms(t_root),
            "folder_ms": ms(t_folder),
            "folder_again_ms": ms(t_again),
            "first_listing_ms": ms(t_mount + t_root),
            "entries": count,
            "rss_mib": rss,
        }
    finally:
        unmount(proc, mnt)


def fuse_read(tool, argv, archive, expected, mnt):
    proc, t_mount = mount(argv(str(archive), mnt), mnt)
    try:
        t_read, data = read_file(f"{mnt}/{MEMBER}")
        if data != expected:
            raise RuntimeError("wrong bytes")
        held = sum(filter(None, (held_bytes(p, str(archive)) for p in descendants(proc.pid))))
        t_again, _ = read_file(f"{mnt}/{MEMBER}")
        rss = max(filter(None, (high_water_mib(p) for p in descendants(proc.pid))), default=None)
        return {
            "mount_ms": ms(t_mount),
            "read_ms": ms(t_read),
            "first_byte_total_ms": ms(t_mount + t_read),
            "read_again_ms": ms(t_again),
            "held_mib": round(held / 2**20, 1),
            "rss_mib": rss,
        }
    finally:
        unmount(proc, mnt)


def gvfs_uri(archive):
    # gio unescapes the host part once, and the backend once more.
    once = urllib.parse.quote(Path(archive).as_uri(), safe="")
    return "archive://" + urllib.parse.quote(once, safe="")


def gvfs_pid():
    found = subprocess.run(["pgrep", "-n", "gvfsd-archive"], capture_output=True, text=True)
    return int(found.stdout) if found.stdout.strip() else None


def unmount_gvfs(uri):
    try:
        subprocess.run(["gio", "mount", "-u", uri], check=False, stderr=subprocess.DEVNULL, timeout=60)
    except subprocess.TimeoutExpired:
        pass
    # A mount that never finished leaves its backend busy.
    subprocess.run(["pkill", "-x", "gvfsd-archive"], check=False)


def gvfs_listing(archive, folder):
    uri = gvfs_uri(archive)
    t_mount, _ = timed(["gio", "mount", uri])
    try:
        t_root, _ = timed(["gio", "list", "-a", "standard::size", f"{uri}/"])
        t_folder, out = timed(["gio", "list", "-a", "standard::size", f"{uri}/{folder}/"], capture=True)
        t_again, _ = timed(["gio", "list", "-a", "standard::size", f"{uri}/{folder}/"])
        pid = gvfs_pid()
        return {
            "mount_ms": ms(t_mount),
            "root_ms": ms(t_root),
            "folder_ms": ms(t_folder),
            "folder_again_ms": ms(t_again),
            "first_listing_ms": ms(t_mount + t_root),
            "entries": len(out.splitlines()),
            "rss_mib": high_water_mib(pid) if pid else None,
        }
    finally:
        unmount_gvfs(uri)


def gvfs_read(archive, expected):
    uri = gvfs_uri(archive)
    t_mount, _ = timed(["gio", "mount", uri])
    try:
        t_read, out = timed(["gio", "cat", f"{uri}/{MEMBER}"], capture=True)
        if out != expected:
            raise RuntimeError("wrong bytes")
        t_again, _ = timed(["gio", "cat", f"{uri}/{MEMBER}"], capture=True)
        pid = gvfs_pid()
        return {
            "mount_ms": ms(t_mount),
            "read_ms": ms(t_read),
            "first_byte_total_ms": ms(t_mount + t_read),
            "read_again_ms": ms(t_again),
            "rss_mib": high_water_mib(pid) if pid else None,
        }
    finally:
        unmount_gvfs(uri)


KIO_SCHEME = {".zip": "zip", ".tar": "tar", ".gz": "tar", ".7z": "sevenz"}


def kio_url(archive, inner=""):
    scheme = KIO_SCHEME.get(Path(archive).suffix)
    if scheme is None:
        raise RuntimeError("no KIO archive worker reads this format")
    return f"{scheme}:{archive}/{inner}"


def kio_env():
    env = dict(os.environ)
    env["QT_QPA_PLATFORM"] = "offscreen"
    return env


def kio_listing(archive, folder):
    # Each kioclient starts its own worker, which opens the archive again.
    t_root, _ = timed(["kioclient", "ls", kio_url(archive)], env=kio_env())
    t_folder, out = timed(["kioclient", "ls", kio_url(archive, folder)], env=kio_env(), capture=True)
    return {
        "root_ms": ms(t_root),
        "folder_ms": ms(t_folder),
        "first_listing_ms": ms(t_root),
        "entries": len([line for line in out.splitlines() if line not in (b".", b"..")]),
    }


def kio_read(archive, expected):
    t_read, out = timed(["kioclient", "cat", kio_url(archive, MEMBER)], env=kio_env(), capture=True)
    if out != expected:
        raise RuntimeError("wrong bytes")
    return {"read_ms": ms(t_read), "first_byte_total_ms": ms(t_read)}


def afc_read(archive, expected):
    with tempfile.TemporaryDirectory() as scratch:
        out = Path(scratch) / "out"
        t_read, _ = timed(["afc", "extract", str(archive), "-o", str(out), "--include", MEMBER])
        if (out / MEMBER).read_bytes() != expected:
            raise RuntimeError("wrong bytes")
    return {"read_ms": ms(t_read), "first_byte_total_ms": ms(t_read)}


def afc_listing(archive, folder):
    t_list, _ = timed(["afc", "list", str(archive)])
    return {"first_listing_ms": ms(t_list)}


def drop_indexes(fixtures):
    for index in list(fixtures.glob("*.index.sqlite")) + list(Path.home().glob(".cache/ratarmount/*")):
        index.unlink()


def main():
    fixtures = Path(sys.argv[1]).resolve()
    results = open(sys.argv[2], "a")
    expected = (fixtures / "trees" / "payload" / MEMBER).read_bytes()
    mnt = tempfile.mkdtemp(prefix="mnt.", dir=os.environ.get("XDG_RUNTIME_DIR", "/tmp"))
    only = set(sys.argv[3:])

    def record(kind, tool, archive, run, call):
        if f"{tool}:{archive}" in SKIP or (run > 0 and f"{tool}:{archive}" in ONCE):
            return
        row = {"kind": kind, "tool": tool, "archive": archive, "run": run}
        try:
            row.update(call())
        except Exception as error:  # noqa: BLE001 - every failure is a result
            row["error"] = str(error)[:300]
        print(json.dumps(row), flush=True)
        results.write(json.dumps(row) + "\n")
        results.flush()

    for tool, argv in FUSE.items():
        if only and tool not in only:
            continue
        if tool == "ratarmount":
            drop_indexes(fixtures)
        for archive, folder in LISTINGS.items():
            for run in range(RUNS):
                record("list", tool, archive, run,
                       lambda: fuse_listing(tool, argv, fixtures / archive, folder, mnt))
        for archive in READS:
            for run in range(RUNS):
                record("read", tool, archive, run,
                       lambda: fuse_read(tool, argv, fixtures / archive, expected, mnt))
        if tool == "ratarmount":
            sizes = {p.name: p.stat().st_size for p in fixtures.glob("*.index.sqlite")}
            print(json.dumps({"kind": "index", "tool": tool, "sizes": sizes}), flush=True)
            results.write(json.dumps({"kind": "index", "tool": tool, "sizes": sizes}) + "\n")
            drop_indexes(fixtures)
    for tool, listing, reading in (
        ("gvfsd-archive", gvfs_listing, gvfs_read),
        ("kio archive worker", kio_listing, kio_read),
        ("afc", afc_listing, afc_read),
    ):
        if only and tool not in only:
            continue
        for archive, folder in LISTINGS.items():
            for run in range(RUNS):
                record("list", tool, archive, run, lambda: listing(fixtures / archive, folder))
        for archive in READS:
            for run in range(RUNS):
                record("read", tool, archive, run, lambda: reading(fixtures / archive, expected))
    os.rmdir(mnt)


if __name__ == "__main__":
    main()
