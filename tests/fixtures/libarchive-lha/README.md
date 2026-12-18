# libarchive LHA fixtures used by ArcForge's tests

ArcForge's LHA tests (#76) read these archives. Each is the uudecoded
`libarchive/test/<name>.uu` of [libarchive](https://github.com/libarchive/libarchive)
at commit `313aa1fa10b657de791e3202c168a6c833bc3543` (tag `v3.7.4`), unchanged.
The `lha` tool made them, as the comments of the test sources that use them
record.

| File | SHA-256 | Upstream test source |
| --- | --- | --- |
| `test_read_format_lha_filename_cp932.lzh` | `c94008b2e0202872a61a48db1815fa09cb9f7f93e754d989d2e26d0e20bf699f` | `libarchive/test/test_read_format_lha_filename.c` |
| `test_read_format_lha_header0.lzh` | `286b32e0f5c98016944681e4694b0c7be5c0575570c876d6fc63195a09d3c508` | `libarchive/test/test_read_format_lha.c` |
| `test_read_format_lha_header1.lzh` | `094084407fa7b6cf4b9e1d32ac122ce122e4637867400ca21a44977b9b08ad16` | `libarchive/test/test_read_format_lha.c` |
| `test_read_format_lha_header2.lzh` | `12bcc4b3e8ac6f81af82f4dc191133fb1cdc1b802e1c63f710c294a463f457c7` | `libarchive/test/test_read_format_lha.c` |
| `test_read_format_lha_header3.lzh` | `d36f9beaf7d1aa482315e810c8cfca327975ffd31a05082004102327310e419d` | `libarchive/test/test_read_format_lha.c` |
| `test_read_format_lha_lh6.lzh` | `99cbc14499cc88361e9182a4912263ae27bcba888f7fe30c00995ab96752421b` | `libarchive/test/test_read_format_lha.c` |
| `test_read_format_lha_lh7.lzh` | `c3aa72e18b294c271737803cedf889f289c4f215d16a192044525d930b045cb6` | `libarchive/test/test_read_format_lha.c` |

They are under libarchive's BSD-2-Clause license. The test sources carry
these notices: `test_read_format_lha.c`, "Copyright (c) 2008, 2010 Michihiro
NAKAJIMA. All rights reserved."; `test_read_format_lha_filename.c`,
"Copyright (c) 2011 Michihiro NAKAJIMA. All rights reserved." The license
text, as libarchive's `COPYING` gives it:

```text
Copyright (c) 2003-2018 <author(s)>
All rights reserved.

Redistribution and use in source and binary forms, with or without
modification, are permitted provided that the following conditions
are met:
1. Redistributions of source code must retain the above copyright
   notice, this list of conditions and the following disclaimer
   in this position and unchanged.
2. Redistributions in binary form must reproduce the above copyright
   notice, this list of conditions and the following disclaimer in the
   documentation and/or other materials provided with the distribution.

THIS SOFTWARE IS PROVIDED BY THE AUTHOR(S) ``AS IS'' AND ANY EXPRESS OR
IMPLIED WARRANTIES, INCLUDING, BUT NOT LIMITED TO, THE IMPLIED WARRANTIES
OF MERCHANTABILITY AND FITNESS FOR A PARTICULAR PURPOSE ARE DISCLAIMED.
IN NO EVENT SHALL THE AUTHOR(S) BE LIABLE FOR ANY DIRECT, INDIRECT,
INCIDENTAL, SPECIAL, EXEMPLARY, OR CONSEQUENTIAL DAMAGES (INCLUDING, BUT
NOT LIMITED TO, PROCUREMENT OF SUBSTITUTE GOODS OR SERVICES; LOSS OF USE,
DATA, OR PROFITS; OR BUSINESS INTERRUPTION) HOWEVER CAUSED AND ON ANY
THEORY OF LIABILITY, WHETHER IN CONTRACT, STRICT LIABILITY, OR TORT
(INCLUDING NEGLIGENCE OR OTHERWISE) ARISING IN ANY WAY OUT OF THE USE OF
THIS SOFTWARE, EVEN IF ADVISED OF THE POSSIBILITY OF SUCH DAMAGE.
```
