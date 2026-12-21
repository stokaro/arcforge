# Six archive workloads on one Apple silicon Mac

[Comparison](../../../ouch-comparison.md#macos-on-one-apple-silicon-runner) ·
[Alternating order](alternating.md) ·
[Measurement job](https://github.com/stokaro/arcforge/actions/runs/50730225725/job/156542182365) ·
[Observer](https://github.com/stokaro/arcforge/blob/9cee6f45fa0e31105c2f3ed282f886c0502ce354/scripts/observe_macos_comparison.py) ·
[Builds and commands](https://github.com/stokaro/arcforge/blob/9cee6f45fa0e31105c2f3ed282f886c0502ce354/.github/workflows/probe-quiet-887.yml)

ZIP creation took 403 ms on the updated build and 304 ms on its
repeat. The two baseline medians were 466 and 465 ms. Both comparisons
favor the updated build. Its parallel workers used more CPU time.

Restoring ZIP metadata was still slower than ordinary ouch. ArcForge
reproduced the times and permitted modes of all 2,487 files and
directories. In these passes ouch matched their modes and differed
on all 2,487 times. The [alternating experiment](alternating.md)
used one ZIP for both builds. There ouch differed only on folder times.
The default ArcForge command uses new timestamps and default permissions.
The tables distinguish those two workloads.

## Conditions

The [earlier reference](../quiet/README.md) used a physical M3 Pro.
That computer was busy during the follow-up. Both versions ran here on
the same replacement Mac. No speed ratio combines the two machines.

- macOS 26.7.3 (25G342), Darwin 25.6.0 on VirtualMac2,1, Apple M1
  (Virtual), three virtual CPUs, 7 GiB of RAM, APFS with ownership enabled.
- Rust 1.100.1 (20ddd0171), release profile, locked dependencies.
  The two afc builds finished before either measurement began.
  [Baseline](https://github.com/stokaro/arcforge/tree/457f8d1e9fedc8846ff6c6b57f6363558bd7539f)
  and [updated source](https://github.com/stokaro/arcforge/tree/83224c202da705383167d2d1627d8744aebe0fc2)
  both report 0.2.0-dev. Each report identifies the executable by SHA-256.
- The Rust 1.65.0 source and compiler inventories, ouch 0.8.3 and
  hyperfine 2.0.0 matched the M3 Pro run by SHA-256. The runner supplied
  bsdtar 3.5.3 with libarchive 3.7.4, Info-ZIP Zip 3.0 and UnZip 6.00.
  Their executable hashes differ from the M3 Pro's. Apple gzip changed
  from 487.40.2 to 479.0.0.700.1, Python from 3.15.2 to 3.15.3 and Git from
  2.54.0 to 2.56.1.
- The [driver](../../../../../scripts/benchmark_ouch_comparison.py) kept
  the compression settings, quiet commands and warm-cache protocol.
  Four warmups preceded at least ten timings per command. An independent
  inventory check covered file contents, names and link targets before
  timing. A separate metadata check for each afc binary verified three
  timestamps and modes per format, links, collision refusal and skipping
  an existing file.
- All extractors in a pass read one archive per format, including both
  afc modes. The driver built those inputs with system tools at the start
  of each pass. The TAR stayed byte-identical across passes. The regenerated
  TAR.GZ and ZIP each kept the same size and content inventory but varied in
  hash. Each report records all three digests.

## Idle checks and timing windows

Each pass began after four samples about 20 seconds apart with at least
80% idle CPU, a one-minute load below 3 and no competing build or
benchmark process detected. The driver checked load and build activity
again before every case. The load rose while the commands ran. The links
give per-case start and end loads, the full CPU observations and the raw
hyperfine measurements. Times are UTC on December 21, 2026.

| Pass | Start | End | Commands | Samples | Idle before | Initial load | Last load | Largest CV |
| --- | --- | --- | ---: | ---: | ---: | ---: | ---: | ---: |
| [Baseline](baseline/README.md) | 05:00:06 | 05:26:39 | 33 | 359 | 80% | 1.10 | 4.10 | 25.31% |
| [Baseline repeat](baseline-repeat/README.md) | 05:28:56 | 05:54:49 | 28 | 280 | 95% | 1.01 | 3.48 | 59.52% |
| [Updated](ordered/README.md) | 05:57:48 | 06:27:24 | 33 | 353 | 98% | 1.28 | 6.53 | 22.49% |
| [Updated repeat](ordered-repeat/README.md) | 06:29:39 | 06:57:54 | 33 | 342 | 98% | 1.91 | 4.93 | 20.32% |

## Wall time in milliseconds

Each column is a median. The last four columns show the other tools from
the two updated passes. The system tool is bsdtar for TAR and TAR.GZ,
Zip for creating ZIP and UnZip for reading it. Each pass also includes
the quiet variants in its own report.

| Case | Command | Baseline | Repeat | Updated | Repeat | ouch | Repeat | System | Repeat |
| --- | --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| tar-create | afc | 1,340.4 | 1,115.2 | 1,438.2 | 1,311.0 | 1,955.3 | 1,924.0 | 1,540.8 | 1,723.3 |
| tar-extract | afc | 5,248.2 | 6,019.1 | 6,288.4 | 6,562.3 | 9,030.7 | 9,203.0 | 7,432.7 | 7,388.3 |
| tar-extract | afc --preserve-metadata | 8,773.6 | 8,693.3 | 8,307.4 | 8,022.6 | 9,030.7 | 9,203.0 | 7,432.7 | 7,388.3 |
| tar.gz-create | afc | 207.0 | — | 219.2 | 233.9 | 173.7 | 201.0 | 644.8 | 637.6 |
| tar.gz-extract | afc | 282.1 | 295.5 | 395.7 | 395.5 | 679.6 | 579.8 | 485.2 | 405.0 |
| tar.gz-extract | afc --preserve-metadata | 584.5 | 539.1 | 611.9 | 576.9 | 679.6 | 579.8 | 485.2 | 405.0 |
| zip-create | afc | 465.9 | 465.2 | 402.8 | 303.5 | 482.4 | 368.7 | 633.0 | 542.7 |
| zip-extract | afc | 489.2 | 389.4 | 480.1 | 392.2 | 595.0 | 679.2 | 784.3 | 607.4 |
| zip-extract | afc --preserve-metadata | 900.1 | 793.9 | 752.1 | 733.9 | 595.0 | 679.2 | 784.3 | 607.4 |

## CPU cost and changes

The first full passes are shown together, with the repeats above for
context. User plus system is the sum of the two mean CPU times. All times
are milliseconds. Changes compare wall medians.

| Case | Command | Median before | After | Change | User + system before | After |
| --- | --- | ---: | ---: | ---: | ---: | ---: |
| tar-create | afc | 1,340.4 | 1,438.2 | +7.3% | 1,369.4 | 1,544.8 |
| tar-extract | afc | 5,248.2 | 6,288.4 | +19.8% | 4,467.9 | 5,398.6 |
| tar-extract | afc --preserve-metadata | 8,773.6 | 8,307.4 | -5.3% | 7,613.7 | 6,853.9 |
| tar.gz-create | afc | 207.0 | 219.2 | +5.9% | 411.8 | 481.5 |
| tar.gz-extract | afc | 282.1 | 395.7 | +40.3% | 327.2 | 391.5 |
| tar.gz-extract | afc --preserve-metadata | 584.5 | 611.9 | +4.7% | 536.2 | 557.4 |
| zip-create | afc | 465.9 | 402.8 | -13.5% | 464.7 | 677.7 |
| zip-extract | afc | 489.2 | 480.1 | -1.9% | 438.1 | 486.5 |
| zip-extract | afc --preserve-metadata | 900.1 | 752.1 | -16.4% | 801.0 | 735.2 |

## Variability

The [first attempt](https://github.com/stokaro/arcforge/actions/runs/50719353493)
ended at its job time limit. The complete job above started over with
both builds. Every case in which any command had a relative standard
deviation above 10% was run again. That covered five baseline cases and
all six updated cases. All 1,334 samples are retained.

Across both builds and both passes, 62 of 127 command results exceeded
10%. The largest spread was in ordinary ouch extracting TAR.GZ on the
baseline repeat. Its first five samples took 400–404 ms and its last
five took 921–1,676 ms when rounded. The same ouch binary took 132.8 ms
to create TAR.GZ in the baseline pass and 173.7 and 201.0 ms in the two
updated passes. The activity trace shows no overlapping local builds, but
it cannot hold a virtual CPU or the storage service at a fixed speed.
The samples leave the source of that drift unresolved.

The table shows every command over the threshold in either pass.
CV is sample standard deviation divided by the mean. Times are medians
with inclusive 25th and 75th percentiles in milliseconds. Use the spread
when interpreting small changes. For example, the ordering of afc with
metadata and ordinary ouch on TAR.GZ extraction depends on the pass.

| Build | Case | Command | First CV | Repeat CV | First median (IQR) | Repeat median (IQR) |
| --- | --- | --- | ---: | ---: | ---: | ---: |
| baseline | tar-create | ouch | 10.66% | 2.25% | 1,503.0 (1,431.7–1,647.9) | 1,308.3 (1,290.7–1,319.9) |
| baseline | tar-create | ouch --quiet | 11.03% | 7.51% | 1,617.7 (1,585.6–1,887.4) | 1,344.1 (1,311.4–1,379.8) |
| baseline | tar-create | tar | 12.67% | 8.99% | 1,628.2 (1,559.8–1,742.8) | 1,516.8 (1,442.1–1,576.5) |
| baseline | tar-create | tar quiet | 12.50% | 10.71% | 2,219.3 (2,017.2–2,309.2) | 1,964.3 (1,806.0–2,190.5) |
| baseline | tar-extract | afc | 11.25% | 8.22% | 5,248.2 (4,942.5–5,632.6) | 6,019.1 (5,545.1–6,314.9) |
| baseline | tar-extract | afc --preserve-metadata | 6.76% | 12.51% | 8,773.6 (8,336.0–9,169.7) | 8,693.3 (8,237.0–9,630.7) |
| baseline | tar-extract | ouch --quiet | 15.24% | 12.76% | 7,686.3 (6,622.3–8,505.4) | 6,616.2 (6,258.1–7,119.9) |
| baseline | tar-extract | tar | 9.52% | 16.30% | 5,215.3 (4,985.3–5,746.6) | 5,379.2 (4,863.5–6,446.0) |
| baseline | tar-extract | tar quiet | 5.10% | 20.31% | 4,524.5 (4,398.6–4,594.1) | 6,047.6 (5,078.5–6,582.5) |
| baseline | tar.gz-extract | afc | 25.31% | 18.41% | 282.1 (262.1–374.5) | 295.5 (284.6–362.7) |
| baseline | tar.gz-extract | afc --preserve-metadata | 13.15% | 9.21% | 584.5 (529.7–613.4) | 539.1 (527.9–570.7) |
| baseline | tar.gz-extract | ouch | 12.81% | 59.52% | 434.3 (422.7–446.6) | 662.3 (403.2–1,199.7) |
| baseline | tar.gz-extract | ouch --quiet | 8.27% | 22.88% | 393.5 (390.4–418.3) | 414.7 (403.7–448.4) |
| baseline | tar.gz-extract | tar | 10.63% | 13.19% | 413.7 (386.6–434.3) | 347.3 (333.1–368.1) |
| baseline | tar.gz-extract | tar quiet | 9.87% | 10.39% | 549.7 (536.0–590.7) | 436.1 (396.6–455.6) |
| baseline | zip-create | afc | 10.73% | 3.52% | 465.9 (436.6–483.4) | 465.2 (457.0–466.3) |
| baseline | zip-create | zip | 8.38% | 17.87% | 551.8 (547.8–596.6) | 578.8 (555.8–618.8) |
| baseline | zip-extract | afc | 10.80% | 17.72% | 489.2 (464.3–497.8) | 389.4 (355.2–425.1) |
| baseline | zip-extract | afc --preserve-metadata | 5.30% | 31.05% | 900.1 (872.0–922.1) | 793.9 (716.8–824.8) |
| baseline | zip-extract | ouch | 10.20% | 21.71% | 629.4 (583.9–680.3) | 519.8 (495.6–537.6) |
| baseline | zip-extract | ouch --quiet | 9.28% | 14.15% | 614.6 (568.4–635.3) | 474.3 (445.2–546.4) |
| baseline | zip-extract | unzip | 11.52% | 21.89% | 716.8 (682.3–730.0) | 556.5 (543.9–582.0) |
| baseline | zip-extract | unzip quiet | 13.98% | 15.19% | 629.9 (592.2–757.7) | 582.4 (515.4–632.0) |
| ordered | tar-create | afc | 20.56% | 4.93% | 1,438.2 (1,359.0–1,570.5) | 1,311.0 (1,270.7–1,345.1) |
| ordered | tar-create | ouch | 12.48% | 9.16% | 1,955.3 (1,696.5–2,112.1) | 1,924.0 (1,866.6–2,045.9) |
| ordered | tar-create | ouch --quiet | 4.66% | 20.32% | 1,595.9 (1,521.0–1,615.5) | 1,958.9 (1,544.0–2,312.1) |
| ordered | tar-create | tar | 5.14% | 14.32% | 1,540.8 (1,500.8–1,595.8) | 1,723.3 (1,547.5–1,911.7) |
| ordered | tar-create | tar quiet | 22.49% | 14.75% | 2,071.2 (1,928.5–2,431.9) | 1,698.3 (1,589.6–1,751.2) |
| ordered | tar-extract | ouch --quiet | 3.34% | 11.83% | 9,179.7 (9,039.3–9,336.3) | 7,882.0 (7,580.2–8,961.6) |
| ordered | tar-extract | tar | 4.21% | 14.80% | 7,432.7 (7,246.7–7,602.0) | 7,388.3 (6,816.3–7,671.9) |
| ordered | tar-extract | tar quiet | 18.29% | 14.44% | 7,282.7 (6,783.3–8,591.2) | 8,082.5 (7,769.6–8,951.7) |
| ordered | tar.gz-create | ouch | 17.91% | 11.04% | 173.7 (159.1–212.1) | 201.0 (181.1–206.9) |
| ordered | tar.gz-extract | afc | 11.84% | 5.60% | 395.7 (350.8–424.4) | 395.5 (389.3–415.4) |
| ordered | tar.gz-extract | afc --preserve-metadata | 10.06% | 16.07% | 611.9 (584.6–665.1) | 576.9 (558.1–600.9) |
| ordered | tar.gz-extract | ouch | 17.57% | 7.07% | 679.6 (581.8–777.9) | 579.8 (546.3–599.0) |
| ordered | tar.gz-extract | ouch --quiet | 17.47% | 4.43% | 577.4 (509.1–594.8) | 489.5 (473.4–505.8) |
| ordered | tar.gz-extract | tar | 11.04% | 13.04% | 485.2 (449.2–513.4) | 405.0 (371.2–461.8) |
| ordered | tar.gz-extract | tar quiet | 15.42% | 7.20% | 480.1 (436.5–485.9) | 443.3 (438.4–457.3) |
| ordered | zip-create | afc | 13.21% | 14.40% | 402.8 (373.3–444.2) | 303.5 (298.8–343.9) |
| ordered | zip-extract | afc | 13.48% | 10.91% | 480.1 (444.7–508.7) | 392.2 (389.5–434.8) |
| ordered | zip-extract | afc --preserve-metadata | 14.29% | 7.49% | 752.1 (726.8–871.3) | 733.9 (700.3–754.2) |
| ordered | zip-extract | ouch | 16.33% | 11.14% | 595.0 (563.9–618.4) | 679.2 (656.5–696.5) |
| ordered | zip-extract | unzip | 10.69% | 10.85% | 784.3 (760.5–815.2) | 607.4 (588.4–679.7) |
| ordered | zip-extract | unzip quiet | 11.26% | 5.83% | 597.0 (574.5–614.0) | 579.8 (568.6–592.5) |
