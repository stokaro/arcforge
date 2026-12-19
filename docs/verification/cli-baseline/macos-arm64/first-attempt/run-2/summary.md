### Packaged CLI performance: aarch64-apple-darwin

Runner unknown unknown (unknown), image unknown unknown, macOS 27.2.1 (26B131). CPU Apple M5 Pro, 18 logical CPUs, 48 GiB memory.

Corpus: 1002 files in 23 folders, 14.3 MiB. Median of 3 runs (create: one run). Report only; a command over 120 s fails.

| Format | Archive MiB | Create ms | Index (list) ms | One entry (preview) ms | Test ms | Extract ms | Extract MiB/s | Extract peak MiB |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| zip | 7.4 | 613.8 | 15.0 | 17.6 | 41.3 | 255.9 | 55.9 | 17.1 |
| 7z | 6.8 | 2698.4 | 26.4 | 19.9 | 121.4 | 426.3 | 33.5 | 19.0 |
| tar.gz | 6.8 | 254.0 | 24.9 | 29.4 | 34.9 | 302.4 | 47.3 | 16.0 |
| tar.zst | 8.6 | 464.2 | 43.9 | 76.5 | 70.6 | 298.1 | 48.0 | 17.4 |
| rar | 7.1 | 947.1 | 11.0 | 9.8 | 33.5 | 368.0 | 38.8 | 33.6 |

Cancellation: `test` of a 2 GiB bzip2 stream stopped 16.1 ms after its 1000.0 ms deadline. Not measured: temporary disk use.
