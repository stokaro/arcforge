### Packaged CLI performance: x86_64-unknown-linux-gnu

Runner unknown unknown (unknown), image unknown unknown, Ubuntu 26.04.1 LTS. CPU Intel(R) Core(TM) i7-1060NG7 CPU @ 1.20GHz, 8 logical CPUs, 15 GiB memory.

Corpus: 1002 files in 23 folders, 14.3 MiB. Median of 3 runs (create: one run). Report only; a command over 120 s fails.

| Format | Archive MiB | Create ms | Index (list) ms | One entry (preview) ms | Test ms | Extract ms | Extract MiB/s | Extract peak MiB |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| zip | 7.4 | 496.6 | 20.0 | 15.2 | 49.5 | 84.3 | 169.6 | 16.6 |
| 7z | 6.8 | 6615.4 | 17.7 | 17.4 | 250.7 | 253.8 | 56.3 | 17.8 |
| tar.gz | 6.8 | 355.1 | 37.0 | 47.2 | 53.7 | 54.8 | 261.0 | 16.9 |
| tar.zst | 8.6 | 697.1 | 82.6 | 134.3 | 151.6 | 79.5 | 179.8 | 17.2 |
| rar | 7.1 | 2550.8 | 15.5 | 9.9 | 63.3 | 68.7 | 208.0 | 30.2 |

Cancellation: `test` of a 2 GiB bzip2 stream stopped 6.8 ms after its 1000.0 ms deadline. Not measured: temporary disk use.
