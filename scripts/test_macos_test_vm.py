"""Tests for the parts of macos_test_vm.py that run without a VM host."""

import hashlib
import io
import os
from pathlib import Path
import subprocess
import sys
import tarfile
import tempfile
import unittest
from unittest.mock import call, patch

sys.path.insert(0, str(Path(__file__).resolve().parent))

import macos_test_vm as vm  # noqa: E402

# A stand-in for Tart 2.31.0: `clone IMAGE NAME` makes the VM folder in
# $TART_HOME/vms, as Tart does.
FAKE_TART = """#!/bin/sh
case "$1" in
  --version) echo 2.31.0 ;;
  clone) mkdir -p "$TART_HOME/vms/$3" && echo "$2" > "$TART_HOME/vms/$3/config.json" ;;
  *) exit 64 ;;
esac
"""


def fake_release() -> bytes:
    buffer = io.BytesIO()
    with tarfile.open(fileobj=buffer, mode="w:gz") as archive:
        data = FAKE_TART.encode()
        member = tarfile.TarInfo("tart.app/Contents/MacOS/tart")
        member.size = len(data)
        member.mode = 0o755
        archive.addfile(member, io.BytesIO(data))
    return buffer.getvalue()


class ImageTests(unittest.TestCase):
    def test_guest_arguments_after_vm_options_stay_with_the_command(self):
        argv = ["macos_test_vm.py", "--host", "test-host", "run", "27", "--put", "a file",
                "--disk-size", "60", "--", "python3", "-B", "check.py", "--keep", "x y"]
        with patch.object(sys, "argv", argv), patch.object(vm, "Host"), patch.object(vm, "run") as run:
            vm.main()
        options = run.call_args.args[1]
        self.assertEqual(options.version, "27")
        self.assertEqual(options.disk_size, 60)
        self.assertFalse(options.keep)
        self.assertEqual(options.command, ["python3", "-B", "check.py", "--keep", "x y"])

    def test_expanding_the_disk_only_sets_the_clone_and_cleans_up_on_failure(self):
        with tempfile.TemporaryDirectory() as output:
            argv = ["macos_test_vm.py", "--host", "test-host", "run", "27",
                    "--results", output, "--disk-size", "60", "--", "true"]
            with patch.object(sys, "argv", argv), patch.object(vm, "Host") as make_host, \
                    patch.object(vm, "log"):
                host = make_host.return_value
                host.name = "test-host"
                host.start.side_effect = vm.Failure("simulated boot failure")
                self.assertEqual(vm.main(), 2)
            name = host.start.call_args.args[0]
            self.assertTrue(vm.is_clone(name))
            self.assertEqual(host.tart.call_args_list, [
                call("clone", vm.golden_name("27"), name),
                call("set", name, "--disk-size", "60"),
            ])
            host.stop_and_delete.assert_called_once_with(name)

    def test_every_version_has_a_cirrus_labs_base_image(self):
        self.assertEqual(sorted(vm.IMAGES), ["12", "13", "14", "15", "26", "27"])
        self.assertEqual(vm.IMAGES["12"], "ghcr.io/cirruslabs/macos-monterey-base:latest")
        self.assertEqual(vm.IMAGES["13"], "ghcr.io/cirruslabs/macos-ventura-base:latest")
        self.assertEqual(vm.IMAGES["14"], "ghcr.io/cirruslabs/macos-sonoma-base:latest")
        self.assertEqual(vm.golden_name("12"), "arcforge-macos12-golden")

    def test_golden_images_are_not_clones(self):
        self.assertFalse(vm.is_clone(vm.golden_name("13")))
        self.assertTrue(vm.is_clone(vm.clone_name("13")))

    def test_only_the_disk_v1_image_needs_the_older_tart(self):
        self.assertEqual(sorted(vm.LEGACY_TART), ["12"])
        release, digest = vm.LEGACY_TART["12"]
        self.assertEqual(release, "2.31.0")
        self.assertRegex(digest, r"^[0-9a-f]{64}$")

    def test_the_capture_alert_is_postponed_from_macos_15(self):
        self.assertEqual([version for version in vm.IMAGES if vm.postpones_capture_alert(version)], ["15", "26", "27"])


class LegacyCloneTests(unittest.TestCase):
    """The script runs in sh with a stand-in curl that serves a fake Tart."""

    def run_script(self, digest_of=None):
        folder = tempfile.TemporaryDirectory()
        self.addCleanup(folder.cleanup)
        home = Path(folder.name)
        release = fake_release()
        served = home / "served.tar.gz"
        served.write_bytes(release)
        bin_dir = home / "bin"
        bin_dir.mkdir()
        curl = bin_dir / "curl"
        # curl -fsSL -o FILE URL: copy the fake release to FILE.
        curl.write_text(f'#!/bin/sh\ncp "{served}" "$3"\n')
        curl.chmod(0o755)
        digest = hashlib.sha256(digest_of if digest_of is not None else release).hexdigest()
        script = vm.legacy_clone_script(vm.IMAGES["12"], "arcforge-macos12-golden", "2.31.0", digest)
        result = subprocess.run(
            ["/bin/sh", "-c", script], capture_output=True, text=True, check=False,
            env={**os.environ, "HOME": str(home), "PATH": f"{bin_dir}:{os.environ['PATH']}"},
        )
        return home, result

    def test_clones_with_the_older_tart_and_moves_the_vm_into_the_tart_home(self):
        home, result = self.run_script()
        self.assertEqual(result.returncode, 0, result.stderr)
        config = home / ".tart/vms/arcforge-macos12-golden/config.json"
        self.assertEqual(config.read_text().strip(), vm.IMAGES["12"])
        self.assertFalse((home / ".tart/legacy-pull").exists())

    def test_a_release_with_another_digest_is_not_run(self):
        home, result = self.run_script(digest_of=b"another release")
        self.assertNotEqual(result.returncode, 0)
        self.assertFalse((home / ".tart/vms/arcforge-macos12-golden").exists())
        self.assertFalse((home / ".tart/legacy-pull").exists())

    def test_names_the_release_and_the_image(self):
        script = vm.legacy_clone_script("ghcr.io/x/y:latest", "vm", "2.31.0", "0" * 64)
        self.assertIn("https://github.com/openai/tart/releases/download/2.31.0/tart.tar.gz", script)
        self.assertIn('TART_HOME="$work/home" "$legacy" clone ghcr.io/x/y:latest vm', script)


class PasswordSshTests(unittest.TestCase):
    def test_password_route_turns_batch_mode_and_keys_off_before_the_shared_options(self):
        host = vm.Host("local")
        with patch.object(vm.subprocess, "run") as run:
            run.return_value = subprocess.CompletedProcess([], 0, "", "")
            host.guest_password_sh("192.168.64.9", "true")
        script = run.call_args.args[0][-1]
        self.assertLess(script.index("BatchMode=no"), script.index("BatchMode=yes"))
        self.assertLess(script.index("PubkeyAuthentication=no"), script.index("admin@192.168.64.9"))
        self.assertIn("SSH_ASKPASS_REQUIRE=force", script)


if __name__ == "__main__":
    unittest.main()
