"""Verify destination isolation, complete input inventories and byte comparison."""

import contextlib
import io
import json
import os
from pathlib import Path
import shutil
import subprocess
import sys
import tempfile
import unittest

import release_assets


class ReleaseAssetTests(unittest.TestCase):
    def setUp(self):
        self.temporary = tempfile.TemporaryDirectory()
        self.addCleanup(self.temporary.cleanup)
        self.root = Path(self.temporary.name)
        self.repository = Path(__file__).resolve().parents[1]
        self.groups = release_assets.inventory(self.repository)
        self.source = self.root / "dist"
        self.source.mkdir()
        self.output = self.root / "delivery with spaces"
        self.original = {}
        for name in set().union(*self.groups.values()):
            content = f"independent source bytes for {name}\n".encode()
            (self.source / name).write_bytes(content)
            self.original[name] = content

    def prepare(self):
        with contextlib.redirect_stdout(io.StringIO()):
            release_assets.prepare(self.groups, self.source, self.output)

    def downloaded(self):
        self.prepare()
        downloaded = self.root / "downloaded"
        shutil.copytree(self.output / "github", downloaded)
        return downloaded

    def test_partition_keeps_all_sources_and_only_linux_and_sdks_go_public(self):
        self.prepare()
        public = self.output / "github"
        direct = self.output / "macos-direct"
        windows = self.output / "windows-full"
        self.assertEqual(len(list(public.iterdir())), 18)
        self.assertEqual(len(list(windows.iterdir())), 12)
        self.assertTrue(all(f.name.startswith("arcforge-library-") or "-unknown-linux-gnu." in f.name
                            for f in public.iterdir()))
        # Six assets per macOS architecture, and the universal bundle with
        # its checksum and the native evidence of each architecture.
        self.assertEqual(len(list(direct.iterdir())), 16)
        universal = sorted(file.name.split("-apple-darwin.")[1] for file in direct.iterdir() if "-universal-" in file.name)
        self.assertEqual(universal, ["aarch64.evidence.json", "x86_64.evidence.json", "zip", "zip.sha256"])
        installers = sorted(file.name for file in windows.iterdir() if ".msi" in file.name)
        self.assertEqual(len(installers), 6)
        libraries = sorted(file.name for file in public.iterdir() if file.name.startswith("arcforge-library-"))
        self.assertEqual(len(libraries), 12)
        self.assertEqual(len([file for file in direct.iterdir() if file.name.startswith("arcforge-library-")]), 6)
        self.assertTrue(all("-pc-windows-msvc.msi" in name for name in installers))
        self.assertTrue(all("-pc-windows-msvc." in file.name or "-unknown-linux-gnu." in file.name for file in public.iterdir()))
        self.assertTrue(all("-apple-darwin." in file.name for file in direct.iterdir()))
        self.assertEqual({file.name for file in public.iterdir()} | {file.name for file in direct.iterdir()} | {file.name for file in windows.iterdir()}, set(self.original))
        for name, content in self.original.items():
            self.assertEqual((self.source / name).read_bytes(), content)
            copied = next(folder / name for folder in (direct, windows, public) if (folder / name).is_file())
            self.assertEqual(copied.read_bytes(), content)
        paths = (self.output / "github-assets.nul").read_bytes().split(b"\0")
        self.assertEqual(paths[-1], b"")
        self.assertEqual({Path(os.fsdecode(path)) for path in paths[:-1]}, {path.resolve() for path in public.iterdir()})

    def test_windows_rows_must_deliver_an_msi_and_others_none(self):
        manifest = json.loads((self.repository / "release/targets.json").read_text())
        for row, change in (("pc-windows-msvc", None), ("unknown-linux-gnu", "msi"), ("pc-windows-msvc", "exe")):
            root = self.root / f"manifest-{row}-{change}"
            (root / "release").mkdir(parents=True)
            shutil.copy(self.repository / "Cargo.toml", root / "Cargo.toml")
            edited = json.loads(json.dumps(manifest))
            for target in edited["targets"]:
                if target["target"].endswith(row):
                    if change is None:
                        target.pop("installer")
                    else:
                        target["installer"] = change
            (root / "release/targets.json").write_text(json.dumps(edited))
            with self.assertRaisesRegex(ValueError, "installer"):
                release_assets.inventory(root)

    def test_missing_mac_asset_rejects_staging_even_though_mac_is_not_public(self):
        (self.source / next(iter(self.groups["macos-direct"]))).unlink()
        with self.assertRaisesRegex(ValueError, "missing="):
            self.prepare()
        self.assertFalse(self.output.exists())

    def test_unexpected_asset_is_not_silently_discarded(self):
        (self.source / "unreviewed-app.zip").write_bytes(b"extra")
        with self.assertRaisesRegex(ValueError, "unexpected="):
            self.prepare()
        self.assertFalse(self.output.exists())

    def test_symlink_cannot_substitute_for_an_expected_asset(self):
        name = next(iter(self.groups["github"]))
        path = self.source / name
        path.unlink()
        path.symlink_to(self.source / next(iter(self.groups["macos-direct"])))
        with self.assertRaisesRegex(ValueError, "regular files"):
            self.prepare()
        self.assertFalse(self.output.exists())

    def test_existing_output_cannot_be_reused_or_overwritten(self):
        self.output.mkdir()
        marker = self.output / "keep-me"
        marker.write_bytes(b"existing data")
        with self.assertRaisesRegex(ValueError, "new directory"):
            self.prepare()
        self.assertEqual(marker.read_bytes(), b"existing data")

    def test_downloaded_public_subset_matches_prepared_bytes(self):
        downloaded = self.downloaded()
        with contextlib.redirect_stdout(io.StringIO()):
            release_assets.compare(self.groups, self.output / "github", downloaded)

    def test_download_with_a_mac_binary_is_rejected(self):
        downloaded = self.downloaded()
        name = next(name for name in self.groups["macos-direct"] if name.endswith(".zip"))
        shutil.copyfile(self.source / name, downloaded / name)
        with self.assertRaisesRegex(ValueError, "unexpected="):
            release_assets.compare(self.groups, self.output / "github", downloaded)

    def test_missing_public_sidecar_is_rejected(self):
        downloaded = self.downloaded()
        next(downloaded.glob("*.sha256")).unlink()
        with self.assertRaisesRegex(ValueError, "missing="):
            release_assets.compare(self.groups, self.output / "github", downloaded)

    def test_changed_download_is_rejected_even_with_same_name_and_size(self):
        downloaded = self.downloaded()
        changed = next(downloaded.iterdir())
        payload = changed.read_bytes()
        changed.write_bytes(bytes([payload[0] ^ 1]) + payload[1:])
        with self.assertRaisesRegex(ValueError, "differs from the prepared bytes"):
            release_assets.compare(self.groups, self.output / "github", downloaded)

    def test_mac_handoff_cannot_be_selected_as_public_prepared_directory(self):
        downloaded = self.downloaded()
        with self.assertRaisesRegex(ValueError, "incorrect asset inventory"):
            release_assets.compare(self.groups, self.output / "macos-direct", downloaded)

    def test_unknown_platform_or_duplicate_target_requires_explicit_routing_work(self):
        configuration = self.root / "configuration"
        (configuration / "release").mkdir(parents=True)
        shutil.copyfile(self.repository / "Cargo.toml", configuration / "Cargo.toml")
        source_manifest = json.loads((self.repository / "release/targets.json").read_text())
        for target in ("x86_64-unknown-future-platform", source_manifest["targets"][1]["target"]):
            with self.subTest(target=target):
                manifest = json.loads(json.dumps(source_manifest))
                manifest["targets"][0]["target"] = target
                (configuration / "release/targets.json").write_text(json.dumps(manifest))
                with self.assertRaisesRegex(ValueError, "unsupported or duplicate"):
                    release_assets.inventory(configuration)

    def test_only_macos_rows_name_a_disk_image(self):
        configuration = self.root / "configuration"
        (configuration / "release").mkdir(parents=True)
        shutil.copyfile(self.repository / "Cargo.toml", configuration / "Cargo.toml")
        source_manifest = json.loads((self.repository / "release/targets.json").read_text())
        mac = next(index for index, row in enumerate(source_manifest["targets"]) if row["target"].endswith("-apple-darwin"))
        for index, change in ((mac, "remove"), (0, "add")):
            with self.subTest(target=source_manifest["targets"][index]["target"]):
                manifest = json.loads(json.dumps(source_manifest))
                if change == "remove":
                    del manifest["targets"][index]["disk_image"]
                else:
                    manifest["targets"][index]["disk_image"] = "dmg"
                (configuration / "release/targets.json").write_text(json.dumps(manifest))
                with self.assertRaisesRegex(ValueError, "only macOS rows name a disk image"):
                    release_assets.inventory(configuration)

    def test_the_universal_bundle_joins_exactly_the_two_macos_targets(self):
        configuration = self.root / "configuration"
        (configuration / "release").mkdir(parents=True)
        shutil.copyfile(self.repository / "Cargo.toml", configuration / "Cargo.toml")
        source_manifest = json.loads((self.repository / "release/targets.json").read_text())
        for change in ("missing", "name", "slice"):
            with self.subTest(change=change):
                manifest = json.loads(json.dumps(source_manifest))
                if change == "missing":
                    del manifest["universal"]
                elif change == "name":
                    manifest["universal"]["target"] = "x86_64-unknown-linux-gnu"
                else:
                    manifest["universal"]["slices"].pop()
                (configuration / "release/targets.json").write_text(json.dumps(manifest))
                with self.assertRaisesRegex(ValueError, "exactly the two macOS targets"):
                    release_assets.inventory(configuration)

    def test_cli_prepare_and_compare_use_repository_manifest(self):
        script = self.repository / "scripts/release_assets.py"
        prepare = subprocess.run(
            [sys.executable, "-B", str(script), "prepare", "--directory", str(self.source), "--output", str(self.output)],
            capture_output=True, text=True,
        )
        self.assertEqual(prepare.returncode, 0, prepare.stderr)
        downloaded = self.root / "downloaded"
        shutil.copytree(self.output / "github", downloaded)
        compare = subprocess.run(
            [sys.executable, "-B", str(script), "compare", "--prepared", str(self.output / "github"), "--downloaded", str(downloaded)],
            capture_output=True, text=True,
        )
        self.assertEqual(compare.returncode, 0, compare.stderr)
        next(downloaded.iterdir()).unlink()
        missing = subprocess.run(compare.args, capture_output=True, text=True)
        self.assertEqual(missing.returncode, 1)
        self.assertIn("incorrect asset inventory", missing.stderr)


if __name__ == "__main__":
    unittest.main()
