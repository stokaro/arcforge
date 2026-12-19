//! Expected digests come from the generators' own input or from another
//! reader (unar 1.10.8, lhasa 0.4.0), never from the reader under test.

use std::{
    fs::{self, File},
    panic::{AssertUnwindSafe, catch_unwind},
    path::{Path, PathBuf},
    sync::atomic::Ordering,
};

use crate::{
    envelope::{self, apple_double, crc16},
    readers::{self, list},
    sink::Control,
};

/// Both forks that `mac_envelopes.py` writes.
const DATA: &str = "406\te1c85d3ae12e3ce1f942c851613c12eb245e7e9fe534b8b284ed794363059ee9";
const FORK: &str = "347\t827ba7d6f59a9dc96032aa0da57553341d9d0789626497a4e5072bcf95984be1";
/// The files that `make_archives.sh` writes.
const TEXT: &str = "5631\t05cd6342d22c3a57bcc2977728065fbba2baf0478c138e885210c408eaca22d3";
const NOISE: &str = "2056\t42853129740793ed5bd2a5476607bd649e99e3d409a253604d65adf9df7c0f65";
const EMPTY: &str = "0\te3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855";
const PAGE: &str = "89873\t5781881e337fbd894e14a230815f1a3debcf42e8968347b79d3ffaf428d1f517";
const LIMIT: u64 = 1 << 20;

fn fixture(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("fixtures")
        .join(name)
}

fn bytes(name: &str) -> Vec<u8> {
    fs::read(fixture(name)).unwrap()
}

fn lines(reader: &str, name: &str) -> Vec<String> {
    list(reader, &fixture(name), None, &Control::new(LIMIT)).unwrap()
}

fn refusal(reader: &str, name: &str) -> String {
    let result = list(reader, &fixture(name), None, &Control::new(LIMIT));
    result.unwrap_err().to_string()
}

fn has(lines: &[String], name: &str, part: &str, content: &str) {
    let start = format!("{name}\t{part}\t{content}");
    assert!(
        lines.iter().any(|line| line.starts_with(&start)),
        "{start} in {lines:#?}"
    );
}

fn envelope_error(bytes: &[u8]) -> String {
    envelope::read(bytes, &Control::new(LIMIT))
        .unwrap_err()
        .to_string()
}

#[test]
fn every_envelope_gives_both_forks_and_the_finder_information() {
    for (file, envelope, name) in [
        ("mac/macbinary1.bin", "MacBinary I", "Resume 1.txt"),
        ("mac/macbinary2.bin", "MacBinary II", "Resume 1.txt"),
        ("mac/macbinary3.bin", "MacBinary III", "Resume 1.txt"),
        (
            "mac/macbinary3-macroman.bin",
            "MacBinary III",
            "R\u{e9}sum\u{e9} 1.txt",
        ),
        ("mac/binhex.hqx", "BinHex 4.0", "R\u{e9}sum\u{e9} 1.txt"),
        (
            "mac/binhex-no-rle.hqx",
            "BinHex 4.0",
            "R\u{e9}sum\u{e9} 1.txt",
        ),
        (
            "mac/applesingle.as",
            "AppleSingle",
            "R\u{e9}sum\u{e9} 1.txt",
        ),
    ] {
        let found = envelope::read(&bytes(file), &Control::new(LIMIT))
            .unwrap()
            .unwrap();
        let shown = found.name.as_deref().unwrap();
        assert_eq!(shown, name, "{file}");
        assert_eq!(found.envelope, envelope);
        assert_eq!(&found.finder_info[..10], b"TEXTttxt\x24\x00", "{file}");
        let lines = lines("envelope", file);
        has(&lines, shown, "data", DATA);
        has(&lines, shown, "rsrc", FORK);
    }
    let lines = lines("envelope", "mac/appledouble.ad");
    has(&lines, "-", "rsrc", FORK);
    assert!(!lines.iter().any(|line| line.contains("\tdata\t")));
}

