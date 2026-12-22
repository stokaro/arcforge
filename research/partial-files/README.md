# What Windows does with a partly sent file

A synthetic Cloud Files provider with full hydration sends files piece by
piece. Another process reads them. [Run 51107094335](https://github.com/stokaro/arcforge/actions/runs/51107094335)
did this on Windows 11 ARM64 and Windows Server 2025 x64. Both behaved the same.
The sources are in `research/explorer-folder-progress/probe`.

| Question | Answer |
| --- | --- |
| Does Windows split a 5 GiB file into several requests? | No. One request covers the whole file. |
| Can a program read the first bytes while the rest is on its way? | No. The read of the first 4 KiB took 3.3 to 3.9 s and returned after the last piece. |
| What stays after the reader gives up, or after the provider fails the last piece? | All pieces that were sent. The next request asks for the missing part only. |
| Can a program read those pieces after a failure? | No. The read asks the provider for the missing part, and fails with error 389 if that fails again. `FILE_FLAG_OPEN_NO_RECALL` changes nothing. |
| What does `CF_OPERATION_TYPE_RESTART_HYDRATION` do in a request for the missing part? | Windows drops all pieces and asks for the whole file. The waiting read gets the new data. |
| Does `CfDehydratePlaceholder` drop the pieces as well? | Yes. |

The first attempt of `Restart.bin` and `Dehydrate.bin` sent wrong bytes. None
of them survived.
