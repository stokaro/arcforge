"""Check the evidence inputs independently of the desktop being exercised."""

import base64
import csv
from email.message import EmailMessage
import hashlib
import io
from pathlib import Path
import random
import shutil
import tempfile
import unittest
from unittest.mock import patch
from zipfile import BadZipFile, ZIP_STORED, ZipFile

import macos_workspace as workspace


class ReplayStatusTest(unittest.TestCase):
    def test_every_replay_reports_its_status_before_the_next_command(self):
        # The driver deliberately collects evidence after failures with
        # errexit off. Even a successful echo would overwrite $?.
        driver = Path(__file__).with_name("check_macos_full_integration.sh").read_text()
        calls = driver[driver.index("for appearance in light dark; do"):].splitlines()
        checked = set()
        for index, line in enumerate(calls):
            call = line.strip()
            if call.startswith("check_result "):
                continue
            if call.startswith(("check_", "bash scripts/check_macos_workspace_operation.sh ")):
                self.assertTrue(calls[index + 1].strip().startswith('check_result "$?" "'), call)
                checked.add(call)
        expected = {"check_flat", "check_empty_folder", "check_extraction_presets",
                    "check_protection", "check_creation", "check_direct", "check_members",
                    "check_additions", "check_comment", "check_inside", "check_movement",
                    "check_collection", "check_policies", "check_relocation", "check_forks",
                    "check_updates", "check_trash", "check_preferences"}
        self.assertFalse(expected - checked)


class OpeningInputsTest(unittest.TestCase):
    def test_missing_part_alternate_reader_and_base_image_are_independent(self):
        with tempfile.TemporaryDirectory() as folder:
            root = Path(folder) / "Archive fixtures"
            workspace.prepare_sidecars(root)
            self.assertEqual((root / workspace.SOURCE).read_bytes(), workspace.notes())
            for i in range(1, 4):
                name = f"Survey.part{i}.rar"
                placed = (root / "Elsewhere" if i == 2 else root) / name
                self.assertEqual(placed.read_bytes(), (
                    workspace.FIXTURES / f"rars/rar50/multivol.part{i}.rar").read_bytes())
            self.assertFalse((root / "Survey.part2.rar").exists())
            cover = (root / "Cover.png").read_bytes()
            with ZipFile(io.BytesIO(cover)) as archive:
                self.assertEqual(archive.namelist(), ["Caption.txt"])
                self.assertEqual(archive.read("Caption.txt"), b"An alpine lake.\n")
                offset = archive.getinfo("Caption.txt").header_offset
                self.assertEqual(cover[:offset], workspace.color_study_png())
            layers = (root / "Albums.bin").read_bytes()
            with ZipFile(io.BytesIO(layers)) as archive:
                self.assertEqual(archive.namelist(), ["Index.txt"])
                self.assertEqual(archive.read("Index.txt"), b"Album index.\n")
                prefix = layers[:archive.getinfo("Index.txt").header_offset]
                rar = (workspace.FIXTURES / "rars/rar50/multifile.rar").read_bytes()
                self.assertEqual(prefix[:3], b"MZ\x90")
                self.assertEqual(prefix[3:4096], bytes(4093))
                self.assertEqual(prefix[4096:], rar)
            base = (root / "Elsewhere/Base.wim").read_bytes()
            delta = (root / "Update.wim").read_bytes()
            self.assertNotEqual(base, delta)
            for content in [base, delta]:
                self.assertEqual(content[:8], b"MSWIM\x00\x00\x00")


