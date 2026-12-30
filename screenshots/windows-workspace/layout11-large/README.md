# Navigating 100,000 ZIP entries

[GitHub Actions](https://github.com/stokaro/arcforge/actions/runs/52813715867) tested [32a5f55](https://github.com/stokaro/arcforge/commit/32a5f55a98e3720aa1841b94f8fd29c709675283) on Windows Server 2025 Datacenter x64, 24H2. These are native desktop frames from the debug application, including window chrome. See the [report with LF line endings](large.json) and [checksums](SHA256SUMS).

The two executables used the same ZIP, 96 DPI, light appearance and a 942 × 661 window on build 26100.34034. The first executable is the default branch at 1106d2c. The second adds a keyboard trip to the last row and back.

| Measurement | Default | PR |
| --- | ---: | ---: |
| First row, ms | 3302 | 2588 |
| Scroll down, ms | 153 | 174 |
| Scroll up, ms | 385 | 340 |
| Peak working set, bytes | 251121664 | 259338240 |

End took 273 ms and Home took 269 ms on the candidate. This is a single paired observation. The report records both executable hashes, the input archive hash and the runner version.

![baseline-open](baseline-open.png)

![candidate-open](candidate-open.png)

![baseline-down](baseline-down.png)

![candidate-down](candidate-down.png)

![baseline-up](baseline-up.png)

![candidate-up](candidate-up.png)

![candidate-End](candidate-End.png)

![candidate-Home](candidate-Home.png)
