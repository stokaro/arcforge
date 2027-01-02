"""Verify the encryption of signed macOS packages, and that the workflows use it."""

import base64
import os
from pathlib import Path
import re
import tempfile
import unittest

import sealed_artifact

WORKFLOWS = Path(__file__).resolve().parents[1] / ".github/workflows"
IDENTITY = {sealed_artifact.SECRET: base64.encodebytes(bytes(range(256)) * 8).decode()}


class SealTests(unittest.TestCase):
    def setUp(self):
        temporary = tempfile.TemporaryDirectory()
        self.addCleanup(temporary.cleanup)
        self.root = Path(temporary.name)
        self.sources = [self.root / "ArcForge 1.zip", self.root / "ArcForge 1.zip.sha256"]
        self.sources[0].write_bytes(b"paid edition " * 300_000)
        self.sources[1].write_bytes(b"")
        self.sealed = self.root / "macos.sealed"
        sealed_artifact.seal(self.sources, self.sealed, IDENTITY)
        self.output = self.root / "dist"

    def test_the_files_come_back_and_are_not_readable_in_between(self):
        self.assertNotIn(b"paid edition", self.sealed.read_bytes())
        self.assertNotIn(b"ArcForge", self.sealed.read_bytes())
        names = sealed_artifact.unseal(self.sealed, self.output, IDENTITY)
        self.assertEqual(names, [path.name for path in self.sources])
        self.assertEqual(sorted(path.name for path in self.output.iterdir()), sorted(names))
        for path in self.sources:
            self.assertEqual((self.output / path.name).read_bytes(), path.read_bytes())

    def test_line_breaks_in_the_secret_do_not_matter(self):
        one_line = {sealed_artifact.SECRET: IDENTITY[sealed_artifact.SECRET].replace("\n", "")}
        self.assertEqual(len(sealed_artifact.unseal(self.sealed, self.output, one_line)), 2)

    def test_the_same_files_are_sealed_differently_each_time(self):
        again = self.root / "again.sealed"
        sealed_artifact.seal(self.sources, again, IDENTITY)
        self.assertNotEqual(again.read_bytes(), self.sealed.read_bytes())

    def test_another_identity_opens_nothing(self):
        other = {sealed_artifact.SECRET: base64.b64encode(b"\1" * 2048).decode()}
        with self.assertRaisesRegex(ValueError, "another identity"):
            sealed_artifact.unseal(self.sealed, self.output, other)
        self.assertEqual(list(self.output.iterdir()), [])

    def test_a_changed_or_short_file_is_refused(self):
        content = bytearray(self.sealed.read_bytes())
        content[len(content) // 2] ^= 1
        for broken in (bytes(content), self.sealed.read_bytes()[:-1], b"", b"PK\3\4" * 100):
            self.sealed.write_bytes(broken)
            with self.assertRaises(ValueError):
                sealed_artifact.unseal(self.sealed, self.output, IDENTITY)
            self.assertEqual(list(self.output.iterdir()), [])

    def test_nothing_is_sealed_without_an_identity(self):
        target = self.root / "open.sealed"
        for value in ("", "c2hvcnQ=", "not base64!"):
            with self.assertRaises(ValueError):
                sealed_artifact.seal(self.sources, target, {sealed_artifact.SECRET: value})
            self.assertFalse(target.exists())

    def test_existing_files_are_kept(self):
        self.output.mkdir()
        (self.output / self.sources[1].name).write_bytes(b"mine")
        with self.assertRaisesRegex(ValueError, "already exists"):
            sealed_artifact.unseal(self.sealed, self.output, IDENTITY)
        self.assertEqual([path.name for path in self.output.iterdir()], [self.sources[1].name])
        with self.assertRaisesRegex(ValueError, "already exists"):
            sealed_artifact.seal(self.sources, self.sealed, IDENTITY)

    def test_only_regular_files_are_sealed(self):
        link = self.root / "link"
        link.symlink_to(self.sources[0])
        for path in (link, self.root, self.root / "missing"):
            with self.assertRaises(ValueError):
                sealed_artifact.seal([path], self.root / "other.sealed", IDENTITY)


def steps(workflow):
    """The text of each step, from its dash to the next one."""
    return re.split(r"(?m)^      - ", (WORKFLOWS / workflow).read_text())[1:]


class WorkflowTests(unittest.TestCase):
    """The repository is public, and so is everything that upload-artifact takes."""

    # A folder or a pattern that can hold a macOS package.
    PACKAGES = re.compile(r"env\.DIST|\bdist/|macos-direct/")

    def uploads(self, workflow):
        found = []
        for step in steps(workflow):
            if "uses: actions/upload-artifact@" in step:
                path = re.search(r"(?m)^          path: (?:\|\n((?:            .*\n)+)|(.*))", step)
                found.append((step, (path[1] or path[2]).split("\n")))
        self.assertTrue(found)
        return found

    def test_packages_of_a_signed_run_are_uploaded_only_sealed(self):
        open_uploads = 0
        for step, paths in self.uploads("ci.yml"):
            paths = [path for path in paths if self.PACKAGES.search(path) and not path.endswith(".evidence.json")]
            if paths:
                open_uploads += 1
                self.assertRegex(step, r"(?m)^        if: .*!inputs\.sign_macos", step)
        # The six native targets, and the universal bundle.
        self.assertEqual(open_uploads, 2)

    def test_the_release_keeps_no_open_macos_package(self):
        for step, paths in self.uploads("release.yml"):
            self.assertTrue(all(path.endswith(".sealed") for path in paths if path), step)

    def test_the_gui_evidence_leaves_out_the_app(self):
        for step, paths in self.uploads("ci.yml"):
            if re.search(r"(?m)^          name: native-gui-\$", step):
                break
        else:
            self.fail("no native GUI evidence")
        self.assertTrue(any(path.strip().startswith("!") and path.endswith("/open-documents/bundle/**") for path in paths))

    def test_each_job_that_needs_the_packages_opens_the_sealed_ones(self):
        for workflow, jobs in (("ci.yml", 4), ("release.yml", 1)):
            text = (WORKFLOWS / workflow).read_text()
            self.assertEqual(text.count("sealed_artifact.py open --directory dist"), jobs)

    def test_sealed_packages_are_downloaded_outside_the_checkout(self):
        """An untracked file makes the source dirty, and the universal bundle refuses that."""
        for workflow, jobs in (("ci.yml", 4), ("release.yml", 1)):
            downloads = [step for step in steps(workflow) if re.search(r"(?m)^          pattern: sealed-", step)]
            self.assertEqual(len(downloads), jobs)
            for step in downloads:
                self.assertRegex(step, r"(?m)^          path: \$\{\{ runner\.temp \}\}/sealed$")


if __name__ == "__main__":
    unittest.main()
