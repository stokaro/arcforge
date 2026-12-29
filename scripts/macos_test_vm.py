#!/usr/bin/env python3
"""Run a command in a disposable macOS VM cloned from a golden image.

The VMs run with Tart (https://github.com/cirruslabs/tart) on an Apple silicon
Mac, the VM host. This script runs on a developer Mac and reaches the host
over SSH (`--host`, default $ARCFORGE_VM_HOST); `--host local` runs Tart
on this Mac instead. The guests are reached through the
host as an SSH jump host. A golden image accepts the SSH keys of the Mac
that built it (`ssh-add -L` and ssh's default identities) and those given
with --authorized-keys.

    golden VERSION build the golden image arcforge-macosVERSION-golden from
                   the Cirrus Labs base image (macOS 12 Monterey, 13
                   Ventura, 14 Sonoma, 15 Sequoia, 26 Tahoe or 27 Golden
                   Gate): SSH keys, privacy grants, no screen lock, then
                   shut down and kept
    run VERSION    clone the golden image, start it headless with a virtual
                   display, wait for SSH and the logged-in desktop, copy
                   files in, run a command, copy results out, delete the clone
    ssh NAME       open a shell (or run a command) in a VM kept with --keep
    status         list the VMs and their disk use on the host
    clean          stop and delete the clones this script left behind

Example, after `cargo xtask package --target aarch64-apple-darwin`:

    python3 scripts/macos_test_vm.py run 26 --screenshot \\
      --put dist/arcforge-0.1.0-dev-aarch64-apple-darwin.zip --put scripts \\
      --put tests/fixtures/native-preview.hex:tests/fixtures --get out -- \\
      'ditto -x -k arcforge-[0-9]*.zip bundle && GITHUB_ACTIONS=true RUNNER_ENVIRONMENT=github-hosted \\
         python3 -B scripts/check_macos_quicklook.py \\
         --app bundle/arcforge-*/ArcForge.app --output out --automation --open-in-app'

The command runs as the guest's `admin` user in a login zsh in its home
folder, where `--put SRC[:DIR]` copies SRC (into DIR, relative to the home
folder). `--get PATH[:DIR]` copies PATH from the guest into DIR on this Mac,
by default the run's results folder, also after the command failed. The
exit status is the command's.

Inside a VM, Quick Look, Finder automation, clicks, panels and privacy
grants are allowed; the golden image grants Accessibility, Screen
Recording, Input Monitoring, synthetic events and Automation of Finder,
System Events and ArcForge to SSH sessions, Terminal, osascript, Python
and the Tart guest agent. Never run such checks on the VM host itself.
Final PR evidence still comes from GitHub runners.

Apple's license allows two macOS VMs on one Mac at a time, and the host is
shared, so a run refuses to start a third VM and caps a VM at 6 CPUs and
12 GB of memory.

Python 3.9 or later; no third-party modules.
"""

from __future__ import annotations

import argparse
import json
import os
from pathlib import Path
import posixpath
import random
import shlex
import string
import subprocess
import sys
import time

ROOT = Path(__file__).resolve().parent.parent
IMAGES = {
    "12": "ghcr.io/cirruslabs/macos-monterey-base:latest",
    "13": "ghcr.io/cirruslabs/macos-ventura-base:latest",
    "14": "ghcr.io/cirruslabs/macos-sonoma-base:latest",
    "15": "ghcr.io/cirruslabs/macos-sequoia-base:latest",
    "26": "ghcr.io/cirruslabs/macos-tahoe-base:latest",
    "27": "ghcr.io/cirruslabs/macos-golden-gate-base:latest",
}
# The macOS 12 base image is stored in Tart's first disk layout (disk.v1
# layers), which Tart 2.32 and later no longer pull (openai/tart#1204).
# Tart 2.31.0, the last release that reads it, pulls and clones it in a
# Tart home of its own on the host; the VM folder then moves into the
# host's Tart home, where the current Tart runs it. The digest is that of
# the release's tart.tar.gz in its tart_2.31.0_checksums.txt.
LEGACY_TART = {
    "12": ("2.31.0", "28d9ef50a2f007d5b22ee70891f3578ec6f290593ea113373e31400a933efe30"),
}
LEGACY_TART_URL = "https://github.com/openai/tart/releases/download/{release}/tart.tar.gz"
PREFIX = "arcforge-macos"
GUEST_USER = "admin"
# The Cirrus Labs images ship with this account; the guests are reachable
# only from the host's private VM network.
GUEST_PASSWORD = "admin"
DISPLAY = "1920x1080"
CPUS = (4, 6)
MEMORY_GB = (8, 12)
MAX_RUNNING = 2
DEFAULT_IDENTITIES = ["id_ed25519", "id_ecdsa", "id_rsa", "id_ed25519_sk", "id_ecdsa_sk"]
# Tart from Homebrew, or the release unpacked into ~/.tart/app.
HOST_PATH = 'PATH="$HOME/.tart/app/tart.app/Contents/MacOS:/opt/homebrew/bin:$PATH"; export PATH; '
GUEST_SSH_OPTIONS = [
    "-o", "BatchMode=yes",
    "-o", "StrictHostKeyChecking=no",
    "-o", "UserKnownHostsFile=/dev/null",
    "-o", "LogLevel=ERROR",
    "-o", "ConnectTimeout=10",
    "-o", "ServerAliveInterval=15",
]

