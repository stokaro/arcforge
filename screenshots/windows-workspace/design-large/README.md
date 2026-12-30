# Navigating 100,000 ZIP entries

[GitHub Actions](https://github.com/stokaro/arcforge/actions/runs/52841209523) tested [79271a2](https://github.com/stokaro/arcforge/commit/79271a2bde826313c38946fdc7d648d27a579419) on Windows Server 2025 Datacenter x64, 24H2. These are native desktop frames from the debug application, including window chrome. See the [report with LF line endings](large.json) and [checksums](SHA256SUMS).

The two executables used the same ZIP, 96 DPI, light appearance and a 942 × 661 window on build 26100.34034. The first executable is the default branch at 1106d2c. The second adds a keyboard trip to the last row and back.

| Measurement | Default | PR |
| --- | ---: | ---: |
| First row, ms | 3333 | 2472 |
| Scroll down, ms | 170 | 313 |
| Scroll up, ms | 371 | 385 |
| Peak working set, bytes | 251162624 | 258490368 |

End took 321 ms and Home took 267 ms on the candidate. This is a single paired observation. The report records both executable hashes, the input archive hash and the runner version.

![baseline-open](baseline-open.png)

![candidate-open](candidate-open.png)

![baseline-down](baseline-down.png)

![candidate-down](candidate-down.png)

![baseline-up](baseline-up.png)

![candidate-up](candidate-up.png)

![candidate-End](candidate-End.png)

![candidate-Home](candidate-Home.png)
