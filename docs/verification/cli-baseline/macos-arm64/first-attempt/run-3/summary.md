### Packaged CLI performance: aarch64-apple-darwin

Runner unknown unknown (unknown), image unknown unknown, macOS 27.2.1 (26B131). CPU Apple M5 Pro, 18 logical CPUs, 48 GiB memory.

Corpus: 1002 files in 23 folders, 14.3 MiB. Median of 3 runs (create: one run). Report only; a command over 120 s fails.

| Format | Archive MiB | Create ms | Index (list) ms | One entry (preview) ms | Test ms | Extract ms | Extract MiB/s | Extract peak MiB |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| zip | 7.4 | 407.8 | 11.1 | 11.0 | 29.5 | 138.9 | 103.0 | 16.5 |
| 7z | 6.8 | 2036.7 | 9.7 | 9.5 | 106.0 | 492.2 | 29.0 | 17.9 |
| tar.gz | 6.8 | 277.9 | 23.5 | 31.1 | 36.4 | 322.1 | 44.4 | 16.2 |
| tar.zst | 8.6 | 489.6 | 41.7 | 62.5 | 71.8 | 291.5 | 49.0 | 16.6 |
| rar | 7.1 | 849.4 | 24.8 | 24.8 | 40.7 | 372.8 | 38.4 | 33.0 |

Cancellation: `test` of a 2 GiB bzip2 stream stopped 11.9 ms after its 1000.0 ms deadline. Not measured: temporary disk use.
