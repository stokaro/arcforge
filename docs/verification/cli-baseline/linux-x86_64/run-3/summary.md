### Packaged CLI performance: x86_64-unknown-linux-gnu

Runner unknown unknown (unknown), image unknown unknown, Ubuntu 26.04.1 LTS. CPU Intel(R) Core(TM) i7-1060NG7 CPU @ 1.20GHz, 8 logical CPUs, 15 GiB memory.

Corpus: 1002 files in 23 folders, 14.3 MiB. Median of 3 runs (create: one run). Report only; a command over 120 s fails.

| Format | Archive MiB | Create ms | Index (list) ms | One entry (preview) ms | Test ms | Extract ms | Extract MiB/s | Extract peak MiB |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| zip | 7.4 | 499.6 | 17.6 | 14.2 | 48.6 | 86.0 | 166.2 | 16.5 |
| 7z | 6.8 | 5785.9 | 13.4 | 13.0 | 210.3 | 249.3 | 57.4 | 17.7 |
| tar.gz | 6.8 | 301.5 | 37.9 | 52.9 | 54.8 | 49.3 | 289.9 | 16.7 |
| tar.zst | 8.6 | 563.4 | 89.2 | 137.3 | 159.7 | 78.8 | 181.4 | 17.2 |
| rar | 7.1 | 2504.1 | 16.9 | 11.0 | 67.5 | 69.6 | 205.3 | 30.4 |

Cancellation: `test` of a 2 GiB bzip2 stream stopped 7.1 ms after its 1000.0 ms deadline. Not measured: temporary disk use.