#[test]
fn the_sidecar_keeps_what_the_envelope_held() {
    let control = Control::new(LIMIT);
    let found = envelope::read(&bytes("mac/applesingle.as"), &control)
        .unwrap()
        .unwrap();
    let sidecar = apple_double(&found).unwrap();
    let again = envelope::read(&sidecar, &control).unwrap().unwrap();
    assert_eq!(again.envelope, "AppleDouble");
    assert_eq!(again.resource, found.resource);
    assert_eq!(again.finder_info, found.finder_info);
    assert!(again.data.is_none());
    assert!(apple_double(&envelope::MacFile::default()).is_none());
}

#[test]
fn damaged_envelopes_are_refused() {
    let hqx = bytes("mac/binhex.hqx");
    let mut changed = hqx.clone();
    let middle = hqx.len() / 2;
    changed[middle] = if hqx[middle] == b'!' { b'"' } else { b'!' };
    assert!(envelope_error(&changed).contains("CRC"));
    assert!(envelope_error(&hqx[..middle]).contains("colon"));

    // A resource fork of 2 GB - 1 in a file of 1 KB, with a matching header CRC.
    let mut long = bytes("mac/macbinary3.bin");
    long[87..91].copy_from_slice(&0x7FFF_FFFF_u32.to_be_bytes());
    let crc = crc16(&long[..124]).to_be_bytes();
    long[124..126].copy_from_slice(&crc);
    assert!(envelope_error(&long).contains("after the file"));

    let mut overlap = bytes("mac/applesingle.as");
    let count = usize::from(overlap[25]);
    let resource = (0..count)
        .map(|index| 26 + 12 * index)
        .find(|at| overlap[at + 3] == 2)
        .unwrap();
    overlap[resource + 4..resource + 8].copy_from_slice(&40_u32.to_be_bytes());
    assert!(envelope_error(&overlap).contains("overlap"));
}

#[test]
fn a_stored_name_cannot_leave_the_folder() {
    let mut header = bytes("mac/macbinary3.bin");
    let mut rename = |name: &[u8]| {
        header[1] = name.len() as u8;
        header[2..65].fill(0);
        header[2..2 + name.len()].copy_from_slice(name);
        let crc = crc16(&header[..124]).to_be_bytes();
        header[124..126].copy_from_slice(&crc);
        header.clone()
    };
    for name in [&b".."[..], b".", b"a\0b"] {
        assert!(envelope_error(&rename(name)).contains("name"));
    }
    let slashes = envelope::read(&rename(b"../../a/b"), &Control::new(LIMIT))
        .unwrap()
        .unwrap();
    assert_eq!(slashes.name.as_deref(), Some("..:..:a:b"));
    // delharc drops the parent steps from a member's path by itself.
    for line in lines("delharc", "lha/dotdot.lzh") {
        assert!(!line.contains(".."), "{line}");
    }
}

#[test]
fn stuffit_forks_match_unar() {
    for file in ["stuffit/classic.sit", "stuffit/stuffit5.sit"] {
        let lines = lines("unretro", file);
        for (name, part, content) in [
            (
                "Test Image",
                "rsrc",
                "9134\t4b8175653903645616d9e07627957ae0dba4c7ac3b3e9aa6afc8e07144dcfbb0",
            ),
            (
                "Test Text",
                "data",
                "11\t9734aef6d3788ba985e78f7b3785dc4817e770be92a4e5e57e64a92cc9c2fc25",
            ),
            (
                "Test Text",
                "rsrc",
                "332\t5f0c7e77ac2430be40532730665ea27f0cf1088ac049e0c06851d62085b87315",
            ),
            (
                "testfile.PICT",
                "data",
                "2694\t318d71cd4d027c6bec6917af3ddc3b7df0ec8b07031045a9cdd9052b94c7782e",
            ),
            (
                "testfile.PICT",
                "rsrc",
                "44549\t011604ad448ef4451081d04bd395c2a974cab637877fb64b45e62ebe39bc452e",
            ),
            (
                "testfile.jpg",
                "data",
                "220\te514232511df1a4f4221a75c27523518c3c62a2fe6470fa56e430364428eecd1",
            ),
            (
                "testfile.png",
                "data",
                "87\tfdda20984cc1591419ec4583e24e72e4dba39d0b96608253f853a2dfb238ad1a",
            ),
            (
                "testfile.txt",
                "data",
                "12\tb645efee0ed710034959eae942277a750d08687c30bcf0e9ec6ea7641527462f",
            ),
            (
                "testfile.txt",
                "rsrc",
                "332\tf788dcd5313a531a27fc62a9b4c951a6653ef11b49f2262ee0796f72c5564b0a",
            ),
        ] {
            has(&lines, name, part, content);
        }
    }
    // The envelope holds the same archive, so it is a layer of its own.
    let control = Control::new(LIMIT);
    let outer = envelope::read(&bytes("stuffit/classic.sit.hqx"), &control)
        .unwrap()
        .unwrap();
    assert_eq!(
        outer.data.as_deref(),
        Some(&bytes("stuffit/classic.sit")[..])
    );
}

