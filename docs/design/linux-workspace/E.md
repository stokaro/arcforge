# E · Activity, cancellation and reports

[Linux gallery](README.md) · [Compare commands](Commands.md) · [Acceptance tests](Acceptance.md) · [Credits](NOTICES.md)

Proposed interaction states. Choose an ID to jump to a step. Each step includes the trigger, expected result and continuation.

- [E01–E05](#e01) · Foreground, background and questions
- [E06–E10](#e06) · Stop, retained output and recovery
- [E11–E16](#e11) · History, unknown totals, metadata and missing services

## E01

**Track foreground progress**

Confirm the reviewed plan after [D09](D.md#d09). The worker starts writing.

![E01 · Track foreground progress](E01.png)

A GTK progress window attached to the archive window offers Continue in background for [E02](E.md#e02). Retain the same job ID when the desktop cannot attach the window and ArcForge provides equivalent controls locally. Stop requests [E06](E.md#e06). Speed needs a measured second. Time remaining needs a known total and five stable seconds on a non-solid stream.

[Full resolution](E01.png) · [Chapter index](E.md)

## E02

**Browse while extraction continues**

Choose Continue in background in [E01](E.md#e01). Select Blue hour.png in the archive.

![E02 · Browse while extraction continues](E02.png)

The job still writes the original three files. Ctrl+J opens [E03](E.md#e03). Stop targets only this job. For multiple concurrent jobs show a count linked to Activity instead of one progress indicator.

[Full resolution](E02.png) · [Chapter index](E.md)

## E03

**Manage running and waiting jobs**

Choose View › Activity or press Ctrl+J. Select the extraction of Postcards.7z. Another operation still owns the same target as Maps.zip.

![E03 · Manage running and waiting jobs](E03.png)

Review opens [E04](E.md#e04). A waiting question frees a slot for unrelated work. Stop on a queued job prevents its start. Never run two writers against the same directory. Dismissing Activity does not stop jobs.

[Full resolution](E03.png) · [Chapter index](E.md)

## E04

**Retry a rejected keyring password**

Choose Review in [E03](E.md#e03). This example uses the desktop GTK password prompt. The saved password did not unlock the original job.

![E04 · Retry a rejected keyring password](E04.png)

Clear the secure field and retain focus. Cancel leaves the job waiting. Verify a supported member or compression block before resuming the same 7z job. Do not query the rejected keyring item again. Update Secret Service only after successful verification and consent. [E15](E.md#e15) covers a missing keyring. Hide secret names from reports.

[Full resolution](E04.png) · [Chapter index](E.md)

## E05

**Return to a question for a different archive**

Open Postcards.7z during the Field notes.zip extraction. Review a new collision from Activity and choose Keep both.

![E05 · Return to a question for a different archive](E05.png)

Resume uses the original Field notes.zip job and its original folder. Back leaves the question in Activity. Stop there preserves completed outputs. Keep the newly opened document frontmost after resuming.

[Full resolution](E05.png) · [Chapter index](E.md)

## E06

**Request a stop**

During the last write, choose Stop in [E01](E.md#e01) or select the running operation and choose Stop in Activity.

![E06 · Request a stop](E06.png)

Disable another stop while waiting for the worker. A confirmed stop opens [E07](E.md#e07). A completed report wins the race and opens [E08](E.md#e08). Closing a document or quitting waits for its jobs to end.

[Full resolution](E06.png) · [Chapter index](E.md)

## E07

**Inspect retained output**

Open Details for the stopped extraction in Activity. Two files finished and the third was partially written.

![E07 · Inspect retained output](E07.png)

Show in Folder reveals the retained output. Identify the exact incomplete file. A replacement interruption preserves the old file and reports any unfinished copy that could not be removed. Retry checks existing outputs again.

[Full resolution](E07.png) · [Chapter index](E.md)

## E08

**Inspect the completed result**

Open Details for this extraction after all three writes succeeded, including a late Stop.

![E08 · Inspect the completed result](E08.png)

Show in Folder reveals the actual files. Copy takes only this report. Copy all includes the log and may contain paths. Close returns to the previous selection and scroll. Repeating extraction begins with Ask.

[Full resolution](E08.png) · [Chapter index](E.md)

## E09

**Describe incomplete results honestly**

A member fails its recorded checksum. From the Some files were not extracted alert choose Details.

![E09 · Describe incomplete results honestly](E09.png)

List the affected record and preserve the other completed files. A user-selected exclusion is different from a damaged member. Keep the source archive even if an action requested moving it after a complete extraction.

[Full resolution](E09.png) · [Chapter index](E.md)

## E10

**Recover before the first write**

A 32 GiB destination has only 254 MiB free. Writing 10.1 MiB would violate the 256 MiB reserve.

![E10 · Recover before the first write](E10.png)

Choose another folder returns to the system panel with the three-file draft intact. Cancel writes nothing. Recheck space while writing. For a volume smaller than 5 GiB preserve five percent instead.

[Full resolution](E10.png) · [Chapter index](E.md)

## E11

**Clear activity history**

Choose Clear log in Activity.

![E11 · Clear activity history](E11.png)

Cancel keeps the current report. Clear log removes saved history and damaged log copies that were set aside. Preserve running jobs, archives and extracted files. Respect the separate retention preference after the next launch.

[Full resolution](E11.png) · [Chapter index](E.md)

## E12

**Show progress without a known total**

Start a streaming extraction whose full size is not yet known.

![E12 · Show progress without a known total](E12.png)

Display bytes actually written and a measured speed. Omit the percentage and remaining time. Switch to a determinate bar only when the total becomes trustworthy. Keep Stop and Continue in background available.

[Full resolution](E12.png) · [Chapter index](E.md)

## E13

**Report the actual metadata result**

Complete the metadata review in [D16](D.md#d16) and finish extraction.

![E13 · Report the actual metadata result](E13.png)

Report restored modification times and mode bits separately. Copy destination copies the real output path. A metadata warning should identify the affected file independently of data integrity. Close keeps the report available.

[Full resolution](E13.png) · [Chapter index](E.md)

## E14

**Handle a failed follow-up action**

After a complete extraction, a requested move to the Archive drive fails because it disconnected.

![E14 · Handle a failed follow-up action](E14.png)

Report the successful extraction separately. Try again repeats only the failed action. Closing retains the source and destination and keeps an Afterward entry in Activity. No failed move falls back to permanent deletion.

[Full resolution](E14.png) · [Chapter index](E.md)

## E15

**Use a password once without a keyring**

Open the password request from Activity in a session without a reachable Secret Service provider.

![E15 · Use a password once without a keyring](E15.png)

Use a desktop secure prompt. No remember option is available here. Do not write to a file, log, command line or clipboard. A locked store has its own recovery. If no approved secure prompt is available, retain the waiting job with a clear reason and allow Stop.

[Full resolution](E15.png) · [Chapter index](E.md)

## E16

**Report a write failure when capacity was unknown**

Repeat [D27](D.md#d27) on a filesystem that reports no free-space figure. The volume rejects a write after the first two files.

![E16 · Report a write failure when capacity was unknown](E16.png)

Show the real operating-system error, completed paths and incomplete member. Never report an invented zero-byte capacity or a successful extraction. Keep the existing output. Choosing another folder starts a new review. A user-cancelled retry leaves this report available.

[Full resolution](E16.png) · [Chapter index](E.md)

---

[D · Plan extraction](D.md) · [F · Create archives](F.md) · [All chapters](README.md)
