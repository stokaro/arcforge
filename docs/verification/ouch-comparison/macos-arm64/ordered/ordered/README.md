# Updated macOS ARM64 measurements

[Compare the builds](../README.md) · [Source `83224c202`](https://github.com/stokaro/arcforge/tree/83224c202da705383167d2d1627d8744aebe0fc2)
· [Report](report.json) · [CPU and load](activity.json)

There were 353 timed runs across 33 commands after four
warmups per command. The last four preflight samples showed one-minute
load between 1.28 and 1.53. None of the 89 activity samples
during the run found `cargo`, `rustc` or `xtask`. The largest relative
standard deviation was 22.49% for `tar quiet` in `tar-create`.

## Wall time

Means in milliseconds. Each ratio compares afc to ordinary ouch on the
same host. For extraction, it uses the preserving afc column.

| Case | afc | afc preserving | ouch | ouch quiet | System | Ratio |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| tar-create | 1566.6 | — | 1935.6 | 1577.5 | tar 1557.7 | 0.809 |
| tar-extract | 6264.7 | 8078.1 | 9114.1 | 9136.8 | tar 7473.8 | 0.886 |
| tar.gz-create | 223.6 | — | 185.8 | 160.3 | tar 646.6 | 1.203 |
| tar.gz-extract | 390.6 | 622.8 | 678.1 | 563.3 | tar 490.8 | 0.919 |
| zip-create | 401.1 | — | 485.2 | 416.0 | zip 652.3 | 0.827 |
| zip-extract | 477.3 | 787.0 | 614.1 | 635.9 | unzip 799.1 | 1.282 |

## Metadata differences

A cell counts differences from the input archive after applying the
[driver's permitted mode mask and whole-second time rules](../../../../../../scripts/benchmark_ouch_comparison.py).
The report records checked and unavailable values separately. Every
command reproduced the contents and link targets. The
[separate fixture](../ordered/restoration.json) also tests an existing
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
| tar-create | afc | 10 | 1566.6 | 1438.2 | 322.1 | 1330.4 | 2334.4 | 20.6% | 526.2 | 1018.6 | 23.8 | 120,248,320 |
| tar-create | ouch | 10 | 1935.6 | 1955.3 | 241.6 | 1659.3 | 2252.3 | 12.5% | 375.5 | 1842.5 | 8.7 | 120,519,168 |
| tar-create | ouch --quiet | 10 | 1577.5 | 1595.9 | 73.5 | 1468.3 | 1678.8 | 4.7% | 282.8 | 1513.8 | 4.1 | 120,519,168 |
| tar-create | tar | 10 | 1557.7 | 1540.8 | 80.0 | 1477.5 | 1737.1 | 5.1% | 361.9 | 1180.9 | 6.2 | 120,237,568 |
| tar-create | tar quiet | 10 | 2209.2 | 2071.2 | 496.8 | 1615.5 | 3017.0 | 22.5% | 446.2 | 1727.6 | 6.2 | 120,237,568 |
| tar-extract | afc | 10 | 6264.7 | 6288.4 | 174.3 | 6007.8 | 6530.2 | 2.8% | 729.0 | 4669.6 | 33.1 | 120,237,568 |
| tar-extract | afc --preserve-metadata | 10 | 8078.1 | 8307.4 | 679.7 | 6982.5 | 9278.5 | 8.4% | 846.0 | 6007.8 | 34.7 | 120,237,568 |
| tar-extract | ouch | 10 | 9114.1 | 9030.7 | 302.5 | 8769.4 | 9897.6 | 3.3% | 876.8 | 7461.5 | 8.4 | 120,237,568 |
| tar-extract | ouch --quiet | 10 | 9136.8 | 9179.7 | 305.4 | 8400.1 | 9437.6 | 3.3% | 835.3 | 7445.6 | 3.6 | 120,237,568 |
| tar-extract | tar | 10 | 7473.8 | 7432.7 | 315.0 | 7074.8 | 8053.9 | 4.2% | 631.1 | 5672.7 | 6.9 | 120,237,568 |
| tar-extract | tar quiet | 10 | 7396.2 | 7282.7 | 1353.1 | 5021.1 | 9166.4 | 18.3% | 552.2 | 5698.8 | 6.9 | 120,237,568 |
| tar.gz-create | afc | 14 | 223.6 | 219.2 | 17.3 | 202.0 | 260.6 | 7.7% | 397.7 | 83.9 | 20.4 | 5,267,206 |
| tar.gz-create | ouch | 18 | 185.8 | 173.7 | 33.3 | 147.9 | 244.9 | 17.9% | 353.6 | 99.9 | 8.1 | 5,455,639 |
| tar.gz-create | ouch --quiet | 21 | 160.3 | 161.7 | 12.5 | 130.8 | 177.8 | 7.8% | 346.1 | 91.8 | 8.0 | 5,455,639 |
| tar.gz-create | tar | 10 | 646.6 | 644.8 | 24.2 | 620.8 | 699.2 | 3.7% | 559.6 | 84.5 | 6.4 | 5,286,959 |
| tar.gz-create | tar quiet | 10 | 639.6 | 628.8 | 34.1 | 606.9 | 717.0 | 5.3% | 556.7 | 80.7 | 6.4 | 5,286,959 |
| tar.gz-extract | afc | 10 | 390.6 | 395.7 | 46.3 | 328.2 | 456.7 | 11.8% | 97.4 | 294.1 | 16.2 | 5,286,959 |
| tar.gz-extract | afc --preserve-metadata | 10 | 622.8 | 611.9 | 62.7 | 512.4 | 722.6 | 10.1% | 109.3 | 448.1 | 16.7 | 5,286,959 |
| tar.gz-extract | ouch | 10 | 678.1 | 679.6 | 119.2 | 507.2 | 862.3 | 17.6% | 121.3 | 504.2 | 4.1 | 5,286,959 |
| tar.gz-extract | ouch --quiet | 10 | 563.3 | 577.4 | 98.4 | 414.1 | 763.1 | 17.5% | 104.0 | 420.4 | 3.8 | 5,286,959 |
| tar.gz-extract | tar | 10 | 490.8 | 485.2 | 54.2 | 421.9 | 603.4 | 11.0% | 72.1 | 344.0 | 6.4 | 5,286,959 |
| tar.gz-extract | tar quiet | 10 | 481.9 | 480.1 | 74.3 | 409.3 | 671.9 | 15.4% | 66.6 | 332.9 | 6.4 | 5,286,959 |
| zip-create | afc | 10 | 401.1 | 402.8 | 53.0 | 294.3 | 468.5 | 13.2% | 523.7 | 154.1 | 21.8 | 6,307,906 |
| zip-create | ouch | 10 | 485.2 | 482.4 | 35.0 | 438.3 | 553.0 | 7.2% | 362.0 | 146.0 | 13.0 | 6,315,881 |
| zip-create | ouch --quiet | 10 | 416.0 | 406.7 | 21.0 | 396.8 | 452.9 | 5.1% | 319.2 | 117.1 | 12.9 | 6,315,881 |
| zip-create | zip | 10 | 652.3 | 633.0 | 63.9 | 597.9 | 808.0 | 9.8% | 556.2 | 92.0 | 3.3 | 6,359,222 |
| zip-create | zip quiet | 10 | 638.4 | 648.4 | 46.3 | 558.6 | 686.9 | 7.2% | 547.7 | 88.2 | 3.3 | 6,359,222 |
| zip-extract | afc | 10 | 477.3 | 480.1 | 64.3 | 360.1 | 603.9 | 13.5% | 145.6 | 340.9 | 20.3 | 6,359,222 |
| zip-extract | afc --preserve-metadata | 10 | 787.0 | 752.1 | 112.5 | 649.6 | 971.3 | 14.3% | 173.7 | 561.5 | 20.7 | 6,359,222 |
| zip-extract | ouch | 10 | 614.1 | 595.0 | 100.3 | 522.1 | 883.5 | 16.3% | 115.0 | 440.1 | 6.0 | 6,359,222 |
| zip-extract | ouch --quiet | 10 | 635.9 | 639.2 | 37.5 | 579.2 | 689.8 | 5.9% | 119.0 | 476.5 | 5.8 | 6,359,222 |
| zip-extract | unzip | 10 | 799.1 | 784.3 | 85.4 | 716.0 | 1019.1 | 10.7% | 219.4 | 502.1 | 2.8 | 6,359,222 |
| zip-extract | unzip quiet | 10 | 617.5 | 597.0 | 69.5 | 553.3 | 777.3 | 11.3% | 186.1 | 357.2 | 2.8 | 6,359,222 |

## Raw measurements

Links contain the individual hyperfine samples, including exit codes.
Start is UTC on December 21, 2026. Load is the one-minute average at
the start and end of timing. JSON whitespace is compacted for review.

| Case | Start | Load before | Load after |
| --- | --- | ---: | ---: |
| [tar-create](raw/tar-create.json) | 06:01:07 | 2.90 | 2.08 |
| [tar-extract](raw/tar-extract.json) | 06:06:10 | 2.54 | 5.90 |
| [tar.gz-create](raw/tar.gz-create.json) | 06:22:37 | 2.35 | 1.98 |
| [tar.gz-extract](raw/tar.gz-extract.json) | 06:23:14 | 1.90 | 5.48 |
| [zip-create](raw/zip-create.json) | 06:25:33 | 2.48 | 2.27 |
| [zip-extract](raw/zip-extract.json) | 06:26:17 | 2.49 | 6.81 |
