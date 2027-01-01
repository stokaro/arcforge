# Replacing a 7z archive after remembering a test password

[Application](https://github.com/stokaro/arcforge/commit/1fe062e1ba9237ec39f28345274dab2d2296b721) · [Run 53119550037](https://github.com/stokaro/arcforge/actions/runs/53119550037) · [Driver and fixture](https://github.com/stokaro/arcforge/blob/4eabea2acad8cf7afe39b6342ab5698f58f3b96b/scripts/check_stale_extraction.ps1) · [Observations](report.json) · [SHA-256](SHA256SUMS)

Windows Server 2025 Datacenter X64 build 26100.34034, 1920 × 1080 desktop at 100%, light. Native desktop frames including the system borders of the active window or dialog. The test binary uses the native-capture feature. Images are unmodified. The synthetic examples are local to the hosted runner.

For each case, open the first archive, Test with Ctrl+T, select Remember in Credential Manager in the native prompt and let the test finish. Close the application and replace the file at that same path. The second archive has a different test password, a readable directory and one 48 MiB stored member. Open it again and submit the Inspector plan. The harness checks the directory containing the archive at each checkpoint. The archive is the only file allowed there until output is expected.

| Route | No output at these checkpoints | Captures in order |
| --- | --- | --- |
| Foreground | plan, before correction, recheck | [first](foreground-01-first.png) · [tested](foreground-02-tested.png) · [plan](foreground-03-plan.png) · [retry](foreground-06-retry.png) · [recheck](foreground-07-recheck.png) · [complete](foreground-08-complete.png) |
| Background | plan, waiting, cancel, before correction | [first](background-01-first.png) · [tested](background-02-tested.png) · [plan](background-03-plan.png) · [waiting](background-04-waiting.png) · [cancel](background-05-cancel.png) · [retry](background-06-retry.png) · [complete](background-08-complete.png) |
| Stop | plan, stop, archive | [first](stop-01-first.png) · [tested](stop-02-tested.png) · [plan](stop-03-plan.png) · [stopped](stop-04-stopped.png) · [returned](stop-05-returned.png) |

In the foreground the new value returns the user to the reviewed plan for a second confirmation. In the background the task waits in Activity. Dismissing its password prompt leaves it waiting. Review reopens the question and the right answer resumes the operation. Both output files matched the expected SHA-256 `152BA99DBAF6C7DDE5955A8484835194ED4FC0F20A0EA774667F148A25CB03C4`. The two archive revisions are test fixtures and the application never modifies the second archive.

Stop while the worker is running produces an acknowledgment, with no password request and no output. After Done the document remains in front. The automated test for a late refusal also checks the race where Stop follows the worker's result but precedes its delivery to the window.
