### Packaged CLI performance: x86_64-unknown-linux-gnu

Runner unknown unknown (unknown), image unknown unknown, Ubuntu 26.04.1 LTS. CPU Intel(R) Core(TM) i7-1060NG7 CPU @ 1.20GHz, 8 logical CPUs, 15 GiB memory.

Corpus: 1002 files in 23 folders, 14.3 MiB. Median of 3 runs (create: one run). Report only; a command over 120 s fails.

| Format | Archive MiB | Create ms | Index (list) ms | One entry (preview) ms | Test ms | Extract ms | Extract MiB/s | Extract peak MiB |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| zip | 7.4 | 508.2 | 15.8 | 14.3 | 50.7 | 92.3 | 154.8 | 16.7 |
| 7z | 6.8 | 6143.4 | 13.3 | 12.3 | 206.6 | 241.0 | 59.3 | 17.6 |
| tar.gz | 6.8 | 260.8 | 34.6 | 46.1 | 54.1 | 48.6 | 294.4 | 17.2 |
| tar.zst | 8.6 | 536.6 | 85.8 | 134.7 | 145.6 | 78.4 | 182.3 | 17.3 |
| rar | 7.1 | 2391.8 | 14.6 | 10.0 | 64.3 | 65.8 | 217.3 | 30.8 |

Cancellation: `test` of a 2 GiB bzip2 stream stopped 6.9 ms after its 1000.0 ms deadline. Not measured: temporary disk use.
