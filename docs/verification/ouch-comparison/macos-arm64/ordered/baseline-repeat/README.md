# Baseline repeat macOS ARM64 measurements

[Compare the builds](../README.md) · [Source `457f8d1e9`](https://github.com/stokaro/arcforge/tree/457f8d1e9fedc8846ff6c6b57f6363558bd7539f)
· [Report](report.json) · [CPU and load](activity.json)

There were 280 timed runs across 28 commands after four
warmups per command. The last four preflight samples showed one-minute
load between 1.01 and 1.89. None of the 78 activity samples
during the run found `cargo`, `rustc` or `xtask`. The largest relative
standard deviation was 59.52% for `ouch` in `tar.gz-extract`.

## Wall time

Means in milliseconds. Each ratio compares afc to ordinary ouch on the
same host. For extraction, it uses the preserving afc column.

| Case | afc | afc preserving | ouch | ouch quiet | System | Ratio |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| tar-create | 1134.7 | — | 1313.3 | 1381.2 | tar 1521.7 | 0.864 |
| tar-extract | 5899.3 | 8908.6 | 8227.7 | 6831.7 | tar 5649.2 | 1.083 |
| tar.gz-extract | 328.3 | 557.9 | 817.6 | 459.0 | tar 359.6 | 0.682 |
| zip-create | 457.6 | — | 383.7 | 382.9 | zip 614.0 | 1.193 |
| zip-extract | 406.6 | 851.1 | 563.2 | 499.8 | unzip 591.0 | 1.511 |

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
| tar-create | afc | 10 | 1134.7 | 1115.2 | 36.4 | 1098.2 | 1204.8 | 3.2% | 329.9 | 788.0 | 142.9 | 120,248,320 |
| tar-create | ouch | 10 | 1313.3 | 1308.3 | 29.6 | 1285.3 | 1380.0 | 2.3% | 273.2 | 1284.0 | 8.7 | 120,519,168 |
| tar-create | ouch --quiet | 10 | 1381.2 | 1344.1 | 103.7 | 1295.2 | 1598.4 | 7.5% | 261.5 | 1332.8 | 4.1 | 120,519,168 |
| tar-create | tar | 10 | 1521.7 | 1516.8 | 136.8 | 1335.5 | 1762.4 | 9.0% | 356.5 | 1156.4 | 6.2 | 120,237,568 |
| tar-create | tar quiet | 10 | 1994.4 | 1964.3 | 213.6 | 1732.4 | 2284.0 | 10.7% | 419.4 | 1560.3 | 6.2 | 120,237,568 |
| tar-extract | afc | 10 | 5899.3 | 6019.1 | 485.1 | 5078.1 | 6435.6 | 8.2% | 680.4 | 4374.1 | 32.8 | 120,237,568 |
| tar-extract | afc --preserve-metadata | 10 | 8908.6 | 8693.3 | 1114.3 | 7329.3 | 11129.7 | 12.5% | 891.2 | 6806.7 | 34.5 | 120,237,568 |
| tar-extract | ouch | 10 | 8227.7 | 8154.6 | 500.3 | 7473.4 | 8828.9 | 6.1% | 812.5 | 6785.2 | 8.4 | 120,237,568 |
| tar-extract | ouch --quiet | 10 | 6831.7 | 6616.2 | 871.5 | 5681.0 | 8389.4 | 12.8% | 637.4 | 5568.0 | 3.7 | 120,237,568 |
| tar-extract | tar | 10 | 5649.2 | 5379.2 | 920.6 | 4662.6 | 7193.6 | 16.3% | 478.5 | 4317.7 | 6.9 | 120,237,568 |
| tar-extract | tar quiet | 10 | 6094.0 | 6047.6 | 1237.7 | 4840.9 | 8907.1 | 20.3% | 452.6 | 4717.7 | 6.9 | 120,237,568 |
| tar.gz-extract | afc | 10 | 328.3 | 295.5 | 60.4 | 277.1 | 443.0 | 18.4% | 76.5 | 235.1 | 16.0 | 5,286,959 |
| tar.gz-extract | afc --preserve-metadata | 10 | 557.9 | 539.1 | 51.4 | 511.0 | 678.7 | 9.2% | 91.7 | 433.5 | 16.3 | 5,286,959 |
| tar.gz-extract | ouch | 10 | 817.6 | 662.3 | 486.6 | 400.2 | 1675.6 | 59.5% | 150.0 | 621.7 | 4.1 | 5,286,959 |
| tar.gz-extract | ouch --quiet | 10 | 459.0 | 414.7 | 105.0 | 376.1 | 680.1 | 22.9% | 85.9 | 314.7 | 3.8 | 5,286,959 |
| tar.gz-extract | tar | 10 | 359.6 | 347.3 | 47.4 | 318.4 | 484.0 | 13.2% | 58.0 | 250.4 | 6.4 | 5,286,959 |
| tar.gz-extract | tar quiet | 10 | 431.4 | 436.1 | 44.8 | 359.8 | 494.8 | 10.4% | 62.6 | 312.5 | 6.4 | 5,286,959 |
| zip-create | afc | 10 | 457.6 | 465.2 | 16.1 | 420.3 | 470.7 | 3.5% | 355.6 | 93.9 | 21.1 | 6,307,906 |
| zip-create | ouch | 10 | 383.7 | 385.8 | 22.2 | 331.5 | 412.6 | 5.8% | 301.7 | 98.2 | 13.0 | 6,315,881 |
| zip-create | ouch --quiet | 10 | 382.9 | 387.6 | 13.4 | 358.6 | 401.7 | 3.5% | 298.7 | 99.7 | 12.9 | 6,315,881 |
| zip-create | zip | 10 | 614.0 | 578.8 | 109.7 | 544.1 | 912.2 | 17.9% | 517.4 | 82.9 | 3.3 | 6,359,222 |
| zip-create | zip quiet | 10 | 573.0 | 554.2 | 46.8 | 539.9 | 691.8 | 8.2% | 498.4 | 72.2 | 3.3 | 6,359,222 |
| zip-extract | afc | 10 | 406.6 | 389.4 | 72.0 | 340.7 | 583.0 | 17.7% | 126.7 | 249.8 | 20.7 | 6,359,222 |
| zip-extract | afc --preserve-metadata | 10 | 851.1 | 793.9 | 264.3 | 674.1 | 1582.6 | 31.0% | 174.4 | 572.8 | 21.0 | 6,359,222 |
| zip-extract | ouch | 10 | 563.2 | 519.8 | 122.3 | 478.5 | 863.9 | 21.7% | 113.9 | 432.0 | 6.0 | 6,359,222 |
| zip-extract | ouch --quiet | 10 | 499.8 | 474.3 | 70.7 | 424.3 | 605.7 | 14.2% | 102.6 | 375.0 | 5.8 | 6,359,222 |
| zip-extract | unzip | 10 | 591.0 | 556.5 | 129.4 | 443.6 | 933.9 | 21.9% | 188.3 | 309.9 | 2.8 | 6,359,222 |
| zip-extract | unzip quiet | 10 | 582.7 | 582.4 | 88.5 | 460.1 | 732.5 | 15.2% | 186.0 | 337.3 | 2.8 | 6,359,222 |

## Raw measurements

Links contain the individual hyperfine samples, including exit codes.
Start is UTC on December 21, 2026. Load is the one-minute average at
the start and end of timing. JSON whitespace is compacted for review.

| Case | Start | Load before | Load after |
| --- | --- | ---: | ---: |
| [tar-create](raw/tar-create.json) | 05:33:08 | 2.33 | 2.22 |
| [tar-extract](raw/tar-extract.json) | 05:37:17 | 2.73 | 5.26 |
| [tar.gz-extract](raw/tar.gz-extract.json) | 05:51:54 | 2.41 | 3.03 |
| [zip-create](raw/zip-create.json) | 05:53:17 | 2.18 | 1.88 |
| [zip-extract](raw/zip-extract.json) | 05:53:57 | 1.96 | 3.10 |
