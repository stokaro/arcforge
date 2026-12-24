# lhasa LHA fixtures

The [LHA tests](../../../docs/lha.md#tests) read these archives. They are files
from the `test/archives` folder of [lhasa](https://github.com/fragglet/lhasa)
at commit `75ed83559f23e9538e0045c62f53f77ab03d03d6`, unchanged but for their
names. The programs and the notes in the last column are what the README files
there say.

| File | Upstream file | Written by |
| --- | --- | --- |
| `lh1.lzh` | `lengths/lh1-64k.lzh` | not recorded |
| `lh2.lzh`, `lh3.lzh` | `unlha32/lh2.lzh`, `unlha32/lh3.lzh` | UNLHA32.DLL 2.67a |
| `lh4.lzh` | `lha_amiga_122/lh4.lzh` | LhA 1.22 for Amiga |
| `lhx.lzh` | `unlha32/h2_lhx.lzh` | UNLHA32.DLL 2.67a |
| `lhark.lzh` | `lhark04d/lh7.lzh` | LHARK 0.4d |
| `lzs.lzs` | `generated/lzs/lzs.lzs` | a script of lhasa, and read by LHA 2.13 for DOS |
| `lz4.lzs` | `larc333/subdir.lzs` | LArc 3.33 |
| `lz5.lzs` | `larc333/initial.lzs` | made by hand to show the first contents of the window, and read by LArc 3.33 |
| `pm0.pma`, `pm2.pma`, `comment.pma` | the same names in `pmarc2` | PMarc 2 |
| `pm1.pma` | `pmarc124/pm1.pma` | PMarc 1.24 |
| `maclha-level0.lzh` | `maclha_224/l0_lh1.lzh` | MacLHA 2.24 |
| `maclha-level1.lzh` | `maclha_224/l1_subdir.lzh` | MacLHA 2.24 |
| `amiga-comment.lzh` | `morphos_lha_2717/h1_metadata.lzh` | LHA 2.7.17 for MorphOS |
| `amiga-folder.lzh` | `lha_amiga_122/lh0_dirs_bug.lzh` | an LhA for Amiga that stores an empty folder as an empty file |
| `amiga-level2.lzh` | `lha_amiga_122/level2.lzh` | LhA 1.22 for Amiga |
| `damaged.pma` | `regression/evil_pm2.lzh` | made to break the `-pm2-` decoder of lhasa |
| `parent-path.lzh` | `regression/dotdot.lzh` | names with `..` |

`manifest.txt` has the SHA-256 of each file, and the size and SHA-256 of what
other programs extract from it.

lhasa is Copyright (c) 2011-2025, Simon Howard, under the
[ISC license](../../../licenses/lhasa-ISC.txt), and its test archives have no
other terms. The packed files are short texts, the MIT license, and version 2
of the GNU General Public License and of the GNU Library General Public
License, whose texts may be passed on unchanged.