/// What a port of the StuffIt reader has to do better than the crate.
#[test]
fn known_gaps_of_the_stuffit_crate() {
    assert!(refusal("unretro", "stuffit/classic-password.sit").contains("encrypted fork"));
    // Its first entry is at 100; the crate asks for at least 114.
    assert!(refusal("unretro", "stuffit/stuffit5-windows.sit").contains("detect"));
    assert!(refusal("unretro", "stuffit/mac.sitx").contains("detect"));

    // A fork that is no resource map is left out without a word.
    let control = Control::new(LIMIT);
    let mut odd = bytes("mac/macbinary3.bin");
    odd[128 + 512] = 0xFF;
    let shown = readers::unretro_lines(odd.clone(), Path::new("odd.bin"), &control).unwrap();
    assert!(
        !shown.iter().any(|line| line.contains("\trsrc\t")),
        "{shown:#?}"
    );
    let own = envelope::read(&odd, &control).unwrap().unwrap();
    assert_eq!(own.resource.len(), 347);
}

#[test]
fn lha_methods_match_lhasa() {
    for (file, method, content) in [
        (
            "lha/initial.lzs",
            "-lz5-",
            "9ca4f11d7f7f42b51c3052936eef90587feb718358813b21298c2cc5e30ff095",
        ),
        (
            "lha/lzs.lzs",
            "-lzs-",
            "8177f97513213526df2cf6184d8ff986c675afb514d4e68a404010521b880643",
        ),
        (
            "lha/lh1-64k.lzh",
            "-lh1-",
            "de2f256064a0af797747c2b97505dc0b9f3df0de4f489eac731c23ae9ca9cc31",
        ),
        (
            "lha/lh4.lzh",
            "-lh4-",
            "8177f97513213526df2cf6184d8ff986c675afb514d4e68a404010521b880643",
        ),
        (
            "lha/lhx.lzh",
            "-lhx-",
            "8177f97513213526df2cf6184d8ff986c675afb514d4e68a404010521b880643",
        ),
        (
            "lha/pm2.pma",
            "-pm2-",
            "891ff81846fa2544373b4eec884593050069973c9be6771ed279959721aee739",
        ),
    ] {
        let lines = lines("delharc", file);
        assert!(
            lines[0].contains(content) && lines[0].ends_with(method),
            "{lines:#?}"
        );
    }
    assert!(
        list(
            "delharc",
            &fixture("lha/truncated.lzh"),
            None,
            &Control::new(LIMIT)
        )
        .is_err()
    );
    // LHARK stores its own format under the name -lh7-; it must not pass.
    assert!(
        list(
            "delharc",
            &fixture("lha/lhark-lh7.lzh"),
            None,
            &Control::new(LIMIT)
        )
        .is_err()
    );
}

#[test]
fn a_member_from_maclha_is_a_macbinary_file() {
    use std::io::Read;

    let file = File::open(fixture("lha/maclha.lzh")).unwrap();
    let mut archive = delharc::LhaDecodeReader::new(file).unwrap();
    let mut member = Vec::new();
    archive.read_to_end(&mut member).unwrap();
    archive.crc_check().unwrap();
    let found = envelope::read(&member, &Control::new(LIMIT))
        .unwrap()
        .unwrap();
    assert_eq!(found.name.as_deref(), Some("hello.txt"));
    assert_eq!(found.data.as_deref(), Some(&b"hello world"[..]));
}

