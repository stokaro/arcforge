"""Verify that the diagnostic build only relocates wgpu-hal and reuses the pinned QuartzCore bindings."""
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
    clock_users = {"arcforge", "arcforge-platform-macos", "eframe", "egui-wgpu"}
    for package in adjusted["package"]:
        if package["name"] in clock_users:
            package["dependencies"].remove("objc2-quartz-core 0.3.2")
            clock_users.remove(package["name"])
    if clock_users or baseline != adjusted:
        raise ValueError("The diagnostic lockfile changed beyond the local Metal copy and clock imports")
    print("The diagnostic lockfile only relocates wgpu-hal and adds four imports of the pinned host clock.")


if __name__ == "__main__":
    main(Path(sys.argv[1]), Path(sys.argv[2]))