class SplitSetTest(unittest.TestCase):
    @unittest.skipUnless(shutil.which("7zz"), "needs the independent 7-Zip reader")
    def test_an_ordinary_zip_and_an_unrelated_z01_are_not_a_volume_set(self):
        with tempfile.TemporaryDirectory() as folder:
            root = Path(folder)
            archive = root / "Alpine prints (2).zip"
            with ZipFile(archive, "w") as writer:
                writer.writestr("Print/", b"")
            with archive.with_suffix(".z01").open("xb") as file:
                file.truncate(32 * 1024**2)
            with patch.object(workspace, "check_split_members"):
                with self.assertRaisesRegex(ValueError, "both ZIP volumes"):
                    workspace.check_split(root)

    def test_independent_reader_checks_every_path_and_member_in_the_large_split_set(self):
        names = ["Print", "Print/Session 00"] + [
            f"Print/Session 00/Alpine lake, evening light and clouds over the mountain ridge {i:04}.raw"
            for i in range(2)
        ]
        data = [random.Random(i).randbytes(220) for i in range(2)]

        def verify(paths, content):
            listing = [f"Path = {path}\nFolder = {'-' if path.endswith('.raw') else '+'}\n"
                       f"Size = {220 if path.endswith('.raw') else 0}\n\n" for path in paths]
            workspace.check_split_members(io.StringIO("".join(listing)), io.BytesIO(content), 1, 2)

        verify(names, b"".join(data))
        verify(names[:2] + names[2:][::-1], b"".join(data[::-1]))
        for paths, content in [
            (names, data[1] + data[0]),
            (names, b"".join(data)[:-1]),
            (names, b"".join(data) + b"x"),
            (names[:-1], data[0]),
            (names[1:], b"".join(data)),
            (names + names[-1:], b"".join(data) + data[1]),
            (names + ["Print/Session 01"], b"".join(data)),
        ]:
            with self.assertRaises(ValueError):
                verify(paths, content)


class InstallerTest(unittest.TestCase):
    def setUp(self):
        directory = tempfile.TemporaryDirectory()
        self.addCleanup(directory.cleanup)
        self.root = Path(directory.name)

    def test_installer_replay_checks_each_link_and_the_installed_bundle(self):
        root = self.root / "installers"
        current = root / "Original/ArcForge.app"
        moved = root / "Moved/ArcForge.app"
        executable = Path("Contents/MacOS/afc")
        (current / executable).parent.mkdir(parents=True)
        (current / executable).write_bytes(b"tool")
        (current / executable).chmod(0o755)
        name = "ArcForgeSpotlight.mdimporter"
        source = current / "Contents/PlugIns" / name
        source.mkdir(parents=True)
        (source / "manifest").write_bytes(b"info")
        (root / "Moved").mkdir()
        workspace.prepare_installer_home(root)
        home = root / "Home"
        link = home / ".local/bin/afc"
        installed = home / "Library/Spotlight" / name

        def check(state):
            workspace.check_installers(root, state)

        check("absent")
        with self.assertRaises(FileExistsError):
            workspace.prepare_installer_home(root)
        with self.assertRaises(ValueError):
            check("installed")
        link.symlink_to(current / executable)
        check("installed")
        with self.assertRaises(ValueError):
            check("absent")
        current.rename(moved)
        check("stale")
        with self.assertRaises(ValueError):
            check("repaired")
        link.unlink()
        with self.assertRaises(ValueError):
            check("stale")
        link.symlink_to(moved / executable)
        check("repaired")
        legacy = link.with_name("arcforge-cli")
        legacy.symlink_to(moved / executable)
        with self.assertRaises(ValueError):
            check("repaired")
        check("legacy")
        legacy.unlink()
        with self.assertRaises(ValueError):
            check("legacy")
        link.unlink()
        check("removed")
        sentinel = installed.parent / "unrelated.txt"
        sentinel.write_bytes(b"changed")
        with self.assertRaises(ValueError):
            check("removed")
        sentinel.write_bytes(b"keep this file\n")
        installed.mkdir()
        (installed / "manifest").write_bytes(b"info")
        check("importer")
        (installed / "manifest").chmod(0o755)
        with self.assertRaises(ValueError):
            check("importer")
        (installed / "manifest").chmod(0o644)
        with self.assertRaises(ValueError):
            check("removed")
        (installed / "manifest").write_bytes(b"changed")
        with self.assertRaises(ValueError):
            check("importer")
        (installed / "manifest").unlink()
        installed.rmdir()
        installed.symlink_to(moved / "Contents/PlugIns" / name)
        with self.assertRaises(ValueError):
            check("importer")
        installed.unlink()
        link.symlink_to("another-command")
        check("conflict")
        (home / ".zshrc").write_bytes(b"updated")
        with self.assertRaises(ValueError):
            check("conflict")


