### Packaged CLI performance: aarch64-apple-darwin

Runner unknown unknown (unknown), image unknown unknown, macOS 27.2.1 (26B131). CPU Apple M5 Pro, 18 logical CPUs, 48 GiB memory.

Corpus: 1002 files in 23 folders, 14.3 MiB. Median of 3 runs (create: one run). Report only; a command over 120 s fails.

| Format | Archive MiB | Create ms | Index (list) ms | One entry (preview) ms | Test ms | Extract ms | Extract MiB/s | Extract peak MiB |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| zip | 7.4 | 431.1 | 12.6 | 11.1 | 29.6 | 135.0 | 105.9 | 16.3 |
| 7z | 6.8 | 1975.9 | 9.5 | 7.9 | 101.1 | 198.1 | 72.2 | 17.6 |
| tar.gz | 6.8 | 121.4 | 20.9 | 29.6 | 31.3 | 122.9 | 116.3 | 16.0 |
| tar.zst | 8.6 | 239.5 | 36.8 | 56.2 | 62.1 | 110.4 | 129.5 | 16.1 |
| rar | 7.1 | 586.9 | 9.6 | 7.9 | 29.0 | 116.8 | 122.4 | 33.1 |

Cancellation: `test` of a 2 GiB bzip2 stream stopped 9.4 ms after its 1000.0 ms deadline. Not measured: temporary disk use.
