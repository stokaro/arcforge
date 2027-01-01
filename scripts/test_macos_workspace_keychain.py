"""Guard the disposable Keychain replay without accessing a real store."""
import os
from pathlib import Path
import signal
import sys
import tempfile
import unittest
from unittest.mock import patch

import check_macos_workspace_keychain as keys


class ReplayTests(unittest.TestCase):
    def setUp(self):
        self.original = ["/example/first keychain", "/example/another"]
        self.active = self.original[:]
        self.default = self.original[:1]
        self.calls = []
        self.phases = []

        def intercept(*args):
            command = args[0]
            self.calls.append(command)
            if command in ("list-keychains", "default-keychain"):
                items = self.active if command == "list-keychains" else self.default
                if "-s" in args:
                    items[:] = args[args.index("-s") + 1:]
                return items[:]
            if command == "create-keychain":
                self.temp = args[-1]
                self.assertTrue(self.temp.startswith("/private/tmp/ArcForgeReplay-"))
                self.assertTrue(self.temp.endswith("/Workspace.keychain-db"))
                self.active.append(self.temp)
            else:
                self.assertIn(command, ["lock-keychain", "unlock-keychain", "delete-keychain"])
                self.assertEqual(self.temp, args[-1])
            return []

        def keyboard(argv, env, check):
            self.assertEqual(argv, ["driver", "app", "--workspace-keychain", "out"])
            self.assertEqual(env["REPLAY_KEYCHAIN"], self.temp)
            self.assertEqual(self.active, [self.temp])
            self.assertEqual(self.default, [self.temp])
            self.phases.append(env["KEYCHAIN_PHASE"])
            return 0

        self.controls = {"kern.hv_vmm_present": "1", "hw.model": "VirtualMac2,1"}
        for mock in (
            patch.dict(os.environ, {"ARCFORGE_DISPOSABLE_MAC": "1"}),
            patch.object(keys, "sysctl", side_effect=self.controls.__getitem__),
            patch.object(keys, "security", side_effect=intercept),
            patch.object(keys, "invoke", side_effect=keyboard),
            patch.object(keys, "quiet_siri", side_effect=lambda: self.calls.append("quiet")),
            patch("builtins.print"),
            patch.object(keys.Path, "is_file", return_value=True),
            patch.object(keys.tempfile, "TemporaryDirectory"),
        ):
            mock.start()
            self.addCleanup(mock.stop)
        keys.tempfile.TemporaryDirectory.return_value.__enter__.return_value = "/private/tmp/ArcForgeReplay-test"

    def test_requires_opt_in_and_both_virtual_mac_checks(self):
        for opt_in, vm, model in (("0", "1", "VirtualMac"), ("1", "0", "VirtualMac"), ("1", "1", "Mac")):
            with self.subTest(opt_in=opt_in, vm=vm, model=model):
                os.environ["ARCFORGE_DISPOSABLE_MAC"] = opt_in
                self.controls.update({"kern.hv_vmm_present": vm, "hw.model": model})
                with self.assertRaises(SystemExit):
                    keys.replay("app", "driver", "out")
                self.assertEqual(self.calls, [])

    def assert_restored(self):
        self.assertEqual(self.active, self.original)
        self.assertEqual(self.default, self.original[:1])
        self.assertEqual(self.calls.count("delete-keychain"), 1)

    def test_only_the_fixture_is_locked_and_removed(self):
        keys.replay("app", "driver", "out")
        self.assertEqual(self.phases, ["remember", "locked", "forget", "replace", "activity"])
        self.assertEqual([op for op in self.calls if op in ("lock-keychain", "unlock-keychain")],
                         ["unlock-keychain", "lock-keychain", "unlock-keychain"])
        self.assert_restored()

    def test_failed_driver_restores_the_original_configuration(self):
        keys.invoke.side_effect = [0, 1]
        with self.assertRaisesRegex(RuntimeError, "locked"):
            keys.replay("app", "driver", "out")
        self.assert_restored()

    def test_extra_store_stops_before_another_driver_can_run(self):
        run = keys.invoke.side_effect

        def changed(*args, **kwargs):
            result = run(*args, **kwargs)
            self.active.append(self.original[0])
            return result

        keys.invoke.side_effect = changed
        with self.assertRaisesRegex(RuntimeError, "only user keychain"):
            keys.replay("app", "driver", "out")
        self.assertEqual(self.phases, ["remember"])
        self.assert_restored()

    def test_creation_failure_restores_the_original_configuration(self):
        action = keys.security.side_effect

        def failed(*args):
            result = action(*args)
            if args[0] == "create-keychain":
                raise RuntimeError("creation interrupted")
            return result

        keys.security.side_effect = failed
        with self.assertRaisesRegex(RuntimeError, "creation interrupted"):
            keys.replay("app", "driver", "out")
        self.assert_restored()
        self.assertEqual(self.phases, [])

    def test_signals_during_setup_and_cleanup_still_restore_the_guest(self):
        action = keys.security.side_effect

        def interrupt(*args):
            result = action(*args)
            if args[0] == "create-keychain" or "-s" in args:
                signal.getsignal(signal.SIGTERM)(signal.SIGTERM, None)
            return result

        keys.security.side_effect = interrupt
        previous = signal.getsignal(signal.SIGTERM)
        with self.assertRaises(SystemExit) as result:
            keys.replay("app", "driver", "out")
        self.assertEqual(result.exception.code, 143)
        self.assertEqual(signal.getsignal(signal.SIGTERM), previous)
        self.assert_restored()
        self.assertEqual(self.phases, [])

    def test_detects_ineffective_restoration_even_after_a_replay_failure(self):
        action = keys.security.side_effect

        def unchanged(*args):
            if args[0] == "list-keychains" and self.original[0] in args:
                return []
            return action(*args)

        keys.security.side_effect = unchanged
        keys.invoke.side_effect = [1]
        with self.assertRaisesRegex(RuntimeError, "Could not restore"):
            keys.replay("app", "driver", "out")

    def test_an_unconfirmed_shutdown_never_reconnects_the_original_store(self):
        keys.invoke.side_effect = keys.IncompleteShutdown()
        with self.assertRaisesRegex(RuntimeError, "Could not restore"):
            keys.replay("app", "driver", "out")
        self.assertEqual(self.active, [self.temp])
        self.assertEqual(self.default, [self.temp])
        self.assertNotIn("delete-keychain", self.calls)


