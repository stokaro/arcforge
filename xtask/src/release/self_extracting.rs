//! The packaged proof of a self-extracting 7z on Windows (#120): the
//! unpacked bundle's CLI writes one from a small tree with its own
//! `arcforge-sfx.exe`, the archive runs and extracts the tree into a fresh
//! folder, every file matches by SHA-256, and 7-Zip lists and tests the
//! `.exe` as a 7z at the program's length.

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use serde_json::{Value, json};
use sha2::{Digest, Sha256};

use super::Target;
use crate::Result;

/// The tree the archive is made of, inside the unpacked bundle.
const INPUT: &str = "arcforge-sfx-input";
const ROOT: &str = "Photos";
const ARCHIVE: &str = "arcforge-smoke-sfx.exe";
/// Where the archive extracts, as `-o` names it; it makes a folder named
/// after itself inside.
const OUTPUT: &str = "arcforge-sfx-output";
const PROGRAM: &str = "arcforge-sfx.exe";

/// 7-Zip where the Windows runners install it. The check needs it, and
/// fails with this path when it is missing rather than skipping.
fn seven_zip() -> Result<PathBuf> {
    let directory = std::env::var_os("ProgramFiles").unwrap_or_else(|| r"C:\Program Files".into());
    let program = PathBuf::from(directory).join("7-Zip").join("7z.exe");
    if program.is_file() {
        Ok(program)
    } else {
        Err(format!(
            "the self-extracting 7z check needs 7-Zip at {}, and it is missing; install 7-Zip there",
            program.display()
        )
        .into())
    }
}

/// Write the input tree: text, a name outside ASCII, a compressible and an
/// incompressible file, an empty file and an empty folder.
fn write_input(directory: &Path) -> Result<()> {
    let root = directory.join(INPUT).join(ROOT);
    fs::create_dir_all(root.join("raw"))?;
    fs::create_dir_all(root.join("empty"))?;
    fs::write(
        root.join("notes.txt"),
        "Extracted by the packaged program.\n",
    )?;
    fs::write(root.join("Привет.txt"), "Имя не из ASCII.\n")?;
    fs::write(root.join("raw/frames.bin"), b"frame ".repeat(40_000))?;
    let mut state = 0x9e37_79b9_7f4a_7c15_u64;
    let noise: Vec<u8> = (0..70_000)
        .map(|_| {
            state ^= state << 13;
            state ^= state >> 7;
            state ^= state << 17;
            (state >> 32) as u8
        })
        .collect();
    fs::write(root.join("raw/noise.bin"), noise)?;
    fs::write(root.join("raw/blank.txt"), b"")?;
    Ok(())
}

/// Every file and folder under `root`, by its path with `/`, with the
/// SHA-256 of each file.
pub(super) fn tree(root: &Path) -> Result<BTreeMap<String, Option<String>>> {
    fn walk(
        root: &Path,
        directory: &Path,
        found: &mut BTreeMap<String, Option<String>>,
    ) -> Result<()> {
        for entry in fs::read_dir(directory)? {
            let entry = entry?;
            let path = entry.path();
            let relative = path
                .strip_prefix(root)?
                .to_str()
                .ok_or("a path in the self-extracting check is not UTF-8")?
                .replace('\\', "/");
            let kind = entry.file_type()?;
            if kind.is_dir() {
                found.insert(relative, None);
                walk(root, &path, found)?;
            } else if kind.is_file() {
                found.insert(
                    relative,
                    Some(format!("{:x}", Sha256::digest(fs::read(&path)?))),
                );
            } else {
                return Err(format!("{} is neither a file nor a folder", path.display()).into());
            }
        }
        Ok(())
    }
    let mut found = BTreeMap::new();
    walk(root, root, &mut found)?;
    Ok(found)
}

/// What 7-Zip prints about the self-extracting file.
#[derive(Clone, Copy)]
pub(super) struct SevenZipOutput<'a> {
    /// `l -slt`: the type and the offset of the archive in the file.
    archive: &'a str,
    /// `l -ba`: one line per entry. A 7z that `ArcForge` creates stores no
    /// attributes, and `-slt` then has no field that names a folder.
    entries: &'a str,
    /// `t`: the test of every entry.
    test: &'a str,
}

