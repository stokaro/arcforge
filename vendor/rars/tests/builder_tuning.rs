#![cfg(feature = "write")]

use rars::{ArchiveReader, ArchiveVersion, Builder, CompressionTuning};

fn sample() -> Vec<u8> {
    let mut x = 0x1234_5678u32;
    let words: [&[u8]; 6] = [
        b"alpha ", b"beta ", b"gamma ", b"delta ", b"rar ", b"tuning ",
    ];
    let mut data = Vec::new();
    while data.len() < 256 * 1024 {
        x = x.wrapping_mul(1_103_515_245).wrapping_add(12_345);
        data.extend_from_slice(words[(x >> 16) as usize % words.len()]);
    }
    data
}

fn write(format: ArchiveVersion, level: u8, tuning: CompressionTuning) -> Vec<u8> {
    let mut builder = Builder::new(format)
        .compression_level(Some(level))
        .compression_tuning(tuning);
    builder
        .add_bytes(b"sample.txt".to_vec(), sample(), None, None)
        .unwrap();
    builder.to_bytes().unwrap()
}

#[test]
fn archives_read_back_at_every_level_in_both_tunings() {
    for tuning in [CompressionTuning::RarLike, CompressionTuning::Rars] {
        for format in [ArchiveVersion::Rar50, ArchiveVersion::Rar70] {
            for level in 0..=5 {
                let bytes = write(format, level, tuning);
                let archive = ArchiveReader::read_owned(bytes).unwrap();
                let data = archive.read_member(b"sample.txt", None).unwrap().unwrap();
                assert_eq!(data, sample(), "{tuning:?} {format:?} level {level}");
            }
        }
    }
}

#[test]
fn the_tunings_differ_only_above_level_two() {
    for level in 0..=2 {
        assert_eq!(
            write(ArchiveVersion::Rar50, level, CompressionTuning::RarLike),
            write(ArchiveVersion::Rar50, level, CompressionTuning::Rars),
            "level {level}"
        );
    }
    for level in 3..=5 {
        assert_ne!(
            write(ArchiveVersion::Rar50, level, CompressionTuning::RarLike),
            write(ArchiveVersion::Rar50, level, CompressionTuning::Rars),
            "level {level}"
        );
    }
    assert_eq!(
        write(ArchiveVersion::Rar50, 3, CompressionTuning::default()),
        write(ArchiveVersion::Rar50, 3, CompressionTuning::RarLike)
    );
}

#[test]
fn older_formats_ignore_the_tuning() {
    for level in [1, 3, 5] {
        assert_eq!(
            write(ArchiveVersion::Rar29, level, CompressionTuning::RarLike),
            write(ArchiveVersion::Rar29, level, CompressionTuning::Rars),
            "level {level}"
        );
    }
}

/// The members of the ladder check below: text, x86-like code that the
/// filter search gives an E8 filter, noise that is stored, and small files.
fn ladder_members() -> Vec<(&'static [u8], Vec<u8>)> {
    let mut state = 0x9e37_79b9_7f4a_7c15u64;
    let mut next = move || {
        state ^= state << 13;
        state ^= state >> 7;
        state ^= state << 17;
        state
    };
    let words: [&[u8]; 12] = [
        b"archive ",
        b"member ",
        b"window ",
        b"ladder ",
        b"level ",
        b"match ",
        b"literal ",
        b"distance ",
        b"filter ",
        b"solid ",
        b"stream ",
        b"header\n",
    ];
    let mut text = Vec::new();
    while text.len() < 384 * 1024 {
        text.extend_from_slice(words[(next() % words.len() as u64) as usize]);
    }
    // Calls and jumps among plain instructions, so x86 targets repeat once
    // the filter makes them absolute.
    let mut code = Vec::new();
    while code.len() < 192 * 1024 {
        match next() % 4 {
            0 => {
                code.push(0xe8);
                let target = (next() % 64) as i32 * 64 - code.len() as i32;
                code.extend_from_slice(&target.to_le_bytes());
            }
            1 => code.extend_from_slice(&[0x48, 0x89, 0xc7, 0x48, 0x83, 0xc4, 0x08]),
            2 => code.extend_from_slice(&[0x55, 0x48, 0x89, 0xe5]),
            _ => code.extend_from_slice(&[0x5d, 0xc3, 0x90, 0x90]),
        }
    }
    let noise: Vec<u8> = (0..64 * 1024).map(|_| next() as u8).collect();
    let mut members: Vec<(&'static [u8], Vec<u8>)> = vec![
        (b"text/words.txt", text),
        (b"bin/code.bin", code),
        (b"bin/noise.bin", noise),
    ];
    let small: [&'static [u8]; 4] = [
        b"small/a.txt",
        b"small/b.txt",
        b"small/c.txt",
        b"small/d.txt",
    ];
    for (index, name) in small.into_iter().enumerate() {
        let line = format!("small file {index}: the same short line again\n");
        members.push((name, line.repeat(40 + index * 13).into_bytes()));
    }
    members
}

fn ladder_archive(
    format: ArchiveVersion,
    level: u8,
    solid: bool,
    tuning: CompressionTuning,
) -> Vec<u8> {
    let mut builder = Builder::new(format)
        .compression_level(Some(level))
        .compression_tuning(tuning)
        .solid(solid);
    for (name, data) in ladder_members() {
        builder.add_bytes(name.to_vec(), data, None, None).unwrap();
    }
    builder.to_bytes().unwrap()
}

