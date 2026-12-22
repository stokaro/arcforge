# Decision: ArcForge's own program for self-extracting 7z archives

Status: decided and implemented, 2026-12-17
([#120](https://github.com/stokaro/arcforge/issues/120)).
Contract: [self-extracting archives for Windows](../sevenz.md#self-extracting-archives-for-windows).

## What was missing

A self-extracting 7z is a Windows program followed by a 7z archive. ArcForge
read 7z archives but did not write self-extracting ones, and it did not see a
7z after a program. The issue asked for an explicit output mode on Windows,
with the program's provenance known and an ordinary 7z never presented as one.

## Options

| Option | For | Against |
| --- | --- | --- |
| 7-Zip's SFX modules (`7z.sfx`, `7zCon.sfx`) | What users know; a window with a folder field | LGPL-2.1 with the unRAR restriction in the same binary; prebuilt C++ that ArcForge cannot build on its toolchain, review or cross-build; 7-Zip's installer behavior, configuration block and `RunProgram`, which run commands from the archive |
| 7-Zip's C sources built into a program of our own | Same decoders as 7-Zip | A C toolchain on both Windows targets, unsafe code, and the LGPL notice and relinking terms in every archive users give away |
| A Rust program built from ArcForge's own reader | One 7z reader, already fuzzed and tested; MIT and Apache-2.0 only; no unsafe code; built by Cargo with the rest of the Windows package | No window; ArcForge has to keep the program |

## Decision

- **Program.** `crates/sfx-windows` builds `arcforge-sfx.exe`, an MIT console
  program with no dependency on `arcforge-core` or the platform crates. It
  decodes with the vendored sevenz-rust2 built without default features:
  storing, LZMA and LZMA2, the BCJ filters and Delta, and no AES and no other
  codec. xtask builds it in a Cargo run of its own, so the features
  `arcforge-core` enables, AES and compression, do not reach it, and its
  [license file](../../crates/sfx-windows/LICENSES.txt) lists exactly the code
  it includes. `--licenses` prints that file, so the notices travel with
  every archive a user gives away.
- **Processor.** Both packages keep the app and CLI native. The Arm64
  package also builds the same small program for x64 with its own Cargo
  invocation. New Archive on Arm asks which processor the recipient uses.
  Arm64 stays the default because Windows 10 on Arm lacks
  [x64 emulation](https://learn.microsoft.com/en-us/windows/arm/apps-on-arm-x86-emulation).
  The x64 option uses only the packaged `arcforge-sfx-x64.exe`. The reader
  checks the requested PE machine before copying any program. There is no
  user-supplied executable path and no fallback to another processor.
- **Layout.** The file is the program, byte for byte, then the 7z archive
  where the program's image ends, with nothing after it. The program finds
  the archive from its own PE headers. It refuses to run with a certificate
  table, since a signed file with data after its image is not what was
  signed, and with any byte after the archive.
- **What the program does.** It extracts regular files and folders into a
  new folder beside itself, or in the folder `-o` names, and lists or tests
  with `-l` and `-t`. It checks every entry before it writes anything, and
  refuses links, reparse points, devices, deletion marks, absolute names,
  `..`, drives, reserved device names, characters and trailing dots or
  spaces Windows does not allow, names that differ only in case and a file
  where a folder must go. It never overwrites: each file is created new,
  checked against its size and CRC as it is written, and removed when it
  does not match. It starts nothing it extracts and reads no configuration
  from the archive: there is no `RunProgram` and no installer mode.
- **Creation.** `create_archive` writes the program, then the 7z, through
  the same stage, verification and publication as a plain 7z. It refuses a
  password, a name without `.exe`, and a program that is not a bare,
  unsigned x64 or Arm64 console program, before it writes anything. After
  writing it checks the file as the program will read it: the program's
  bytes, where the program finds the archive, that every block uses a
  method the program decodes, and the program's own checks of every entry.
  Those catch what the planner lets through because it is valid where the
  files are: two names that differ only in case, from a folder that tells
  case apart, are one file on Windows. Names are compared as NTFS compares
  them, one character to its single uppercase, so final and medial sigma
  are one letter and `ß` stays itself. Only the Windows package carries the program,
  so other hosts refuse with that reason.
- **New Archive.** The choice is a type in the native save panel,
  **Self-extracting 7z archive** (`.exe`), after 7z, and only in ArcForge
  for Windows. 7-Zip's Add to Archive window and WinRAR's offer a "Create
  SFX archive" check box beside the archive name instead; ArcForge has no
  window of its own for that, and a drawn check box is what the platform
  rule forbids. The panel's type list already chooses the format (#502),
  sets the `.exe` suffix the program needs, and a typed `Name.exe` chooses
  it as the list does. LZMA2 or Store follows as for a 7z. The review
  offers no Password… for it, and a password chosen earlier is refused with
  the reason and No Password, as for a type without passwords.
- **Detection.** The 7z provider looks for an archive only after a Windows
  program's image, as its PE headers say, and at most 64 KiB past it, which
  covers ArcForge's layout, 7-Zip's and a short configuration block before
  the archive. A candidate counts only when its start header and next header
  match their CRCs. The program stays the default view and the archive is an
  Open As choice, as for a ZIP after a program
  ([#857](https://github.com/stokaro/arcforge/issues/857)). The 64 KiB window
  keeps detection from reading megabytes of every large installer, and one
  search instead of two keeps the open's progress a single run.

## Limitations

These are open tasks.

- **Signing.** When ArcForge's Windows builds are signed
  ([#572](https://github.com/stokaro/arcforge/issues/572)), the signing step
  must leave both extraction programs unsigned and sign each finished
  self-extracting archive instead. ArcForge refuses a signed program, because
  the archive after its image would break the signature.
- A window with a folder picker, creation on macOS and Linux, and encrypted
  self-extracting archives are not offered.
