### Packaged CLI performance: aarch64-apple-darwin

Runner unknown unknown (unknown), image unknown unknown, macOS 27.2.1 (26B131). CPU Apple M5 Pro, 18 logical CPUs, 48 GiB memory.

Corpus: 1002 files in 23 folders, 14.3 MiB. Median of 3 runs (create: one run). Report only; a command over 120 s fails.

| Format | Archive MiB | Create ms | Index (list) ms | One entry (preview) ms | Test ms | Extract ms | Extract MiB/s | Extract peak MiB |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| zip | 7.4 | 814.0 | 19.3 | 20.5 | 36.9 | 407.0 | 35.1 | 16.7 |
| 7z | 6.8 | 3317.8 | 15.6 | 16.4 | 116.7 | 410.8 | 34.8 | 17.8 |
| tar.gz | 6.8 | 591.7 | 23.1 | 28.7 | 36.7 | 631.3 | 22.6 | 15.9 |
| tar.zst | 8.6 | 401.0 | 40.8 | 59.8 | 80.3 | 324.1 | 44.1 | 16.9 |
| rar | 7.1 | 1120.5 | 17.7 | 16.7 | 36.6 | 429.6 | 33.3 | 33.2 |

Cancellation: `test` of a 2 GiB bzip2 stream stopped 20.3 ms after its 1000.0 ms deadline. Not measured: temporary disk use.
