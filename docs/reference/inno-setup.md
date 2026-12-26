# Inno Setup reuse inventory

The reader of [Inno Setup installers](../installer-files.md#inno-setup) follows
the sources that the author publishes. This page records what was taken and
what ArcForge changed. Paths are relative to
`crates/core/src/archive/package/inno`.

## Pinned source

| | |
| --- | --- |
| Repository | [jrsoftware/issrc](https://github.com/jrsoftware/issrc) |
| Revisions | The tags `is-5_5_0` to `is-7_1_1`. The last is [`2527da77ff7983514f535d19391a748c5d898336`](https://github.com/jrsoftware/issrc/tree/2527da77ff7983514f535d19391a748c5d898336) |
| License | Inno Setup License, [text](../../licenses/inno-setup.txt) |
| Copyright | (C) 1997-2026 Jordan Russell, portions (C) 2000-2026 Martijn Laan |

No Pascal code is in ArcForge, and no part of the compiler or of the setup
program is shipped.

## What was taken

| File | From | Changes |
| --- | --- | --- |
| `layout.rs`, `records.rs`, `chunks.rs` | `Struct.pas`, later `Shared.Struct.pas`: the IDs, the records and the options | One description of the differences instead of one unit for each release. Every count, length and offset is checked. Fields without a use are passed over. |
| `slices.rs` | `Extract.pas`, later `Setup.FileExtractor.pas`: the names and headers of data files, and how a chunk goes on in the next one | Files are found by the shared resolver. |
| `protection.rs` | `Main.pas`, `Extract.pas`, `Shared.EncryptionFunc.pas`: the password check, the keys and the nonces | Written in Rust. ARC4, XChaCha20 and PBKDF2 in `cipher.rs` are written from their public descriptions and tested with published values. |
| `names.rs` | `CmnFunc2.pas`, later `Shared.CommonFunc.pas`: `SkipPastConst`, which finds the end of a constant | All constants are found in one pass. They stay in the path and are not replaced. |
| `code_page.rs` | `Compile.pas`, `CmnFunc2.pas`: the bytes that start a character of two bytes, from the computer that compiles. `SelLangForm.pas`: a language with the code page 0 is offered on every computer | The author's setup leaves the names to the computer that it runs on. ArcForge guesses their code page from these bytes and the languages. |
| `calls.rs` | `Compress.pas`, later `Compression.Base.pas`: `TransformCallInstructions` | Only the way back. It works on a stream in blocks of 64 KiB. |

## Test data

[`inno-records.py`](../../research/installer-fixtures/inno-records.py) reads the
structure units and writes the
[table of records](../../tests/fixtures/inno/records.txt). The tests make
installers from this table, so it does not come from `layout.rs`, and each
checks the other. To write it again, save the unit of each tag and run:

```sh
python3 -B research/installer-fixtures/inno-records.py \
  5.5.0+ansi=5_5_0.pas 5.5.6+ansi=5_5_6.pas 5.5.7+ansi=5_6_1.pas \
  6.0.0=6_0_5.pas 6.1.0=6_2_2.pas 6.3.0=6_3_3.pas 6.4.0.1=6_4_1.pas \
  6.4.2=6_4_2.pas 6.4.3=6_4_3.pas 6.5.0=6_5_1.pas 6.5.2=6_5_4.pas \
  6.6.0=6_6_0.pas 6.6.1=6_6_1.pas 6.7.0=6_7_4.pas 7.0.0.1=7_0_0_2.pas \
  7.0.0.3=7_1_0.pas 7.1.1=7_1_1.pas > tests/fixtures/inno/records.txt
```

[`samples.py`](../../research/installer-fixtures/samples.py) makes scripts for
the compilers of the author. The fixtures `real-*.bin` are parts of what they
wrote: the records of our own scripts, the chunks with our own files, and the
default names that the compiler puts in, such as fonts. No program, message,
image or library of Inno Setup is in them.
[`iscrypt.c`](../../research/installer-fixtures/iscrypt.c) has the three
functions that the compilers up to 6.3 call for ARC4. `ArcFour.pas` declares
them, and the code is ours.
