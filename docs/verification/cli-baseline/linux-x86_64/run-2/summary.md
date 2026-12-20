### Packaged CLI performance: x86_64-unknown-linux-gnu

Runner unknown unknown (unknown), image unknown unknown, Ubuntu 26.04.1 LTS. CPU Intel(R) Core(TM) i7-1060NG7 CPU @ 1.20GHz, 8 logical CPUs, 15 GiB memory.

Corpus: 1002 files in 23 folders, 14.3 MiB. Median of 3 runs (create: one run). Report only; a command over 120 s fails.

| Format | Archive MiB | Create ms | Index (list) ms | One entry (preview) ms | Test ms | Extract ms | Extract MiB/s | Extract peak MiB |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| zip | 7.4 | 558.8 | 15.4 | 14.1 | 48.5 | 84.8 | 168.7 | 16.6 |
| 7z | 6.8 | 5694.5 | 15.7 | 13.3 | 209.2 | 245.8 | 58.2 | 17.5 |
| tar.gz | 6.8 | 259.7 | 35.9 | 48.8 | 53.6 | 48.6 | 294.2 | 16.8 |
| tar.zst | 8.6 | 626.2 | 86.6 | 137.9 | 160.3 | 81.3 | 176.0 | 17.2 |
| rar | 7.1 | 2380.1 | 14.5 | 10.3 | 78.3 | 74.1 | 193.0 | 30.1 |

Cancellation: `test` of a 2 GiB bzip2 stream stopped 5.3 ms after its 1000.0 ms deadline. Not measured: temporary disk use.
