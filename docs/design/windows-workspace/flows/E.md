# E · Follow operations and recover output

[All screens](README.md) · [Issue #1200](https://github.com/stokaro/arcforge/issues/1200) · [D · Plan extraction and resolve conflicts](D.md) · [F · Create an archive](F.md)

Design renders · 12 states. Select an ID in the text to follow a transition. The numbers identify states, including alternative outcomes.

- [E01. Track a foreground extraction](#e01-track-a-foreground-extraction)
- [E02. Browse while the job runs](#e02-browse-while-the-job-runs)
- [E03. Manage running and waiting jobs](#e03-manage-running-and-waiting-jobs)
- [E04. Retry a password for the original job](#e04-retry-a-password-for-the-original-job)
- [E05. Resolve a question after switching archives](#e05-resolve-a-question-after-switching-archives)
- [E06. Request a stop without declaring a result](#e06-request-a-stop-without-declaring-a-result)
- [E07. Inspect retained output after cancellation](#e07-inspect-retained-output-after-cancellation)
- [E08. Verify the completed report](#e08-verify-the-completed-report)
- [E09. Report a damaged entry separately](#e09-report-a-damaged-entry-separately)
- [E10. Recover before the first write](#e10-recover-before-the-first-write)
- [E11. Clear the log without touching files](#e11-clear-the-log-without-touching-files)
- [E12. Show progress with no known total](#e12-show-progress-with-no-known-total)

## E01. Track a foreground extraction

After [D09](D.md#d09-review-a-new-collision) choose Keep both and confirm. Begin writing only when the last check succeeds.

![ArcForge Windows · E01 · Track a foreground extraction](E01.png)

Continue in Background frees the workspace in [E02](E.md#e02-browse-while-the-job-runs). Stop requests cancellation in [E06](E.md#e06-request-a-stop-without-declaring-a-result). Show speed only after one measured second. Estimate time only for a known total and a stable rate for five seconds on non-solid data.

## E02. Browse while the job runs

Continue in Background in [E01](E.md#e01-track-a-foreground-extraction). Select Blue hour.png in the archive and inspect it while the original three-file operation continues.

![ArcForge Windows · E02 · Browse while the job runs](E02.png)

Click the status or press Ctrl+J for [E03](E.md#e03-manage-running-and-waiting-jobs). Stop targets only this job. When more jobs start, replace individual controls with the operation count and a link to Activity.

## E03. Manage running and waiting jobs

Open Activity with Ctrl+J. Select the extraction of Postcards.7z that needs a password. Another extraction is running and a writer is queued for the same folder.

![ArcForge Windows · E03 · Manage running and waiting jobs](E03.png)

Choose Review for [E04](E.md#e04-retry-a-password-for-the-original-job). A waiting question frees a slot for other work. Stop on a queued job prevents it from starting. A fixed limit can queue a resumed job. Never run two writers against the same folder.

## E04. Retry a password for the original job

Review the password request for Postcards.7z from [E03](E.md#e03-manage-running-and-waiting-jobs). The first attempt failed. Return focus to the protected field.

![ArcForge Windows · E04 · Retry a password for the original job](E04.png)

Use the supported Windows password prompt. Verify the password before resuming the original job. Cancel leaves it waiting. Saving in Credential Manager is optional. Exclude secrets and protected names from reports and previews.

## E05. Resolve a question after switching archives

Open Postcards.7z while Field notes.zip runs in the background. In Activity select the waiting Field notes.zip extraction, choose Review and pick Keep both.

![ArcForge Windows · E05 · Resolve a question after switching archives](E05.png)

Resume applies only to that job and its original folder. Back leaves the question in Activity. Stop there ends the waiting job and reports any files already retained.

## E06. Request a stop without declaring a result

Choose Stop in [E01](E.md#e01-track-a-foreground-extraction) or in Activity while the third file is being written.

![ArcForge Windows · E06 · Request a stop without declaring a result](E06.png)

Disable repeated Stop requests while the worker responds. A confirmed stop opens [E07](E.md#e07-inspect-retained-output-after-cancellation). A completed report wins the race and goes to [E08](E.md#e08-verify-the-completed-report). Closing a window also waits for its jobs to finish.

## E07. Inspect retained output after cancellation

Open Details from the cancelled result. This run completed two files before the stop and retained one unfinished file.

![ArcForge Windows · E07 · Inspect retained output after cancellation](E07.png)

Open file location reveals the retained output. Do not silently remove it or imply rollback. An interruption during replacement keeps the old file and reports any unfinished copy that could not be removed.

## E08. Verify the completed report

Choose Details after all three writes succeeded, even if Stop arrived too late. Select the exact operation, not just its archive.

![ArcForge Windows · E08 · Verify the completed report](E08.png)

Open file location reveals the results. Copy includes the selected report and its paths. Back restores the previous Inspector, list selection, scroll and focus wherever still valid. Repeating extraction begins with safe replacement defaults.

## E09. Report a damaged entry separately

The copy of Blue hour.png fails verification. Finish the other two items and present the warning when the job ends.

![ArcForge Windows · E09 · Report a damaged entry separately](E09.png)

Details selects the report and its omitted entry. Preserve the existing Blue hour.png and suppress source move or deletion. Intentional skips alone do not trigger this warning.

## E10. Recover before the first write

A second destination lacks room for the planned output and the required free-space reserve. Stop before creating the output folder.

![ArcForge Windows · E10 · Recover before the first write](E10.png)

Choose another folder to reopen the same draft, rerun the checks and review fresh conflicts. Cancel restores the original selection. A failure after writing must instead identify every retained output.

## E11. Clear the log without touching files

Filter Activity to warnings for Field notes, inspect the omitted file and choose Clear log. The confirmation states that all history is affected.

![ArcForge Windows · E11 · Clear the log without touching files](E11.png)

Cancel keeps the current filters. Clear log removes completed records and damaged log backups only. Copy all includes paths from the whole log. Settings controls retention across restarts.

## E12. Show progress with no known total

Extract a streaming archive without a reliable unpacked size. Start the activity indicator and show actual bytes written.

![ArcForge Windows · E12 · Show progress with no known total](E12.png)

Keep Stop and Continue in Background available. Never invent a percentage or remaining time. Switch to a measured fraction only if a trustworthy total becomes available.

[All screens](README.md) · [Issue #1200](https://github.com/stokaro/arcforge/issues/1200) · [D · Plan extraction and resolve conflicts](D.md) · [F · Create an archive](F.md) · [Icon credits](NOTICES.md)
