"""Run ArcForge's D-Bus clients against a disposable desktop, never a user's session."""

import os
from pathlib import Path
import subprocess
import sys
import time

import pyatspi


def run(*args, **kwargs):
    return subprocess.run(args, check=True, timeout=30, **kwargs)


def test_command(binary, case):
    # A typo in the filter would otherwise make libtest succeed with zero tests.
    command = [binary, "--ignored", "--exact", case]
    listing = run(*command, "--list", stdout=subprocess.PIPE, text=True)
    if f"{case}: test" not in listing.stdout.splitlines():
        raise RuntimeError(f"missing desktop test {case}")
    return command


def dismiss_chooser(process):
    desktop = pyatspi.Registry.getDesktop(0)
    deadline = time.monotonic() + 30
    while time.monotonic() < deadline and process.poll() is None:
        try:
            chooser = next((window for app in desktop if app for window in app
                            if window and "ArcForge desktop test" in (window.name or "")), None)
            if chooser is not None:
                # GTK registers its accessible object before Mutter gives
                # the dialog keyboard focus. A key sent then is lost.
                if not chooser.getState().contains(pyatspi.STATE_SHOWING):
                    time.sleep(0.1)
                    continue
                print("AT-SPI found the portal chooser", flush=True)
                time.sleep(0.4)
                run("xdotool", "key", "Escape")
                try:
                    process.wait(timeout=2)
                except subprocess.TimeoutExpired:
                    continue
                if process.returncode:
                    raise RuntimeError("portal did not report cancellation")
                return
        except (LookupError, RuntimeError) as error:
            if process.poll() is not None:
                raise
            print(f"Waiting for chooser accessibility: {error}", flush=True)
        time.sleep(0.2)
    raise RuntimeError("the portal chooser never appeared in the accessibility tree")


def main(linux, report, source):
    session = os.environ["ARCFORGE_REPLAY_SESSION"]
    if (os.getenv("GITHUB_ACTIONS") != "true" or session not in ("gnome", "plasma")
            or Path(os.environ["XDG_DATA_HOME"]).resolve() != report.parent.resolve() / "data"
            or report.parent.resolve().parent != Path(os.environ["RUNNER_TEMP"]).resolve()):
        raise RuntimeError("only run inside the disposable desktop workflow")
    report.mkdir()
    print(f"Testing {source} under {session}", flush=True)
    os.environ["ARCFORGE_DISPOSABLE_SESSION"] = "1"
    # Both desktops use the same Secret Service provider with a new collection.
    # No account data, keyring files or desktop captures leave this runner.
    # There is no PAM login in a nested session. Use the temporary, unlocked
    # collection provided by GNOME Keyring as this session's default.
    run("gdbus", "call", "--session", "--dest", "org.freedesktop.secrets",
        "--object-path", "/org/freedesktop/secrets", "--method",
        "org.freedesktop.Secret.Service.SetAlias", "default", "/org/freedesktop/secrets/collection/session")
    run("gdbus", "call", "--session", "--dest", "org.freedesktop.secrets",
        "--object-path", "/org/freedesktop/secrets", "--method",
        "org.freedesktop.Secret.Service.ReadAlias", "default")
    run(*test_command(linux.with_name("fs-tests"),
                      "linux_secret_service::tests::desktop_session_round_trips_one_temporary_item"))
    run("gdbus", "wait", "--session", "--timeout", "20", "org.freedesktop.Notifications")
    run(*test_command(linux,
                      "portal::tests::desktop_session_reads_the_color_scheme_and_sends_a_notification"))
    command = test_command(linux, "file_chooser::tests::desktop_session_opens_and_dismisses_the_portal_chooser")
    with subprocess.Popen(command) as process:
        try:
            dismiss_chooser(process)
        finally:
            if process.poll() is None:
                process.kill()


if __name__ == "__main__":
    main(Path(sys.argv[1]), Path(sys.argv[2]), sys.argv[3])
