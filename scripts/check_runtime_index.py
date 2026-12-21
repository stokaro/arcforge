"""Check both desktop indexers against a synthetic runtime folder in a fresh session."""
import argparse
import contextlib
import json
import os
from pathlib import Path
import select
import signal
import subprocess as sp
import time

parser = argparse.ArgumentParser(description=__doc__)
parser.add_argument("indexer", choices=["localsearch", "baloo"])
parser.add_argument("out", type=Path)
parser.add_argument("--cli", type=Path)
args = parser.parse_args()
out = args.out.resolve()
out.mkdir(parents=True, exist_ok=True)
home = Path(os.environ["HOME"])
config = Path(os.environ["XDG_CONFIG_HOME"])
runtime = Path(os.environ["XDG_RUNTIME_DIR"])
assert os.geteuid() and home.name == "profile" and runtime.name == "run"
assert str(runtime.parent).startswith("/tmp/af-index.") and runtime.parent != home.parent
assert all(p.stat().st_uid == os.geteuid() and p.stat().st_mode & 0o077 == 0 for p in (runtime, runtime.parent, home, home.parent))
assert str(home.parent).startswith(("/dev/shm/af-index.", "/tmp/af-index."))
docs = home / "Documents"
docs.mkdir()
(config / "user-dirs.dirs").write_text('XDG_DOCUMENTS_DIR="$HOME/Documents"\n')
names = ["Orbitpaper", "Honeycomblens"]
hidden = "Sunberryfolio"
test_data = b"example for indexing\n"

def output(*args):
    end = sp.run(args, capture_output=True, timeout=16, text=True)
    return end.returncode, end.stdout + end.stderr

@contextlib.contextmanager
def process(log, command, stop):
    with (out / log).open("w") as stream:
        proc = sp.Popen(command, stdin=sp.PIPE if log == "mount.log" else sp.DEVNULL, stdout=sp.PIPE if log == "mount.log" else stream, stderr=stream)
        try:
            yield proc
        finally:
            if proc.poll() is None:
                proc.send_signal(stop)
                proc.wait(timeout=45)

@contextlib.contextmanager
def mount():
    if args.cli is None:
        # A rehearsal of the positive control. Never counted as FUSE evidence.
        point = runtime / "place"
        point.mkdir()
        (point / (hidden + ".txt")).write_bytes(test_data)
        yield point
        return
    archive = runtime.parent / "Example.7z"
    item = runtime.parent / (hidden + ".txt")
    item.write_bytes(test_data)
    password = os.urandom(18).hex().encode() + b"\n"
    sp.run([args.cli.resolve(), "create", archive, item, "--password-stdin", "--encrypt-names"],
           input=password, check=True, capture_output=True, timeout=30)
    item.unlink()
    original = archive.read_bytes()
    with process("mount.log", [args.cli.resolve(), "mount", "--json", "--idle-seconds", "600",
                               "--include-protected", "--password-stdin", archive], signal.SIGINT) as child:
        with child.stdin:
            child.stdin.write(password)
        assert select.select([child.stdout], [], [], 30)[0]
        ready = child.stdout.readline()
        if not ready:
            raise RuntimeError(f"No mount ready reply: {(out / 'mount.log').read_text()[-450:]}")
        record = json.loads(ready)
        point = Path(record["data"]["path"])
        assert point.is_mount() and point.parent == runtime / "arcforge"
        assert child.poll() is None
        yield point
        assert child.poll() is None
    assert not point.exists() and archive.read_bytes() == original

def indices():
    data = (out / "mount.log").read_text()
    return {key:data.splitlines().count("observed " + key) for key in ("lookup","opendir","readdir","readdirplus","open","read")}

def wait_index(bin_name, search, proc, name):
    start = time.monotonic()
    while time.monotonic()-start < 105:
        assert proc.poll() is None, (bin_name, proc.returncode)
        status, lines = output(*search, name)
        if status == 0 and name + ".txt" in lines:
            print("positive", name, round(time.monotonic()-start,1), flush=True)
            return
        time.sleep(2)
    print("Index status", output(*summary))
    raise RuntimeError(f"No {name} after 105 seconds. Last query: {status} {lines[:480]}")

if args.indexer == "localsearch":
    binary = Path("/usr/libexec/localsearch-3")
    query = ["localsearch", "search", "--files"]
    summary = ["localsearch", "status"]
else:
    binary, = list(Path("/usr/lib").glob("*/libexec/kf6/baloo_file"))
    (config / "baloofilerc").write_text("[Basic Settings]\nIndexing-Enabled=true\n")
    query = ["baloosearch6"]
    summary = ["balooctl6", "status"]

print(args.indexer, "mounted" if args.cli else "control rehearsal", flush=True)
with mount() as point:
    if args.cli:
        before = indices()
    (docs / (names[0]+".txt")).write_bytes(test_data)
    with process("index.log", [binary], signal.SIGTERM) as indexer:
        start = time.monotonic()
        if args.indexer == "localsearch":
            sp.run(["gdbus", "wait", "--session", "--timeout=45", "org.freedesktop.LocalSearch3"], check=True)
        wait_index(binary, query, indexer, names[0])
        (docs / (names[1]+".txt")).write_bytes(test_data)
        wait_index(binary, query, indexer, names[1])
        if args.cli:
            time.sleep(max(10, 90 - (time.monotonic() - start)))
        elapsed = round(time.monotonic()-start,1)
        assert indexer.poll() is None
        code, result = output(*query, hidden)
        print("unseen", hidden, code, result[:200])
        assert code == 0 and hidden + ".txt" not in result, result
        status, report = output(*summary)
        print(report[:380])
        assert status == 0
        if args.indexer == "baloo":
            assert "Files failed to index: 0" in report, report
        if args.cli:
            after = indices()
            print("request count without the reader", after)
            assert before == after
    if args.cli:
        assert (point / (hidden + ".txt")).read_bytes() == test_data
        probe = indices()
        assert probe["read"] > after["read"] and probe["open"] > after["open"]
        print("request count with the reader", probe)
        data = dict(indexer=args.indexer, markers=2, outside_matches=0, seconds=elapsed,
                    start=before, end=after, manually_read=probe)
        (out / "counts.json").write_text(json.dumps(data, indent=2))
print("Unmount and source comparison passed" if args.cli else "Control rehearsal passed")
