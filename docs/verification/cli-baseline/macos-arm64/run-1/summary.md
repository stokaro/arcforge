### Packaged CLI performance: aarch64-apple-darwin

Runner unknown unknown (unknown), image unknown unknown, macOS 27.2.1 (26B131). CPU Apple M5 Pro, 18 logical CPUs, 48 GiB memory.

Corpus: 1002 files in 23 folders, 14.3 MiB. Median of 3 runs (create: one run). Report only; a command over 120 s fails.

| Format | Archive MiB | Create ms | Index (list) ms | One entry (preview) ms | Test ms | Extract ms | Extract MiB/s | Extract peak MiB |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| zip | 7.4 | 594.0 | 12.7 | 10.9 | 28.9 | 149.9 | 95.4 | 16.5 |
| 7z | 6.8 | 1954.6 | 9.6 | 9.4 | 101.2 | 199.4 | 71.7 | 17.7 |
| tar.gz | 6.8 | 104.3 | 21.5 | 28.5 | 30.6 | 104.8 | 136.5 | 15.5 |
| tar.zst | 8.6 | 258.4 | 38.0 | 56.2 | 63.7 | 115.7 | 123.5 | 16.0 |
| rar | 7.1 | 625.8 | 9.6 | 7.9 | 29.1 | 113.6 | 125.8 | 33.3 |

Cancellation: `test` of a 2 GiB bzip2 stream stopped 9.2 ms after its 1000.0 ms deadline. Not measured: temporary disk use.
