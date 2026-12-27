# ZIP and 7z creation settings

[See the 7z preset editor on all three desktops](../../screenshots/writer-settings/README.md).

Use **Settings > Presets** to edit a creation preset. On the **Format** page,
choose **7z**, then set the level, dictionary limit and compression threads.
Turn on **Solid** to choose a block size. Use **File > New Archive with Preset**
to review the selection before saving. For custom 7z settings the review
includes the estimated encoder workspace. Switching to Store removes the
dictionary and thread choices. Turning off Solid clears the group size.

## What the writer can change

| Control | ZIP | Standalone 7z |
| --- | --- | --- |
| Method and level | Store or Deflate. Only Deflate takes a level, 1–9. | Level 0 selects Store (Copy). Levels 1–9 select LZMA2. The default is 5. |
| Dictionary | Deflate uses a fixed 32 KiB window. | LZMA2 accepts powers of two from 4 KiB to 16 MiB. The default limit depends on the level. |
| Threads | One per file. Different files can compress in parallel. | 1–4 per LZMA2 block. The default is 1. |
| Solid data | Each file is independent. | Optional for both Copy and LZMA2. Set a grouping target from 1 to 268,435,456 bytes per block. The default with Solid on is 256 MiB. |
| Output | One ZIP or one ZIP per input. ZIP64 permits large sizes and offsets. | One file for the selection. |
| Volume size | From 64 KiB on: a split ZIP with volumes of up to 4,294,967,295 bytes, or [numbered files](../zip-browser.md#archives-in-volumes). | From 64 KiB on, in numbered files. |
| Password | AES-256 protects contents. Names remain visible. | A password protects contents. **Encrypt names** also protects the listing. |

Store has no encoder dictionary or compression level. A solid group contains
whole members. A single file larger than the target gets a block of its own.
Grouping small, similar files can save space but reading one of them may
require decoding everything before it in that block.

## Predict resource use

```sh
afc create Reports.7z Reports --level 4 --dictionary-size 64KiB --threads 2 \
  --solid --solid-block-size 8MiB --dry-run --json
afc create --each Out --format zip --compression deflate --level 6 \
  Monday Tuesday --dry-run --json
```

The inputs and the output folder must exist. Remove `--dry-run` to write the
files. For a password prompt use `--ask-password`. Add `--encrypt-names` if
the 7z listing must stay private.

Inspect `data.compression_plan` in the dry run. The same [plan](../../crates/core/src/archive/creation/controls.rs)
feeds the desktop and CLI. Each control reports `selectable`, `fixed` or
`unavailable`. Its value gives the active choice or the reason the control
is unavailable. `can_encrypt_names` describes a capability. The separate
`encrypted` and `names_encrypted` fields describe the selection for a single
archive. With `--each`, ZIP names stay visible and only `encrypted` is present.

- For LZMA2 the automatic dictionary ceiling is 2 raised to the power of
  (level + 15) bytes. Each block uses the next power of two that fits its
  input, clamped to 4 KiB through the chosen ceiling.
- `encoder_memory_bytes` estimates the total LZMA2 encoder workspaces for
  the chosen maximum dictionary and worker count. It excludes input and
  output buffers, headers and verification. A missing estimate does not
  mean zero memory use.
- Parallel workers process independent chunks. `chunk_bytes` reports the
  largest of 1 MiB, the level's initial dictionary and the dictionary ceiling.
  Extra workers can increase memory and reduce compression. A short block
  may have too little work to use them all.
- The [operation limit](../architecture.md#queued-operations) counts jobs.
  Each running compressor has its own worker count. Lowering the operation
  limit leaves already running work alone.

ArcForge checks invalid combinations and the memory needed to verify the
largest planned 7z block before writing. Stop cancels work in progress,
including pending parallel output. Publication requires a successful finish
and verification.

## Independent readback

Build `afc` and pass the paths of that executable and an independent 7-Zip
executable to the [check](../../scripts/verify_writer_controls.py).

```sh
python3 scripts/verify_writer_controls.py target/debug/afc /path/to/7zz
```

On macOS ARM64, 7-Zip 26.06 passed the cases below with `afc` built at
`6c2d296a5`. The app uses its own writers and readers. This executable is only
needed to repeat the independent check.

The check generates three synthetic inputs. Two fit together in 1,300,001
bytes. One exceeds 2 MiB. It compares block membership and methods, runs
7-Zip's integrity test, extracts to an empty temporary folder and compares
every byte. It checks which names a reader without the password can list.

| Case | Expected result |
| --- | --- |
| LZMA2, 4 KiB, 1 worker | Three independent blocks |
| LZMA2, 4 KiB, 2 workers | Two encrypted blocks, visible names |
| LZMA2, 4 KiB, 4 workers | Two encrypted blocks, hidden names |
| Level 9 with a 16 MiB ceiling | A file just over 2 MiB uses a 4 MiB dictionary |
| Copy with 1 and 1,300,001 byte targets | Three blocks and two blocks respectively |
| Encrypted Deflate | ZIP AES-256, visible names |
| Store with one ZIP per input | Three independent ZIPs, one original file each |
