# Choosing a forward tree decoder

**Keep the x86-64 reader.** The branch experiment saved 11 ms on a hosted
Linux machine, but it gained only 1.68 ms on the Xeon and lost 12.68 ms on
the first Intel Mac run. On the repeat the raw loop gained 64.64 ms while
extraction lost 54.48 ms. An improvement in a raw loop alone does not meet
the [extraction criterion](https://github.com/stokaro/arcforge/issues/898).

**Use fixed-size forward trees on ARM64 Linux and macOS.** With only that
change, reading the final 64 KiB took 4.2% less time on Linux and 2.8% less
on macOS on the M3 Pro. Gains varied by machine. The virtual M1 split its
16 extraction pairs evenly and the median raw time increased by 4 ms.
The two M3 Pro environments share a processor model. The same change
may have different effects on other files and machines.

## What costs time

The [earlier study](README.md#where-the-time-goes) located most of the
difference in LZMA2. With no filesystem or 7z container involved, the
unmodified Rust reader on the Xeon took 838.39 ms against 618.96 ms for
`xz`. That leaves **219.43 ms** in the raw comparison. Reading one late
file with the existing CLI took 870.60 ms against 644.95 ms for streaming
everything with libarchive. Those commands do different work. Both must
decode the same prefix before they can return its last bytes.

The range decoder updates a probability and its range before it can read
the next bit. We tested two ways to reduce time in that serial loop.

- The [trial patch](decoder-trial.diff) branched at binary choices that the
  next instruction tests and used three explicit model lookups for short
  lengths on x86-64. The processor and workload affected whether it paid off.
  Neither change enters the x86-64 build.
- The [selected implementation](../../../vendor/lzma-rust2/src/range_dec.rs)
  lets the compiler see the number of bits for each forward tree. The 8,
  64 and 256 element models need 3, 6 and 8 decisions. The same scalar bit
  operation updates the same probabilities. The
  [test](../../../vendor/lzma-rust2/src/range_dec/trees.rs) checks the
  symbol, model, input position and registers. Block traversal, integrity
  checks, cancellation points and dictionary allocation are unchanged.

## Measurements

[Raw samples](decisions.json) include all measured pairs. Each arrow runs
from the baseline to the candidate. Times are medians in milliseconds.
A win is a strictly shorter elapsed time at the same round index, out of 16.
Rows marked **selected** retest the shipping decoder after removing the
experimental x86-64 paths. Other rows measure the trial. A lower median
can coincide with fewer paired wins.

| Host | Last file | Wins | Raw block | Wins | xz | bsdtar full stream |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| Debian 13 · Xeon E-2276G | 870.60 → 868.92 | 9 | 838.39 → 836.24 | 7 | 618.96 | 644.95 |
| Debian 12 · M3 Pro | 565.18 → 545.81 | 15 | 567.61 → 548.89 | 16 | 601.40 | 632.81 |
| macOS · M3 Pro | 790.23 → 761.80 | 15 | 798.56 → 781.95 | 13 | 794.59 | 790.37 |
| Debian 12 · M3 Pro, selected | 571.50 → 547.31 | 16 | 573.41 → 554.69 | 16 | 605.21 | 635.35 |
| macOS · M3 Pro, selected | 752.30 → 731.41 | 14 | 761.12 → 743.73 | 15 | 747.92 | 765.37 |
| [Ubuntu 24.04 · EPYC 9V74](https://github.com/stokaro/arcforge/actions/runs/50833428260/job/156886333950) | 863.27 → 852.55 | 16 | 893.35 → 876.59 | 16 | 837.02 | 875.60 |
| [macOS 15 · M1](https://github.com/stokaro/arcforge/actions/runs/50833428260/job/156886333576) | 967.97 → 952.27 | 8 | 962.10 → 966.08 | 6 | 1009.55 | 1067.11 |
| [macOS 15 · i7-8700B](https://github.com/stokaro/arcforge/actions/runs/50833428260/job/156886333926) | 1067.97 → 1080.65 | 10 | 1048.63 → 1022.95 | 10 | 707.19 | 1088.66 |
| [macOS 15 · Intel, repeat](https://github.com/stokaro/arcforge/actions/runs/50833428260/job/156909560972) | 1256.74 → 1311.22 | 5 | 1255.23 → 1190.59 | 13 | 889.08 | 1283.65 |

| Host | First file, elapsed | First file, CPU | Last file, CPU | Raw block, CPU | xz CPU | bsdtar CPU |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| Debian 13 · Xeon E-2276G | 17.19 → 16.75 | 17.06 → 16.65 | 870.25 → 868.70 | 838.05 → 835.97 | 618.71 | 644.71 |
| Debian 12 · M3 Pro | 8.60 → 8.04 | 8.56 → 8.00 | 564.86 → 545.61 | 567.27 → 548.63 | 601.11 | 631.89 |
| macOS · M3 Pro | 17.85 → 17.04 | 16.04 → 15.28 | 782.87 → 755.39 | 789.75 → 773.78 | 786.09 | 786.02 |
| Debian 12 · M3 Pro, selected | 8.51 → 7.98 | 8.47 → 7.94 | 570.44 → 547.06 | 572.98 → 554.02 | 604.48 | 634.67 |
| macOS · M3 Pro, selected | 16.29 → 16.19 | 14.70 → 14.55 | 749.22 → 728.08 | 759.57 → 742.13 | 745.98 | 763.46 |
| Ubuntu 24.04 · EPYC 9V74 | 16.27 → 15.86 | 16.20 → 15.82 | 863.11 → 852.38 | 893.08 → 876.33 | 836.79 | 875.33 |
| macOS 15 · M1 | 27.76 → 25.75 | 26.11 → 23.37 | 965.40 → 950.21 | 960.34 → 964.30 | 1007.98 | 1061.63 |
| macOS 15 · i7-8700B | 29.90 → 29.15 | 26.49 → 25.95 | 1064.02 → 1075.06 | 1046.14 → 1020.84 | 703.20 | 1086.29 |
| macOS 15 · Intel, repeat | 38.63 → 36.32 | 34.05 → 32.72 | 1252.30 → 1306.22 | 1252.61 → 1188.20 | 886.06 | 1277.97 |

The first Intel Mac job printed its complete measurements before an
artifact upload failed. The repeat is a separate measurement. The Ubuntu and M1 jobs retained their original samples and count once.
The hosted jobs used Ubuntu 24.04 or macOS 15.8.3. The other systems ran
Debian 13 on an Intel Xeon E-2276G at 3.80 GHz, Debian 12 on ARM64 in a
Linux VM and macOS 27.3 on an Apple M3 Pro. All builds used
the locked dependencies and Rust 1.100.1 with LLVM 23.1.5.

## Reproduce the decision

Use the [paired build instructions](README.md#repeat-the-comparison) from
a checkout containing the study and the control revision.

1. For the control, export `0847a55dcf940fdc42f43ec492bdcd2a8b857fc7`
   to the empty base directory. This includes the earlier ARM64 inline hint.
2. For the trial, export that same revision to a second directory and
   apply the patch there with `git apply --unidiff-zero /path/to/decoder-trial.diff`.
   The [paired workflow](https://github.com/stokaro/arcforge/blob/122f64800e37797770a1d3787a335213b47f15eb/.github/workflows/probe-archive-metrics.yml)
   builds the equivalent sources. For the selected version start from the
   control again and copy only `vendor/lzma-rust2/src/range_dec.rs` and
   `vendor/lzma-rust2/src/range_dec/trees.rs` from this checkout.
3. Build the two pairs with the same compiler flags. Pass the second
   directory to `build_pair` for the candidate. Use `--rounds 16`.
   Each round reverses the order. Discard two warmups.
4. Check the decoder separately in the candidate directory.

```bash
rustc --edition 2024 --test --crate-name lzma_rust2 --cfg 'feature="std"' \
  -o decision-tests vendor/lzma-rust2/src/lib.rs
./decision-tests range_dec::trees::
```

[measure.py](measure.py) checks the 100 two-MiB text files and the final
64 KiB against an independent decompressor. The decoded size is 209,780,736
bytes. The raw LZMA2 stream is 25,964,122 bytes with a 1 MiB dictionary.
Its SHA-256 on all three local systems was
`17d38376affcf4497f5ec5b34c54a7a2623935d827e0b6470ac00d6aa38d7a7f`.
Archive metadata can differ across hosts. Both readers and the full
libarchive and xz output must match every original byte before timing.
Both CLIs extract the first and last files separately into fresh
directories. Each file is compared after the timer stops. The selective
bsdtar command did not return the correct late file, so only its verified
full stream is timed. Child CPU time combines user and system time.
