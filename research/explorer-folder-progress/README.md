# How Windows lists and reads a Cloud Files folder

A disposable sync root for [#910](https://github.com/stokaro/arcforge/issues/910).
The [provider](probe/src/provider.rs) creates placeholders and serves reads.
A [second process](probe/src/reader.rs) lists the folders and reads the files.
Nothing here ships with ArcForge. The product decision is in
`docs/decisions/windows-folder-listing.md` on main.

Run the [workflow](../../.github/workflows/probe-explorer-progress.yml) on this
branch. `probe/run.ps1` takes one part: `reads`, `batches` or `large`. Print the
timing table with `python3 -I table.py` from the folder with the downloaded
artifacts.

## Runs

| Run | Parts | Result |
| --- | --- | --- |
| [51049690260](https://github.com/stokaro/arcforge/actions/runs/51049690260) | Reads on both systems, batches on Windows Server 2025 x64, 100,000 files on Windows 11 ARM64 | Complete. Two other jobs reached the 40-minute limit and left no data: batches on Windows 11 and 100,000 files on Server. |
| [51053610283](https://github.com/stokaro/arcforge/actions/runs/51053610283) | Reads on both systems with a refused listing | Complete |

[Listing times](results/listing.txt) has one line for each volume, layout,
file count, method, batch size and thread count. All times are in
milliseconds. `usable` is the time until another process has a complete first
listing. `walk` visits every folder. `close` removes the placeholders. `MB` is
the change of free space on the whole volume, so other activity affects it.
Two values on a line come from two rounds.

Real-time protection was on for the listing times. Windows reported solid-state
disks for all volumes except the system disk of Windows 11, a virtual disk of
an unspecified type. No hard disk was available.
