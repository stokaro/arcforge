"""Check Orca button announcements and the lifetime of the private session."""

import os
from pathlib import Path
import subprocess
import tempfile
import unittest

from check_x11_form_speech import spoken_button


class SpeechTests(unittest.TestCase):
    def test_spoken_label_across_word_markers(self):
        message = ('<speak><mark name="0:4"/>More <mark name="5:12"/>Options '
                   '<mark name="13:17"/>push <mark name="18:25"/>button.</speak>')
        self.assertTrue(spoken_button(message, "More Options"))
        self.assertFalse(spoken_button(message, "Fewer Options"))

    def test_plain_text_and_role(self):
        self.assertTrue(spoken_button("Fewer Options push button.", "Fewer Options"))
        self.assertFalse(spoken_button("Fewer Options entry", "Fewer Options"))
        self.assertFalse(spoken_button("More Options", "More Options"))

    def test_markup_is_not_speech(self):
        self.assertFalse(spoken_button('<speak><mark name="More Options"/>push button</speak>', "More Options"))
        self.assertFalse(spoken_button('<speak>More Options push button', "More Options"))

    @unittest.skipUnless(os.name == "posix", "The X11 replay uses Bash")
    def test_speech_runtime_detaches_only_its_portal_and_keeps_replay_status(self):
        replay = Path(__file__).with_name("run_linux_desktop_replay.sh")
        for result in (0, 23):
            with self.subTest(result=result), tempfile.TemporaryDirectory() as name:
                root = Path(name)
                runtime = root / "speech"
                # Exercise the outer script and its EXIT trap without opening a
                # display or running a real D-Bus session or unmount command.
                commands = {
                    "mktemp": 'mkdir "$TEST_RUNTIME" && echo "$TEST_RUNTIME"',
                    "Xvfb": "exit 0",
                    "timeout": "exit 0",
                    "dbus-run-session": f'mkdir "$XDG_RUNTIME_DIR/doc"; exit {result}',
                    "fusermount3": 'test -d "$2" && echo "$@" > "$TEST_RUNTIME.args"',
                    "fusermount": "exit 1",
                    # Simulate a still-busy directory on both exit paths.
                    "rm": ('test -f "$TEST_RUNTIME.args" && echo "$@" > "$TEST_RUNTIME.busy"\n'
                           'exit 1'),
                }
                for command, body in commands.items():
                    script = root / command
                    script.write_text(f"#!/bin/sh\n{body}\n", encoding="utf-8")
                    script.chmod(0o700)
                run = subprocess.run(
                    ["bash", replay, "x11", "app", root / "output", "source", "check_x11_form_speech.py"],
                    env={"PATH": f"{root}:/usr/bin:/bin", "TEST_RUNTIME": str(runtime)},
                    timeout=10, capture_output=True, text=True,
                )
                self.assertEqual(run.returncode, result, run.stderr)
                self.assertTrue((root / "speech.args").exists(), "Portal was not detached before cleanup")
                self.assertEqual((root / "speech.args").read_text().strip(), f"-uz {runtime}/doc")
                cleanup = (root / "speech.busy").read_text().strip()
                self.assertIn("--one-file-system", cleanup)
                self.assertTrue(cleanup.endswith(f" -- {runtime}"), cleanup)
                self.assertIn("could not remove the speech runtime", run.stderr)
