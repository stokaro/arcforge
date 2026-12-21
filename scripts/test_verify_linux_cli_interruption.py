"""The interruption test needs one pinned runtime and must expose Docker failures."""

from contextlib import redirect_stderr
import io
import subprocess
import unittest
from unittest.mock import patch

import verify_linux_cli_interruption as probe


MISSING = subprocess.CompletedProcess([], 1, "", "image missing")
PRESENT = subprocess.CompletedProcess([], 0, "sha256:example\n", "")


class RuntimeTest(unittest.TestCase):
    def test_create_failure_keeps_the_daemon_message(self):
        error = subprocess.CalledProcessError(1, ["docker", "create"], stderr="CPU quota is not available")
        with (patch.object(subprocess, "run", side_effect=error) as run,
              redirect_stderr(io.StringIO()) as log, self.assertRaises(subprocess.CalledProcessError)):
            probe.docker("worker", "create", "example")
        self.assertIn("CPU quota is not available", log.getvalue())
        run.assert_called_once()

    def test_local_image_needs_no_registry(self):
        with patch.object(probe, "docker", return_value=PRESENT) as docker:
            self.assertEqual(probe.runtime_image("worker"), probe.UBUNTU)
        docker.assert_called_once_with("worker", "image", "inspect", probe.UBUNTU, check=False)

    def test_mirror_must_supply_the_same_digest(self):
        limit = subprocess.CompletedProcess([], 1, "", "pull rate limit")
        with (patch.object(probe, "docker", side_effect=[MISSING, MISSING, limit, PRESENT]) as docker,
              redirect_stderr(io.StringIO()) as log):
            image = probe.runtime_image("worker")
        self.assertEqual(image, "mirror.gcr.io/library/" + probe.UBUNTU)
        self.assertIn("pull rate limit", log.getvalue())
        self.assertEqual([call.args for call in docker.call_args_list[-2:]], [
            ("worker", "pull", probe.UBUNTU),
            ("worker", "pull", image),
        ])

    def test_no_runtime_is_a_failure_before_starting_the_cli(self):
        with (patch.object(probe, "docker", return_value=MISSING) as docker,
              redirect_stderr(io.StringIO()) as log, self.assertRaises(RuntimeError)):
            probe.runtime_image("worker")
        self.assertIn(probe.UBUNTU, log.getvalue())
        self.assertIn("mirror.gcr.io", log.getvalue())
        self.assertFalse(any(call.args[1] == "create" for call in docker.call_args_list))
