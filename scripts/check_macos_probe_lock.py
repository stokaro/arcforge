"""Verify that the diagnostic build changes only the location of wgpu-hal."""
from pathlib import Path
import sys
import tomllib


def main(original, traced):
    baseline = tomllib.loads(original.read_text())
    adjusted = tomllib.loads(traced.read_text())
    hal = [package for package in baseline["package"] if package["name"] == "wgpu-hal"]
    if len(hal) != 1 or hal[0]["version"] != "30.0.2":
        raise ValueError("Expected one pinned wgpu-hal package")
    if not hal[0].pop("source").startswith("registry+") or not hal[0].pop("checksum"):
        raise ValueError("The original dependency should come from the registry")
    if baseline != adjusted:
        raise ValueError("The diagnostic lockfile changed more than the location of wgpu-hal")
    print("The diagnostic lockfile changes only wgpu-hal from the registry to the local copy.")


if __name__ == "__main__":
    main(Path(sys.argv[1]), Path(sys.argv[2]))
