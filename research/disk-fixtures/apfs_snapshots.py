"""Generate APFS images with snapshots and record what macOS reads from them.

Run in a disposable macOS VM as an administrator who may use sudo without a
password, such as the images of scripts/macos_test_vm.py:

    python3 scripts/macos_test_vm.py run 27 --put research/disk-fixtures \\
      --get out:. -- 'cd disk-fixtures && python3 -B apfs_snapshots.py ../out'

Only programs with an Apple entitlement can create a snapshot. Time Machine is
one: `tmutil localsnapshot` includes a disk image once its volume is no longer
excluded from backups and Finder shows it, which `nobrowse` prevents. It also
makes a snapshot of the VM's own disk, so do not run this on a Mac that you
use.

macOS mounts every snapshot with `mount_apfs -s`, and the record holds the
files it reads there. ArcForge exports a snapshot as an image whose only
volume is marked to go back to that snapshot. This script makes the same image
on its own, checks it with fsck_apfs, mounts it read-only and for writing, and
records its SHA-256 only if macOS reads the files of the snapshot both times.
"""

import argparse
import gzip
import hashlib
import json
import os
from pathlib import Path
import plistlib
import subprocess
import tempfile
import time

from apple import STAMP, run, walk

BLOCK = 4096
PATTERN = bytes((i * 7) & 0xFF for i in range(64 * 1024))


def quiet(*args):
    return subprocess.run(args, check=True, capture_output=True, text=True).stdout


def attach(image, *options):
    """Attach `image` without mounting it; the volumes' devices by name."""
    result = subprocess.run(["hdiutil", "attach", "-plist", "-nobrowse", "-noautoopen", "-owners",
                             "on", "-nomount", *options, image], check=True, capture_output=True)
    entities = plistlib.loads(result.stdout)["system-entities"]
    disk = min((e["dev-entry"] for e in entities), key=len)
    container = next(e["dev-entry"] for e in entities
                     if e.get("content-hint") == "EF57347C-0000-11AA-AA11-00306543ECAC")
    listing = plistlib.loads(quiet("diskutil", "apfs", "list", "-plist", container).encode())
    volumes = {v["Name"]: "/dev/" + v["DeviceIdentifier"]
               for v in listing["Containers"][0]["Volumes"]}
    return disk, container, volumes


def mount(device, folder, *options):
    options = ("-o", ",".join(options)) if options else ()
    run("sudo", "-n", "mount_apfs", *options, device, folder)


def unmount(folder):
    os.sync()
    run("sudo", "-n", "umount", folder)


def snapshot(folder):
    """A snapshot of the volume mounted at `folder`, and its name."""
    before = set(quiet("tmutil", "listlocalsnapshots", folder).splitlines())
    os.sync()
    run("sudo", "-n", "tmutil", "localsnapshot", stdout=subprocess.DEVNULL)
    found = set(quiet("tmutil", "listlocalsnapshots", folder).splitlines()) - before
    assert len(found) == 1, found
    time.sleep(1.1)  # the names count seconds
    return found.pop()


def write(path, data):
    path.write_bytes(data)
    os.utime(path, (STAMP, STAMP))


def change(folder, step):
    """The files of one point in time. Each step changes, adds, renames and
    deletes some, and rewrites one block in the middle of a larger file."""
    if step == 0:
        (folder / "Docs").mkdir()
        write(folder / "Docs/Guide.txt", b"Blue notes.\n")
        os.link(folder / "Docs/Guide.txt", folder / "Docs/Guide link.txt")
        os.symlink("Docs/Guide.txt", folder / "Link to Guide")
        write(folder / "Notes.txt", b"First version.\n")
        run("xattr", "-w", "com.example.note", "first", folder / "Notes.txt")
        write(folder / "Large.bin", PATTERN)
    elif step == 1:
        write(folder / "Notes.txt", b"Second version, a little longer.\n")
        run("xattr", "-w", "com.example.note", "second", folder / "Notes.txt")
        (folder / "Docs/Guide.txt").unlink()
        (folder / "Docs/Guide link.txt").rename(folder / "Docs/Manual.txt")
        write(folder / "Only in the middle.txt", b"Deleted later.\n")
        with open(folder / "Large.bin", "r+b") as file:
            file.seek(4096 * 5)
            file.write(b"changed!" * 512)
    else:
        (folder / "Only in the middle.txt").unlink()
        (folder / "Link to Guide").unlink()
        (folder / "Large.bin").unlink()
        write(folder / "Notes.txt", b"Third version.\n")
        write(folder / "Last.txt", b"New.\n")


