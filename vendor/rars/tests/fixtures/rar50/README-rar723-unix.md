# rar723_unix_defaults.rar, rar723_unix_qo_rr_comment.rar

RAR 7.23 for macOS (arm64), run on two text files this project wrote:
`first.txt` (2999 bytes, CRC32 `0x6e893491`) and `second.txt` (1999 bytes,
CRC32 `0x1fadf9ce`), both with mtime 2026-01-02 03:04:05 local time. Their
words are picked by the high half of an LCG (`x = x * 1103515245 + 12345`,
seed `0x12345678`) from a ten-word list.

- `rar723_unix_defaults.rar`: `rar a -ma5 -m3 first.txt second.txt`
- `rar723_unix_qo_rr_comment.rar`: `rar a -ma5 -m3 -qo+ -rr5% -zcomment.txt
  first.txt second.txt`, where `comment.txt` holds
  `rars preservation fixture\n`

RAR for Unix sets the skip-if-unknown header flag (`0x0004`) on the main
header, the `QO` and `RR` service headers and the end header, and Unix as the
host of its `QO`, `RR` and `CMT` service records.
