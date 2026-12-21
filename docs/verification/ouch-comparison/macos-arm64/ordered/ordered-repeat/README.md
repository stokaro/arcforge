# Updated repeat macOS ARM64 measurements

[Compare the builds](../README.md) · [Source `83224c202`](https://github.com/stokaro/arcforge/tree/83224c202da705383167d2d1627d8744aebe0fc2)
· [Report](report.json) · [CPU and load](activity.json)

There were 342 timed runs across 33 commands after four
warmups per command. The last four preflight samples showed one-minute
load between 1.91 and 2.77. None of the 85 activity samples
during the run found `cargo`, `rustc` or `xtask`. The largest relative
standard deviation was 20.32% for `ouch --quiet` in `tar-create`.

## Wall time

Means in milliseconds. Each ratio compares afc to ordinary ouch on the
same host. For extraction, it uses the preserving afc column.

| Case | afc | afc preserving | ouch | ouch quiet | System | Ratio |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| tar-create | 1301.4 | — | 1945.3 | 1937.9 | tar 1772.4 | 0.669 |
| tar-extract | 6529.9 | 7965.9 | 9021.2 | 8179.9 | tar 7457.1 | 0.883 |
| tar.gz-create | 237.2 | — | 196.4 | 182.0 | tar 660.2 | 1.208 |
| tar.gz-extract | 399.8 | 604.5 | 574.7 | 489.7 | tar 416.8 | 1.052 |
| zip-create | 330.3 | — | 374.4 | 365.9 | zip 546.3 | 0.882 |
| zip-extract | 412.7 | 716.8 | 693.9 | 635.7 | unzip 634.3 | 1.033 |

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
| tar-create | afc | 10 | 1301.4 | 1311.0 | 64.2 | 1162.4 | 1376.3 | 4.9% | 452.8 | 829.8 | 25.3 | 120,248,320 |
| tar-create | ouch | 10 | 1945.3 | 1924.0 | 178.1 | 1633.1 | 2273.7 | 9.2% | 392.1 | 1850.5 | 8.7 | 120,519,168 |
| tar-create | ouch --quiet | 10 | 1937.9 | 1958.9 | 393.7 | 1464.9 | 2443.9 | 20.3% | 345.0 | 1832.8 | 4.1 | 120,519,168 |
| tar-create | tar | 10 | 1772.4 | 1723.3 | 253.7 | 1521.0 | 2201.8 | 14.3% | 406.1 | 1355.3 | 6.2 | 120,237,568 |
| tar-create | tar quiet | 10 | 1748.3 | 1698.3 | 257.9 | 1434.1 | 2235.5 | 14.8% | 367.6 | 1367.6 | 6.2 | 120,237,568 |
| tar-extract | afc | 10 | 6529.9 | 6562.3 | 604.2 | 5435.1 | 7459.5 | 9.3% | 762.1 | 4802.2 | 33.0 | 120,237,568 |
| tar-extract | afc --preserve-metadata | 10 | 7965.9 | 8022.6 | 448.5 | 7106.7 | 8508.1 | 5.6% | 828.1 | 5845.3 | 34.8 | 120,237,568 |
| tar-extract | ouch | 10 | 9021.2 | 9203.0 | 707.6 | 7135.4 | 9560.8 | 7.8% | 881.3 | 7361.5 | 8.4 | 120,237,568 |
| tar-extract | ouch --quiet | 10 | 8179.9 | 7882.0 | 967.3 | 6837.6 | 9682.6 | 11.8% | 789.1 | 6738.9 | 3.7 | 120,237,568 |
| tar-extract | tar | 10 | 7457.1 | 7388.3 | 1103.8 | 5929.0 | 9764.5 | 14.8% | 624.3 | 5677.1 | 6.9 | 120,237,568 |
| tar-extract | tar quiet | 10 | 8456.2 | 8082.5 | 1220.9 | 7014.3 | 10967.8 | 14.4% | 634.1 | 6571.0 | 6.9 | 120,237,568 |
| tar.gz-create | afc | 11 | 237.2 | 233.9 | 11.7 | 221.3 | 254.4 | 4.9% | 416.0 | 92.4 | 20.4 | 5,267,206 |
| tar.gz-create | ouch | 17 | 196.4 | 201.0 | 21.7 | 161.1 | 236.0 | 11.0% | 361.7 | 110.7 | 8.1 | 5,455,639 |
| tar.gz-create | ouch --quiet | 14 | 182.0 | 180.8 | 12.2 | 166.1 | 202.2 | 6.7% | 379.6 | 104.4 | 8.0 | 5,455,639 |
| tar.gz-create | tar | 10 | 660.2 | 637.6 | 60.0 | 613.5 | 797.1 | 9.1% | 572.7 | 84.6 | 6.4 | 5,286,959 |
| tar.gz-create | tar quiet | 10 | 616.7 | 615.0 | 13.3 | 601.7 | 642.3 | 2.2% | 543.8 | 70.8 | 6.4 | 5,286,959 |
| tar.gz-extract | afc | 10 | 399.8 | 395.5 | 22.4 | 366.1 | 439.4 | 5.6% | 94.0 | 308.1 | 16.2 | 5,286,959 |
| tar.gz-extract | afc --preserve-metadata | 10 | 604.5 | 576.9 | 97.2 | 531.5 | 868.2 | 16.1% | 102.5 | 427.5 | 16.6 | 5,286,959 |
| tar.gz-extract | ouch | 10 | 574.7 | 579.8 | 40.6 | 510.5 | 645.3 | 7.1% | 108.5 | 444.1 | 4.1 | 5,286,959 |
| tar.gz-extract | ouch --quiet | 10 | 489.7 | 489.5 | 21.7 | 458.6 | 523.5 | 4.4% | 96.1 | 381.0 | 3.8 | 5,286,959 |
| tar.gz-extract | tar | 10 | 416.8 | 405.0 | 54.3 | 353.4 | 507.9 | 13.0% | 65.0 | 299.9 | 6.4 | 5,286,959 |
| tar.gz-extract | tar quiet | 10 | 456.3 | 443.3 | 32.9 | 428.9 | 529.5 | 7.2% | 65.6 | 331.3 | 6.4 | 5,286,959 |
| zip-create | afc | 10 | 330.3 | 303.5 | 47.6 | 296.4 | 441.3 | 14.4% | 473.0 | 113.2 | 21.7 | 6,307,906 |
| zip-create | ouch | 10 | 374.4 | 368.7 | 15.8 | 367.0 | 418.3 | 4.2% | 296.3 | 102.4 | 13.0 | 6,315,881 |
| zip-create | ouch --quiet | 10 | 365.9 | 365.8 | 3.8 | 361.4 | 374.7 | 1.0% | 290.6 | 97.2 | 12.9 | 6,315,881 |
| zip-create | zip | 10 | 546.3 | 542.7 | 16.5 | 530.3 | 581.5 | 3.0% | 484.1 | 60.7 | 3.3 | 6,359,222 |
| zip-create | zip quiet | 10 | 533.9 | 529.0 | 10.5 | 525.1 | 558.3 | 2.0% | 478.6 | 54.2 | 3.3 | 6,359,222 |
| zip-extract | afc | 10 | 412.7 | 392.2 | 45.0 | 369.4 | 519.0 | 10.9% | 142.0 | 291.1 | 20.2 | 6,359,222 |
| zip-extract | afc --preserve-metadata | 10 | 716.8 | 733.9 | 53.7 | 610.7 | 768.8 | 7.5% | 167.5 | 520.9 | 20.6 | 6,359,222 |
| zip-extract | ouch | 10 | 693.9 | 679.2 | 77.3 | 591.1 | 854.8 | 11.1% | 123.9 | 495.1 | 6.0 | 6,359,222 |
| zip-extract | ouch --quiet | 10 | 635.7 | 648.6 | 63.2 | 514.8 | 725.6 | 9.9% | 117.6 | 466.0 | 5.8 | 6,359,222 |
| zip-extract | unzip | 10 | 634.3 | 607.4 | 68.8 | 564.9 | 768.5 | 10.8% | 197.9 | 389.3 | 2.8 | 6,359,222 |
| zip-extract | unzip quiet | 10 | 578.3 | 579.8 | 33.7 | 519.6 | 643.5 | 5.8% | 187.4 | 345.3 | 2.8 | 6,359,222 |

## Raw measurements

Links contain the individual hyperfine samples, including exit codes.
Start is UTC on December 21, 2026. Load is the one-minute average at
the start and end of timing. JSON whitespace is compacted for review.

| Case | Start | Load before | Load after |
| --- | --- | ---: | ---: |
| [tar-create](raw/tar-create.json) | 06:33:52 | 2.29 | 1.70 |
| [tar-extract](raw/tar-extract.json) | 06:38:35 | 2.66 | 4.79 |
| [tar.gz-create](raw/tar.gz-create.json) | 06:54:24 | 2.59 | 2.30 |
| [tar.gz-extract](raw/tar.gz-extract.json) | 06:54:59 | 2.36 | 3.89 |
| [zip-create](raw/zip-create.json) | 06:56:24 | 2.66 | 2.28 |
| [zip-extract](raw/zip-extract.json) | 06:57:01 | 2.73 | 5.18 |
