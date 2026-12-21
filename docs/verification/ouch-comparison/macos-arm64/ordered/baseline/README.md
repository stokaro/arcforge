# Baseline macOS ARM64 measurements

[Compare the builds](../README.md) · [Source `457f8d1e9`](https://github.com/stokaro/arcforge/tree/457f8d1e9fedc8846ff6c6b57f6363558bd7539f)
· [Report](report.json) · [CPU and load](activity.json)

There were 359 timed runs across 33 commands after four
warmups per command. The last four preflight samples showed one-minute
load between 1.10 and 1.78. None of the 80 activity samples
during the run found `cargo`, `rustc` or `xtask`. The largest relative
standard deviation was 25.31% for `afc` in `tar.gz-extract`.

## Wall time

Means in milliseconds. Each ratio compares afc to ordinary ouch on the
same host. For extraction, it uses the preserving afc column.

| Case | afc | afc preserving | ouch | ouch quiet | System | Ratio |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| tar-create | 1390.1 | — | 1545.4 | 1690.4 | tar 1699.0 | 0.899 |
| tar-extract | 5287.4 | 8721.1 | 9205.2 | 7637.2 | tar 5331.2 | 0.947 |
| tar.gz-create | 216.0 | — | 131.8 | 130.3 | tar 572.4 | 1.638 |
| tar.gz-extract | 321.2 | 578.7 | 455.6 | 408.2 | tar 422.5 | 1.270 |
| zip-create | 475.1 | — | 396.0 | 366.7 | zip 575.8 | 1.200 |
| zip-extract | 485.3 | 903.6 | 624.0 | 601.0 | unzip 727.8 | 1.448 |

## Metadata differences

A cell counts differences from the input archive after applying the
[driver's permitted mode mask and whole-second time rules](../../../../../../scripts/benchmark_ouch_comparison.py).
The report records checked and unavailable values separately. Every
command reproduced the contents and link targets. The
[separate fixture](../baseline/restoration.json) also tests an existing
destination with the same executable.

| Case | Command | File times | File modes | Directory times | Directory modes |
| --- | --- | ---: | ---: | ---: | ---: |
| tar-extract | afc | 36,804 | 36,804 | 2,716 | 2,716 |
| tar-extract | afc --preserve-metadata | 0 | 0 | 0 | 0 |
| tar-extract | ouch | 0 | 0 | 2,716 | 0 |
| tar-extract | ouch --quiet | 0 | 0 | 2,716 | 0 |
| tar-extract | tar | 0 | 0 | 0 | 0 |
| tar-extract | tar quiet | 0 | 0 | 0 | 0 |
| tar.gz-extract | afc | 2,163 | 2,163 | 324 | 324 |
| tar.gz-extract | afc --preserve-metadata | 0 | 0 | 0 | 0 |
| tar.gz-extract | ouch | 0 | 0 | 324 | 0 |
| tar.gz-extract | ouch --quiet | 0 | 0 | 324 | 0 |
| tar.gz-extract | tar | 0 | 0 | 0 | 0 |
| tar.gz-extract | tar quiet | 0 | 0 | 0 | 0 |
| zip-extract | afc | 2,163 | 2,163 | 324 | 324 |
| zip-extract | afc --preserve-metadata | 0 | 0 | 0 | 0 |
| zip-extract | ouch | 2,163 | 0 | 324 | 0 |
| zip-extract | ouch --quiet | 2,163 | 0 | 324 | 0 |
| zip-extract | unzip | 0 | 0 | 0 | 0 |
| zip-extract | unzip quiet | 0 | 0 | 0 | 0 |

## All commands

All times are milliseconds. User and system times are means. The last two
columns give maximum resident memory in MiB and the size of the archive
in bytes. For creation this is the output checked before timing. Each
extraction command for a format reads the same input archive.

| Case | Command | Runs | Mean | Median | SD | Min | Max | CV | User | System | Peak RSS | Archive |
| --- | --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| tar-create | afc | 10 | 1390.1 | 1340.4 | 135.5 | 1252.8 | 1623.7 | 9.7% | 387.4 | 982.0 | 142.2 | 120,248,320 |
| tar-create | ouch | 10 | 1545.4 | 1503.0 | 164.7 | 1350.6 | 1804.9 | 10.7% | 301.8 | 1475.4 | 8.7 | 120,519,168 |
| tar-create | ouch --quiet | 10 | 1690.4 | 1617.7 | 186.5 | 1453.0 | 1936.7 | 11.0% | 302.9 | 1617.7 | 4.1 | 120,519,168 |
| tar-create | tar | 10 | 1699.0 | 1628.2 | 215.3 | 1514.1 | 2205.2 | 12.7% | 390.8 | 1298.2 | 6.2 | 120,237,568 |
| tar-create | tar quiet | 10 | 2154.2 | 2219.3 | 269.4 | 1722.0 | 2498.2 | 12.5% | 452.1 | 1692.8 | 6.2 | 120,237,568 |
| tar-extract | afc | 10 | 5287.4 | 5248.2 | 594.6 | 4431.7 | 6311.3 | 11.2% | 597.5 | 3870.4 | 32.8 | 120,237,568 |
| tar-extract | afc --preserve-metadata | 10 | 8721.1 | 8773.6 | 589.1 | 7765.6 | 9507.2 | 6.8% | 875.6 | 6738.2 | 34.5 | 120,237,568 |
| tar-extract | ouch | 10 | 9205.2 | 9078.5 | 505.5 | 8494.3 | 10421.3 | 5.5% | 894.3 | 7527.3 | 8.4 | 120,237,568 |
| tar-extract | ouch --quiet | 10 | 7637.2 | 7686.3 | 1164.2 | 6216.8 | 9260.0 | 15.2% | 730.4 | 6335.1 | 3.7 | 120,237,568 |
| tar-extract | tar | 10 | 5331.2 | 5215.3 | 507.4 | 4642.2 | 6069.3 | 9.5% | 454.6 | 4120.7 | 6.9 | 120,237,568 |
| tar-extract | tar quiet | 10 | 4568.3 | 4524.5 | 233.2 | 4351.1 | 5011.5 | 5.1% | 341.0 | 3567.9 | 6.9 | 120,237,568 |
| tar.gz-create | afc | 14 | 216.0 | 207.0 | 18.6 | 205.0 | 254.4 | 8.6% | 347.1 | 64.7 | 23.9 | 5,267,206 |
| tar.gz-create | ouch | 24 | 131.8 | 132.8 | 6.9 | 118.7 | 143.7 | 5.3% | 286.0 | 71.4 | 8.3 | 5,455,639 |
| tar.gz-create | ouch --quiet | 21 | 130.3 | 130.2 | 5.4 | 119.4 | 138.5 | 4.2% | 282.1 | 73.0 | 8.0 | 5,455,639 |
| tar.gz-create | tar | 10 | 572.4 | 563.1 | 16.8 | 558.7 | 605.5 | 2.9% | 505.1 | 65.7 | 6.4 | 5,286,959 |
| tar.gz-create | tar quiet | 10 | 564.7 | 553.5 | 22.3 | 552.1 | 607.9 | 3.9% | 501.2 | 62.0 | 6.4 | 5,286,959 |
| tar.gz-extract | afc | 10 | 321.2 | 282.1 | 81.3 | 241.2 | 483.1 | 25.3% | 79.5 | 247.7 | 15.8 | 5,286,959 |
| tar.gz-extract | afc --preserve-metadata | 10 | 578.7 | 584.5 | 76.1 | 448.0 | 704.4 | 13.1% | 94.0 | 442.2 | 16.4 | 5,286,959 |
| tar.gz-extract | ouch | 10 | 455.6 | 434.3 | 58.3 | 418.8 | 606.9 | 12.8% | 91.4 | 332.2 | 4.1 | 5,286,959 |
| tar.gz-extract | ouch --quiet | 10 | 408.2 | 393.5 | 33.7 | 373.8 | 481.0 | 8.3% | 84.7 | 306.4 | 3.8 | 5,286,959 |
| tar.gz-extract | tar | 10 | 422.5 | 413.7 | 44.9 | 383.1 | 525.2 | 10.6% | 65.7 | 305.7 | 6.4 | 5,286,959 |
| tar.gz-extract | tar quiet | 10 | 573.3 | 549.7 | 56.6 | 521.1 | 702.7 | 9.9% | 77.8 | 416.7 | 6.4 | 5,286,959 |
| zip-create | afc | 10 | 475.1 | 465.9 | 51.0 | 424.0 | 575.2 | 10.7% | 366.0 | 98.8 | 21.0 | 6,307,906 |
| zip-create | ouch | 10 | 396.0 | 396.1 | 25.7 | 361.6 | 433.8 | 6.5% | 307.7 | 104.7 | 13.0 | 6,315,881 |
| zip-create | ouch --quiet | 10 | 366.7 | 367.4 | 29.4 | 320.9 | 408.5 | 8.0% | 289.3 | 89.3 | 12.9 | 6,315,881 |
| zip-create | zip | 10 | 575.8 | 551.8 | 48.3 | 534.4 | 684.2 | 8.4% | 494.1 | 76.1 | 3.3 | 6,359,222 |
| zip-create | zip quiet | 10 | 555.3 | 552.7 | 14.4 | 538.2 | 583.8 | 2.6% | 488.1 | 64.7 | 3.3 | 6,359,222 |
| zip-extract | afc | 10 | 485.3 | 489.2 | 52.4 | 404.8 | 596.9 | 10.8% | 138.1 | 300.0 | 20.7 | 6,359,222 |
| zip-extract | afc --preserve-metadata | 10 | 903.6 | 900.1 | 47.9 | 837.6 | 1006.6 | 5.3% | 176.0 | 625.0 | 21.0 | 6,359,222 |
| zip-extract | ouch | 10 | 624.0 | 629.4 | 63.7 | 518.8 | 693.1 | 10.2% | 121.3 | 473.7 | 5.9 | 6,359,222 |
| zip-extract | ouch --quiet | 10 | 601.0 | 614.6 | 55.7 | 496.0 | 672.3 | 9.3% | 113.6 | 448.6 | 5.8 | 6,359,222 |
| zip-extract | unzip | 10 | 727.8 | 716.8 | 83.9 | 646.1 | 949.4 | 11.5% | 207.7 | 430.9 | 2.8 | 6,359,222 |
| zip-extract | unzip quiet | 10 | 667.7 | 629.9 | 93.4 | 572.8 | 803.5 | 14.0% | 196.3 | 406.3 | 2.8 | 6,359,222 |

## Raw measurements

Links contain the individual hyperfine samples, including exit codes.
Start is UTC on December 21, 2026. Load is the one-minute average at
the start and end of timing. JSON whitespace is compacted for review.

| Case | Start | Load before | Load after |
| --- | --- | ---: | ---: |
| [tar-create](raw/tar-create.json) | 05:03:53 | 2.51 | 1.73 |
| [tar-extract](raw/tar-extract.json) | 05:07:57 | 2.94 | 6.92 |
| [tar.gz-create](raw/tar.gz-create.json) | 05:22:09 | 2.64 | 2.59 |
| [tar.gz-extract](raw/tar.gz-extract.json) | 05:23:05 | 2.12 | 3.49 |
| [zip-create](raw/zip-create.json) | 05:24:55 | 2.35 | 2.06 |
| [zip-extract](raw/zip-extract.json) | 05:25:35 | 2.85 | 4.01 |
