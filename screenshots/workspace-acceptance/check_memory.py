"""Confirm the memory threshold and final bytes in an unpacked ArcForge release."""
import hashlib
import json
from pathlib import Path
import subprocess
import sys
import tempfile


def digest(data):
    return hashlib.sha256(data).hexdigest()


def verify(binary, fixture):
    original = bytes.fromhex(fixture.read_text(encoding="ascii"))
    assert digest(original) == 'fecd8b2fa150a0ceed8ad23ed212aedd445f18a5a27e4b9573ad5ed9427c388d'
    needed = 514 * 1024 * 1024 + 256 * 1024 + 1
    result = {"source_sha256": digest(original), "binary_sha256": digest(binary.read_bytes()), "actions": []}
    with tempfile.TemporaryDirectory() as work:
        source = Path(work) / "Long Window.zst"
        source.write_bytes(original)
        for label, budget in (("before", needed - 1), ("approved", needed), ("after", needed - 1)):
            dest = Path(work) / label
            child = subprocess.run([binary, "extract", "--json", "--max-memory-bytes", str(budget),
                                    "--output", dest, "--", source], capture_output=True, timeout=60)
            step = {"budget": budget, "exit": child.returncode}
            if label == "approved":
                assert child.returncode == 0 and not child.stderr, child.stderr[:220]
                json.loads(child.stdout)
                assert list(dest.iterdir()) == [dest / "Long Window"]
                output = dest / "Long Window"
                assert not output.is_symlink() and output.is_file()
                data = output.read_bytes()
                assert data == b"Field notes, kept in a frame with a 512 MiB window.\n"
                step.update(written=len(data), output_sha256=digest(data))
            else:
                assert child.returncode == 4 and not child.stdout, child.stderr[:220]
                error = json.loads(child.stderr)["data"]["error"]
                assert error["kind"] == "memory_needed" and error["detail"]["needed"] == needed
                assert not dest.exists() and not dest.is_symlink()
                step.update(written=0, error=error["kind"], needed=needed)
            assert source.read_bytes() == original
            result["actions"].append(step)
    return result


if __name__ == "__main__":
    if not __debug__:
        sys.exit("Run the verifier with Python assertions enabled")
    print(json.dumps(verify(Path(sys.argv[1]).resolve(), Path("tests/fixtures/long-window-zstd.hex")), indent=2))