# Privacy grants baked into the golden image. Over SSH, macOS holds
# /usr/libexec/sshd-keygen-wrapper responsible for every process the
# session starts (python3, osascript, swift helpers, screencapture);
# `tart exec` runs under the guest agent; Terminal covers local work.
# Client type 1 is a path, 0 a bundle identifier.
TCC_CLIENTS = [
    (1, "/usr/libexec/sshd-keygen-wrapper"),
    (1, "/usr/bin/osascript"),
    (0, "org.python.python"),
    (0, "com.apple.Terminal"),
    (1, "$AGENT"),
]
TCC_SERVICES = [
    "kTCCServiceAccessibility",
    "kTCCServicePostEvent",
    "kTCCServiceScreenCapture",
    "kTCCServiceListenEvent",
]
APPLE_EVENT_TARGETS = ["com.apple.finder", "com.apple.systemevents", "com.stokaro.arcforge"]


class Failure(Exception):
    pass


def postpones_capture_alert(version: str) -> bool:
    """Whether the golden build moves the date of the screen capture alert
    of macOS 15 and later; replayd of macOS 14 and earlier keeps no
    ScreenCaptureApprovals.plist and shows no such alert."""
    return int(version) >= 15


def legacy_clone_script(image: str, name: str, release: str, digest: str) -> str:
    """Host shell script: pull `image` with Tart `release` into a Tart home
    of its own, clone it into the VM `name` there, move that VM into the
    host's Tart home, and delete the old Tart and its image cache. The
    work folder sits beside the VMs, so the move is a rename."""
    work = '"$HOME/.tart/legacy-pull"'
    url = LEGACY_TART_URL.format(release=release)
    return f"""set -eu
work={work}
rm -rf "$work"
mkdir -p "$work/home" "$HOME/.tart/vms"
trap 'rm -rf "$work"' EXIT
curl -fsSL -o "$work/tart.tar.gz" {shlex.quote(url)}
echo {shlex.quote(digest + "  " + "tart.tar.gz")} > "$work/tart.sha256"
(cd "$work" && shasum -a 256 -c tart.sha256)
tar -xzf "$work/tart.tar.gz" -C "$work"
legacy="$work/tart.app/Contents/MacOS/tart"
"$legacy" --version
TART_HOME="$work/home" "$legacy" clone {shlex.quote(image)} {shlex.quote(name)}
test ! -e "$HOME/.tart/vms/"{shlex.quote(name)}
mv "$work/home/vms/"{shlex.quote(name)} "$HOME/.tart/vms/"{shlex.quote(name)}
"""


def log(message: str) -> None:
    print(f"[vm] {message}", file=sys.stderr, flush=True)


def quote(arguments) -> str:
    return " ".join(shlex.quote(str(argument)) for argument in arguments)