/// The path of each entry in a `7z l -ba` listing and whether it is a
/// folder. The columns have fixed widths: date and time in 19 characters,
/// attributes in 5, two sizes in 12 each, then the name.
fn listed_entries(listing: &str) -> Result<BTreeMap<String, bool>> {
    const ATTRIBUTES: usize = 20;
    const NAME: usize = 53;
    listing
        .lines()
        .filter(|line| !line.trim().is_empty())
        .map(|line| {
            let (attributes, name) = line
                .get(ATTRIBUTES..)
                .zip(line.get(NAME..))
                .filter(|(_, name)| !name.is_empty())
                .ok_or_else(|| format!("7-Zip printed an unexpected line: {line:?}"))?;
            Ok((name.replace('\\', "/"), attributes.starts_with('D')))
        })
        .collect()
}

/// What the CLI's JSON, 7-Zip's output and the two trees say about the new
/// archive, checked against the bundle's program.
fn checks(
    report: &Value,
    name: &str,
    architecture: &str,
    program: &[u8],
    seven_zip: SevenZipOutput<'_>,
    input: &BTreeMap<String, Option<String>>,
    output: &BTreeMap<String, Option<String>>,
) -> Result<Value> {
    let sfx = &report["data"]["report"]["self_extracting"];
    let program_sha256 = format!("{:x}", Sha256::digest(program));
    let length = program.len() as u64;
    if sfx["program"] != name
        || sfx["architecture"] != architecture
        || sfx["program_sha256"] != program_sha256
        || sfx["program_bytes"] != length
        || sfx["archive_offset"] != length
    {
        return Err(format!(
            "the CLI did not report the bundle's {name} for {architecture} ({length} bytes, SHA-256 {program_sha256}): {sfx}"
        )
        .into());
    }
    if input.is_empty() || input != output {
        return Err(format!(
            "the program did not extract the tree it holds: expected {input:?}, found {output:?}"
        )
        .into());
    }
    let archive = seven_zip
        .archive
        .split("\n\n")
        .find(|block| block.contains("Path = "))
        .ok_or("7-Zip listed no archive in the self-extracting file")?;
    let field = |block: &str, name: &str| {
        block
            .lines()
            .find_map(|line| line.trim_end().strip_prefix(&format!("{name} = ")))
            .map(str::to_owned)
    };
    if field(archive, "Type").as_deref() != Some("7z")
        || field(archive, "Offset").as_deref() != Some(&length.to_string())
    {
        return Err(format!(
            "7-Zip did not read a 7z at byte {length} of the self-extracting file:\n{archive}"
        )
        .into());
    }
    let listed = listed_entries(seven_zip.entries)?;
    let expected: BTreeMap<String, bool> = input
        .iter()
        .map(|(path, digest)| (path.clone(), digest.is_none()))
        .collect();
    if listed != expected {
        return Err(format!(
            "7-Zip listed other entries than the tree: expected {expected:?}, listed {listed:?}"
        )
        .into());
    }
    if !seven_zip
        .test
        .lines()
        .any(|line| line.trim() == "Everything is Ok")
    {
        return Err(format!(
            "7-Zip's test of the self-extracting file failed:\n{}",
            seven_zip.test
        )
        .into());
    }
    Ok(json!({
        "program": name,
        "architecture": architecture,
        "program_bytes": length,
        "program_sha256": program_sha256,
        "entries": input.len(),
        "files": input.values().filter(|digest| digest.is_some()).count(),
        "seven_zip": {"type": "7z", "offset": length, "test": "Everything is Ok"},
    }))
}

/// Run the proof in the unpacked bundle `directory` of a Windows target;
/// `None` elsewhere, where no program ships.
pub(super) fn verify(directory: &Path, target: &Target) -> Result<Option<Value>> {
    if !target.target.contains("windows") {
        return Ok(None);
    }
    let seven_zip = seven_zip()?;
    let cli = directory.join(target.cli()?);
    let native = target
        .target
        .split_once('-')
        .ok_or("missing target architecture")?
        .0;
    let mut result = verify_one(directory, &cli, &seven_zip, PROGRAM, native)?;
    if let Some(helper) = target
        .helpers()
        .iter()
        .find(|h| h.output() == PROGRAM && h.file != PROGRAM)
    {
        let work = directory.join("sfx-x64");
        fs::create_dir(&work)?;
        result["compatible_x64"] = verify_one(&work, &cli, &seven_zip, helper.file, "x86_64")?;
    }
    Ok(Some(result))
}

