# Installer payloads: research harness

Evidence for [docs/research/installers.md](../../docs/research/installers.md)
([#105](https://github.com/stokaro/arcforge/issues/105)). It is not part of
the ArcForge workspace and no product code uses it.

```sh
cargo +1.100.1 test
cargo +1.100.1 run --release -- is-cab fixtures/is-cab/v5/data1.hdr
cargo +1.100.1 run --release -- wise Python-2.2.3.exe --out NEW_FOLDER --limit 100000000
python3 -I make_fixtures.py fixtures     # writes the same bytes again
```

The program prints SHA-256, size, the check that held, and the path of each
member. It reads files. It never starts one, and it has no code to do so.

| Format | Code | Reads |
| --- | --- | --- |
| `is-z` | `src/is_z.rs` | InstallShield 3 `.Z`, one volume |
| `is-cab` | `src/is_cab.rs` | `ISc(` sets: `data1.hdr` and volumes, or one `data1.cab` |
| `is-exe` | `src/is_exe.rs` | five layouts behind a Setup program |
| `install4j` | `src/install4j.rs` | Windows `.exe`, Unix `.sh`, and the `.dat` files of a macOS installer |
| `wise` | `src/wise.rs` | Wise with a ZIP-form payload, 16-bit and 32-bit stubs |
| `setup-factory` | `src/setup_factory.rs` | Setup Factory with 64-bit sizes (8 to 10) |
| `createinstall` | `src/gea.rs`, `src/lzge.rs` | CreateInstall 8 with a GEA 2 archive |

VISE has no reader here. The report compares two existing MIT readers.

`src/lzge.rs` is a port of the LZGE and Huffman decoders of
[gentee/c-gentee](https://github.com/gentee/c-gentee) at
f231d698ef7ed54406888619427db7432dccec0e. The layouts in `is_z.rs`, `is_cab.rs`
and `is_exe.rs` follow agrif/unshield, twogood/unshield and lifenjoiner/ISx,
all MIT; the code is new. The readers hold whole files in memory. A product
reader must not.

## Fixtures

| Files | Origin | License |
| --- | --- | --- |
| `fixtures/is-cab`, `is-exe`, `install4j`, `wise`, `setup-factory`, `createinstall`, `expected.txt` | `make_fixtures.py`. The programs are a PE header and zero bytes, with no code. `expected.txt` comes from the generator's input, not from a reader. | made here, MIT |
| `fixtures/is-z/demo.z` | [agrif/unshield](https://github.com/agrif/unshield) 118bc362b576f68ac4fad59237585aa8cc541bc9, `src/examples/demo.z` | MIT, below |
| `fixtures/is-z/medium.Z`, `stored.Z` | [wfr/unshieldv3](https://github.com/wfr/unshieldv3) 4e5700fb97ba9f0338b49c1031834ce42177f265, `test-data/TestArchive1-MediumCompression.Z` and `TestArchive1-NoCompression.Z`. They hold a README, the Apache icon and the text of the license. | [Apache-2.0](https://www.apache.org/licenses/LICENSE-2.0) |

The LZGE block in `make_fixtures.py` was packed by Gentee's own encoder at the
commit above, so the test of the port does not depend on the port. To build
it: take `src/projects/gea/LZGE` and `Huffman`, point their includes at a
`gea.h` with the integer types and `malloc`, and compile with
`gcc -m32 -std=gnu89` (the source keeps pointers in 32-bit integers). The
encoder reads one byte before its input. `lzge_encode` with level 8 gives 273
bytes, SHA-256
`c594089f1f74451f85c51390f0da952320a00cb43e9c4624a2cd1b35e32cb36a`.

## Notices

agrif/unshield: Copyright (c) 2020 Aaron Griffith <aargri@gmail.com>.
gentee/c-gentee: Copyright (c) 2006-2014 The Gentee Group. Both under the MIT
License:

> Permission is hereby granted, free of charge, to any person obtaining a copy
> of this software and associated documentation files (the "Software"), to deal
> in the Software without restriction, including without limitation the rights
> to use, copy, modify, merge, publish, distribute, sublicense, and/or sell
> copies of the Software, and to permit persons to whom the Software is
> furnished to do so, subject to the following conditions:
>
> The above copyright notice and this permission notice shall be included in
> all copies or substantial portions of the Software.
>
> THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR
> IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY,
> FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE
> AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER
> LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM,
> OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN THE
> SOFTWARE.

## Samples that are not in the repository

Downloaded on 2026-12-18, read only, never started. The last column is the
SHA-256 of the file.

| Sample | Source | SHA-256 |
| --- | --- | --- |
| py152.exe | python.org/ftp/python/win32/ | 67ae0a9e1187292d5d341a3bbfd0bf10c1483105ae244b8aeb38bd98aca35c75 |
| Python-2.0.1.exe | python.org/ftp/python/2.0.1/ | d8ce498a186d39a9b1eff2af356e0e7d8e4bbbfa57c2eab728640ac7dd1b7bba |
| Python-2.1.3.exe | python.org/ftp/python/2.1.3/ | ad40472b1df9fe74d66de4c425f34f96606ab7748912cb0057ae78e1d5657fc1 |
| Python-2.2.3.exe | python.org/ftp/python/2.2.3/ | e6dbc1d0702888bf0bb073c44c70aebc734e3eae42c3fab0f46e8450490b68b9 |
| Python-2.3.5.exe | python.org/ftp/python/2.3.5/ | c57a956c67a560d3d318bbc4d1747a49dc142feea760f0e2d1722d9fd9c9b7b9 |
| TripleA 2026-12.16.15931, `.exe` (install4j 13.2) | github.com/triplea-game/triplea, releases | aa595e280e6a62eaac27c88dec358a8d45cf75b041c270a1cc7a773d2352ca30 |
| the same, `.sh` | same | b58084508dd3c6d9c8c3288a0619c50d4cc1e58f3043c012e9cd037e422be725 |
| TripleA_1.9.0.0.11575_windows-32bit.exe (install4j 7) | same | c7cded4c10787d58b42552a2cbacad5afb2c613f4b3e1d4f8823d89b154997d4 |
| TripleA_1.9.0.0.11575_unix.sh | same | c4d5dc53b177165f312a44f812e9b29a13e18024d5412ee115b0b5111b5dded3 |
| Cytoscape_3_10_5_unix.sh (install4j 10) | github.com/cytoscape/cytoscape, releases | e9d97c59a52d59b15f9e91a46d4df6b089fd896b54dbc9c36c8799a35b3082e2 |
| Cytoscape_3_10_5_windows_64bit.exe | same | cc6316c9e6dbf35ef468d2e5ef4ead6de1a665f76abfb15db31300097aba424f |
| Cytoscape 3.10.5 for macOS, `.dmg` | same | 0182e1551e19ba332c76e673bf618f2106f5655c8b2e1b09deb1706d2bc35a0d |
| Open_mSupply_Desktop_v3.5.0.exe (Setup Factory) | github.com/msupply-foundation/open-msupply, release v3.5.0 | a2161ac7bdf13badfcbafeb8015ab6a4e9550679c1f78206f83d9af66d1c371f |
| ci-setup.exe (CreateInstall 8.5.0) | createinstall.com/downloads/ | ee8912731986ddb4e22e494ba2c2591ca3b5cdb157a47fd877176bbf719f4f84 |
| cil-setup.exe (Light) | same | baf5c6b37cac401bb2b38949efa29cbc2a461d6845e5c42ceaba4d86056fd4db |
| cif-setup.exe (Free) | same | f089bec3a1a85197ea1b019fd737f438c6ccde1dc5a22fa6356ed5bb79b5bf64 |
| ci.zip (CreateInstall of 2003) | archive.org, item tucows_329726_CreateInstall | c33f201fed340f69a33ba099b15a2b4a4c92773ab196d1f9160ee3d09b87d46c |
| apache_1_3_6_win32.exe | archive.apache.org/dist/httpd/binaries/win32/ | 9c160ed25b002645921740e522e266e42fb9ceb93763cf67f0bdb2ab33a39db6 |
| apache_1_3_9_win32.exe | same | 7012f989ca2bcdc779357044be1771ca51d325aef75e414d8febc939f4b0d901 |
| apache_1_3_12_win32.exe | same | cca39510b79ff5fe683c9459e7bf5b2a7b3faee95a2da28f9fbd3200208e1395 |
| apache_1_3_14_win32_r2.exe | same | 64984e5ab3945290a4304c385ef800e95d325e146d0a4d2bba30ebeecab6ea15 |
| apache_1.3.22-win32-x86.exe | same | 0ae272e427fa78e3e8b0f9772166796cb38d4ab17d28d403e5b1525b9d1eb020 |
| apache_1.3.26-win32-x86-no_src.exe | same | 7d2a7524a26329d4b7ddb5c3d3e05a56864ee296f2e3df852386e307ee32e9dd |
| Holodeck-2_8_0.exe (InstallShield 7 set) | github.com/SecurityInnovation/Holodeck/releases/download/v2.8.0/ | 6435338ed90374d0f71c0599d0e81cec7f6b2d0a6db51eae0472eb4a42236291 |
| ExcelJsonTable setup.exe (ISSetupStream, MIT project) | github.com/SaladLab/ExcelJsonTable/releases/download/1.1.1/ | bea8b2efa999e303be4c35b89f076f2bf38ec5b8c36a0c8532ab5df790486f16 |
| YAPA setup.exe (the same, MIT) | github.com/lukaszbanasiak/YAPA/releases/download/v1.1.0/ | c5dfa8a67f8fc7d51931ff11349c59aa8f5aac2874a5e4c5d50860516d7b56d3 |
| YAGM setup.exe (the same, MIT) | github.com/YetAnotherGreatRepo/YAGM/releases/download/0.1/ | 27b21314b84d07af8e8315d113837700c3f304a151f9e27943aed36a9c1747ef |
| SteamAccountSwitcherSetup1.1.exe (the same) | github.com/W3D3/SteamAccountSwitcher/releases/download/1.1/ | def16f47d2076a7a3b558c16a46ffaa4640d5c35e0fd367f63ac905e3c3e270b |
| CheckCellInstaller_1.0.5.exe (the same) | github.com/plasma-umass/DataDebug/releases/download/v1.0.5/ | 5abec609d793da6a7577871a458011ccbbc8f18e2ee5ce0c91ed569b1f33dd25 |
| HLUTool_Setup_for_MapInfo_32bit.exe (the same) | github.com/HabitatFramework/HLUTool/releases/download/v4.0.2m/ | 16df1cbeb1ab0ff346829387278b6d6dbe3f278ba6e87450187b287b11bb1582 |
| avigomanager, baldurs_gate_patch, wireplay, the-feeble-files-spanish: `test/v0/*/test_data.zip` | twogood/unshield 6f14d7a7a8273ba0fffb21bfd4d0c3736c4eb9ce | b6b5c168b08df4f50cd68128735613036e8f252f535f7e39322e1200233d983b, 5255804eba78c0679eed847b67073e00c8aabe4b40fbf13b86b465d58cebea6a, 3aef013b0314a5309a190cbf6828687c50c898638d811a36abce7b8be574918e, cddb05ec2b747c9c316e0ea65168d028269e3b11a17468a9f448c96bb7e1accc |
| hotfind-124-ppc.hqx (Installer VISE Lite 3.6) | ftp.funet.fi/pub/mac/info-mac/inet/ | 40b2efb92d6e01827aab0466f23b5f924e371decc264cefe875885b34162cca9 |
| hotfind-124-68k.hqx | same | 0d9327388646ae18b0c9a99cc5d093d78f2f02a8230a3ac903c419f73706a686 |

## Results

`arcforge-installers-eval FORMAT FILE`, exit code 0. The hash is SHA-256 of the
listing after `LC_ALL=C sort`.

| Format and file | Members | Bytes | Listing |
| --- | --- | --- | --- |
| `is-z` wfr/unshieldv3 TestArchive1-FastCompression.Z | 3 | 23629 | 574528e919ca2a5ca9fc93128a83e5fa21fcb90dfbf2736cbfb4aa1eeecfdde7 |
| `is-z` wfr/unshieldv3 TestArchive1-HighCompression.Z | 3 | 23629 | 574528e919ca2a5ca9fc93128a83e5fa21fcb90dfbf2736cbfb4aa1eeecfdde7 |
| `is-z` wfr/unshieldv3 TestArchive1-MediumCompression.Z | 3 | 23629 | 574528e919ca2a5ca9fc93128a83e5fa21fcb90dfbf2736cbfb4aa1eeecfdde7 |
| `is-z` wfr/unshieldv3 TestArchive1-NoCompression.Z | 3 | 23629 | 574528e919ca2a5ca9fc93128a83e5fa21fcb90dfbf2736cbfb4aa1eeecfdde7 |
| `is-z` agrif/unshield demo.z | 2 | 18 | b2469d2609e47aa3a3b7c4c59a106d2cd9f5c4c9cef4cf94619d1af43d4b4add |
| `is-z` agrif/unshield undhr.z | 1 | 10932 | 40a6246751d5bc34f267677a4519aa2f44fa14dbaff1f8a728b10b974ef22250 |
| `is-z` Apache 1.3.6, member-1 | 1 | 216571 | 0a8181d57f5ce6da28beb0db8a2c7e7c973d09d87b17c3979e73c69236160603 |
| `is-z` Apache 1.3.6, member-9 | 11 | 637876 | 8b60679037ffff1e6ac1788234b28f8d3abdb3c36f5aab9c2c616cc084779151 |
| `is-z` Apache 1.3.6, member-10 | 512 | 5796640 | 6ba130e67c189ef62ee383e76f320eedf5c388bd37b055aff5b8f15b80c3fa5a |
| `is-cab` avigomanager | 51 | 11490472 | bc6d91d5d28253054895918c9e74e9f235b86faee32f9aa4ab189911e8934aa7 |
| `is-cab` baldurs_gate_patch | 132 | 35212186 | 811657b050fa0403c3a18a9391c400001d7df4b6e397b2ee36ad6a033a36f219 |
| `is-cab` wireplay | 108 | 3032675 | 944a8f289f0128b402a879b907a0c085057dbefc0816ee59efda790393b83d9b |
| `is-cab` the-feeble-files-spanish | 319 | 35086759 | 33efc148619215c76ded6c1227713d014c9d414d0a3557be3ae1dd717c3f6b38 |
| `is-cab` Apache 1.3.9, from its package.cab | 512 | 6173785 | 4ede1b35ff4b3b556406281e0fb5edb51a6b02e23e79882a150fcf14d9f8fdfc |
| `is-cab` Apache 1.3.12, the same | 560 | 6700640 | 4d4e44ef57886b8d0b526f5635879658fa7688a3decfc8578abb65c5919dc422 |
| `is-cab` Apache 1.3.14, the same | 635 | 7260642 | a07a72afe16232bcc396498d7d6615d5a06ed484a4724c284a920d22fc0a1b05 |
| `is-cab` Holodeck, from its list | 958 | 56119275 | 1c03ea8c5ba677908d2135b39b9ee9e963b9287d3fbb5b0f8177041323f21162 |
| `is-exe` ExcelJsonTable | 5 | 1073120 | 82f7cc2843b057a60b12a634eecb2cf612ff4cb65716e5bff939cbcd4cef25d9 |
| `is-exe` YAPA | 3 | 2920386 | a2718a63dfe3005be55fa0484d448aaaad2dce011900c25892f16826e3b7b7b2 |
| `is-exe` YAGM | 3 | 1623134 | 29a80a783f13b947f63e03cec7de02ebfc0390c19aed86841f89370ea9343ba0 |
| `is-exe` SteamAccountSwitcher | 4 | 1136892 | 7308363cace24f44f739620303da45990995fb66a710f978455b2b6d3c6fa5a9 |
| `is-exe` CheckCell | 12 | 1577106 | daaa09e38921dcdfdfe930c1084c9c3c3cef0fa8f1e3f695032d8cd25c33b073 |
| `is-exe` HLUTool | 3 | 2923518 | 87291fa74e7a28dc58f45a3363ddd6cb870b3e50dcb55687d86ff734ddc0a503 |
| `is-exe` Holodeck | 14 | 48435202 | a9280b8589e7f51c02328aa912a71f97479fd46a4f7c5c5300219f99ad4c6b04 |
| `is-exe` apache_1_3_6_win32.exe | 11 | 3008620 | 88f548e29a8544350386efcb11bcbb9d433a51587f7162aea5a4e7aa862819e9 |
| `is-exe` apache_1_3_9_win32.exe | 1 | 2869815 | 411bf12510c8d4391057488cfeca24a0602c017c25657c738a986384d052924c |
| `is-exe` apache_1_3_12_win32.exe | 1 | 3036276 | 3c0c78191ddc3e7d5cbf0bc1712f1772b0f7131a46d6ed9b422ed8cec090ab22 |
| `is-exe` apache_1_3_14_win32_r2.exe | 1 | 3652968 | 2080b5606d1b5e9938113e6086338baae494be99ec0350dd63b219e46b69e4a6 |
| `is-exe` apache_1.3.22-win32-x86.exe | 4 | 5207811 | 1d11741eddbe182b38c2b750f7041ac9e05c760cb84dbf6ec42ad30e0b579af5 |
| `is-exe` apache_1.3.26-win32-x86-no_src.exe | 4 | 5275459 | 9e2e0f4ea2f8bac12e46577d244396d426c1f66c88085f6b6f2f0406860999ff |
| `install4j` TripleA 2026 `.exe` | 26 | 96673088 | bdfd22a164cb3b8e4907f3513fed7e21c0f3a39b3a25a3ead99a6470b4d8d949 |
| `install4j` TripleA 2026 `.sh` | 10 | 98231756 | d42ca5064b85e4ffc068f156477932b0ba1e14a2c4df0805a77cbdf49042d2bd |
| `install4j` TripleA 1.9 `.exe` | 932 | 24429738 | 75b876a4b9ddc39c07acffc8c195ae9834af0420710e420f8ca40548ad78a738 |
| `install4j` TripleA 1.9 `.sh` | 921 | 23068559 | 6b9cbb19f871b70a2a97c4163a7be83b317a1fe6c9371d489a0a5e5fd902d662 |
| `wise` py152.exe | 1199 | 11941886 | 2ef0673c4a8e84ce23a0dba87aca51ae18e31da7c784773758f2e44786004218 |
| `wise` Python-2.0.1.exe | 1860 | 18840459 | 17bb82948e0842f9e1fd6142d3f8f1f10029436c50cb10674821ee70f9f17acc |
| `wise` Python-2.1.3.exe | 2025 | 20625407 | d81e876c25435fe612f40320e2133440c99df299707d9438b6fb13b79c0598af |
| `wise` Python-2.2.3.exe | 2286 | 23745931 | 685b413cf0762abd7f43cea05f3eacde0db7d28b8cc04599f3f222345d6968a5 |
| `wise` Python-2.3.5.exe | 1508 | 23105396 | 187c89ce40cf5ae848793ff309ef80f228a4fd236c523fba909ae2791c5573f5 |
| `setup-factory` Open_mSupply_Desktop_v3.5.0.exe | 178 | 284965235 | 1587782ffcac502f8aad860f58793cb20b9786f9872705f0372b199405cd37c6 |
| `createinstall` ci-setup.exe | 674 | 10518324 | 5950c54a02db55d773c99851912a81b83126407fc2048249428bdb1266ebdac6 |
| `createinstall` cil-setup.exe | 674 | 10517786 | 50a2b3b7a2d14b9fa1db531004c0600a3e5f8a9db231025c18a19a328f8ff13b |
| `createinstall` cif-setup.exe | 678 | 10608761 | 0ef37484dc437484c75abfdd1c863a415cae041566097c99f24761d6e269add6 |
| `install4j` Cytoscape_3_10_5_unix.sh (Linux) | 691 | 262846202 | f78e27941ee64f0f2d0cb874d33d7c384ab062e3c225302965c3a2612159d8b3 |
| `install4j` Cytoscape_3_10_5_windows_64bit.exe (Linux) | 739 | 257194321 | 9a3f00f561ef5da89d89dd9f9fefb5020817c8ff6e21b26d6878d7b2e2c13e6d |