class Host:
    """The Mac that runs Tart, over SSH or this Mac itself."""

    def __init__(self, name: str):
        self.name = name
        self.local = name == "local"

    def argv(self, script: str) -> list:
        script = HOST_PATH + script
        if self.local:
            return ["/bin/sh", "-c", script]
        # The remote login shell may be zsh; run the script in sh.
        return ["ssh", "-o", "BatchMode=yes", self.name, "/bin/sh -c " + shlex.quote(script)]

    def sh(self, script: str, check: bool = True, capture: bool = True, **options):
        result = subprocess.run(
            self.argv(script), text=True, check=False,
            stdout=subprocess.PIPE if capture else None,
            stderr=subprocess.PIPE if capture else None, **options,
        )
        if check and result.returncode != 0:
            detail = (result.stderr or "").strip() if capture else ""
            raise Failure(f"on {self.name}: {script} exited {result.returncode}: {detail}")
        return result

    def tart(self, *arguments, check: bool = True, capture: bool = True, **options):
        return self.sh("tart " + quote(arguments), check=check, capture=capture, **options)

    def vms(self) -> list:
        return json.loads(self.tart("list", "--source", "local", "--format", "json").stdout or "[]")

    def running(self) -> list:
        return [vm["Name"] for vm in self.vms() if vm.get("Running") or vm.get("State") == "running"]

    def virtual_machines(self) -> int:
        """Every running Virtualization framework VM, Tart's and other apps' (VirtualBuddy)."""
        listing = self.sh("ps -axo comm=", check=False).stdout
        return sum(line.strip().endswith("com.apple.Virtualization.VirtualMachine") for line in listing.splitlines())

    def exists(self, name: str) -> bool:
        return any(vm["Name"] == name for vm in self.vms())

    def ensure_capacity(self) -> None:
        running = self.running()
        others = max(self.virtual_machines() - len(running), 0)
        if len(running) + others >= MAX_RUNNING:
            raise Failure(
                f"{len(running)} Tart VMs ({', '.join(running) or 'none'}) and {others} other VMs already run "
                f"on {self.name}; Apple allows {MAX_RUNNING} macOS VMs at a time. Stop one, or run `clean`."
            )

    def start(self, name: str) -> None:
        # Detached from this SSH session, with its output in a log the
        # delete step removes. Only the simple command goes to the
        # background: a backgrounded list would keep the session's output
        # open and SSH would not return.
        self.sh(
            f"mkdir -p \"$HOME/.tart/logs\"; nohup tart run --no-graphics {shlex.quote(name)} "
            f"> \"$HOME/.tart/logs/{name}.log\" 2>&1 < /dev/null &"
        )

    def ip(self, name: str, timeout: int) -> str:
        result = self.tart("ip", "--wait", str(timeout), name, check=False)
        if result.returncode != 0 or not result.stdout.strip():
            tail = self.sh(f"tail -n 20 \"$HOME/.tart/logs/{name}.log\"", check=False).stdout
            raise Failure(f"{name} got no IP address within {timeout} s; tart run said:\n{tail}")
        return result.stdout.strip()

    def guest_password_sh(self, ip: str, command: str, check: bool = True, **options):
        """Run `command` in the guest over SSH from the host, signed in with
        the base image's password. The macOS 12 base image has no Tart guest
        agent, so the golden build reaches it this way until the guest
        accepts the keys."""
        askpass = f"#!/bin/sh\necho {GUEST_PASSWORD}\n"
        # ssh keeps the first value of an option, so these come first.
        ssh = quote([
            "ssh", "-o", "BatchMode=no", "-o", "PubkeyAuthentication=no",
            "-o", "PreferredAuthentications=password,keyboard-interactive",
            "-o", "NumberOfPasswordPrompts=1", *GUEST_SSH_OPTIONS, f"{GUEST_USER}@{ip}", command,
        ])
        return self.sh(
            'askpass="$(mktemp)"; trap \'rm -f "$askpass"\' EXIT; '
            f'printf {shlex.quote(askpass)} > "$askpass"; chmod 700 "$askpass"; '
            f'SSH_ASKPASS="$askpass" SSH_ASKPASS_REQUIRE=force DISPLAY=:0 {ssh}',
            check=check, **options,
        )

    def stop_and_delete(self, name: str) -> None:
        if name in self.running():
            self.tart("stop", "--timeout", "20", name, check=False)
        self.tart("delete", name, check=False)
        self.sh(f"rm -f \"$HOME/.tart/logs/{name}.log\"", check=False)
        if self.exists(name):
            log(f"could not delete {name}; run `clean`")


