#!/usr/bin/env python3
"""Interrupt the Linux CLI as PID 1 after it has started converting an archive."""

import argparse
import json
from pathlib import Path
import shutil
import subprocess
import sys
import tempfile
import time
import zipfile


UBUNTU = "ubuntu@sha256:168a88cc61bdd95c8f871e3903d4e0a525e340c2b28a70dadd6d1503ecc7c391"
LABEL = "com.stokaro.arcforge.probe=linux-cli-interruption"


def docker(context, *arguments, check=True):
    try:
        return subprocess.run(
            ["docker", "--context", context, *arguments],
            check=check,
            capture_output=True,
            text=True,
            timeout=120,
        )
    except subprocess.CalledProcessError as error:
        print(error.stderr, file=sys.stderr)
        raise


def runtime_image(context):
    # Both names pin the same Ubuntu manifest. Select it before either
    # signal so a registry failure cannot be confused with a CLI failure.
    images = (UBUNTU, f"mirror.gcr.io/library/{UBUNTU}")
    for image in images:
        if docker(context, "image", "inspect", image, check=False).returncode == 0:
            return image
    for image in images:
        pull = docker(context, "pull", image, check=False)
        if pull.returncode == 0:
            return image
        print(f"Could not pull {image}: {pull.stderr.strip()}", file=sys.stderr)
    raise RuntimeError("The pinned Ubuntu image is unavailable")


def await_decoded_data(context, container):
    deadline = time.monotonic() + 30
    while time.monotonic() < deadline:
        # Session records are replaced atomically while find walks the tree.
        # A listed name disappearing does not invalidate the spool observation.
        files = docker(
            context, "exec", container, "/usr/bin/find", "/case/temporary",
            "-ignore_readdir_race", "-type", "f", "-size", "+1M", "-printf", "%s\\n",
            check=False,
        )
        if files.returncode:
            output = docker(context, "logs", container, check=False)
            raise RuntimeError(
                f"Could not observe the conversion spool: {files.stderr.strip()}"
                f"\nCLI stderr: {output.stderr.strip()}\nCLI stdout: {output.stdout.strip()}"
            )
        if files.stdout.strip():
            return max(map(int, files.stdout.split()))
        time.sleep(0.1)
    raise RuntimeError("Conversion did not write decoded data in time")


def interrupt(context, image, inputs, evidence, signal, expected):
    container = docker(
        context, "create", "--pull", "never", "--network", "none", "--cpus", "0.25",
        "--label", LABEL, "--env", "TMPDIR=/case/temporary",
        "--env", "ARCFORGE_PORTABLE_HOME=/case/settings", "--env", "PATH=",
        "--workdir", "/case", "--entrypoint", "/case/afc", image,
        "convert", "--json", "--output", "/case/output/converted.tar",
        "--", "/case/source.zip",
    ).stdout.strip()
    try:
        # Docker creates the working directory. Copy its contents, not a nested folder.
        docker(context, "cp", f"{inputs}/.", f"{container}:/case")
        docker(context, "start", container)
        decoded_bytes = await_decoded_data(context, container)
        docker(context, "kill", "--signal", signal, container)
        status = int(docker(context, "wait", container).stdout)
        output = docker(context, "logs", container)
        error = json.loads(output.stderr)
        if (
            status != expected
            or output.stdout
            or error.get("kind") != "error"
            or error.get("schema_version") != 2
            or error["data"]["exit_code"] != expected
            or error["data"]["error"]["kind"] != "cancelled"
        ):
            raise RuntimeError(
                f"SIG{signal} after {decoded_bytes} decoded bytes: "
                f"process status {status}, expected {expected}; stderr {output.stderr.strip()}"
            )

        evidence.mkdir()
        for name in ("source.zip", "temporary", "output"):
            docker(context, "cp", f"{container}:/case/{name}", str(evidence / name))
        if (evidence / "source.zip").read_bytes() != (inputs / "source.zip").read_bytes():
            raise RuntimeError("Cancellation changed the source archive")
        if any((evidence / "output").iterdir()) or any(
            (evidence / "temporary").rglob("session-*")
        ):
            raise RuntimeError("Cancellation left a destination or a private session")
        print(f"SIG{signal} after {decoded_bytes} decoded bytes: exit {status}, source preserved")
    finally:
        docker(context, "rm", "-f", container)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--context", required=True, help="Docker context for the Linux container")
    parser.add_argument("--cli", type=Path, required=True, help="Path to the x86-64 Linux CLI")
    args = parser.parse_args()
    image = runtime_image(args.context)
    print(f"Interruption test runtime: {image}", flush=True)
    with tempfile.TemporaryDirectory(prefix="arcforge-linux-interruption-") as directory:
        root = Path(directory)
        inputs = root / "inputs"
        inputs.mkdir()
        for name in ("temporary", "output"):
            (inputs / name).mkdir()
        binary = inputs / "afc"
        shutil.copyfile(args.cli, binary)
        binary.chmod(0o755)
        with zipfile.ZipFile(inputs / "source.zip", "w", zipfile.ZIP_DEFLATED, compresslevel=1) as archive:
            with archive.open("large.bin", "w") as member:
                chunk = bytes(1 << 20)
                for _ in range(512):
                    member.write(chunk)
        for signal, expected in (("INT", 130), ("TERM", 143)):
            interrupt(args.context, image, inputs, root / signal, signal, expected)


if __name__ == "__main__":
    main()
