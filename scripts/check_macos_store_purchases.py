#!/usr/bin/env python3
"""Buy in the packaged store application, against Apple's local test store.

StoreKit Testing opens a store on this Mac for a program that Xcode tests, and
then for every program with the same bundle ID. A small Xcode project in
crates/store-macos/test-store opens it with the bundle ID of ArcForge and keeps it
open. The replay then uses the packaged application, which Xcode did not build.

There is no account, no network and no money. What the App Store does with the
products of App Store Connect shows only with a sandbox account and TestFlight.
"""

import argparse
import os
from pathlib import Path
import plistlib
import subprocess
import tempfile
import time


ROOT = Path(__file__).resolve().parent.parent
PROJECT = ROOT / "crates/store-macos/test-store/StoreSession.xcodeproj"


def check_restore(folder: Path) -> None:
    """Check all restore messages, including failures the test store cannot supply."""
    binary = folder / "check-restore"
    subprocess.run(["xcrun", "swiftc", "-parse-as-library", "-warnings-as-errors",
                    str(ROOT / "crates/store-macos/swift/EntitlementRead.swift"),
                    str(ROOT / "scripts/check_macos_restore.swift"), "-o", str(binary)], check=True)
    subprocess.run([str(binary)], check=True)


def build_control(folder: Path) -> None:
    """Build the independent StoreKit client outside both product bundles."""
    app = folder / "StoreControl.app"
    binary = app / "Contents/MacOS/StoreControl"
    binary.parent.mkdir(parents=True)
    (app / "Contents/Info.plist").write_bytes(plistlib.dumps({
        "CFBundleIdentifier": "com.stokaro.arcforge",
        "CFBundleExecutable": binary.name,
        "CFBundleName": "StoreControl",
        "CFBundlePackageType": "APPL",
        "CFBundleShortVersionString": "1.0",
        "CFBundleVersion": "1",
    }))
    entitlements = folder / "Control.plist"
    entitlements.write_bytes(plistlib.dumps({"com.apple.security.app-sandbox": True}))
    subprocess.run(["xcrun", "swiftc", "-parse-as-library", str(PROJECT.parent / "CancellationControl.swift"),
                    "-o", str(binary)], check=True)
    subprocess.run(["codesign", "--force", "--sign", "-", "--entitlements", str(entitlements), str(app)], check=True)
    subprocess.run(["codesign", "--verify", "--strict", str(app)], check=True)


def main() -> int:
    if os.environ.get("GITHUB_ACTIONS") != "true" or os.environ.get("RUNNER_ENVIRONMENT") != "github-hosted":
        raise SystemExit("Use a disposable hosted macOS desktop")
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("--app", required=True, type=Path)
    parser.add_argument("--output", required=True, type=Path)
    parser.add_argument("--scene", default="app-store-purchases",
                        help="Exercise a packaged app scene with an Xcode test purchase of Ultimate")
    options = parser.parse_args()
    purchases = options.scene == "app-store-purchases"
    if not options.scene.startswith("app-store-"):
        parser.error("Expected an App Store scene")
    with tempfile.TemporaryDirectory(prefix="arcforge-test-store-") as name:
        folder = Path(name)
        commands = folder / "commands"
        commands.mkdir()
        if purchases:
            check_restore(folder)
            build_control(commands)
        # Only the XCTest host reads this file. No product binary sees an
        # environment switch or a settings file that could grant a level.
        if not purchases:
            (commands / "seed").write_text("com.stokaro.arcforge.ultimate", encoding="utf-8")
        # Leave Host.app in Xcode's normal DerivedData. When the test host
        # lives in a temporary directory, Launch Services cannot find the
        # bundle to verify an off-device test purchase (SKServiceError 2).
        # Only the commands and log belong to this temporary directory.
        log = folder / "xcodebuild.log"
        with log.open("wb") as written:
            session = subprocess.Popen(
                ["xcodebuild", "test", "-project", str(PROJECT), "-scheme", "Host", "-destination", "platform=macOS"],
                stdout=written, stderr=subprocess.STDOUT,
                env={**os.environ, "TEST_RUNNER_ARCFORGE_TEST_STORE": str(commands)},
            )
        try:
            limit = time.monotonic() + 420
            while not (commands / "ready").exists():
                if session.poll() is not None or time.monotonic() > limit:
                    print(log.read_text(errors="replace")[-6000:])
                    raise SystemExit("The test store did not open")
                time.sleep(1)
            app, output = str(options.app.resolve()), str(options.output.resolve())
            if options.scene == "app-store-transfer":
                command = [str(Path(os.environ["RUNNER_TEMP"]) / "transfer-test"), app, output]
            else:
                command = ["xcrun", "swift", "scripts/capture_macos_settings_activity.swift", app, output, options.scene]
            replay = subprocess.run(
                command, cwd=ROOT, check=False, timeout=1800 if options.scene == "app-store-formats" else 900,
                env={**os.environ, "ARCFORGE_TEST_STORE": str(commands)} if purchases else None,
            )
            if session.poll() is not None and not purchases:
                raise SystemExit("The local test store stopped during the replay")
            return replay.returncode
        finally:
            session.terminate()
            try:
                session.wait(30)
            except subprocess.TimeoutExpired:
                session.kill()


if __name__ == "__main__":
    raise SystemExit(main())