class Guest:
    def __init__(self, host: Host, ip: str):
        self.host = host
        self.ip = ip

    def ssh_argv(self, command: str | None = None, tty: bool = False) -> list:
        argv = ["ssh", *GUEST_SSH_OPTIONS]
        if tty:
            argv.append("-t")
        if not self.host.local:
            argv += ["-J", self.host.name]
        argv.append(f"{GUEST_USER}@{self.ip}")
        if command is not None:
            argv.append(command)
        return argv

    def sh(self, command: str, check: bool = True, capture: bool = True, **options):
        result = subprocess.run(
            self.ssh_argv(command), text=True, check=False,
            stdout=subprocess.PIPE if capture else None,
            stderr=subprocess.PIPE if capture else None, **options,
        )
        if check and result.returncode != 0:
            detail = (result.stderr or "").strip() if capture else ""
            raise Failure(f"in the guest: {command} exited {result.returncode}: {detail}")
        return result

    def wait_for_ssh(self, timeout: float) -> None:
        deadline = time.monotonic() + timeout
        while self.sh("true", check=False).returncode != 0:
            if time.monotonic() > deadline:
                raise Failure(f"no SSH to {GUEST_USER}@{self.ip} within {timeout:.0f} s")
            time.sleep(2)

    def wait_for_desktop(self, timeout: float) -> None:
        # The Dock and Finder start once the automatic login has finished.
        deadline = time.monotonic() + timeout
        while self.sh(f"pgrep -x -u {GUEST_USER} Dock && pgrep -x -u {GUEST_USER} Finder", check=False).returncode:
            if time.monotonic() > deadline:
                raise Failure(f"the guest's desktop did not start within {timeout:.0f} s")
            time.sleep(2)

    def put(self, source: Path, directory: str) -> None:
        if not source.exists():
            raise Failure(f"{source} does not exist")
        directory = guest_relative(directory)
        packer = subprocess.Popen(
            ["tar", "-C", str(source.parent), "-cf", "-", source.name],
            stdout=subprocess.PIPE, env={**os.environ, "COPYFILE_DISABLE": "1"},
        )
        try:
            self.sh(f"mkdir -p {shlex.quote(directory)} && tar -xf - -C {shlex.quote(directory)}", stdin=packer.stdout)
        finally:
            packer.stdout.close()
            packed = packer.wait()
        if packed != 0:
            raise Failure(f"tar could not read {source}")

    def get(self, path: str, directory: Path) -> bool:
        path = guest_relative(path).rstrip("/") or "."
        parent, name = posixpath.split(path)
        if self.sh(f"test -e {shlex.quote(path)}", check=False).returncode != 0:
            log(f"the guest has no {path}")
            return False
        directory.mkdir(parents=True, exist_ok=True)
        packer = subprocess.Popen(
            self.ssh_argv(f"tar -C {shlex.quote(parent or '.')} -cf - {shlex.quote(name)}"),
            stdout=subprocess.PIPE,
        )
        unpacked = subprocess.run(["tar", "-xf", "-", "-C", str(directory)], stdin=packer.stdout, check=False)
        packer.stdout.close()
        if packer.wait() != 0 or unpacked.returncode != 0:
            raise Failure(f"could not copy {path} from the guest")
        return True


def guest_relative(path: str) -> str:
    """A guest path for a shell argument: ~/x becomes x, relative to the home folder."""
    if path in ("~", "~/"):
        return "."
    return path[2:] if path.startswith("~/") else path


def shell_command(words: list) -> str:
    """One word is a shell command line as it stands; several are quoted as arguments."""
    words = words[1:] if words[:1] == ["--"] else words
    return words[0] if len(words) == 1 else quote(words)


def split_spec(spec: str) -> tuple:
    source, separator, target = spec.partition(":")
    if not source:
        raise argparse.ArgumentTypeError(f"{spec!r} names no path")
    return source, (target if separator else None)


def bounded(low: int, high: int, unit: str):
    def parse(text: str) -> int:
        value = int(text)
        if not low <= value <= high:
            raise argparse.ArgumentTypeError(f"{value} {unit} is outside {low}-{high} {unit}")
        return value
    return parse


def golden_name(version: str) -> str:
    return f"{PREFIX}{version}-golden"


