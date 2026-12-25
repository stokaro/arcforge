# deark reuse inventory

The [ARC reader](../arc.md) takes the layout of the format and the rules of
methods 3 to 6 from deark. This page records what was taken and what ArcForge
changed.

## Pinned source

| | |
| --- | --- |
| Project | [deark](https://github.com/jsummers/deark) |
| Revision | [`316a2c52a3c54ec7fc81a211f2ffd376329026c0`](https://github.com/jsummers/deark/tree/316a2c52a3c54ec7fc81a211f2ffd376329026c0) |
| License | MIT-style; [notice](../../licenses/deark-MIT.txt) |
| Author | Copyright (C) 2016-2026 Jason Summers |

deark is written in C and is not a dependency. The files used have no code of
another author; the `foreign` folder of deark was not used.

## ARC

Paths are relative to `crates/core/src/archive/arc/`. The code was written for
ArcForge's streams after the C files, so no file is a copy.

| ArcForge file | Upstream file | Changes |
| --- | --- | --- |
| `format.rs` | `modules/arc.c`: the fields of a header, the end marks, the records of ARC 6, the comments of PKPAK and PAK | Headers are read one at a time within the length of the archive. A header must be possible before it counts. Spark and ArcMac are left out. |
| `decode.rs` | `src/fmtutil-rle.c` (runs), `src/fmtutil-cmpr.c` (Huffman codes of method 4), `src/fmtutil-lzw.c` (methods 5 and 6) | Bits come from a bounded reader with limits and cancellation, and output goes out in pieces. A damaged code or tree is an error. |

Methods 8 and 9 use ArcForge's own decoder of Unix `compress`,
`crates/core/src/archive/stream/lzw.rs`.

## Method 7

deark names method 7 and does not read it. It differs from method 6 only in
the place that a string gets in the table, and so in the numbers of the codes.
The rule was found by running a program, not by reading one:

1. `arc` 5.21q reads method 7. It was given archives whose files have one code
   each, for all 4,096 codes, and printed the byte of each code that is in the
   table at the start.
2. The code of the byte `B` came out as `(B - 1) * 2785` modulo 4096. With the
   sum of method 6, where a string of one byte starts from `FFFF`, the
   place is `((before + byte) mod 65536) * 2785` modulo 4096.
3. `research/legacy-archives/make_old_arc.py` writes whole files with that
   rule, long enough to fill the table. `arc` reads them, and its output equals
   the input.

The source of `arc` is under the GPL. Neither it nor the source of nomarch or
The Unarchiver was read.
