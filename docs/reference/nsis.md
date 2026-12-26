# NSIS reuse inventory

The reader of [NSIS installers](../installer-files.md#nsis) follows the source
of NSIS. This page records what was taken and what ArcForge changed. Paths are
relative to `crates/core/src/archive/package`.

## Pinned source

| | |
| --- | --- |
| Project | [Nullsoft Scriptable Install System](https://nsis.sourceforge.io/) |
| Release | 3.11, the source package `nsis-3.11-src` |
| License | zlib/libpng, and the bzip2 license for `Source/bzip2`, [text](../../licenses/nsis-Zlib.txt) |
| Copyright | (C) 1999-2025 Contributors; bzip2 (C) 1996-2000 Julian R Seward |

The Deflate of NSIS 2 follows `Source/zlib/INFBLOCK.C` of the tags `v20` to
`v251`, which have the same license.

No C or C++ code is in ArcForge. `Source/7zip` in the same package has the
Common Public License, and ArcForge takes nothing from it. 7-Zip was run to
compare files. Its source was not used.

## What was taken

| File | From | Changes |
| --- | --- | --- |
| `nsis.rs` | `Source/exehead/fileform.h`, `fileform.c`: the first header, its flags, the lengths of blocks and the CRC32. `Source/build.cpp`: the order of the parts | Written in Rust. Every length and offset is checked, the codec is found from the data, and a layout that does not fit is refused. |
| `nsis/header.rs` | `fileform.h`: the tables of the header, sections and instructions. `Source/lang.cpp`: the order of the language tables | The width of offsets and the size of a section are found from the tables, so builds with longer strings open. |
| `input/nsis_deflate.rs` | `Source/zlib/INFBLOCK.C` of NSIS 2: a stored block has its length once | Written in Rust. miniz_oxide decodes the other blocks. |
| `crates/core/src/archive/code_page.rs` | `Contrib/Language files/*.nlf`: the code page of each language | A table by language number. Installers of Inno Setup and CHM files use it too. |
| `nsis/strings.rs` | `fileform.h`, `util.c`, `build.cpp`, `Source/Platform.h`: the string codes, and the names of variables and of the folders of Windows | A code gives a name for display. Nothing is looked up on the computer. The string codes of NSIS 2 are not in this source: they are from general knowledge of the format, and only 7-Zip confirms them. |
| `nsis/script.rs` | `fileform.h`, `exec.c`: the numbers and operands of the instructions that place files, jump or write a variable. `build.cpp`: the zeros in the place of an unused function | No instruction is run. |
| `nsis/uninstaller.rs` | `exec.c`, `build.cpp`: how the installer writes the uninstaller | The changes to the program are checked first and applied while it is copied. |
| `input/nsis_bzip2.rs` | `Source/bzip2`: which parts of a bzip2 stream NSIS leaves out | The decoder is ArcForge's own. It reads forward from a bounded stream with limits and cancellation. |

## Fixtures

`tests/fixtures/nsis` is written by `research/installer-fixtures/nsis.py`.
makensis packed the data. The program in front is ArcForge's own PE file, so no
code of NSIS is stored. The language tables have the default English texts of
NSIS. In the samples `script*.bin` a text of ArcForge replaces the icons. The
others have no uninstaller. `real-*.bin` are from makensis 2.46 and 2.51 and
written by `research/installer-fixtures/samples.py` in the same way.