#[test]
fn arj_methods_match_the_input() {
    for method in 1..=4 {
        let lines = lines("unretro", &format!("arj/method{method}.arj"));
        has(&lines, "text.txt", "data", &format!("{TEXT}\tarj{method}"));
        has(&lines, "noise.bin", "data", NOISE);
        has(&lines, "empty.dat", "data", EMPTY);
    }
    assert!(refusal("unretro", "arj/garbled.arj").contains("garbled"));
    assert!(refusal("unretro", "arj/volume.arj").contains("volume 1"));
}

#[test]
fn chm_files_match_the_input() {
    let lines = lines("chm", "chm/pages.chm");
    has(&lines, "/noise.bin", "data", NOISE);
    has(&lines, "/sub/long.html", "data", PAGE);
}

#[cfg(feature = "unarc")]
#[test]
fn classic_arc_methods_match_the_input() {
    has(&lines("unarc", "arc/stored.arc"), "text.txt", "data", TEXT);
    has(
        &lines("unarc", "arc/crunched.arc"),
        "text.txt",
        "data",
        TEXT,
    );
    has(
        &lines("unarc", "arc/squashed.arc"),
        "text.txt",
        "data",
        TEXT,
    );
    let open = |password| {
        list(
            "unarc",
            &fixture("arc/garbled.arc"),
            Some(password),
            &Control::new(LIMIT),
        )
    };
    assert!(open("wrong").is_err());
    // ARC makes the password upper case before it uses it.
    has(&open("SECRET").unwrap(), "text.txt", "data", TEXT);
}

#[test]
fn every_reader_stops_at_the_limit_and_on_cancel() {
    for (reader, file) in [
        ("envelope", "mac/binhex.hqx"),
        ("envelope", "mac/macbinary3.bin"),
        ("delharc", "lha/lh1-64k.lzh"),
        ("chm", "chm/pages.chm"),
        ("unretro", "stuffit/classic.sit"),
        ("unretro", "arj/method1.arj"),
    ] {
        let small = list(reader, &fixture(file), None, &Control::new(100));
        assert!(
            small.unwrap_err().to_string().contains("output limit"),
            "{file}"
        );
        let stopped = Control::new(LIMIT);
        stopped.cancelled.store(true, Ordering::Relaxed);
        let result = list(reader, &fixture(file), None, &stopped);
        assert!(
            result.unwrap_err().to_string().contains("cancelled"),
            "{file}"
        );
    }
}

/// Change single bytes of every fixture. A reader may refuse the result or
/// read it, but it must come back without a panic and within the limit.
#[test]
fn changed_bytes_never_panic() {
    let folder = tempfile::tempdir().unwrap();
    let mut runs = 0;
    for (reader, files) in [
        ("envelope", "mac"),
        ("unretro", "stuffit"),
        ("unretro", "arj"),
        ("delharc", "lha"),
        ("chm", "chm"),
    ] {
        for entry in fs::read_dir(fixture(files)).unwrap() {
            let path = entry.unwrap().path();
            let original = fs::read(&path).unwrap();
            let target = folder.path().join(path.file_name().unwrap());
            // All of the first 256 bytes, then about 100 places in the rest.
            let step = (original.len() / 100).max(1);
            let places = (0..original.len().min(256)).chain((256..original.len()).step_by(step));
            for at in places {
                for value in [0xFF, original[at] ^ 1] {
                    let mut changed = original.clone();
                    changed[at] = value;
                    fs::write(&target, changed).unwrap();
                    let control = Control::new(LIMIT);
                    let result = catch_unwind(AssertUnwindSafe(|| {
                        let _ = list(reader, &target, None, &control);
                    }));
                    assert!(result.is_ok(), "{reader} {} at {at}", path.display());
                    runs += 1;
                }
            }
        }
    }
    println!("{runs} changed files");
}