def include(folder):
    run("sudo", "-n", "tmutil", "removeexclusion", "-v", folder, stdout=subprocess.DEVNULL)


def read(device, names, work):
    """What macOS reads from the volume now and from each snapshot."""
    live = work / "read"
    live.mkdir(exist_ok=True)
    mount(device, live, "rdonly", "nobrowse")
    result = {"files": walk(live), "snapshots": {}}
    listed = plistlib.loads(quiet("diskutil", "apfs", "listSnapshots", "-plist", live).encode())
    ids = {s["SnapshotName"]: s["SnapshotXID"] for s in listed["Snapshots"]}
    for name in names:
        old = work / "old"
        old.mkdir(exist_ok=True)
        run("sudo", "-n", "mount_apfs", "-o", "rdonly,nobrowse", "-s", name, live, old)
        result["snapshots"][name] = {"xid": ids[name], "files": walk(old)}
        unmount(old)
    unmount(live)
    return result


def number(data, at, size=8):
    return int.from_bytes(data[at:at + size], "little")


def seal(block):
    """Set the Fletcher-64 checksum of an APFS object."""
    a = b = 0
    for at in range(8, len(block), 4):
        a = (a + number(block, at, 4)) % 0xFFFFFFFF
        b = (b + a) % 0xFFFFFFFF
    low = 0xFFFFFFFF - (a + b) % 0xFFFFFFFF
    high = 0xFFFFFFFF - (a + low) % 0xFFFFFFFF
    block[:8] = (high << 32 | low).to_bytes(8, "little")


