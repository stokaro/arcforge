# Explorer commands after installation on x64

[CI run](https://github.com/stokaro/arcforge/actions/runs/52661288921) for [04bcda0](https://github.com/stokaro/arcforge/commit/04bcda0c90c5e7dc3d155f4cb639cefeceaa0d0e) used Microsoft Windows Server 2025 Datacenter 26100.34034 and the native X64 MSI 0.4.0. The [installer evidence](https://github.com/stokaro/arcforge/actions/runs/52661288921/artifacts/18210835687) includes the full report. All 30 checks passed, including install and upgrade rollback, per-user and machine upgrades, default handler preservation and restoration of the test machine.

The six window captures show opening a registered archive, opening another archive and the Explorer Test, Extract, Compress and Open as folder commands. The Extract command opens the system folder picker. The PNGs are byte-for-byte copies from the artifact. The [observations](observations.json) list the window sizes and capture methods, the report and MSI hashes and each check result. The report did not record scaling. Run `sha256sum -c SHA256SUMS` in this directory to verify the copies.

![ArcForge opened a non-ASCII archive through its registered open command](05-open-archive.png)

![The already running ArcForge opened a second archive through the registered ZIP handler](05b-second-archive.png)

![File Explorer tested the selected archive in its existing ArcForge window](05c-explorer-test.png)

![File Explorer opened the ArcForge destination picker](05d-explorer-extract.png)

![File Explorer opened New Archive with one selected file](05e-explorer-compress.png)

![Explorer opened the selected ZIP as a read-only folder through the installed command](05f-explorer-folder.png)