fn verify_one(
    directory: &Path,
    cli: &Path,
    seven_zip: &Path,
    name: &str,
    architecture: &str,
) -> Result<Value> {
    write_input(directory)?;
    let option = if name == PROGRAM {
        "--self-extracting"
    } else {
        "--self-extracting=x64"
    };
    let created = super::run_smoke_command(
        directory,
        "sfx-create",
        Command::new(cli).args([
            "create",
            "--format",
            "7z",
            option,
            "--solid",
            "--json",
            "--",
            ARCHIVE,
            &format!("{INPUT}/{ROOT}"),
        ]),
    )?;
    let report: Value = serde_json::from_slice(&created)?;
    let program = fs::read(cli.with_file_name(name))?;
    let executable = fs::read(directory.join(ARCHIVE))?;
    if !executable.starts_with(&program) {
        return Err(format!("{ARCHIVE} does not start with the packaged {name}").into());
    }
    if directory.join(OUTPUT).exists() {
        return Err(format!("{OUTPUT} exists before the self-extracting archive runs").into());
    }
    let ran = super::run_smoke_command(
        directory,
        "sfx-extract",
        Command::new(directory.join(ARCHIVE)).args(["-y", "-o", OUTPUT]),
    )?;
    if !String::from_utf8_lossy(&ran).contains("Extracted ") {
        return Err("the self-extracting archive did not report its extraction".into());
    }
    let input = tree(&directory.join(INPUT))?;
    let output = tree(&directory.join(OUTPUT).join("arcforge-smoke-sfx"))?;
    // A second run never overwrites: it makes the next folder.
    super::run_smoke_command(
        directory,
        "sfx-extract-again",
        Command::new(directory.join(ARCHIVE)).args(["-y", "-o", OUTPUT]),
    )?;
    if tree(&directory.join(OUTPUT).join("arcforge-smoke-sfx (2)"))? != input
        || tree(&directory.join(OUTPUT).join("arcforge-smoke-sfx"))? != output
    {
        return Err(
            "a second run of the self-extracting archive did not extract beside the first".into(),
        );
    }
    let archive = super::run_smoke_command(
        directory,
        "sfx-7zip-list",
        Command::new(seven_zip).args(["l", "-slt", ARCHIVE]),
    )?;
    // Without the switch, 7-Zip on Windows prints names in the system's code
    // page and replaces what does not fit.
    let entries = super::run_smoke_command(
        directory,
        "sfx-7zip-entries",
        Command::new(seven_zip).args(["l", "-ba", "-sccUTF-8", ARCHIVE]),
    )?;
    let test = super::run_smoke_command(
        directory,
        "sfx-7zip-test",
        Command::new(seven_zip).args(["t", ARCHIVE]),
    )?;
    let mut result = checks(
        &report,
        name,
        architecture,
        &program,
        SevenZipOutput {
            archive: &String::from_utf8_lossy(&archive).replace("\r\n", "\n"),
            entries: std::str::from_utf8(&entries)?,
            test: &String::from_utf8_lossy(&test),
        },
        &input,
        &output,
    )?;
    result["archive_sha256"] = json!(format!("{:x}", Sha256::digest(&executable)));
    result["seven_zip"]["program"] = json!(seven_zip.display().to_string());
    Ok(result)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The start of `7z l -slt` for a program of 4,096 bytes with a 7z after
    /// it.
    const ARCHIVE_VIEW: &str = "\n7-Zip 26.06 (x64)\n\nScanning the drive for archives:\n1 file, 9000 bytes\n\nListing archive: arcforge-smoke-sfx.exe\n\n--\nPath = arcforge-smoke-sfx.exe\nType = 7z\nOffset = 4096\nPhysical Size = 4904\nSolid = +\nBlocks = 1\n\n----------\nPath = Photos\nSize = 0\nCRC = \n";
    /// `7z l -ba -sccUTF-8` as 7-Zip 26.06 prints it for a 7z that the CLI
    /// created: no attributes are stored, and the second file of a solid
    /// block has no packed size.
    const ENTRIES: &str = "2026-12-18 03:54:02 D....            0            0  Photos\r\n2026-12-18 03:54:02 .....            5           10  Photos\\notes.txt\r\n2026-12-18 03:54:02 .....            1               Photos\\Привет.txt\r\n";
    const TEST: &str = "Testing archive: arcforge-smoke-sfx.exe\n--\nPath = arcforge-smoke-sfx.exe\nType = 7z\n\nEverything is Ok\n\nFiles: 1\n";

    fn trees() -> BTreeMap<String, Option<String>> {
        BTreeMap::from([
            ("Photos".to_owned(), None),
            ("Photos/notes.txt".to_owned(), Some("abc".to_owned())),
            ("Photos/Привет.txt".to_owned(), Some("012".to_owned())),
        ])
    }

    fn report(program: &[u8]) -> Value {
        json!({"data": {"report": {"self_extracting": {
            "program": PROGRAM,
            "architecture": "x86_64",
            "program_bytes": program.len(),
            "program_sha256": format!("{:x}", Sha256::digest(program)),
            "archive_offset": program.len(),
        }}}})
    }

    fn refused(
        report: &Value,
        seven_zip: SevenZipOutput<'_>,
        input: &BTreeMap<String, Option<String>>,
        output: &BTreeMap<String, Option<String>>,
    ) -> bool {
        checks(
            report,
            PROGRAM,
            "x86_64",
            &[7_u8; 4096],
            seven_zip,
            input,
            output,
        )
        .is_err()
    }

    #[test]
    fn the_proof_needs_the_bundled_program_the_same_tree_and_7zip_at_its_length() -> Result<()> {
        let program = vec![7_u8; 4096];
        let good = SevenZipOutput {
            archive: ARCHIVE_VIEW,
            entries: ENTRIES,
            test: TEST,
        };
        let checked = checks(
            &report(&program),
            PROGRAM,
            "x86_64",
            &program,
            good,
            &trees(),
            &trees(),
        )?;
        assert_eq!(checked["seven_zip"]["offset"], 4096);
        assert_eq!(checked["files"], 2);
        let mut wrong_cpu = report(&program);
        wrong_cpu["data"]["report"]["self_extracting"]["architecture"] = json!("aarch64");
        assert!(refused(&wrong_cpu, good, &trees(), &trees()));
        let mut alternate = report(&program);
        let x64 = "arcforge-sfx-x64.exe";
        alternate["data"]["report"]["self_extracting"]["program"] = json!(x64);
        assert!(refused(&alternate, good, &trees(), &trees()));
        let checked = checks(
            &alternate,
            x64,
            "x86_64",
            &program,
            good,
            &trees(),
            &trees(),
        )?;
        assert_eq!(checked["program"], x64);
        assert_eq!(checked["architecture"], "x86_64");

        // Another program than the bundle's.
        assert!(refused(&report(&[8_u8; 4096]), good, &trees(), &trees()));
        // A file that extracted differently, or not at all.
        let mut changed = trees();
        changed.insert("Photos/notes.txt".into(), Some("def".into()));
        assert!(refused(&report(&program), good, &trees(), &changed));
        let empty = BTreeMap::new();
        assert!(refused(&report(&program), good, &empty, &empty));
        // 7-Zip read the file as a program or at another offset, or its
        // test failed.
        for (from, to) in [
            ("Type = 7z", "Type = PE"),
            ("Offset = 4096", "Offset = 4608"),
        ] {
            let archive = ARCHIVE_VIEW.replace(from, to);
            let seven_zip = SevenZipOutput {
                archive: &archive,
                ..good
            };
            assert!(refused(&report(&program), seven_zip, &trees(), &trees()));
        }
        let failed = TEST.replace("Everything is Ok", "ERROR: CRC Failed");
        let seven_zip = SevenZipOutput {
            test: &failed,
            ..good
        };
        assert!(refused(&report(&program), seven_zip, &trees(), &trees()));
        // Another name, a file in place of the folder, or a line that is no
        // entry.
        for (from, to) in [
            ("notes.txt", "other.txt"),
            ("Привет", "______"),
            ("D....", "....."),
            ("2026-12-18 03:54:02 D....", "D"),
        ] {
            let entries = ENTRIES.replace(from, to);
            let seven_zip = SevenZipOutput {
                entries: &entries,
                ..good
            };
            assert!(refused(&report(&program), seven_zip, &trees(), &trees()));
        }
        Ok(())
    }

    #[test]
    fn the_tree_names_folders_and_hashes_files() -> Result<()> {
        let directory = super::super::unpack::Directory::new()?;
        write_input(&directory.0)?;
        let found = tree(&directory.0.join(INPUT))?;
        assert_eq!(found["Photos"], None);
        assert_eq!(found["Photos/empty"], None);
        assert_eq!(
            found["Photos/raw/blank.txt"].as_deref(),
            Some("e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855")
        );
        assert!(found.contains_key("Photos/Привет.txt"));
        assert_eq!(found.len(), 8);
        Ok(())
    }
}
