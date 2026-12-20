# macOS arm64 extraction and creation times before the next performance changes

The [comparison](../../../ouch-comparison.md#macos-arm64-with-a-low-starting-load) describes the workload and the selection of runs.
Each table gives milliseconds except for counts, relative deviation, memory and archive size.
User and system time are CPU means. Peak memory is the largest resident set across the timed runs.
Bytes refer to the file written during validation or the common archive read by all extractors.
Each command had four warm-ups. Relative deviation is the sample standard deviation divided by the mean.
The two load readings bracket the entire group of commands.

## TAR creation

[Raw samples](initial/raw/tar-create.json) · [Round trips](initial/report.json) · Load 2.87 → 3.27

| Command | Runs | Mean | Median | SD | SD / mean | Min | Max | User | System | Peak MiB | Archive bytes |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| afc | 10 | 1258.3 | 1257.9 | 12.4 | 0.98% | 1240.8 | 1281.1 | 244.3 | 994.5 | 132.9 | 120,248,320 |
| ouch | 10 | 1417.8 | 1416.4 | 28.0 | 1.97% | 1370.4 | 1461.5 | 150.8 | 1355.4 | 9.1 | 120,519,168 |
| ouch --quiet | 10 | 1446.3 | 1439.7 | 20.6 | 1.43% | 1423.2 | 1491.6 | 146.3 | 1378.8 | 4.5 | 120,519,168 |
| tar | 10 | 2517.3 | 2503.3 | 35.1 | 1.39% | 2487.9 | 2587.7 | 373.4 | 2119.6 | 2.3 | 160,708,096 |
| tar quiet | 10 | 2388.8 | 2381.4 | 33.8 | 1.42% | 2363.6 | 2481.2 | 332.7 | 2018.4 | 2.4 | 160,708,096 |

## TAR extraction

[Raw samples](rested/raw/tar-extract.json) · [Round trips](rested/report.json) · Load 2.92 → 5.55

| Command | Runs | Mean | Median | SD | SD / mean | Min | Max | User | System | Peak MiB | Archive bytes |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| afc | 10 | 3171.1 | 3151.8 | 42.9 | 1.35% | 3127.6 | 3239.6 | 239.2 | 2890.3 | 33.4 | 160,708,096 |
| afc --preserve-metadata | 10 | 4030.5 | 4027.2 | 86.8 | 2.15% | 3909.4 | 4132.6 | 274.5 | 3695.0 | 34.4 | 160,708,096 |
| ouch | 10 | 4919.6 | 4964.0 | 189.6 | 3.85% | 4502.3 | 5093.0 | 357.2 | 4642.9 | 9.2 | 160,708,096 |
| ouch --quiet | 10 | 4787.4 | 4807.5 | 129.9 | 2.71% | 4476.7 | 4993.2 | 331.7 | 4513.8 | 4.5 | 160,708,096 |
| tar | 10 | 3824.1 | 3821.9 | 19.4 | 0.51% | 3796.4 | 3867.1 | 282.3 | 3492.9 | 2.9 | 160,708,096 |
| tar quiet | 10 | 3719.7 | 3708.6 | 38.3 | 1.03% | 3666.6 | 3784.6 | 246.4 | 3420.8 | 2.9 | 160,708,096 |

## TAR.GZ creation

[Raw samples](initial/raw/tar.gz-create.json) · [Round trips](initial/report.json) · Load 2.93 → 3.32

| Command | Runs | Mean | Median | SD | SD / mean | Min | Max | User | System | Peak MiB | Archive bytes |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| afc | 18 | 152.8 | 151.4 | 3.6 | 2.35% | 149.7 | 163.5 | 328.5 | 77.2 | 33.9 | 5,266,320 |
| ouch | 32 | 85.9 | 85.7 | 2.1 | 2.50% | 83.3 | 95.1 | 253.6 | 84.9 | 13.9 | 5,455,293 |
| ouch --quiet | 32 | 85.9 | 86.0 | 0.4 | 0.45% | 85.1 | 86.6 | 248.3 | 84.6 | 14.0 | 5,455,293 |
| tar | 10 | 542.0 | 539.7 | 5.1 | 0.93% | 538.3 | 554.1 | 412.7 | 126.7 | 2.5 | 5,440,276 |
| tar quiet | 10 | 534.2 | 532.9 | 4.5 | 0.85% | 530.7 | 546.1 | 410.4 | 121.3 | 2.5 | 5,440,276 |

## TAR.GZ extraction

[Raw samples](initial/raw/tar.gz-extract.json) · [Round trips](initial/report.json) · Load 2.96 → 3.67

| Command | Runs | Mean | Median | SD | SD / mean | Min | Max | User | System | Peak MiB | Archive bytes |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| afc | 10 | 216.9 | 218.3 | 5.6 | 2.60% | 207.9 | 228.2 | 41.8 | 189.8 | 16.5 | 5,440,276 |
| afc --preserve-metadata | 10 | 256.2 | 255.7 | 2.6 | 1.02% | 252.1 | 261.8 | 43.9 | 231.2 | 16.6 | 5,440,276 |
| ouch | 10 | 344.2 | 341.4 | 9.6 | 2.79% | 334.5 | 368.7 | 57.0 | 289.2 | 4.8 | 5,440,276 |
| ouch --quiet | 10 | 337.3 | 337.6 | 2.1 | 0.63% | 332.3 | 339.9 | 56.5 | 284.4 | 4.5 | 5,440,276 |
| tar | 10 | 259.0 | 259.8 | 4.2 | 1.63% | 249.4 | 263.9 | 38.5 | 216.4 | 2.4 | 5,440,276 |
| tar quiet | 10 | 253.4 | 252.4 | 2.2 | 0.87% | 251.4 | 257.4 | 36.1 | 213.5 | 2.4 | 5,440,276 |

## ZIP creation

[Raw samples](initial/raw/zip-create.json) · [Round trips](initial/report.json) · Load 2.69 → 2.73

| Command | Runs | Mean | Median | SD | SD / mean | Min | Max | User | System | Peak MiB | Archive bytes |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| afc | 10 | 356.5 | 342.8 | 26.3 | 7.38% | 332.5 | 399.6 | 254.0 | 85.4 | 21.4 | 6,307,906 |
| ouch | 10 | 281.2 | 280.7 | 2.4 | 0.86% | 279.1 | 287.0 | 207.7 | 79.0 | 13.4 | 6,315,881 |
| ouch --quiet | 10 | 297.1 | 298.6 | 5.2 | 1.74% | 287.7 | 302.5 | 209.6 | 90.5 | 13.3 | 6,315,881 |
| zip | 10 | 435.5 | 439.9 | 13.0 | 2.99% | 419.6 | 451.3 | 362.0 | 71.5 | 3.0 | 6,359,222 |
| zip quiet | 10 | 410.9 | 411.9 | 4.4 | 1.06% | 402.7 | 416.5 | 352.7 | 56.3 | 3.0 | 6,359,222 |

## ZIP extraction

[Raw samples](initial/raw/zip-extract.json) · [Round trips](initial/report.json) · Load 2.73 → 3.56

| Command | Runs | Mean | Median | SD | SD / mean | Min | Max | User | System | Peak MiB | Archive bytes |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| afc | 10 | 260.6 | 260.5 | 1.1 | 0.43% | 258.5 | 262.3 | 70.5 | 187.6 | 20.9 | 6,359,222 |
| afc --preserve-metadata | 10 | 309.5 | 308.6 | 5.6 | 1.82% | 303.5 | 324.3 | 74.5 | 232.6 | 21.5 | 6,359,222 |
| ouch | 10 | 298.2 | 297.7 | 2.5 | 0.83% | 295.2 | 304.3 | 52.0 | 251.2 | 6.7 | 6,359,222 |
| ouch --quiet | 10 | 297.2 | 296.6 | 2.8 | 0.94% | 294.5 | 303.8 | 51.6 | 249.6 | 6.7 | 6,359,222 |
| unzip | 10 | 355.7 | 354.7 | 7.0 | 1.97% | 345.3 | 368.1 | 136.8 | 218.0 | 2.5 | 6,359,222 |
| unzip quiet | 10 | 358.4 | 358.5 | 1.8 | 0.51% | 354.1 | 360.3 | 135.3 | 221.1 | 2.5 | 6,359,222 |