class WorkspaceTest(unittest.TestCase):
    def setUp(self):
        directory = tempfile.TemporaryDirectory()
        self.addCleanup(directory.cleanup)
        self.root = Path(directory.name) / "run"
        workspace.prepare(self.root)

    def test_record_replay_has_distinct_bytes_and_indexes_even_when_paths_match(self):
        workspace.prepare_records(self.root)
        with ZipFile(self.root / "Versions.zip") as archive:
            records = archive.infolist()
            self.assertEqual(len(records), 42)
            self.assertEqual(records[0].filename, ".Private.txt")
            self.assertEqual(
                [(i, archive.read(item)) for i, item in enumerate(records)
                 if item.filename == "Reports/Notes.txt"],
                [(15, b"old"), (41, b"correct")],
            )
            self.assertEqual(records[41].CRC, 0xcb106bbb)
            self.assertIsNone(archive.testzip())

    def test_finder_inputs_keep_private_data_in_the_archive_and_check_the_replacement(self):
        workspace.prepare_folders(self.root)
        with ZipFile(self.root / "Photos.zip") as archive:
            self.assertEqual(archive.read("Two.bin"), b"x" * (16 << 20))
        with ZipFile(self.root / "Portfolio.zip") as archive:
            self.assertEqual(archive.read("Public.txt"), b"For everyone.\n")
            with self.assertRaises(RuntimeError):
                archive.read("Private.txt")
            self.assertEqual(archive.read("Private.txt", pwd=b"sample"), b"Only in the archive.\n")
        with self.assertRaises(ValueError):
            workspace.check_folders(self.root)
        path = self.root / "Photos.zip"
        path.write_bytes((self.root / "Replacement.zip").read_bytes())
        workspace.check_folders(self.root)
        with ZipFile(path, "a") as archive:
            archive.writestr("OneMore.txt", "unexpected")
        with self.assertRaises(ValueError):
            workspace.check_folders(self.root)

    def test_conversion_and_cleanup_validate_different_record_sets(self):
        workspace.prepare_tools(self.root)
        source = self.root / "Workshop.zip"
        with ZipFile(source) as archive:
            expected = {item.filename: (archive.read(item), item.comment) for item in archive.infolist()}
        self.assertEqual(len(expected), 8)
        self.assertEqual(sum(bool(comment) for _, comment in expected.values()), 2)

        def cleaned(drop="._Notes.txt", erase=False):
            with ZipFile(self.root / "Portable.zip", "w") as archive:
                for name, (payload, comment) in expected.items():
                    if name != drop:
                        info = workspace.entry(name, ZIP_STORED)
                        info.comment = b"" if erase else comment
                        archive.writestr(info, payload)

        def reader(args):
            return "\n".join(expected).encode() if args[1] == "-tf" else expected[args[-1]][0]

        (self.root / "Workshop converted.7z").write_bytes(b"7z\xbc\xaf\x27\x1c")
        cleaned()
        with patch.object(workspace.subprocess, "check_output", side_effect=reader):
            workspace.check_tools(self.root)
        for reply in [b"Notes.txt\n", b"\n".join(name.encode() for name in expected)]:
            with patch.object(workspace.subprocess, "check_output", return_value=reply):
                with self.assertRaises(ValueError):
                    workspace.check_tools(self.root)
        for drop in ["._Loose.txt", "._Large.bin", "._README.md", ".DS_Store", "none"]:
            cleaned(drop)
            with self.assertRaises(ValueError):
                workspace.check_cleaned(self.root, expected)
        cleaned(erase=True)
        with self.assertRaises(ValueError):
            workspace.check_cleaned(self.root, expected)
        source.write_bytes(b"changed")
        with self.assertRaisesRegex(ValueError, "original ZIP"):
            workspace.check_tools(self.root)

    def test_listing_uses_the_exported_id_order_and_staged_scope(self):
        workspace.prepare_listing(self.root)
        names = ["Cherry.txt", "Plums/Grapes.txt", "Apple.txt", "Plums/Berry.txt"]

        def write(scope, order, staged=True):
            ending = "txt" if scope == "current_view" else "csv"
            path = self.root / "Listings" / f"Field list {scope.replace('_', ' ')} listing.{ending}"
            if scope == "archive":
                path = path.with_name("Field list full archive listing.csv")
            with path.open("w", newline="") as stream:
                writer = csv.writer(stream, delimiter="\t" if ending == "txt" else ",")
                writer.writerow(["row_type", "schema_version", "snapshot_id", "metadata_revision",
                                 "view_revision", "scope", "filter", "folder", "staged_changes",
                                 "entry_id", "path"])
                writer.writerow(["listing", "1", "snapshot", "revision", "view", scope, "", "",
                                 str(staged).lower(), "", ""])
                for index in order:
                    writer.writerow(["entry", "", "", "", "", "", "", "", "", index, names[index]])

        write("archive", [0, 1, 2, 3])
        write("current_view", [2, 0])
        write("selection", [1, 3])
        workspace.check_listing(self.root)
        for scope, order, staged in [
            ("current_view", [0, 2], True), ("archive", [0, 1, 2, 3], False),
            ("selection", [1, 1, 3], True), ("selection", [3], True),
        ]:
            write(scope, order, staged)
            with self.assertRaises(ValueError):
                workspace.check_listing(self.root)
            write(scope, {"current_view": [2, 0], "archive": [0, 1, 2, 3], "selection": [1, 3]}[scope])
        names[1] = "Pairs/Grapes.txt"
        write("selection", [1, 3])
        with self.assertRaises(ValueError):
            workspace.check_listing(self.root)

    def test_names_require_both_headers_utf8_comment_and_unchanged_sources(self):
        workspace.prepare_names(self.root)
        path = self.root / "Routes.zip"
        with ZipFile(path, "x") as archive:
            row = workspace.entry("Tromsø.txt", ZIP_STORED)
            row.comment = "Café".encode()
            archive.writestr(row, b"A walk in Norway.\n")
            archive.writestr(workspace.entry("Weather.txt", ZIP_STORED), b"Light snow.\n")
        workspace.check_names(self.root)
        good = path.read_bytes()
        for bad in (good[:7] + b"\x00" + good[8:],
                    good.replace("Tromsø".encode(), "Tromsá".encode(), 1),
                    good.replace("Café".encode(), b"Caffe"),
                    good.replace(b"Light snow.", b"Heavy rain.")):
            path.write_bytes(bad)
            with self.assertRaises((ValueError, BadZipFile)):
                workspace.check_names(self.root)
        path.write_bytes(good)
        source = self.root / "Headings.zip"
        source.write_bytes(source.read_bytes().replace(b"North.txt", b"South.txt"))
        with self.assertRaises(ValueError):
            workspace.check_names(self.root)

    def test_mail_omission_belongs_to_the_rebuilt_page_only(self):
        workspace.prepare_mail(self.root)
        folder = self.root / "Mail"
        taken = folder / "Inbox/0003 Page.eml"
        original = taken.read_bytes()
        with self.assertRaises(ValueError):
            workspace.check_mail(self.root)
        for name, subject in workspace.MAIL_SUBJECTS.items():
            path = folder / name
            path.parent.mkdir(exist_ok=True)
            message = EmailMessage()
            message["Subject"] = subject
            message.set_content("Test")
            if subject == "Page":
                for number in [1, 3]:
                    content = hashlib.shake_256(f"image {number}".encode()).digest(200)
                    message.add_attachment(content, maintype="image", subtype="png", filename=f"image{number}.png")
                message.add_attachment("image2.png: wrong checksum", filename="Not in this file.txt")
            path.write_bytes(message.as_bytes())
        workspace.check_mail(self.root)
        taken.write_bytes(b"replaced")
        with self.assertRaises(ValueError):
            workspace.check_mail(self.root)
        taken.write_bytes(original)
        page = folder / "Inbox/0003 Page 2.eml"
        data = page.read_bytes()
        # Retain both filenames while substituting the other picture's payload.
        first, third = (base64.encodebytes(hashlib.shake_256(f"image {n}".encode()).digest(200)) for n in (1, 3))
        self.assertIn(first, data)
        page.write_bytes(data.replace(first, third))
        with self.assertRaises(ValueError):
            workspace.check_mail(self.root)
        page.write_bytes(data.replace(b"image2.png", b"image1.png"))
        with self.assertRaises(ValueError):
            workspace.check_mail(self.root)
        page.write_bytes(data)
        other = folder / "Inbox/0001 Bcc.eml"
        other.write_bytes(data.replace(b"Subject: Page", b"Subject: Bcc"))
        with self.assertRaises(ValueError):
            workspace.check_mail(self.root)

    def test_nested_save_preserves_the_child_copy_and_publishes_only_that_copy(self):
        destination = self.root / "Projects/Field notes.zip"
        with ZipFile(self.root / workspace.SOURCE) as original, ZipFile(destination, "x") as copy:
            for entry in original.infolist():
                name = "Revised.txt" if entry.filename == "README.txt" else entry.filename
                copy.writestr(name, original.read(entry))
        with self.assertRaises(ValueError):
            workspace.check_nested(self.root)
        with ZipFile(self.root / "Delivery.zip", "w") as parent:
            parent.write(destination, workspace.SOURCE)
        workspace.check_nested(self.root)
        with ZipFile(destination, "a") as copy:
            copy.writestr("unexpected.txt", b"extra")
        with self.assertRaises(ValueError):
            workspace.check_nested(self.root)
        with ZipFile(self.root / "Delivery.zip", "w") as parent:
            parent.write(destination, workspace.SOURCE)
        with self.assertRaises(ValueError):
            workspace.check_nested(self.root)

    def test_move_requires_a_saved_destination_before_the_source_changes(self):
        source = self.root / "Delivery.zip"
        original = source.read_bytes()
        workspace.prepare_move(self.root)
        destination = self.root / workspace.SOURCE
        outgoing = source.read_bytes()
        with self.assertRaises(ValueError):
            workspace.check_move(self.root, final=False)
        with ZipFile(destination, "a") as archive:
            archive.writestr("Documents/Instructions.txt", b"Keep the original until Save.\n")
        workspace.check_move(self.root, final=False)
        with self.assertRaises(ValueError):
            workspace.check_move(self.root, final=True)
        source.write_bytes(original)
        with self.assertRaises(ValueError):
            workspace.check_move(self.root, final=False)
        workspace.check_move(self.root, final=True)
        with ZipFile(source, "w") as archive:
            archive.writestr("Field notes.zip", outgoing)
        with self.assertRaises(ValueError):
            workspace.check_move(self.root, final=True)
        source.write_bytes(original)
        destination.write_bytes(workspace.notes())
        with ZipFile(destination, "a") as archive:
            archive.writestr("Documents/Instructions.txt", b"New contents.\n")
        with self.assertRaises(ValueError):
            workspace.check_move(self.root, final=True)
        with ZipFile(destination, "w") as archive:
            archive.writestr("Documents/Instructions.txt", b"Keep the original until Save.\n")
        with self.assertRaises(ValueError):
            workspace.check_move(self.root, final=True)

    def test_batch_checks_all_four_archives_and_the_two_taken_names(self):
        directory = self.root / "Field exports"
        readings = self.root / "Field readings"
        self.assertEqual({p.name for p in directory.iterdir()}, {
            "Rain.txt", "Route.csv", "Rain.txt.zip", "Route.csv.zip",
        })
        self.assertEqual({p.name for p in readings.iterdir()}, {"Lake.tsv", "Wind.log"})
        for name in ["Rain.txt", "Route.csv"]:
            with ZipFile(directory / f"{name} (1).zip", "x") as archive:
                archive.write(directory / name, name)
        with self.assertRaises(ValueError):
            workspace.check_batch(self.root)
        for name in ["Lake.tsv", "Wind.log"]:
            with ZipFile(directory / f"{name}.zip", "x") as archive:
                archive.write(readings / name, name)
        workspace.check_batch(self.root)
        misplaced = readings / "Lake.tsv.zip"
        (directory / "Lake.tsv.zip").rename(misplaced)
        with self.assertRaises(ValueError):
            workspace.check_batch(self.root)
        misplaced.rename(directory / "Lake.tsv.zip")
        extra = directory / "Wind.log (1).zip"
        extra.write_bytes(b"unexpected")
        with self.assertRaises(ValueError):
            workspace.check_batch(self.root)
        extra.unlink()
        with ZipFile(directory / "Lake.tsv.zip", "w") as archive:
            archive.write(readings / "Wind.log", "Lake.tsv")
        with self.assertRaises(ValueError):
            workspace.check_batch(self.root)
        with ZipFile(directory / "Lake.tsv.zip", "w") as archive:
            archive.write(readings / "Lake.tsv", "Lake.tsv")
        with ZipFile(directory / "Rain.txt (1).zip", "w") as archive:
            archive.writestr("Rain.txt", b"wrong bytes")
        with self.assertRaises(ValueError):
            workspace.check_batch(self.root)
        with ZipFile(directory / "Rain.txt (1).zip", "w") as archive:
            archive.write(directory / "Rain.txt", "Rain.txt")
        (directory / "Route.csv.zip").write_bytes(b"overwritten")
        with self.assertRaises(ValueError):
            workspace.check_batch(self.root)

    def test_preview_documents_match_the_complete_stored_members(self):
        path = self.root / "documents"
        workspace.documents(path)
        with self.assertRaises(FileExistsError):
            workspace.documents(path)
        for mode in ("pdf", "relaunch", "rtf", "large"):
            member = path / mode / ("Note.rtf" if mode == "rtf" else "Pages.pdf")
            with ZipFile(member.with_suffix(".zip")) as archive:
                self.assertEqual(archive.namelist(), [member.name])
                record = archive.getinfo(member.name)
                self.assertEqual(record.compress_type, 0)
                if mode == "large":
                    self.assertTrue(120 << 20 < record.file_size < 121 << 20)
                with archive.open(record) as saved, member.open("rb") as source:
                    while chunk := source.read(1 << 20):
                        self.assertEqual(saved.read(len(chunk)), chunk)
                    self.assertEqual(saved.read(1), b"")
        self.assertEqual((path / "pdf/Pages.pdf").read_bytes(), (path / "relaunch/Pages.pdf").read_bytes())

    def test_baseline_and_alternate_inputs(self):
        original = self.root / "Field notes.zip"
        with ZipFile(original) as archive:
            self.assertIsNone(archive.testzip())
            pictures = [archive.read(f"Illustrations/{name}.png")
                        for name in ("Alpine lake", "Blue hour", "First light")]
            self.assertEqual(len(set(pictures)), 3)
            self.assertTrue(all(data.startswith(b"\x89PNG") for data in pictures))
        with ZipFile(self.root / "Delivery.zip") as outer:
            self.assertEqual(outer.read("Field notes.zip"), original.read_bytes())
        with ZipFile(self.root / "Duplicates.zip") as archive:
            first, second = archive.infolist()
            self.assertEqual(first.filename, second.filename)
            self.assertNotEqual(archive.read(first), archive.read(second))
        with ZipFile(self.root / "Damaged.zip") as archive:
            self.assertEqual(archive.testzip(), "Damaged.txt")
            self.assertEqual(archive.read("Intact.txt"), b"Keep this record.\n")
        with self.assertRaises(BadZipFile):
            ZipFile(self.root / "Partial.zip")
        self.assertEqual((self.root / "Field.z01").stat().st_size, 65536)
        self.assertTrue((self.root / "Protected.7z").read_bytes().startswith(b"7z"))
        with ZipFile(self.root / "Large.zip") as archive:
            self.assertGreaterEqual(len(archive.infolist()), 10000)
        with self.assertRaises(FileExistsError):
            workspace.prepare(self.root)

    def test_changed_collision_requires_only_the_expected_files_and_bytes(self):
        workspace.check_projects(self.root, "before")
        target = self.root / "Projects/Illustrations"
        (target / "First light.png").mkdir()
        workspace.check_projects(self.root, "canceled")
        with ZipFile(self.root / "Field notes.zip") as archive:
            for name, result in [("Alpine lake", "Alpine lake 2"),
                                 ("Blue hour", "Blue hour"),
                                 ("First light", "First light 2")]:
                (target / f"{result}.png").write_bytes(archive.read(f"Illustrations/{name}.png"))
        workspace.check_projects(self.root, "completed")
        # A Finder window may write its own view preferences.
        metadata = target / ".DS_Store"
        metadata.write_bytes(b"view settings")
        workspace.check_projects(self.root, "completed")
        metadata.unlink()
        metadata.symlink_to(target / "Blue hour.png")
        with self.assertRaises(ValueError):
            workspace.check_projects(self.root, "completed")
        metadata.unlink()
        extra = target / "unexpected.txt"
        extra.touch()
        with self.assertRaises(ValueError):
            workspace.check_projects(self.root, "completed")
        extra.unlink()
        (target / "Blue hour.png").write_bytes(b"wrong job")
        with self.assertRaises(ValueError):
            workspace.check_projects(self.root, "completed")

    def test_recovery_keeps_both_originals_and_uses_the_next_free_name(self):
        source = self.root / workspace.SOURCE
        edited = self.root / "Revised (recovered 2).zip"
        target = self.root / "Revised.zip"
        taken = self.root / "Revised (recovered).zip"
        target.write_bytes(source.read_bytes())
        taken.write_bytes(b"Already here.\n")
        with ZipFile(source) as original, ZipFile(edited, "x") as recovered:
            for item in original.infolist():
                recovered.writestr(item.filename.replace("Alpine lake", "Braies"), original.read(item))
        workspace.check_recovery(self.root)
        for path in (source, target, taken):
            previous = path.read_bytes()
            path.write_bytes(b"changed")
            with self.assertRaises(ValueError):
                workspace.check_recovery(self.root)
            path.write_bytes(previous)
        with ZipFile(edited, "a") as changed:
            changed.writestr("not offered", b"unrelated")
        with self.assertRaises(ValueError):
            workspace.check_recovery(self.root)

    def test_repair_and_rebuild_match_the_originals_and_leave_the_other_set_untouched(self):
        workspace.prepare_repair(self.root)
        folder = self.root / "Survey"
        with self.assertRaises(ValueError):
            workspace.check_repair(self.root)
        pristine = (workspace.FIXTURES / "rars/rar15_40/rar300/with_recovery_rar300.rar").read_bytes()
        repaired = folder / "Survey repaired.rar"
        repaired.write_bytes(pristine)
        part = folder / "Range.part2.rar"
        part.write_bytes(workspace.repair_volumes()["part2.rar"])
        workspace.check_repair(self.root)
        for path in (repaired, part, folder / "Survey.rar", folder / "Sparse.part1.rev"):
            content = path.read_bytes()
            path.write_bytes(content[:-1])
            with self.assertRaises(ValueError):
                workspace.check_repair(self.root)
            path.write_bytes(content)
        extra = folder / "Sparse.part2.rar"
        extra.write_bytes(part.read_bytes())
        with self.assertRaises(ValueError):
            workspace.check_repair(self.root)

    def test_damage_is_limited_to_the_third_image_and_cannot_be_repaired_in_place(self):
        workspace.prepare_damage(self.root)
        path = self.root / "Field damage.zip"
        with ZipFile(path) as bad, ZipFile(self.root / workspace.SOURCE) as good:
            self.assertEqual(bad.namelist(), good.namelist())
            self.assertEqual(bad.testzip(), workspace.THIRD)
            for name in good.namelist():
                if name != workspace.THIRD:
                    self.assertEqual(bad.read(name), good.read(name))
        workspace.check_damage(self.root)
        path.write_bytes(workspace.notes())
        with self.assertRaises(ValueError):
            workspace.check_damage(self.root)

    def test_save_as_reopens_and_compares_every_member(self):
        with ZipFile(self.root / "Delivery.zip") as delivery:
            original = delivery.read("Field notes.zip")
        # A concurrent editor has already published another valid ZIP.
        with ZipFile(self.root / "Field notes.zip", "a") as source:
            source.writestr("Concurrent.txt", b"Keep my work.\n")
        with ZipFile(io.BytesIO(original)) as archive, ZipFile(self.root / "Revised.zip", "x") as saved:
            for row in archive.infolist():
                saved.writestr(row.filename.replace("Alpine lake", "Braies"), archive.read(row))
        workspace.check_save(self.root)
        (self.root / "Field notes.zip").write_bytes(original)
        with self.assertRaises(ValueError):
            workspace.check_save(self.root)
