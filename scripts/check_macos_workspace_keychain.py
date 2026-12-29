"""Use a private throwaway keychain only in a fresh macOS test VM."""

from contextlib import contextmanager, ExitStack
import os
from pathlib import Path
import secrets
import shlex
import signal
import subprocess
import sys
import tempfile
import time


def sysctl(key):
    return subprocess.check_output(["/usr/sbin/sysctl", "-n", key], text=True).strip()


def security(*args):
    result = subprocess.run(["/usr/bin/security", *args], capture_output=True, text=True, timeout=20)
    if result.returncode:
        raise RuntimeError(f"Test keychain operation {args[0]} failed")
    return shlex.split(result.stdout)


def configuration():
    return (security("default-keychain", "-d", "user"), security("list-keychains", "-d", "user"))


@contextmanager
def cancellation():
    # A second signal during cleanup must not interrupt restoration.
    stopped = None

    def stop(signum, _frame):
        nonlocal stopped
        stopped = stopped or signum

    def check():
        if stopped:
            raise SystemExit(128 + stopped)

    with ExitStack() as stack:
        for name in (signal.SIGINT, signal.SIGTERM):
            stack.callback(signal.signal, name, signal.signal(name, stop))
        yield check
        check()


def members(session):
    # Foundation may put the app in its own process group. Only the new
    # session belongs to us. No process names or arguments enter the report.
    pids = subprocess.check_output(["/bin/ps", "-ax", "-o", "pid="], text=True)
    for pid in map(int, pids.split()):
        try:
            if pid > 1 and os.getsid(pid) == session:
                yield pid
        except ProcessLookupError:
            pass


def shutdown(driver):
    if driver.poll() is None:
        driver.kill()
    driver.wait(timeout=10)
    deadline = time.monotonic() + 10
    while remaining := list(members(driver.pid)):
        if time.monotonic() >= deadline:
            raise RuntimeError("The disposable session did not exit")
        for pid in remaining:
            try:
                if os.getsid(pid) == driver.pid:
                    os.kill(pid, signal.SIGKILL)
            except ProcessLookupError:
                pass
        time.sleep(0.1)


class IncompleteShutdown(RuntimeError):
    """Leave the guest isolated until the VM runner deletes it."""


def invoke(argv, env, check, timeout=300):
    driver = subprocess.Popen(argv, env=env, start_new_session=True, stdin=subprocess.DEVNULL,
                              stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
    try:
        deadline = time.monotonic() + timeout
        while driver.poll() is None:
            check()
            if time.monotonic() >= deadline:
                raise RuntimeError("Timed out waiting for the fixture")
            time.sleep(0.1)
        return driver.returncode
    finally:
        try:
            shutdown(driver)
        except Exception as error:
            raise IncompleteShutdown("The guest session is still in use") from error


def replay(binary, keyboard, output):
    if (os.environ.get("ARCFORGE_DISPOSABLE_MAC") != "1" or sysctl("kern.hv_vmm_present") != "1"
            or not sysctl("hw.model").startswith("VirtualMac")):
        raise SystemExit("A disposable macOS test VM is required")
    default, search = configuration()
    if len(default) != 1 or not search or default[0] not in search:
        raise RuntimeError("Cannot restore this guest's keychain configuration")
    with cancellation() as check, tempfile.TemporaryDirectory(prefix="ArcForgeReplay-", dir="/private/tmp") as root:
        chain = str(Path(root).resolve() / "Workspace.keychain-db")
        key = secrets.token_hex(24)

        def run(phase):
            check()
            if configuration() != ([chain], [chain]):
                raise RuntimeError("The test keychain must be the only user keychain")
            try:
                result = invoke([keyboard, binary, "--workspace-keychain", output],
                                dict(os.environ, REPLAY_KEYCHAIN=chain, KEYCHAIN_PHASE=phase), check)
            except IncompleteShutdown:
                # A job might still use the keychain. Do not reconnect it
                # to the guest's original store. The VM will be discarded.
                cleanup.pop_all()
                raise
            check()
            if result:
                raise RuntimeError(f"Replay failed during {phase}")
            print(f"{phase} passed", flush=True)

        def remove():
            if Path(chain).is_file():
                security("delete-keychain", chain)

        # Creation can change the search list before the command returns.
        try:
            with ExitStack() as cleanup:
                cleanup.callback(remove)
                cleanup.callback(security, "list-keychains", "-d", "user", "-s", *search)
                cleanup.callback(security, "default-keychain", "-d", "user", "-s", *default)
                security("create-keychain", "-p", key, chain)
                check()
                security("list-keychains", "-d", "user", "-s", chain)
                security("default-keychain", "-d", "user", "-s", chain)
                security("unlock-keychain", "-p", key, chain)
                run("remember")
                security("lock-keychain", chain)
                run("locked")
                security("unlock-keychain", "-p", key, chain)
                run("forget")
        finally:
            if configuration() != (default, search):
                raise RuntimeError("Could not restore the guest keychain configuration")
            print("Restored the original default and search list", flush=True)


if __name__ == "__main__":
    try:
        replay(*sys.argv[1:])
    except Exception:
        sys.exit("The disposable Keychain replay failed.")