def snapshot_image(data, name, xid):
    """The container with volume `name` alone, marked to go back to snapshot
    `xid`. The superblocks are found by their type and transaction."""
    data = bytearray(data)
    volumes, containers = [], []
    for at in range(0, len(data), BLOCK):
        kind = data[at + 32:at + 36]
        if kind in (b"APSB", b"NXSB"):
            block = data[at:at + BLOCK]
            seal(block)
            assert block == data[at:at + BLOCK], at
            (volumes if kind == b"APSB" else containers).append((number(block, 16), at))
    title = lambda at: data[at + 704:at + 960].split(b"\0")[0].decode()
    physical = lambda at: number(data, at + 24, 4) >> 30 == 1
    _, live = max(v for v in volumes if title(v[1]) == name and not physical(v[1]))
    [copy] = [at for found, at in volumes
              if found == xid and physical(at) and data[at + 240:at + 256] == data[live + 240:live + 256]]

    def change(at, first, values):
        block = data[at:at + BLOCK]
        for i, value in enumerate(values):
            block[first + 8 * i:first + 8 * i + 8] = value.to_bytes(8, "little")
        seal(block)
        data[at:at + BLOCK] = block

    change(live, 160, [xid, copy // BLOCK])
    newest = max(containers)[0]
    for found, at in containers:
        if found == newest:
            ids = [number(data, at + 184 + 8 * i) for i in range(100)]
            change(at, 184, [oid if oid == number(data, live + 8) else 0 for oid in ids])
    return data


def check_snapshots(image, name, snapshots, stored, work):
    """Mount an image of each snapshot of volume `name` and compare the files
    with those of the mounted snapshot. The bytes after `stored` are zeros."""
    data = image.read_bytes()
    folder = work / "live"
    folder.mkdir(exist_ok=True)
    for snapshot in snapshots.values():
        marked = work / "marked.dmg"
        changed = snapshot_image(data, name, snapshot["xid"])
        marked.write_bytes(changed)
        snapshot["image_sha256"] = hashlib.sha256(changed).hexdigest()
        snapshot["stored_sha256"] = hashlib.sha256(changed[:stored]).hexdigest()
        # Mounted for writing, macOS goes back to the snapshot for good.
        for options in (["-readonly"], []):
            disk, _, devices = attach(marked, *options)
            assert list(devices) == [name], devices
            checked = subprocess.run(["sudo", "-n", "fsck_apfs", "-n", devices[name]],
                                     capture_output=True, text=True)
            assert checked.returncode == 0, checked
            assert "revert_to_xid set" in checked.stderr + checked.stdout, checked
            mount(devices[name], folder, "nobrowse", *(["rdonly"] if options else []))
            assert walk(folder) == snapshot["files"], name
            unmount(folder)
            run("hdiutil", "detach", "-quiet", disk)
        marked.unlink()


def pack(image, target):
    """Store a small image whole, and a large one up to its last byte that is
    not zero, in whole MiB."""
    data = image.read_bytes()
    stored = len(data)
    if stored >= 64 << 20:
        stored = -(-len(data.rstrip(b"\0")) // (1 << 20)) << 20
    target.write_bytes(gzip.compress(data[:stored], mtime=0))
    return {"length": len(data), "stored": stored,
            "image_sha256": hashlib.sha256(data).hexdigest()}


def make(work, name, size, volumes):
    image = work / f"{name}.dmg"
    # hdiutil takes the format of the image only with a source folder.
    empty = work / "empty"
    empty.mkdir(exist_ok=True)
    quiet("hdiutil", "create", "-fs", "APFS", "-volname", volumes[0], "-layout", "NONE",
          "-format", "UDRW", "-size", size, "-srcfolder", empty, image)
    disk, container, devices = attach(image)
    for volume in volumes[1:]:
        quiet("diskutil", "apfs", "addVolume", container, "APFS", volume, "-nomount")
    if len(volumes) > 1:
        run("hdiutil", "detach", "-quiet", disk)
        disk, container, devices = attach(image)
    folders = {}
    for volume in volumes:
        folders[volume] = Path("/Volumes") / volume
        run("sudo", "-n", "mkdir", folders[volume])
        mount(devices[volume], folders[volume])
        run("sudo", "-n", "chown", str(os.getuid()), folders[volume])
        include(folders[volume])
    return image, disk, devices, folders


def release(disk, folders):
    for folder in folders.values():
        unmount(folder)
    run("hdiutil", "detach", "-quiet", disk)


def one_volume(out, work):
    image, disk, devices, folders = make(work, "one", "16m", ["Field Kit"])
    folder = folders["Field Kit"]
    names = []
    for step in range(3):
        change(folder, step)
        if step < 2:
            names.append(snapshot(folder))
    release(disk, folders)
    report = pack(image, out / "apfs-snapshots.img.gz")
    disk, _, devices = attach(image, "-readonly")
    report.update(read(devices["Field Kit"], names, work))
    run("hdiutil", "detach", "-quiet", disk)
    quiet("hdiutil", "convert", image, "-format", "UDZO", "-o", out / "apfs-snapshots.dmg")
    check_snapshots(image, "Field Kit", report["snapshots"], report["stored"], work)
    return {"apfs-snapshots": report}


def two_volumes(out, work):
    """APFS allows one volume for each 512 MiB of container."""
    image, disk, devices, folders = make(work, "two", "1g", ["First", "Second"])
    names = {volume: [] for volume in folders}
    for step in range(2):
        for volume, folder in folders.items():
            write(folder / "Name.txt", f"{volume}, version {step + 1}\n".encode())
        if step == 0:
            shared = snapshot(folders["First"])
            names["First"].append(shared)
            names["Second"].append(shared)
    release(disk, folders)
    report = pack(image, out / "apfs-snapshots-volumes.img.gz")
    disk, _, devices = attach(image, "-readonly")
    report["volumes"] = {v: read(devices[v], names[v], work) for v in folders}
    run("hdiutil", "detach", "-quiet", disk)
    for volume, found in report["volumes"].items():
        check_snapshots(image, volume, found["snapshots"], report["stored"], work)
    return {"apfs-snapshots-volumes": report}


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("out", type=Path, help="a new directory")
    out = parser.parse_args().out.absolute()
    out.mkdir()
    os.environ.update(TZ="UTC", LC_ALL="C")
    with tempfile.TemporaryDirectory() as temporary:
        work = Path(temporary)
        report = {"macos": quiet("sw_vers", "-productVersion").strip()}
        report["images"] = {**one_volume(out, work), **two_volumes(out, work)}
    (out / "apfs-snapshots.json").write_text(json.dumps(report, indent=2, ensure_ascii=False) + "\n")
    print(json.dumps(report, indent=2, ensure_ascii=False))
