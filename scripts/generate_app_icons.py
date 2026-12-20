#!/usr/bin/env python3
"""Regenerate ArcForge's native icons with the shared vector and packaging pipeline."""

from pathlib import Path
import subprocess
import sys


def main():
    # Keep the original flags and working directory for existing build recipes.
    generator = Path(__file__).with_suffix(".mjs")
    return subprocess.call(["node", str(generator), *sys.argv[1:]])


if __name__ == "__main__":
    sys.exit(main())