class DriverTests(unittest.TestCase):
    def test_failure_does_not_forward_paths(self):
        script = "import sys; print('/private/fixture', file=sys.stderr); sys.exit(1)"
        with patch.object(keys.subprocess, "Popen", wraps=keys.subprocess.Popen) as spawn, \
                patch.object(keys, "members", return_value=[]):
            self.assertEqual(keys.invoke([sys.executable, "-c", script], {}, lambda: None), 1)
        self.assertEqual(spawn.call_args.kwargs["stderr"], keys.subprocess.DEVNULL)
        self.assertEqual(spawn.call_args.kwargs["stdout"], keys.subprocess.DEVNULL)

    def test_timeout_removes_a_stalled_driver_and_its_child(self):
        with tempfile.TemporaryDirectory() as root:
            marker = Path(root) / "child"
            script = """
import os, subprocess, sys, time
from pathlib import Path
child = subprocess.Popen([sys.executable, "-c", "import os, time; os.setpgrp(); time.sleep(20)"])
Path(sys.argv[1]).write_text(f"{os.getpid()} {child.pid}")
time.sleep(20)
"""
            with self.assertRaisesRegex(RuntimeError, "Timed out"):
                keys.invoke([sys.executable, "-c", script, str(marker)], {}, lambda: None, timeout=1.5)
            parent, child = map(int, marker.read_text().split())
            self.assertNotIn(child, list(keys.members(parent)))
            with self.assertRaises(ProcessLookupError):
                os.kill(parent, 0)
