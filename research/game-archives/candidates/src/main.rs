//! Runs published crates over the fixtures and compares their output with the
//! inputs. From research/game-archives:
//!
//!     cargo run --manifest-path candidates/Cargo.toml -- fixtures
//!
//! A crate may panic; that is a result, not a failed run.

use std::collections::BTreeMap;
use std::fs;
use std::io::Cursor;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::Path;

type Found = Result<BTreeMap<String, Vec<u8>>, String>;

const NAMES: [&str; 4] = [
    "text/readme.txt",
    "art/pixels.tga",
    "sound/tone.wav",
    "data/big.bin",
];

fn main() {
    let root = std::env::args().nth(1).unwrap_or_else(|| "fixtures".into());
    let root = Path::new(&root);
    let want: BTreeMap<String, Vec<u8>> = NAMES
        .iter()
        .map(|n| {
            (
                (*n).to_owned(),
                fs::read(root.join("inputs").join(n)).expect("input"),
            )
        })
        .collect();
    let report = |tool: &str, file: &str, run: &dyn Fn(&Path) -> Found| {
        let path = root.join(file);
        let found = catch_unwind(AssertUnwindSafe(|| run(&path))).unwrap_or(Err("PANIC".into()));
        let line = match found {
            Ok(found) if found == want => "same bytes".to_owned(),
            Ok(found) => {
                let same = want
                    .iter()
                    .filter(|(n, d)| found.get(*n) == Some(d))
                    .count();
                let sizes: Vec<usize> = found.values().map(Vec::len).collect();
                format!("WRONG BYTES, NO ERROR: {same} of 4 the same, sizes {sizes:?}")
            }
            Err(error) => format!("error: {error}"),
        };
        println!("{tool:17} {file:28} {line}");
    };
    std::panic::set_hook(Box::new(|info| {
        println!("{:17} {}", "", info.to_string().replace('\n', " "))
    }));

    for file in [
        "v1-zlib",
        "v1-nolist",
        "v1-crypt",
        "v1-pkware",
        "v1-huffman",
        "v2-bzip2",
        "v2-single",
        "v3-sparse",
        "v4-zlib",
    ] {
        let file = format!("tool/{file}.mpq");
        report("mpq 0.8.1", &file, &with_mpq);
        report("wow-mpq 0.8.0", &file, &with_wow_mpq);
        report("ceres-mpq 0.1.9", &file, &with_ceres_mpq);
    }
    for file in ["xp.rgssad", "ace.rgss3a"] {
        report("rpgmad-lib 8.1.0", file, &with_rpgmad);
    }
    for file in ["v1_dir.vpk", "v2_dir.vpk", "single.vpk", "lonely_dir.vpk"] {
        report("vpk 0.3.1", file, &with_vpk);
        report("valve_pak 0.1.0", file, &with_valve_pak);
    }
    report("sga 0.2.0", "homeworld2.big", &|path| {
        sga::read_archive(path)
            .map(|_| BTreeMap::new())
            .map_err(|e| format!("{e:#}"))
    });
    // The crate writes version 10; in its reader 11 differs in the header only.
    for version in [10, 11] {
        println!(
            "{:17} write and read version {version:<4} {}",
            "sga 0.2.0",
            sga_round_trip(&want, version)
        );
    }
}

fn with_mpq(path: &Path) -> Found {
    let mut archive = mpq::Archive::open(path).map_err(|e| e.to_string())?;
    let mut out = BTreeMap::new();
    for name in NAMES {
        let file = archive
            .open_file(&name.replace('/', "\\"))
            .map_err(|e| e.to_string())?;
        let mut data = vec![0; file.size() as usize];
        file.read(&mut archive, &mut data)
            .map_err(|e| e.to_string())?;
        out.insert(name.to_owned(), data);
    }
    Ok(out)
}

fn with_wow_mpq(path: &Path) -> Found {
    let mut archive = wow_mpq::Archive::open(path).map_err(|e| e.to_string())?;
    let read = |name: &str| {
        archive
            .read_file(&name.replace('/', "\\"))
            .map(|data| (name.to_owned(), data))
    };
    NAMES
        .into_iter()
        .map(read)
        .collect::<Result<_, _>>()
        .map_err(|e| e.to_string())
}

fn with_ceres_mpq(path: &Path) -> Found {
    let file = fs::File::open(path).map_err(|e| e.to_string())?;
    let mut archive = ceres_mpq::Archive::open(file).map_err(|e| e.to_string())?;
    let read = |name: &str| {
        let data = archive.read_file(&name.replace('/', "\\"));
        data.map(|data| (name.to_owned(), data))
    };
    let found: Result<_, _> = NAMES.into_iter().map(read).collect();
    found.map_err(|e| e.to_string())
}

fn with_valve_pak(path: &Path) -> Found {
    let archive = valve_pak::open(path).map_err(|e| e.to_string())?;
    let mut out = BTreeMap::new();
    for name in archive.list_files() {
        let mut file = archive.get_file(name).map_err(|e| e.to_string())?;
        out.insert(name.clone(), file.read_all().map_err(|e| e.to_string())?);
    }
    Ok(out)
}

fn with_rpgmad(path: &Path) -> Found {
    let mut data = fs::read(path).map_err(|e| e.to_string())?;
    let entries = rpgmad_lib::decrypt_in_place(&mut data).map_err(|e| e.to_string())?;
    let mut out = BTreeMap::new();
    for entry in entries {
        let name = String::from_utf8_lossy(entry.path).replace('\\', "/");
        out.insert(name, entry.data.to_vec());
    }
    Ok(out)
}

fn with_vpk(path: &Path) -> Found {
    let archive = vpk::from_path(path).map_err(|e| e.to_string())?;
    let mut out = BTreeMap::new();
    for (name, entry) in &archive.tree {
        out.insert(
            name.clone(),
            entry.get().map_err(|e| e.to_string())?.into_owned(),
        );
    }
    Ok(out)
}

fn sga_round_trip(want: &BTreeMap<String, Vec<u8>>, version: u16) -> String {
    let dir = std::env::temp_dir().join(format!("game-archives-sga-{}", std::process::id()));
    for (name, data) in want {
        let path = dir.join(name);
        fs::create_dir_all(path.parent().expect("a folder")).expect("a folder");
        fs::write(path, data).expect("a file");
    }
    let done = catch_unwind(AssertUnwindSafe(|| -> Result<usize, String> {
        let packed = dir.with_extension("sga");
        sga::pack_dir("test", &dir, &packed).map_err(|e| format!("pack: {e:#}"))?;
        let mut archive = sga::read_archive(&packed).map_err(|e| format!("read: {e:#}"))?;
        archive.version = version;
        let mut file = Cursor::new(Vec::new());
        archive
            .write(&mut file)
            .map_err(|e| format!("write: {e:#}"))?;
        file.set_position(0);
        let back = sga::Archive::read(&mut file).map_err(|e| format!("read: {e:#}"))?;
        Ok(want
            .iter()
            .filter(|(name, data)| back.read_file(name).as_ref() == Some(data))
            .count())
    }));
    match done {
        Ok(Ok(same)) => format!("{same} of 4 the same"),
        Ok(Err(error)) => format!("error: {error}"),
        Err(_) => "PANIC".into(),
    }
}
