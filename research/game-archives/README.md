# Game archives: prototypes and fixtures

Evidence for [#112](https://github.com/stokaro/arcforge/issues/112). The
findings are in [docs/research/game-archives.md](../../docs/research/game-archives.md).
This is not part of the ArcForge workspace and nothing here ships.

## Run

Use the repository's toolchain. A private target directory keeps the shared
one clean.

```sh
export CARGO_TARGET_DIR=/path/to/a/private/target
cargo test --locked                                    # fixtures and hostile cases
cargo run --release -- hash fixtures/v2_dir.vpk        # SHA-256 of every entry
cargo run --release -- extract fixtures/v3.rpa 3 out   # one entry to a new file
cargo run --manifest-path candidates/Cargo.toml -- fixtures   # published crates
python3 -I make_fixtures.py check fixtures             # are the fixtures current?
```

`make_fixtures.py check` needs the same zlib and liblzma output as the machine
that wrote the fixtures (Python 3 on macOS and Debian 13 gave the same bytes).

`candidates` is a project of its own, without a lock file. Some of those crates
depend on packages with open advisories (`bzip2` 0.3.3, `rsa` 0.9.10).

## Files

| Path | Content |
| --- | --- |
| `src/` | The readers: `tables` (VP, PAK, WAD, BSP, Zanzarah, SGA 2, Godot), `vpk`, `mpq`, `rpa`, `crypt` (Egosoft, Homeworld, RGSS), `unity` |
| `tests/evidence.rs` | Every fixture against its input, then malformed, missing, linked, cancelled and altered cases |
| `candidates/` | Published crates over the same fixtures |
| `make_fixtures.py` | Writes `fixtures/*` with the standard library only |
| `make_mpq.c`, `read_mpq.c` | Write and read MPQ files with StormLib |
| `make_more_mpq.c`, `wrap_mpq.py`, `list_mpq.c` | The same for the MPQ files that only the tests of the core have |
| `make_unity.py`, `list_unity.py` | Write and list more Unity bundles with UnityPy, for the same tests |
| `pack.gd` | Writes a PCK with Godot's own `PCKPacker` |
| `make_rpa.py` | Writes an RPA-3.0 with Ren'Py's own archiver |
| `independent.py` | Reads the generated files with other programs |

## Fixtures

All input files are synthetic: a text, a TGA image, a WAV tone and 5,000 bytes
of mixed data. No game content is here. The fixtures are under this project's
MIT license; 299,906 bytes in all.

`fixtures/*` comes from `make_fixtures.py`. `fixtures/tool/*` was written by:

| Fixture | Program |
| --- | --- |
| `v*.mpq` | `make_mpq.c` with StormLib 9.22 (Debian `libstorm-dev` 9.22-1, MIT) |
| `godot3.6.pck` | Debian `godot3-server` 3.6+ds-2 with `pack.gd` |
| `godot4.*.pck` | Official Linux builds of Godot 4.0, 4.4.1, 4.6 and 4.8 (MIT) with `pack.gd`. Godot 4.0 fills its padding with random bytes, so a new run differs there |
| `godot4.6-encrypted.pck` | Same, with `KEY=000102…1e1f` (the 32 bytes 0 to 31) |
| `official.rpa` | Debian `renpy` 8.3.4+dfsg-2+deb13u1 with `make_rpa.py` |
| `rpatool.rpa` | rpatool `74f26d5d` (WTFPL), `python3 rpatool -c rpatool.rpa art/pixels.tga …` |

## Independent readers

They ran in a `debian:trixie` container as black boxes. `independent.py` expects
them at the paths it names.

| Reader | Version | License | Read |
| --- | --- | --- | --- |
| StormLib | Debian 9.22-1 | MIT | MPQ |
| HLLib | `a1e37afa` (RavuAlHemio/hllib) | LGPL-2.1-or-later for the library; the repository also has `GPL.txt` | PAK, WAD, VPK, VBSP |
| vp | `8712319` (daftmugi/vp) | MIT | VP |
| vgio | 1.3.0 | MIT | PAK, WAD2, BSP 29 |
| vpk (Python) | 1.4.0 | MIT | VPK |
| srctools | 2.7.0 | MIT (package metadata) | VPK, VBSP |
| UnityPy | 1.25.4 | MIT | UnityFS, UnityRaw, UnityWeb. For Zstandard with zstandard 0.26.0, BSD-3-Clause |
| Ren'Py | 8.3.4 | MIT | RPA |
| unrpa | 2.3.0 | GPL-3.0 | RPA |
| x4cat | `62148b0` | MIT | X4 catalogs |
| x3kc | `1fdadcc` (DIMOSUS/x3kc) | MIT | X2/X3 catalogs, and `.pck` files. `catx.py` and `unpck.py` |
| relic-tool-sga-v2 | 2.1.0 | GPL-3.0 | SGA 2 |
| python-naabal | `1ff7b7f` (aheadley/python-naabal) | MIT | Homeworld BIG, stored and packed. Unchanged, with Python 2.7 |
| zanzapack | `c1862c4` (kabbi/zanzarah-tools) | MIT | Zanzarah |

## Real samples, not committed

| Sample | SHA-256 |
| --- | --- |
| LibreQuake 0.09-beta `lite.zip` ([releases](https://github.com/lavenderdotpet/LibreQuake/releases), BSD-style license in its `COPYING`) | `428e736b2f01d953e09a08c60bee975bdc4a0ac2219e97fa095c8af41754da83` |
| `devilutionx.mpq` release 5 ([assets](https://github.com/diasurgical/devilutionx-assets/releases), free fonts and images, licenses in the repository) | `190701ca282fef8fa8b3f165322760813d6b199462bb4e2587a20068c08accd3` |
| `1.0.0.16117/1.SC2Replay` ([sc2reader](https://github.com/ggtracker/sc2reader) `382b1935`, MIT test data) | `da41516d285acb2ddb9d07b039e64499c50ffdb5312babd35fb17de802b8b4c4` |
| `3.16/AbyssalReef.SC2Replay` (same) | `9eacb378e6d976429f58120be845aa64e671fe51c4ad81be4d1180caaba66558` |

Unity's own test files, from [UnityDataTools](https://github.com/Unity-Technologies/UnityDataTools)
`1eb37f9a`, folder `TestCommon/Data`, Unity Companion License:

| File | SHA-256 |
| --- | --- |
| `AssetBundles/2019.4.0f1/assetbundle` | `5be1e2e5876cce95b2b5169e106a29783efc402ec1fd1f66cb61f8c5bc0cb3a7` |
| `AssetBundles/2019.4.0f1/scenes` | `d04fd0e4fd55011f614838d1bd4b087ed774c10c0c5640d1d2f9355224a723bb` |
| `AssetBundles/2021.3.0f1/assetbundle` | `5c5aa780572505bd798474654b9649c7d6dcfe0fba86ede3d324c43830940290` |
| `AssetBundles/2021.3.0f1/scenes` | `59aa60b152d5a472f1be771b3f4fe12cc0a05b0782db71198a0ff5b7e05ca025` |
| `AssetBundles/2023.1.0a16/assetbundle` | `3a2a05e39495f19cc034d1717c0964979be84012b22248dbd4f3106524e5cc9a` |
| `AssetBundles/2023.1.0a16/scenes` | `2c2d3da65e6495c811bed29abb0a8c856ae99c3df3bc9070c0480d6fefa2637d` |
| `AssetBundleTypeTreeVariations/v26/managedreferences.bundle` | `9e94184ce94d58630f7e9ffa95382473705957e7641a6db0b950af99a1ae615f` |
| `PlayerDataCompressed/data.unity3d` | `791c810c6de37fa89a77261c959c856f68d096d3ff631dae458139d7c6378815` |
| `LegacyFormats/AssetBundles/alienprefab` | `b55952144c8923ac3de5b684e062a93c58657da6e9a402b2bf79a89b8a8371cc` |
| `LegacyFormats/AssetBundles/v22.scene.bundle` | `8f64aac03a53c6213f69ee95c8649d0616f236486f3fd841a7c0f5e41205e5c4` |
| `LeadingEdgeBuilds/AssetBundlesLz4/scenes` | `633f0c9712e177203011aa0bb4f657abb2a4c2f577fb087d104b28e0c8e94c0e` |
| `LeadingEdgeBuilds/AssetBundles/scenes` | `386049e6e550df15efbd17fc7ea16c68cb4caa1cd4967fc764faeb11428cbac3` |
| `WebBundles/HelloWorld.data` | `2b2abb879ab0983f2469f45a5b0827bfa8f354c9b08738795065aa7f601d3201` |
| `contentdirectory-zstd/content0.archive`, with a block of Zstandard | `08ad8f69e38fcc721cb4e03822f65bb77e6ab2173e189fa066d30acb3f80a802` |

[ValvePak](https://github.com/ValveResourceFormat/ValvePak) `c3add494`, folder
`ValvePak/ValvePak.Test/Files`. The repository is MIT, but some files hold
Valve's own maps:

| File | SHA-256 |
| --- | --- |
| `test_dir.vpk` | `e9fe9f8279ff4dd602e93ae3ce4a3d9766e9198299b69672d50171b9742d0153` |
| `test_000.vpk` | `b6b38a43229c47efb00befe258ed54344382c3e1a517a92d78e55706f4b2d321` |
| `test_single.vpk` | `cc31b03f450f410ccf484ead66b7bdab2b687c208bfadfbcfdc89aa76bbd8ef3` |
| `preload.vpk` | `99aead5cced3a63da97babd85475b4c225aa35324879ac4298ca0e35a3c50953` |
| `broken_dir.vpk` | `91315824b5d070c1ae696c767dafe0906ccb48374abfd4d577cbe9b6db45e3a0` |
| `fall_2025_rewardfx.vpk` | `3577617304ea2fcc77ac40d039ccd623e0950643f7b79713f1e76e5a3b22336d` |
| `cs2_new_signature_actually_signed.vpk` | `8279de4e7c0a1d8b52d98b33efebac409ad13eb0b6ab8320b09e7d85b3a9d6b4` |
| `monster_hunter_dashboard_balek3_chunk_hash.vpk` | `7b061873dfbcb08ac04aca4b9dfe8b7f626d9feb14cca20b8a9815e3251235ad` |
| `test_without_suffix.vpk` | `e9fe9f8279ff4dd602e93ae3ce4a3d9766e9198299b69672d50171b9742d0153` |

Maps. The first is in [Valve's Source SDK 2013](https://github.com/ValveSoftware/source-sdk-2013)
`20709ee1` (Source 1 SDK License), folder `game/mod_hl2mp/maps`. The others are
the test files of [bsp_tool](https://github.com/snake-biscuits/bsp_tool)
`5584955b` (GPL-3.0), folder `tests/maps`, of
[srctools](https://github.com/TeamSpen210/srctools) `2f15a30c`, folder
`tests/test_vec`, and of the
[website of Momentum Mod](https://github.com/momentum-mod/website) `97e53753`
(MIT), folders `apps/backend-e2e/files` and `scripts/assets`:

| File | SHA-256 |
| --- | --- |
| `dm_lockdown.bsp` | `93e4c7367b99cf35bae30467acc10c31c8bea48ac5199e80f5e73cc490da3523` |
| `Quake/mp_lobby.bsp` | `16e938af766f14ee72125fd0d123007c7f3a8dba6a19a4b5a6b0b446c0e63ae5` |
| `Momentum Mod/mp_lobby.bsp` | `f1bd0400070350f7e597643c3cd6f30996d375834dccc529aa3c3555c1c70a61` |
| `Team Fortress 2/mp_lobby.bsp` | `5baa19716fc06c66a814afe9d87d3fd8ec684d6b457c43afbeb3d74d223995a1` |
| `Team Fortress 2/test2.bsp` | `2922035b7d7a9bbea62d1a45545186a68b06c6092d0e1e8bf9bbe83d328b1187` |
| `Team Fortress 2/test_displacement_decompile.bsp` | `2032b092479f83ce1705fd5cfb90a63d19df368859e3583331d3032d53eb16d2` |
| `Team Fortress 2/test_physcollide.bsp` | `a40d51e77bb8adb09ba337f5685d1f64f18d8a1e77dc717b0e131ecda1b3b539` |
| `rot_main.bsp` | `4f76e99a3163173c542fba17c29f104d296e2506b543be5d002ed5315c4a9d59` |
| `map.bsp` | `79928562dda5f4a01621260ef283ff9d903dd84d5690975dd5c73fc31822f70c` |
| `map_nozip.bsp` | `1099fb69a94821b6ac3e081214b2ef473ccd8d75bdbc55fc057fec73d16536cd` |
| `surf_fruits.bsp` | `40feda69a2e333d71516b30c413c78002ef1d8517fd6ddea49cae196257e1968` |

Packages of FreeSpace Open mods from [Nebula](https://fsnebula.org): the
MediaVPs 5.0.3 (`mv_animglows`, `mv_effects_3`, `mv_root`) and 3.6.10
(`MV_Core.7z`), and FreeSpace Port 3.7.3 (`UTF-8.7z`). `vp` 8712319 read
`3610_Patch`, `MV_Core`, `MV_Root` and `a-utf-8`:

| File | SHA-256 |
| --- | --- |
| `MV_AnimGlows.vp` | `e91bfc0418725dfa816981f5be20def1b6487080dd022ed30e30eba1491850c0` |
| `MV_Effects_3.vp` | `7f11adf1b5d168bcf94d9962818d76ae41019cf673cc2a27ac1c3d37d8160f02` |
| `MV_Root.vp` | `bb3295c8d5114ea4b7a2d6b1c1d8e6f5f91dd422b0bd9e0af7c9d4cf1c779526` |
| `MV_Core.vp` | `3c274f72275034740672624f59046b48ebfbbf7adb450909d44cb062e544fe28` |
| `3610_Patch.vp` | `67ce918d5575e80affb6e602e0d21659859759178e9388aa95e840c68e1c3993` |
| `a-utf-8.vp` | `88b267838a1d47eee9eedc5068b33a13880b893098c859b18d695387d81a683a` |

SGA archives, the test files of [relic-tool-sga-v2](https://github.com/MAK-Relic-Tool/SGA-V2)
`4e581253` (GPL-3.0), folder `tests/data/dataset`:

| File | SHA-256 |
| --- | --- |
| `sample-10-26-2023/manual.sga` | `a3cea72fdbc3c7ea77c65686145afb5d2ddacecf7c8629285183997620269210` |
| `sample-10-26-2023/modpackager.sga` | `ab2618eb9551ff5ad353a99d99a4c3021bdbe38459999c5db0415b2cfe6e53a6` |
| `sample-10-28-2023/manual.sga` | `e51f66208e7440369bef37c5163f278ec942cd82baa9d35812991109d0b5fed1` |
| `sample-10-28-2023/modpackager.sga` | `8fad7f8eb8b3178a8fabde52969630f7b1fb82281fe23430f39f924a7578f9dd` |

Zanzarah PAK, the test files of [zzio](https://github.com/Helco/zzio) `16a1aa90`
(MIT), folder `zzio.tests/resources`:

| File | SHA-256 |
| --- | --- |
| `archive_sample.pak` | `f02a4f03845e630bad91acfe57a3bdd6057445871663b26363fab7f79242468a` |
| `archive_sample2.pak` | `4b246a47921aa2451c0a2925cf46bafcb27bd618d4085f4c67dd78c7af82cad2` |

Catalogs of mods for X3 (the first three) and X4, from GitHub. The data file of
the last one is shorter than its catalog says:

| Repository | Revision | License | File | SHA-256 |
| --- | --- | --- | --- | --- |
| Rumialumia/Piratetech-eXtended | `118f129a` | MIT | `Piratetech-eXtended.cat` | `8fc25fbe50b74ec4a3bdef34ca4c1b23e9f43e28e2d1efa5081e51f490e9c767` |
| Rumialumia/Piratetech-eXtended | `118f129a` | MIT | `Piratetech-eXtended.dat` | `513fe590302f9a0f109dbf381255373eaf2ec5660834b9a0e651aa310dc67690` |
| NodusCursorius/Redanni_Refugee | `fc2539c7` | none named | `addon/10.cat` | `db5d49de22e4a80d5f8993b3f625cdb2706c9678a5658e8c44044b940d6a601e` |
| NodusCursorius/Redanni_Refugee | `fc2539c7` | none named | `addon/10.dat` | `5cfcd69eddc8ad1925fe749ead3276853b6367d565bc9c75e1530a36cda865db` |
| ArgonautOne22/x3-swlu-gic | `bad5e11a` | GPL-2.0 | `addon/17.cat` | `19894e77409f96af68d22a794cafbb3a97683065a75af532f8705f07d5052a21` |
| ArgonautOne22/x3-swlu-gic | `bad5e11a` | GPL-2.0 | `addon/17.dat` | `631ad27f8385e978ec9d23c3b30c0f237eaf24ffd230a61a731596bed8b56d32` |
| genen/AtlasShipLog | `0d5d19c0` | none named | `attachments/ext_01.cat` | `cafb9edf431b94d2adb1f8799e72ae7689daf321b264fc812d2cc71b3ae21b10` |
| genen/AtlasShipLog | `0d5d19c0` | none named | `attachments/ext_01.dat` | `3699b0cc8fab995d643d12d37734da5fd8c2c2198553957441068781cf324d69` |
| kuertee/x4-mod-ui-extensions | `adae8277` | none named | `subst_01.cat` | `ab78201a7641abad1fd8942f27b9f2e3d1bb9445971417eb16dcc8a9714c370a` |
| kuertee/x4-mod-ui-extensions | `adae8277` | none named | `subst_01.dat` | `8fb5a8473e3d5fd0da88c3e9462fb0c49b83a42e3332e684e6cc8d7b689fd734` |
| temetvince/x4-mod-fly-you-fools | `ef196276` | Unlicense | `tv.flyyoufools/ext_01.cat` | `9c34f4c7480d45d2de9422643920ba7fb4aed65665aecdaa439e05731fe2c76a` |
| temetvince/x4-mod-fly-you-fools | `ef196276` | Unlicense | `tv.flyyoufools/ext_01.dat` | `e224c3ceb661ad04bfb1ef4074d9356289a8e12dd8807f7ebfd8e688aa28b801` |
| Meldrey/x4_pp_mams | `1384d83a` | Unlicense | `pp_mams_packed/ext_01.cat` | `c053cdde315a36191e6d04dc8ba5d48fcf38b395ead12b024fdd104fc00b164b` |
| Meldrey/x4_pp_mams | `1384d83a` | Unlicense | `pp_mams_packed/ext_01.dat` | `3cc5a69434c64bbaa6a64b6ffcb065f769f3d154f3e392b2d0bd64019d25c2e5` |
| UniTrader/ut_console | `4324f363` | none named | `subst_01.cat` | `7d49a7feaa21aa26d9c0e90a3d93643942687c65fc4c4ee01d6998b0713038fb` |
| UniTrader/ut_console | `4324f363` | none named | `subst_01.dat` | `c57c457f50eb11467865752da147e9671f6bd8ed6880285fbde71c50a5b53de8` |
| ArgonautOne22/x3-swlu-gic | `bad5e11a` | GPL-2.0 | `addon/types/TWareT.pck` | `2f6d5bf879839d0d1f2a14034b8219b48b9d56765ed2e59720199ebdc5236516` |
| ArgonautOne22/x3-swlu-gic | `bad5e11a` | GPL-2.0 | `addon/scripts/plugin.turbo.switch.pck` | `7959093e9dc3c6cf2e933c6ab6f2805d7e82896c40bba0669c9a4906948dad89` |