def clone_name(version: str) -> str:
    suffix = "".join(random.choices(string.ascii_lowercase + string.digits, k=4))
    return f"{PREFIX}{version}-{time.strftime('%Y%m%d-%H%M%S')}-{suffix}"


def is_clone(name: str) -> bool:
    return name.startswith(PREFIX) and not name.endswith("-golden")


def public_keys(files: list) -> list:
    """Keys for the guest's authorized_keys: the given files, or the keys this Mac's ssh offers by default."""
    keys = []
    if files:
        for path in files:
            keys += path.read_text().splitlines()
    else:
        agent = subprocess.run(["ssh-add", "-L"], capture_output=True, text=True, check=False)
        if agent.returncode == 0:
            keys += agent.stdout.splitlines()
        for name in DEFAULT_IDENTITIES:
            path = Path.home() / ".ssh" / f"{name}.pub"
            if path.is_file():
                keys += path.read_text().splitlines()
    keys = sorted({
        key.strip() for key in keys
        if key.strip().startswith(("ssh-", "ecdsa-", "sk-")) and "-cert-" not in key.split(" ", 1)[0]
    })
    if not keys:
        raise Failure("no public SSH key found; pass --authorized-keys FILE")
    return keys


def golden_setup_script(keys: list) -> str:
    rows = []
    for client_type, client in TCC_CLIENTS:
        for service in TCC_SERVICES:
            rows.append(f"('{service}', {client_type}, '{client}', 2, 0, 1, NULL, 'UNUSED')")
        for target in APPLE_EVENT_TARGETS:
            rows.append(f"('kTCCServiceAppleEvents', {client_type}, '{client}', 2, 0, 1, 0, '{target}')")
    sql = (
        "INSERT OR REPLACE INTO access (service, client_type, client, auth_value, auth_reason, "
        "auth_version, indirect_object_identifier_type, indirect_object_identifier) VALUES\n"
        + ",\n".join(rows) + ";"
    )
    authorized = "\n".join(keys)
    return f"""set -euo pipefail
# The system privacy database can be written only with System Integrity
# Protection off; the Cirrus Labs base images are built with it off.
case "$(csrutil status)" in
  *disabled*) ;;
  *) echo "System Integrity Protection is on in this image; the privacy grants need it off" >&2; exit 3 ;;
esac
mkdir -p ~/.ssh && chmod 700 ~/.ssh
cat >> ~/.ssh/authorized_keys <<'KEYS'
{authorized}
KEYS
sort -u -o ~/.ssh/authorized_keys ~/.ssh/authorized_keys && chmod 600 ~/.ssh/authorized_keys
AGENT="$(realpath /opt/homebrew/bin/tart-guest-agent 2>/dev/null || echo /opt/homebrew/bin/tart-guest-agent)"
# macOS 27 keeps the user's database in a container of tccd.
user_database="$HOME/Library/Application Support/com.apple.TCC/TCC.db"
if [ ! -e "$user_database" ]; then
  user_database="$(sudo find /private/var/containers/Data/ProtectedSystem -user "$USER" \\
    -path '*/com.apple.TCC/TCC.db' -print -quit)"
fi
for database in "/Library/Application Support/com.apple.TCC/TCC.db" "$user_database"; do
  sudo sqlite3 "$database" <<SQL
{sql}
SQL
done
# Keep the desktop awake and unlocked; the base image does most of this.
defaults -currentHost write com.apple.screensaver idleTime 0
sudo pmset -a displaysleep 0 sleep 0 disksleep 0 >/dev/null
sysadminctl -screenLock off -password {GUEST_PASSWORD} 2>/dev/null || true
# Start each clone with an empty desktop: the macOS 26 image reopens the
# Terminal window that was open when it was saved.
defaults write com.apple.loginwindow TALLogoutSavesState -bool false
defaults write com.apple.loginwindow LoginwindowLaunchesRelaunchApps -bool false
pkill -x Terminal || true
sw_vers
sudo sqlite3 "/Library/Application Support/com.apple.TCC/TCC.db" \\
  "SELECT count(*) FROM access WHERE client LIKE '%sshd-keygen-wrapper' AND auth_value = 2"
"""


