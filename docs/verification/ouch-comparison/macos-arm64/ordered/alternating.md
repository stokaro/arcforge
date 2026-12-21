# Alternating commands on the same Mac

[All passes](README.md) ·
[Raw data](alternating.json) ·
[Job](https://github.com/stokaro/arcforge/actions/runs/50747811384/job/156597537498) ·
[Observer](https://github.com/stokaro/arcforge/blob/24fe442ec0ce260486358ff3b8502baa5f986d9a/scripts/observe_macos_interleaved.py) ·
[Workflow](https://github.com/stokaro/arcforge/blob/24fe442ec0ce260486358ff3b8502baa5f986d9a/.github/workflows/probe-quiet-887.yml)

The first passes ran one build at a time. Even the unchanged ouch
executable varied between passes. We ran a second experiment on December
21, 2026 to separate changes in command order from changes in the program.
We kept the [hyperfine measurements](README.md) and this experiment
separate. These 258 timings use the monotonic clock around each process.

## What held up

- ZIP creation was faster in all 12 rounds. The paired median
  ratio was 0.673, a reduction of 33%. TAR.GZ creation was also faster in all 12 rounds,
  though it still took 1.21 times as long as ouch. For TAR creation
  the new build won seven rounds out of 12.
- In the first passes, default TAR.GZ extraction took 40% longer on
  the updated build. In alternating order its paired ratio was 1.033,
  with four wins and six losses. The measurements do not establish
  either a 40% penalty or parity. Default TAR extraction also had
  mixed results.
- With `--preserve-metadata`, the new build was faster than the old
  one in 29 of 30 rounds. It still took 1.21 times as long as ouch
  for ZIP. The outputs differed in timestamps, as described below.

Times are wall medians in milliseconds. “Ratio” is the median of
updated time divided by baseline time **in the same round**. Values
below 1 favor the update. “Wins” counts rounds where the updated
build finished faster. The last column pairs the update with the
ordinary ouch command. A ratio of separate medians can differ from
the median of paired ratios.

| Operation | Baseline | Updated | ouch | Ratio (resampled range) | Wins | Updated / ouch |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| Create TAR | 1,384.8 | 1,333.5 | 1,684.5 | 0.964× (0.819–1.058) | 7/12 | 0.783× |
| Extract TAR | 5,422.3 | 5,481.5 | 8,064.0 | 0.984× (0.836–1.100) | 5/10 | 0.684× |
| Extract TAR with metadata | 9,656.6 | 6,821.9 | 8,064.0 | 0.673× (0.637–0.884) | 9/10 | 0.909× |
| Create TAR.GZ | 269.7 | 228.5 | 187.9 | 0.853× (0.830–0.887) | 12/12 | 1.214× |
| Extract TAR.GZ | 361.3 | 383.6 | 562.3 | 1.033× (0.950–1.141) | 4/10 | 0.670× |
| Extract TAR.GZ with metadata | 799.4 | 511.8 | 562.3 | 0.654× (0.622–0.708) | 10/10 | 0.924× |
| Create ZIP | 432.6 | 293.9 | 397.0 | 0.673× (0.665–0.684) | 12/12 | 0.740× |
| Extract ZIP | 436.1 | 396.7 | 482.1 | 0.906× (0.814–0.993) | 8/10 | 0.800× |
| Extract ZIP with metadata | 904.7 | 582.2 | 482.1 | 0.646× (0.605–0.713) | 10/10 | 1.207× |

The range is a sensitivity check on this small sample. It uses the
250th and 9,750th ordered medians from 10,000 resamples of the paired
ratios. Each resample uses the original round count, with replacement.
To reproduce it, use Python `random.Random(887)` once and call
`choices(ratios, k=len(ratios))` in table order. The range describes
variation in these rounds. It cannot measure variation across machines.

## Reproduction and validation

The second job ran on a virtual Apple M1 with three CPUs, 7 GiB of RAM,
macOS 26.7.3 (25G342) and ownership enabled on APFS. It built both
release executables with the locked dependencies and Rust 1.100.1.
Both executables, ouch 0.8.3 and the two input inventories matched
the SHA-256 values of the earlier job. The observer made each input
archive once, used those exact bytes for all extraction commands and
checked the archive hashes after every case.

Each round ran each command once. A rotating order and its reversals
put each command in each position equally often. Each ordered pair of
neighbors occurred equally often as well. Creation used three commands
over 12 rounds. Extraction used five over ten rounds. Four full warm-up
rounds came first. Preparation, cleanup and validation were outside the
timed interval. The raw report includes the execution order, elapsed
nanoseconds and user and system CPU time for each invocation.

Before and after timing each case, the observer reran every command
and checked file contents, names, folders and link targets against
the input inventory. All 48 checks passed. Both builds with metadata
also matched every recorded file and folder mode and modification
time. Default extraction uses new times and permissions. The separate
restoration tests checked times, modes, links, collisions and skipped
files on both builds.

In this experiment ouch matched the file times, but differed on 2,716
folder times for TAR and 324 each for TAR.GZ and ZIP. In the previous
job it also differed on 2,163 ZIP file times. The ZIPs in the two jobs
had identical content inventories and different archive hashes.

### A four-file timestamp check

A separate check illustrates why a ZIP result can depend on the input
times. We used the same ouch executable on macOS 27.2.1, the updated
ArcForge source and Apple's Info-ZIP 3.0. We set the four files' times
to consecutive UTC seconds starting at 1735689600, set the parent
directory to the first second, and ran `zip -qr input.zip input`.
For each time zone we built a fresh ZIP, checked the extended UTC times
and compared those with the extracted times on an ownership-enabled
APFS volume. Each row gives the signed error in seconds for the four
files, in creation order.

| TZ during creation and extraction | ouch | afc with metadata |
| --- | --- | --- |
| UTC | 0, +1, 0, +1 | 0, 0, 0, 0 |
| Europe/Prague | +3,600, +3,601, +3,600, +3,601 | 0, 0, 0, 0 |
| America/Los_Angeles | −28,800, −28,799, −28,800, −28,799 | 0, 0, 0, 0 |

In all three archives the DOS seconds were 0, 2, 2 and 4. ArcForge
also restored the directory time. Ouch did not. The experiment shows
sensitivity to ZIP timestamps. We did not retain the input ZIPs from
the two runners, so we cannot ascribe every difference to a specific
timestamp field.

## Timing spread and CPU cost

Wall time shows the median and inclusive quartiles. CV is sample
standard deviation divided by the mean. User and system CPU times
are medians in milliseconds, measured with `RUSAGE_CHILDREN`.

| Operation | Command | Runs | Wall ms (IQR) | CV | User ms | System ms |
| --- | --- | ---: | ---: | ---: | ---: | ---: |
| Create TAR | baseline | 12 | 1,384.8 (1,307.7–1,501.7) | 14.6% | 395.5 | 966.2 |
| Create TAR | ordered | 12 | 1,333.5 (1,283.3–1,391.9) | 9.4% | 454.9 | 845.0 |
| Create TAR | ouch | 12 | 1,684.5 (1,597.0–1,823.3) | 9.5% | 329.8 | 1,627.9 |
| Extract TAR | baseline | 10 | 5,422.3 (5,082.5–6,021.5) | 14.8% | 618.0 | 4,048.6 |
| Extract TAR | ordered | 10 | 5,481.5 (5,156.9–5,802.0) | 8.4% | 634.8 | 4,067.4 |
| Extract TAR | ouch | 10 | 8,064.0 (7,663.0–8,570.7) | 7.0% | 779.8 | 6,596.8 |
| Extract TAR | baseline with metadata | 10 | 9,656.6 (8,958.1–10,743.6) | 15.6% | 969.0 | 7,603.0 |
| Extract TAR | ordered with metadata | 10 | 6,821.9 (6,653.6–7,593.3) | 11.8% | 713.8 | 5,245.3 |
| Create TAR.GZ | baseline | 12 | 269.7 (262.7–278.1) | 3.8% | 462.3 | 95.4 |
| Create TAR.GZ | ordered | 12 | 228.5 (226.7–238.5) | 4.5% | 423.2 | 84.1 |
| Create TAR.GZ | ouch | 12 | 187.9 (177.1–198.5) | 7.5% | 382.7 | 114.9 |
| Extract TAR.GZ | baseline | 10 | 361.3 (339.6–385.2) | 29.4% | 94.8 | 279.3 |
| Extract TAR.GZ | ordered | 10 | 383.6 (358.1–434.4) | 13.4% | 96.7 | 303.6 |
| Extract TAR.GZ | ouch | 10 | 562.3 (510.1–575.5) | 11.1% | 110.2 | 446.5 |
| Extract TAR.GZ | baseline with metadata | 10 | 799.4 (762.8–818.2) | 7.3% | 124.5 | 627.0 |
| Extract TAR.GZ | ordered with metadata | 10 | 511.8 (503.7–534.3) | 11.6% | 100.9 | 400.3 |
| Create ZIP | baseline | 12 | 432.6 (428.9–441.1) | 4.0% | 344.8 | 83.3 |
| Create ZIP | ordered | 12 | 293.9 (287.3–314.4) | 5.1% | 451.6 | 106.0 |
| Create ZIP | ouch | 12 | 397.0 (393.7–401.3) | 3.0% | 305.7 | 112.9 |
| Extract ZIP | baseline | 10 | 436.1 (427.5–466.0) | 20.7% | 133.2 | 278.8 |
| Extract ZIP | ordered | 10 | 396.7 (369.3–452.8) | 12.4% | 140.6 | 294.9 |
| Extract ZIP | ouch | 10 | 482.1 (469.2–495.3) | 8.8% | 103.1 | 373.2 |
| Extract ZIP | baseline with metadata | 10 | 904.7 (871.9–987.4) | 11.9% | 171.7 | 595.8 |
| Extract ZIP | ordered with metadata | 10 | 582.2 (548.3–622.4) | 13.4% | 150.9 | 422.5 |

## Runner activity

The last four samples before the run each had at least 80% idle CPU,
a one-minute load below 3 and no active build. Each case also started
below 3. The observer found no Cargo, rustc or xtask process in
the 76 activity samples. During the run the one-minute load reached
14.17 and idle CPU reached 0%. The measurements include contention
during the workloads. Load columns give one, five and fifteen minutes.

| Case | Start | End |
| --- | --- | --- |
| tar-create | 2.71, 7.64, 11.15 | 1.97, 6.24, 10.30 |
| tar-extract | 2.32, 5.31, 9.45 | 5.39, 5.31, 7.12 |
| tar.gz-create | 2.73, 4.38, 6.42 | 2.55, 4.26, 6.34 |
| tar.gz-extract | 2.26, 4.01, 6.15 | 4.85, 4.53, 6.22 |
| zip-create | 2.71, 4.01, 5.91 | 2.43, 3.87, 5.81 |
| zip-extract | 2.45, 3.82, 5.77 | 3.16, 3.80, 5.65 |
