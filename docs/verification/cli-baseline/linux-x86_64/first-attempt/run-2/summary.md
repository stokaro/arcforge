### Packaged CLI performance: x86_64-unknown-linux-gnu

Runner unknown unknown (unknown), image unknown unknown, Ubuntu 26.04.1 LTS. CPU Intel(R) Core(TM) i7-1060NG7 CPU @ 1.20GHz, 8 logical CPUs, 15 GiB memory.

Corpus: 1002 files in 23 folders, 14.3 MiB. Median of 3 runs (create: one run). Report only; a command over 120 s fails.

| Format | Archive MiB | Create ms | Index (list) ms | One entry (preview) ms | Test ms | Extract ms | Extract MiB/s | Extract peak MiB |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| zip | 7.4 | 486.4 | 16.1 | 15.3 | 48.7 | 81.8 | 174.8 | 16.8 |
| 7z | 6.8 | 6141.1 | 12.2 | 13.2 | 208.2 | 237.4 | 60.2 | 17.7 |
| tar.gz | 6.8 | 276.2 | 34.5 | 47.4 | 52.8 | 50.3 | 284.0 | 16.8 |
| tar.zst | 8.6 | 690.2 | 86.8 | 141.6 | 160.7 | 80.5 | 177.6 | 17.1 |
| rar | 7.1 | 2401.1 | 14.5 | 10.2 | 74.5 | 65.5 | 218.4 | 30.2 |

Cancellation: `test` of a 2 GiB bzip2 stream stopped 9.7 ms after its 1000.0 ms deadline. Not measured: temporary disk use.