/// Each archive's format, level, solid mode, size and BLAKE2s.
type Expected = &'static [(ArchiveVersion, u8, bool, usize, &'static str)];

/// Write [`ladder_members`] in `tuning` as each row says and compare the
/// archives with the row's size and BLAKE2s; on a difference, list them all.
fn check_ladder(tuning: CompressionTuning, expected: Expected) {
    let found: Vec<_> = expected
        .iter()
        .map(|&(format, level, solid, ..)| {
            let bytes = ladder_archive(format, level, solid, tuning);
            let hash = blake2s_simd::blake2s(&bytes).to_hex().to_string();
            (format, level, solid, bytes.len(), hash)
        })
        .collect();
    let matches = found
        .iter()
        .zip(expected)
        .all(|(found, expected)| found.3 == expected.3 && found.4 == expected.4);
    let report: Vec<String> = found
        .iter()
        .map(|(format, level, solid, len, hash)| {
            format!("(ArchiveVersion::{format:?}, {level}, {solid}, {len}, \"{hash}\"),")
        })
        .collect();
    assert!(matches, "{tuning:?} wrote:\n{}", report.join("\n"));
}

/// `rars`'s own ladder, which upstream dropped for its rar-like levels, is
/// kept as `CompressionTuning::Rars`. These are the sizes and BLAKE2s of the
/// archives ArcForge's copy wrote with it before it moved to upstream
/// `52490c6c` (the copy at ArcForge commit `b05f4eb`), so the ladder still
/// writes exactly what it wrote then.
#[test]
fn the_rars_ladder_writes_what_it_wrote_before_the_move_to_upstream() {
    let expected: Expected = &[
        (
            ArchiveVersion::Rar50,
            3,
            false,
            133195,
            "570deb2f1d5abc02f4dea20839502aac9b22ff0e016048934b2024cf504c7727",
        ),
        (
            ArchiveVersion::Rar50,
            4,
            false,
            132549,
            "34880a6f6b1536c03548d379d0699953a990e99ffd1a63fec20f0182246f6abd",
        ),
        (
            ArchiveVersion::Rar50,
            5,
            false,
            132437,
            "78ead37479ffdda7e96b8fad891334876917cbf85711104a350c5ae524b6e718",
        ),
        (
            ArchiveVersion::Rar50,
            3,
            true,
            133122,
            "58a276046e093dc520f7cf0cfc8bc504af4c04714b4e602b5838ea7c1f8e5060",
        ),
        (
            ArchiveVersion::Rar50,
            4,
            true,
            132476,
            "94f55371c59cef026deb774be8b6695a39f4ebd92567f18b618f32df597aa447",
        ),
        (
            ArchiveVersion::Rar50,
            5,
            true,
            132364,
            "ab3e6e704fb3ef6a98b61ba67eedfe493f9a3e33454ec090e8529ffa5590d3fa",
        ),
        (
            ArchiveVersion::Rar70,
            3,
            false,
            133195,
            "570deb2f1d5abc02f4dea20839502aac9b22ff0e016048934b2024cf504c7727",
        ),
        (
            ArchiveVersion::Rar70,
            5,
            true,
            132364,
            "ab3e6e704fb3ef6a98b61ba67eedfe493f9a3e33454ec090e8529ffa5590d3fa",
        ),
    ];
    check_ladder(CompressionTuning::Rars, expected);
}

/// The rar-like levels 3 to 5 search with the settings ArcForge measured
/// against RAR 7.23 (#403), on upstream's ladder. These are the sizes and
/// BLAKE2s of the archives the copy at ArcForge commit `b05f4eb` wrote with
/// them, before it moved to upstream `52490c6c`.
#[test]
fn the_rar_like_levels_write_what_they_wrote_before_the_move_to_upstream() {
    let expected: Expected = &[
        (
            ArchiveVersion::Rar50,
            3,
            false,
            149361,
            "e46e6eae6b386e43d418acea179b3fbbaf510407db413ea0277fa743e6a57c02",
        ),
        (
            ArchiveVersion::Rar50,
            4,
            false,
            142506,
            "8e302ff1d9ae7fd8e1830d3d482e9b98ffc0efdfd580148dae3dbecf64ab969a",
        ),
        (
            ArchiveVersion::Rar50,
            5,
            false,
            140003,
            "dc38c8ebd8c3c3acd759f31cc27e1c986b601a82e047629c27986788f8a97d80",
        ),
        (
            ArchiveVersion::Rar50,
            3,
            true,
            149288,
            "a8db8a8896d78a11f1a6e51d36183b0017fa00b24c2252b610025dc85f81d513",
        ),
        (
            ArchiveVersion::Rar50,
            4,
            true,
            142433,
            "ced23036985a44395355e877de46efd5aa65500ad6c52a63423c14fa9db6f7f1",
        ),
        (
            ArchiveVersion::Rar50,
            5,
            true,
            139930,
            "f37416b0b4b1bcbb77b35008ceb4b6a13a99800a61266316cb1c4ff868ac3e11",
        ),
    ];
    check_ladder(CompressionTuning::RarLike, expected);
}
