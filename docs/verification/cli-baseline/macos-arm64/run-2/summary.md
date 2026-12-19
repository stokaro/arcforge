### Packaged CLI performance: aarch64-apple-darwin

Runner unknown unknown (unknown), image unknown unknown, macOS 27.2.1 (26B131). CPU Apple M5 Pro, 18 logical CPUs, 48 GiB memory.

Corpus: 1002 files in 23 folders, 14.3 MiB. Median of 3 runs (create: one run). Report only; a command over 120 s fails.

| Format | Archive MiB | Create ms | Index (list) ms | One entry (preview) ms | Test ms | Extract ms | Extract MiB/s | Extract peak MiB |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| zip | 7.4 | 403.0 | 12.8 | 12.2 | 27.6 | 119.7 | 119.4 | 16.4 |
| 7z | 6.8 | 1993.9 | 9.6 | 9.4 | 99.8 | 207.8 | 68.8 | 17.4 |
| tar.gz | 6.8 | 104.4 | 20.1 | 27.5 | 30.2 | 98.4 | 145.2 | 15.5 |
| tar.zst | 8.6 | 239.2 | 41.3 | 58.4 | 62.2 | 114.3 | 125.1 | 16.2 |
| rar | 7.1 | 667.3 | 10.7 | 7.9 | 30.5 | 114.0 | 125.4 | 33.4 |

Cancellation: `test` of a 2 GiB bzip2 stream stopped 8.6 ms after its 1000.0 ms deadline. Not measured: temporary disk use.
