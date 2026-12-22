# How Explorer lists and reads a large archive

**Decision, December 22, 2026.** Create the first folder of a view before
Explorer opens and fill every other folder when a program looks into it.
Decode up to three files at the same time. Report decoded bytes as progress
and treat each request of Windows on its own. This answers
[#910](https://github.com/stokaro/arcforge/issues/910).

The [probe](https://github.com/stokaro/arcforge/blob/f3b88cdd7858735f9fc623010d024449aadb0ddc/research/explorer-folder-progress/README.md)
registered a disposable sync root on hosted Windows 11 Enterprise 26200 on
ARM64 and Windows Server 2025 on x64. It created files without local data in
one folder (flat) or in folders of 100 (nested), and timed another process
that listed them. Real-time protection was on for these times.

## Listing

| 100,000 files on Windows 11 | System disk | Local NVMe disk |
| --- | --- | --- |
| Nested, everything in advance | 30.1 s | 9.4 s |
| Nested, on demand: first folder | 0.15 s | 0.08 s |
| Nested, on demand: one more folder | 0.03 s | 0.01 s |
| Nested, on demand: a program that visits all of them | 30.5 s | 9.1 s |
| Flat, either way | 48.6–52.3 s | 8.0–8.2 s |
| Removal, nested | 69–70 s | 41 s |
| Removal, flat | 153–157 s | 36–37 s |

- Filling on demand takes about as long in total for a program that visits
  every folder. A person who opens a few folders waits for those only.
- A flat folder takes the same time either way. Windows holds an
  on-demand listing back until its last batch, and Explorer cannot say how
  far it is. ArcForge therefore creates the first folder itself, with a
  count in its window and a way to cancel.
- With 20,000 files on Server 2025, batches of 128, 1,024 and 8,192 entries
  differed no more than two runs of the same size. So did one and four
  threads. The first batch of 1,024 in a flat folder took 0.08 to 0.7 s,
  which bounds the wait for a cancellation. A batch of 8,192 took up to
  5.9 s.
- The provider used 16 to 18 MB of memory for the flat folder and 8 to 11
  MB for the nested one. The free space fell by 44 MB at most, about 460
  bytes per file.
- Removal takes two to five times as long as creation. It runs in the
  background and only covers what was filled.

The hosted machines have solid-state or virtual disks. A hard disk remains
unverified ([#943](https://github.com/stokaro/arcforge/issues/943)).

## Requests

These observations decided how the helper tracks requests. Both systems
agreed unless noted.

- `RequestKey` was always 0, and `TransferKey` was the same for every
  request of one file. After a cancellation, a new request with the same
  key can arrive while the old one is still running.
- Answering a canceled request with a failure ended the next reader with
  error 393 on x64. ArcForge sends nothing once it knows of a cancellation.
- A transfer for a canceled request fails with error 398, which can happen
  before the cancel callback arrives.
- Two readers of one file cause one request. If one of them gives up, the
  other still gets its data, and Windows sends no cancellation.
- Stop in Explorer's copy window cancels nothing while the copy waits for
  the first bytes. Windows sends no cancellation and the window stays until
  the decoder reaches the file, 19 and 24 s later for a file behind 768 MiB.
  Other files of the archive open in the meantime. Closing the folder in
  ArcForge ends the wait with an error.
- A request without any report for 60 s fails with error 426. Reports with
  an unchanged value keep it alive.
- 120 callbacks can block at the same time, and a cancellation still
  arrives at once.
- A program that gives up on a listing makes Windows ask for the folder
  again, up to 90 times for eight programs in a row. While several of those
  requests sent their batches side by side, the next listing waited for more
  than 45 s in 18 of 18 runs on x64. ArcForge therefore fills a folder for one
  request at a time.
- Windows can attach the next program to a listing it has canceled, without
  a new request. ArcForge fell silent after a cancellation, and that program
  waited for minutes in about a third of the runs. A failure as the answer did
  not help either. Skipping the batches that Windows refused once
  made 9,952 of 12,000 files look like the whole folder. ArcForge now
  ignores the cancellation. It offers a refused batch again until Windows
  takes it, asks anew or the folder closes. The next listing was then complete
  in all of 160 runs with 8 to 12 interrupted ones before it, after 21 s at
  most for 30,000 files. A pause of up to 200 s in between changed nothing.
- A folder that the provider refused to fill looked empty to another
  program, without an error. Opening a known name inside it returned error
  389. An empty listing would hide the failure, so ArcForge closes the
  view.