# macOS 15 and later ask again every 30 days whether a process that holds
# Screen Recording may "bypass the system private window picker", in an
# alert that covers the screen. replayd records when it asked in this file,
# under the responsible process; a date far ahead keeps the alert away.
# The container exists only after the first capture, so take one, dismiss
# the alert, then move the date.
APPROVAL_SCRIPT = """set -eu
approvals="$HOME/Library/Group Containers/group.com.apple.replayd/ScreenCaptureApprovals.plist"
agent="$(realpath /opt/homebrew/bin/tart-guest-agent 2>/dev/null || echo /opt/homebrew/bin/tart-guest-agent)"
screencapture -x /tmp/arcforge-approval.png
rm -f /tmp/arcforge-approval.png
for attempt in 1 2 3 4 5 6 7 8 9 10; do
  sleep 1
  osascript -e 'tell application "System Events" to tell process "UserNotificationCenter" to click button "Allow" of window 1' \\
    >/dev/null 2>&1 && break
done
sleep 2
/usr/bin/python3 - "$approvals" /usr/libexec/sshd-keygen-wrapper "$agent" <<'PYTHON'
import datetime, plistlib, sys
path, clients = sys.argv[1], sys.argv[2:]
try:
    with open(path, "rb") as stream:
        approvals = plistlib.load(stream)
except FileNotFoundError:
    sys.exit(f"replayd wrote no {path}")
now = datetime.datetime.utcnow().replace(microsecond=0)
for client in clients:
    approvals.setdefault(client, {}).update({
        "kScreenCaptureAlertableUsageCount": 1,
        "kScreenCaptureApprovalLastAlerted": now,
        "kScreenCaptureApprovalLastUsed": now,
        "kScreenCapturePrivacyHintDate": datetime.datetime(2100, 1, 1),
        "kScreenCapturePrivacyHintPolicy": 2592000,
    })
with open(path, "wb") as stream:
    plistlib.dump(approvals, stream, fmt=plistlib.FMT_BINARY)
print("screen capture alert postponed for", ", ".join(clients))
PYTHON
"""


def golden(host: Host, options) -> int:
    name = golden_name(options.version)
    image = IMAGES[options.version]
    if host.exists(name):
        if not options.rebuild:
            raise Failure(f"{name} exists; pass --rebuild to replace it")
        host.stop_and_delete(name)
    host.ensure_capacity()
    keys = public_keys(options.authorized_keys)
    started = time.monotonic()
    if options.version in LEGACY_TART:
        release, digest = LEGACY_TART[options.version]
        log(f"cloning {image} into {name} with Tart {release}, which reads its disk layout")
        host.sh(legacy_clone_script(image, name, release, digest), capture=False)
    else:
        log(f"cloning {image} into {name} (pulls the image first if needed)")
        host.tart("clone", image, name, capture=False)
    host.tart(
        "set", name, "--cpu", str(options.cpus), "--memory", str(options.memory * 1024), "--display", DISPLAY,
    )
    try:
        host.start(name)
        ip = host.ip(name, 300)
        log(f"{name} is at {ip}; waiting for the guest agent")
        started_waiting = time.monotonic()
        deadline = started_waiting + 300
        agent = True
        while host.tart("exec", name, "true", check=False).returncode != 0:
            # An image without the agent (macOS 12) is reached with its
            # password once SSH has answered for a minute without the agent.
            if (time.monotonic() - started_waiting > 60
                    and host.guest_password_sh(ip, "true", check=False).returncode == 0):
                agent = False
                log("the guest has no Tart guest agent; setting it up over SSH with its password")
                break
            if time.monotonic() > deadline:
                raise Failure("the Tart guest agent did not answer within 300 s")
            time.sleep(3)
        if agent:
            setup = host.sh(
                "tart exec -i " + shlex.quote(name) + " /bin/bash -s", input=golden_setup_script(keys),
            )
        else:
            setup = host.guest_password_sh(ip, "/bin/bash -s", input=golden_setup_script(keys))
        log("guest setup:\n" + setup.stdout.strip())
        guest = Guest(host, ip)
        guest.wait_for_ssh(120)
        guest.wait_for_desktop(300)
        if postpones_capture_alert(options.version):
            # Over SSH, so that the alert names the SSH session.
            log(guest.sh("/bin/bash -s", input=APPROVAL_SCRIPT).stdout.strip())
        log("SSH with the key works; shutting the guest down")
        guest.sh("sudo shutdown -h now", check=False)
        deadline = time.monotonic() + 180
        while name in host.running():
            if time.monotonic() > deadline:
                host.tart("stop", "--timeout", "30", name, check=False)
                break
            time.sleep(3)
    except BaseException:
        host.stop_and_delete(name)
        raise
    host.sh(f"rm -f \"$HOME/.tart/logs/{name}.log\"", check=False)
    if not options.keep_image:
        # Keep only the golden images: the pulled image, by tag and by
        # digest, is fetched again by the next --rebuild.
        repository = image.rpartition(":")[0]
        for vm in json.loads(host.tart("list", "--source", "oci", "--format", "json").stdout or "[]"):
            if vm["Name"].startswith((repository + ":", repository + "@")):
                host.tart("delete", vm["Name"], check=False)
    log(f"{name} is ready ({time.monotonic() - started:.0f} s)")
    return 0


