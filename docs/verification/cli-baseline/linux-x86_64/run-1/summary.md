### Packaged CLI performance: x86_64-unknown-linux-gnu

Runner unknown unknown (unknown), image unknown unknown, Ubuntu 26.04.1 LTS. CPU Intel(R) Core(TM) i7-1060NG7 CPU @ 1.20GHz, 8 logical CPUs, 15 GiB memory.

Corpus: 1002 files in 23 folders, 14.3 MiB. Median of 3 runs (create: one run). Report only; a command over 120 s fails.

| Format | Archive MiB | Create ms | Index (list) ms | One entry (preview) ms | Test ms | Extract ms | Extract MiB/s | Extract peak MiB |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| zip | 7.4 | 479.3 | 16.6 | 14.3 | 50.2 | 83.1 | 172.1 | 16.6 |
| 7z | 6.8 | 5872.7 | 13.3 | 12.1 | 204.9 | 240.7 | 59.4 | 17.8 |
| tar.gz | 6.8 | 285.8 | 37.0 | 47.2 | 51.5 | 48.1 | 297.1 | 17.0 |
| tar.zst | 8.6 | 572.8 | 95.4 | 145.5 | 153.1 | 82.8 | 172.6 | 17.3 |
| rar | 7.1 | 2430.0 | 16.8 | 12.3 | 74.8 | 70.7 | 202.3 | 30.2 |

Cancellation: `test` of a 2 GiB bzip2 stream stopped 6.6 ms after its 1000.0 ms deadline. Not measured: temporary disk use.
