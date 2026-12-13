import os
from pathlib import Path
import stat
import struct
import tempfile
import unittest
import zipfile

import verify_editor_extraction as editor


class EditorExtractionTests(unittest.TestCase):
    source_utc = 1_768_473_000
    editor_utc = 1_768_473_004
    added_utc = 1_000
    members = (
        ("Documents/", b"", 0o750),
        ("Documents/Guide.txt", b"Edited guide\n", 0o644),
        ("Documents/Old.txt", b"Restored by Undo\n", 0o640),
        ("Index.txt", b"Renamed\n", 0o600),
        ("Agenda.txt", b"Added\n", 0o644),
    )

    def setUp(self):
        directory = Path(self.enterContext(tempfile.TemporaryDirectory()))
        self.archive = directory / "saved.zip"
        self.destination = directory / "extracted"
        self.destination.mkdir()

    def build(self, *, default_modes=False, wrong_host=None):
        times = {"Documents/Guide.txt": self.editor_utc, "Agenda.txt": self.added_utc}
        with zipfile.ZipFile(self.archive, "w") as archive:
            for name, payload, mode in self.members:
                is_directory = name.endswith("/")
                path = self.destination / name
                if is_directory:
                    path.mkdir()
                else:
                    path.write_bytes(payload)
                if default_modes:
                    mode = 0o755 if is_directory else 0o644
                kind = stat.S_IFDIR if is_directory else stat.S_IFREG
                member = zipfile.ZipInfo(name)
                member.create_system = 0 if name == wrong_host else 3
                member.external_attr = (kind | mode) << 16
                utc = times.get(name, self.source_utc)
                member.extra = struct.pack("<HHBI", 0x5455, 5, 1, utc)
                archive.writestr(member, payload)
                if os.name == "posix":
                    path.chmod(mode)
        for name, _, _ in self.members:
            utc = times.get(name, self.source_utc)
            os.utime(self.destination / name, (utc, utc))

    def verify(self):
        editor.verify(self.archive, self.destination, self.source_utc, self.editor_utc, self.added_utc)

    def test_exact_payload_and_metadata_pass(self):
        self.build()
        self.verify()

    def test_changed_payload_is_refused(self):
        self.build()
        (self.destination / "Documents/Guide.txt").write_bytes(b"Another edit\n")
        with self.assertRaisesRegex(SystemExit, "unexpected extracted bytes for Documents/Guide.txt"):
            self.verify()

    def test_changed_time_is_refused(self):
        self.build()
        os.utime(self.destination / "Index.txt", (self.editor_utc, self.editor_utc))
        with self.assertRaisesRegex(SystemExit, "unexpected extracted modification time for Index.txt"):
            self.verify()

    def test_extra_output_is_refused(self):
        self.build()
        (self.destination / "Unexpected.txt").touch()
        with self.assertRaisesRegex(SystemExit, "the extracted hierarchy differs"):
            self.verify()

    @unittest.skipUnless(os.name == "posix", "requires POSIX mode bits")
    def test_matching_default_modes_are_refused(self):
        self.build(default_modes=True)
        with self.assertRaisesRegex(SystemExit, "ZIP.*permissions for Documents"):
            self.verify()

    @unittest.skipUnless(os.name == "posix", "requires POSIX mode bits")
    def test_a_non_unix_member_cannot_disable_the_mode_check(self):
        self.build(wrong_host="Documents/")
        with self.assertRaisesRegex(SystemExit, "ZIP.*permissions for Documents"):
            self.verify()

    @unittest.skipUnless(os.name == "posix", "requires POSIX mode bits")
    def test_the_extracted_directory_must_keep_its_mode(self):
        self.build()
        (self.destination / "Documents").chmod(0o755)
        with self.assertRaisesRegex(SystemExit, "unexpected extracted permissions for Documents"):
            self.verify()