def run(host: Host, options) -> int:
    golden = golden_name(options.version)
    if not host.exists(golden):
        raise Failure(f"{golden} does not exist on {host.name}; build it with `golden {options.version}`")
    command = shell_command(options.command)
    name = clone_name(options.version)
    results = (options.results or ROOT / "target" / "macos-test-vm" / name).resolve()
    timings = {}
    exit_status = 0
    version = []
    mark = time.monotonic()

    def lap(phase: str) -> None:
        nonlocal mark
        now = time.monotonic()
        timings[phase] = round(now - mark, 1)
        mark = now
        log(f"{phase}: {timings[phase]} s")

    host.ensure_capacity()
    started = time.monotonic()
    host.tart("clone", golden, name)
    keep = options.keep
    try:
        if options.cpus or options.memory or options.disk_size:
            arguments = ["set", name]
            if options.cpus:
                arguments += ["--cpu", str(options.cpus)]
            if options.memory:
                arguments += ["--memory", str(options.memory * 1024)]
            if options.disk_size:
                arguments += ["--disk-size", str(options.disk_size)]
            host.tart(*arguments)
        lap("clone")
        host.start(name)
        guest = Guest(host, host.ip(name, 180))
        guest.wait_for_ssh(180)
        lap("boot_to_ssh")
        guest.wait_for_desktop(180)
        lap("desktop")
        version = guest.sh("sw_vers -productVersion; sw_vers -buildVersion").stdout.split()
        log(f"{name}: macOS {' '.join(version)} at {guest.ip}")
        for spec in options.put:
            source, directory = spec
            guest.put(Path(source).expanduser().resolve(), directory or ".")
        lap("put")
        if command:
            log(f"running: {command}")
            exit_status = guest.sh(
                "/bin/zsh -l -c " + shlex.quote(command), check=False, capture=False, stdin=subprocess.DEVNULL,
            ).returncode
            log(f"exit status {exit_status}")
        lap("command")
        if options.screenshot:
            guest.sh("screencapture -x /tmp/arcforge-vm-screen.png", check=False)
            if guest.get("/tmp/arcforge-vm-screen.png", results):
                (results / "arcforge-vm-screen.png").replace(results / "screen.png")
        for spec in options.get:
            path, directory = spec
            guest.get(path, Path(directory).expanduser() if directory else results)
        lap("get")
        if keep:
            log(f"kept {name}: python3 scripts/macos_test_vm.py --host {host.name} ssh {name}")
    except BaseException:
        keep = keep and not isinstance(sys.exc_info()[1], KeyboardInterrupt)
        raise
    finally:
        if not keep:
            host.stop_and_delete(name)
            lap("delete")
        timings["total"] = round(time.monotonic() - started, 1)
        results.mkdir(parents=True, exist_ok=True)
        (results / "vm.json").write_text(json.dumps({
            "clone": name, "golden": golden, "host": host.name, "macos": version,
            "command": command, "exit_status": exit_status, "kept": keep, "seconds": timings,
        }, indent=2) + "\n")
        log(f"total: {timings['total']} s; results in {results}")
    return exit_status


def ssh(host: Host, options) -> int:
    ip = host.ip(options.name, 10)
    guest = Guest(host, ip)
    command = shell_command(options.command)
    argv = guest.ssh_argv(command or None, tty=not command)
    return subprocess.run(argv, check=False).returncode


def status(host: Host, options) -> int:
    print(host.tart("list").stdout, end="")
    print(host.sh("du -shc \"$HOME\"/.tart/vms/* \"$HOME\"/.tart/cache 2>/dev/null; df -h \"$HOME\" | tail -1",
                  check=False).stdout, end="")
    return 0


def clean(host: Host, options) -> int:
    for name in [vm["Name"] for vm in host.vms() if is_clone(vm["Name"])]:
        log(f"deleting {name}")
        host.stop_and_delete(name)
    return 0


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__.splitlines()[0],
                                     formatter_class=argparse.RawDescriptionHelpFormatter,
                                     epilog="\n".join(__doc__.splitlines()[2:]))
    parser.add_argument("--host", default=os.environ.get("ARCFORGE_VM_HOST"),
                        help="SSH destination of the VM host, or `local` (default: $ARCFORGE_VM_HOST)")
    commands = parser.add_subparsers(dest="action", required=True)

    build = commands.add_parser("golden", help="build the golden image for a macOS version")
    build.add_argument("version", choices=sorted(IMAGES))
    build.add_argument("--rebuild", action="store_true", help="replace an existing golden image")
    build.add_argument("--authorized-keys", type=Path, action="append",
                       help="public keys for the guest (default: ssh-add -L and ssh's default identities)")
    build.add_argument("--cpus", type=bounded(*CPUS, "CPUs"), default=CPUS[0])
    build.add_argument("--memory", type=bounded(*MEMORY_GB, "GB"), default=MEMORY_GB[0], help="GB")
    build.add_argument("--keep-image", action="store_true", help="keep the pulled base image in Tart's cache")

    execute = commands.add_parser("run", help="run a command in a fresh clone of a golden image")
    execute.add_argument("version", choices=sorted(IMAGES))
    execute.add_argument("--put", type=split_spec, action="append", default=[], metavar="SRC[:DIR]",
                         help="copy a file or folder into DIR in the guest (default: its home folder)")
    execute.add_argument("--get", type=split_spec, action="append", default=[], metavar="PATH[:DIR]",
                         help="copy a guest path into DIR here (default: the results folder)")
    execute.add_argument("--results", type=Path,
                         help="results folder (default: target/macos-test-vm/CLONE)")
    execute.add_argument("--screenshot", action="store_true",
                         help="save the guest's screen after the command as screen.png in the results folder")
    execute.add_argument("--keep", action="store_true", help="leave the clone running")
    execute.add_argument("--cpus", type=bounded(*CPUS, "CPUs"))
    execute.add_argument("--memory", type=bounded(*MEMORY_GB, "GB"), help="GB")
    execute.add_argument("--disk-size", type=bounded(50, 64, "GB"),
                         help="increase only the disposable clone's virtual disk to this size in GB")
    execute.add_argument("command", nargs="*", help="after --: the command, run in a login zsh")

    shell = commands.add_parser("ssh", help="open a shell in a running VM")
    shell.add_argument("name")
    shell.add_argument("command", nargs="*", help="after --: a command instead of a shell")

    commands.add_parser("status", help="list the VMs and their disk use")
    commands.add_parser("clean", help="stop and delete clones left behind")

    # Older argparse releases consume the empty command immediately
    # after the version, then reject "-- COMMAND" following --put etc.
    # Keep guest flags, including --keep, out of the host parser.
    argv = sys.argv[1:]
    split = argv.index("--") if "--" in argv else len(argv)
    options = parser.parse_args(argv[:split])
    if guest_args := argv[split + 1:]:
        if options.action not in ("run", "ssh"):
            parser.error(f"{options.action} does not accept a guest command")
        options.command.extend(guest_args)
    if not options.host:
        parser.error("name the VM host with --host or $ARCFORGE_VM_HOST (an SSH destination, or `local`)")
    host = Host(options.host)
    handlers = {"golden": golden, "run": run, "ssh": ssh, "status": status, "clean": clean}
    try:
        return handlers[options.action](host, options)
    except Failure as error:
        log(f"error: {error}")
        return 2


if __name__ == "__main__":
    sys.exit(main())
