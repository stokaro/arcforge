//! Write the Quantum cabinets of the reference corpus (docs/cab.md).
//!
//!     cargo run -p arcforge-quantum --example quantum_cabinets -- OUT
//!
//! The test encoder writes each folder; the cabinet records follow MS-CAB,
//! with a block split between cabinets the way MakeCab splits one. OUT
//! receives the cabinets and `expected.txt`: for each file of each
//! cabinet set, its size, SHA-256 and path, in the cabinet's order.
//! `scripts/generate_cab_fixtures.py quantum` then reads every cabinet with
//! cabextract, 7-Zip and expand.exe before any of them joins the corpus.

#[path = "../tests/support/encoder.rs"]
mod encoder;

use std::fmt::Write as _;
use std::fs;
use std::path::Path;

use encoder::{
    Random, Token, decode_tokens, encode, random_tokens, slots_used, tokenize, window_slots,
};
use sha2::{Digest, Sha256};

const FROM_PREVIOUS: u16 = 0xfffd;
const TO_NEXT: u16 = 0xfffe;
const BOTH: u16 = 0xffff;
/// 2026-01-02 03:04:06, as MS-DOS date and time.
const DATE: u16 = (46 << 9) | (1 << 5) | 2;
const TIME: u16 = (3 << 11) | (4 << 5) | 3;
const ARCHIVE: u16 = 0x20;

/// A folder: its method field, its files and its blocks, each the data it
/// stores and the size it decodes to.
struct Folder {
    method: u16,
    files: Vec<(String, Vec<u8>)>,
    blocks: Vec<(Vec<u8>, usize)>,
}

fn quantum_method(level: u16, window_bits: u8) -> u16 {
    2 | level << 4 | u16::from(window_bits) << 8
}

/// A Quantum folder of `files`, from `tokens` when given, or from matches
/// over the files' data.
fn quantum(
    level: u16,
    window_bits: u8,
    files: Vec<(String, Vec<u8>)>,
    tokens: Option<Vec<Token>>,
) -> Folder {
    let data: Vec<u8> = files.iter().flat_map(|(_, data)| data.clone()).collect();
    let tokens = tokens.unwrap_or_else(|| tokenize(&data, window_bits));
    assert_eq!(decode_tokens(&tokens), data, "the tokens give the files");
    let blocks = encode(window_bits, &tokens)
        .into_iter()
        .map(|frame| (frame.data, frame.size))
        .collect();
    Folder {
        method: quantum_method(level, window_bits),
        files,
        blocks,
    }
}

fn stored(files: Vec<(String, Vec<u8>)>) -> Folder {
    let data: Vec<u8> = files.iter().flat_map(|(_, data)| data.clone()).collect();
    let blocks = data
        .chunks(32 * 1024)
        .map(|chunk| (chunk.to_vec(), chunk.len()))
        .collect();
    Folder {
        method: 0,
        files,
        blocks,
    }
}

/// The MS-CAB checksum of `bytes` from `seed`: little-endian words, the
/// bytes after the last whole word most significant first.
fn checksum(bytes: &[u8], seed: u32) -> u32 {
    let (words, tail) = bytes.as_chunks::<4>();
    let mut value = seed;
    for &word in words {
        value ^= u32::from_le_bytes(word);
    }
    value
        ^ tail
            .iter()
            .fold(0_u32, |tail, &byte| tail << 8 | u32::from(byte))
}

/// One cabinet's part of a folder: the pieces of blocks it stores, each
/// with the size it declares (0 for a piece a later cabinet completes).
struct Part {
    pieces: Vec<(Vec<u8>, usize)>,
    /// The blocks, by index, it holds a piece of.
    blocks: Vec<usize>,
}

/// Split one folder's blocks between cabinets: `cuts` are the bytes of
/// stored data in each cabinet but the last.
fn split(blocks: &[(Vec<u8>, usize)], cuts: &[usize]) -> Vec<Part> {
    let mut parts = vec![];
    let mut part = Part {
        pieces: vec![],
        blocks: vec![],
    };
    let mut room = cuts.first().copied();
    let mut cut = 0;
    for (index, (data, size)) in blocks.iter().enumerate() {
        let mut rest = &data[..];
        loop {
            match room {
                Some(left) if left < rest.len() => {
                    if left > 0 {
                        part.pieces.push((rest[..left].to_vec(), 0));
                        part.blocks.push(index);
                    }
                    rest = &rest[left..];
                    parts.push(std::mem::replace(
                        &mut part,
                        Part {
                            pieces: vec![],
                            blocks: vec![],
                        },
                    ));
                    cut += 1;
                    room = cuts.get(cut).copied();
                }
                _ => {
                    part.pieces.push((rest.to_vec(), *size));
                    part.blocks.push(index);
                    if let Some(left) = &mut room {
                        *left -= rest.len();
                    }
                    break;
                }
            }
        }
    }
    parts.push(part);
    parts
}

fn push_name(bytes: &mut Vec<u8>, name: &str) {
    bytes.extend_from_slice(name.as_bytes());
    bytes.push(0);
}

/// Write the cabinets of a set (or one cabinet), `stem` + its number, or
/// `stem` alone when there is one. The last folder of the first cabinet
/// may be split by `cuts`.
fn write(out: &Path, stem: &str, folders: &[Folder], cuts: &[usize], expected: &mut String) {
    let count = cuts.len() + 1;
    let names: Vec<String> = if count == 1 {
        vec![format!("{stem}.cab")]
    } else {
        (1..=count)
            .map(|number| format!("{stem}{number}.cab"))
            .collect()
    };
    let last = folders.len() - 1;
    let parts = split(&folders[last].blocks, cuts);
    for (cabinet, name) in names.iter().enumerate() {
        // The folders in this cabinet: every folder in the first, and the
        // continued last folder in each later one.
        let own: Vec<usize> = if cabinet == 0 {
            (0..folders.len()).collect()
        } else {
            vec![last]
        };
        let mut header = Vec::new();
        let mut flags = 0_u16;
        if cabinet > 0 {
            flags |= 1;
        }
        if cabinet + 1 < count {
            flags |= 2;
        }
        let mut names_part = Vec::new();
        if cabinet > 0 {
            push_name(&mut names_part, &names[cabinet - 1]);
            push_name(&mut names_part, &format!("Disk {cabinet}"));
        }
        if cabinet + 1 < count {
            push_name(&mut names_part, &names[cabinet + 1]);
            push_name(&mut names_part, &format!("Disk {}", cabinet + 2));
        }
        // Files: those whose bytes a block this cabinet holds part of
        // decodes to.
        let mut files = Vec::new();
        for (slot, &folder) in own.iter().enumerate() {
            let data = &folders[folder];
            let mut at = 0;
            let mut starts = vec![0];
            for (_, size) in &data.blocks {
                starts.push(starts.last().unwrap() + size);
            }
            for (path, bytes) in &data.files {
                let (from, to) = (at, at + bytes.len());
                at = to;
                // An empty file belongs to the block its offset is in, or to
                // the last block when it ends the folder.
                let mut touched: Vec<usize> = (0..data.blocks.len())
                    .filter(|&block| starts[block] < to.max(from + 1) && from < starts[block + 1])
                    .collect();
                if touched.is_empty() {
                    touched.push(data.blocks.len() - 1);
                }
                let index = if folder != last || count == 1 {
                    slot as u16
                } else {
                    let holders: Vec<usize> = touched
                        .iter()
                        .flat_map(|&block| {
                            parts
                                .iter()
                                .enumerate()
                                .filter(move |(_, part)| part.blocks.contains(&block))
                                .map(|(cabinet, _)| cabinet)
                        })
                        .collect();
                    let first = holders.iter().copied().min().unwrap_or(0);
                    let final_ = holders.iter().copied().max().unwrap_or(0);
                    if cabinet < first || cabinet > final_ {
                        continue;
                    }
                    match (first < cabinet, cabinet < final_) {
                        (true, true) => BOTH,
                        (true, false) => FROM_PREVIOUS,
                        (false, true) => TO_NEXT,
                        (false, false) => slot as u16,
                    }
                };
                files.push((
                    path.replace('/', "\\"),
                    bytes.len() as u32,
                    from as u32,
                    index,
                ));
            }
        }
        // The blocks of each folder here.
        let pieces: Vec<Vec<(Vec<u8>, usize)>> = own
            .iter()
            .map(|&folder| {
                if folder == last {
                    parts[cabinet].pieces.clone()
                } else {
                    folders[folder].blocks.clone()
                }
            })
            .collect();
        let fixed = 36 + names_part.len() + 8 * own.len();
        let files_size: usize = files.iter().map(|(path, ..)| 16 + path.len() + 1).sum();
        let mut data_at = fixed + files_size;
        let mut folder_records = Vec::new();
        for (slot, &folder) in own.iter().enumerate() {
            folder_records.extend_from_slice(&(data_at as u32).to_le_bytes());
            folder_records.extend_from_slice(&(pieces[slot].len() as u16).to_le_bytes());
            folder_records.extend_from_slice(&folders[folder].method.to_le_bytes());
            data_at += pieces[slot]
                .iter()
                .map(|(data, _)| 8 + data.len())
                .sum::<usize>();
        }
        let total = data_at;
        header.extend_from_slice(b"MSCF");
        header.extend_from_slice(&0_u32.to_le_bytes());
        header.extend_from_slice(&(total as u32).to_le_bytes());
        header.extend_from_slice(&0_u32.to_le_bytes());
        header.extend_from_slice(&(fixed as u32).to_le_bytes());
        header.extend_from_slice(&0_u32.to_le_bytes());
        header.extend_from_slice(&[3, 1]);
        header.extend_from_slice(&(own.len() as u16).to_le_bytes());
        header.extend_from_slice(&(files.len() as u16).to_le_bytes());
        header.extend_from_slice(&flags.to_le_bytes());
        header.extend_from_slice(&0x0828_u16.to_le_bytes());
        header.extend_from_slice(&(cabinet as u16).to_le_bytes());
        header.extend_from_slice(&names_part);
        header.extend_from_slice(&folder_records);
        for (path, size, offset, index) in &files {
            header.extend_from_slice(&size.to_le_bytes());
            header.extend_from_slice(&offset.to_le_bytes());
            header.extend_from_slice(&index.to_le_bytes());
            header.extend_from_slice(&DATE.to_le_bytes());
            header.extend_from_slice(&TIME.to_le_bytes());
            header.extend_from_slice(&ARCHIVE.to_le_bytes());
            push_name(&mut header, path);
        }
        for folder in &pieces {
            for (data, size) in folder {
                let mut sizes = [0_u8; 4];
                sizes[..2].copy_from_slice(&(data.len() as u16).to_le_bytes());
                sizes[2..].copy_from_slice(&(*size as u16).to_le_bytes());
                let sum = checksum(&sizes, checksum(data, 0));
                header.extend_from_slice(&sum.to_le_bytes());
                header.extend_from_slice(&sizes);
                header.extend_from_slice(data);
            }
        }
        assert_eq!(header.len(), total);
        fs::write(out.join(name), &header).unwrap();
    }
    for folder in folders {
        for (path, data) in &folder.files {
            let digest = sha256(data);
            writeln!(expected, "{} {} {digest} {path:?}", names[0], data.len()).unwrap();
        }
    }
}

fn sha256(data: &[u8]) -> String {
    Sha256::digest(data)
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

/// Check that `tokens` use every slot a window of 2^`window_bits` bytes
/// has, for each kind of match.
fn every_slot(tokens: &[Token], window_bits: u8) {
    let slots = window_slots(window_bits);
    let [short3, short4, long, lengths] = slots_used(tokens);
    assert_eq!(
        short3.len(),
        slots.min(24),
        "3-byte matches, window 2^{window_bits}"
    );
    assert_eq!(
        short4.len(),
        slots.min(36),
        "4-byte matches, window 2^{window_bits}"
    );
    assert_eq!(long.len(), slots, "longer matches, window 2^{window_bits}");
    assert_eq!(lengths.len(), 27, "lengths, window 2^{window_bits}");
}

/// Text that compresses well: numbered lines with repeated words.
fn text(lines: usize, seed: u64) -> Vec<u8> {
    let words = [
        "cabinet", "folder", "frame", "window", "Quantum", "model", "match", "literal", "archive",
        "block", "selector", "length", "position", "decoder",
    ];
    let mut random = Random(seed);
    let mut text = String::new();
    for line in 0..lines {
        write!(text, "{line:05}:").unwrap();
        for _ in 0..4 + random.below(9) {
            text.push(' ');
            text.push_str(words[random.below(words.len() as u64) as usize]);
        }
        text.push_str(".\r\n");
    }
    text.into_bytes()
}

fn noise(size: usize, seed: u64) -> Vec<u8> {
    let mut random = Random(seed);
    (0..size).map(|_| random.next() as u8).collect()
}

fn main() {
    let out = std::env::args()
        .nth(1)
        .expect("usage: quantum_cabinets OUT");
    let out = Path::new(&out);
    fs::create_dir_all(out).unwrap();
    let mut expected = String::new();
    let file = |path: &str, data: Vec<u8>| (path.to_owned(), data);

    // Files sharing one folder over several frames, a 32 KiB window.
    write(
        out,
        "quantum-text",
        &[quantum(
            4,
            15,
            vec![
                file("hello.txt", b"Hello from a Quantum cabinet.\r\n".to_vec()),
                file("empty.txt", Vec::new()),
                file("docs/readme.txt", text(120, 1)),
                file("data/long.txt", text(2500, 2)),
                file("data/noise.bin", noise(3000, 3)),
            ],
            None,
        )],
        &[],
        &mut expected,
    );

    // The members of the Windows Installer fixtures in a Quantum folder:
    // an MSI package reads it as its external notes.cab.
    write(
        out,
        "quantum-notes",
        &[quantum(
            2,
            12,
            vec![
                file("ReadMe", b"Read me.\n".to_vec()),
                file("Guide", b"The second file.\n".to_vec()),
            ],
            None,
        )],
        &[],
        &mut expected,
    );

    // The smallest window, wrapped many times over, by matches of every
    // kind the window allows.
    let (tokens, data) = random_tokens(&mut Random(10), 10, 150_000, 35);
    every_slot(&tokens, 10);
    write(
        out,
        "quantum-window10",
        &[quantum(1, 10, vec![file("tokens.bin", data)], Some(tokens))],
        &[],
        &mut expected,
    );

    // Every position and length slot of a 2 MiB window, and folders of
    // other windows and a stored one in the same cabinet.
    let (tokens, data) = random_tokens(&mut Random(21), 21, 2_200_000, 3);
    every_slot(&tokens, 21);
    let (small, small_data) = random_tokens(&mut Random(13), 13, 40_000, 25);
    write(
        out,
        "quantum-folders",
        &[
            quantum(7, 13, vec![file("small.bin", small_data)], Some(small)),
            stored(vec![file("stored.txt", text(30, 4))]),
            quantum(7, 21, vec![file("slots.bin", data)], Some(tokens)),
        ],
        &[],
        &mut expected,
    );

    // A match back across the whole 2 MiB window after it wrapped.
    let marker = noise(4096, 5);
    let mut far = marker.clone();
    far.extend(std::iter::repeat_n(0, (2 << 20) - 4096 - 512));
    far.extend_from_slice(&marker);
    far.extend_from_slice(&text(40, 6));
    write(
        out,
        "quantum-far",
        &[quantum(5, 21, vec![file("far.bin", far)], None)],
        &[],
        &mut expected,
    );

    // A set: the folder goes on in the next cabinet, a block split
    // between them.
    let files = vec![
        file("first.txt", text(300, 7)),
        file("middle.bin", noise(20_000, 8)),
        file("last.txt", text(2500, 9)),
    ];
    let folder = quantum(3, 16, files, None);
    // The second block is split over all three cabinets.
    let first_block = folder.blocks[0].0.len();
    write(
        out,
        "quantum-set",
        &[folder],
        &[first_block + 700, 300],
        &mut expected,
    );

    fs::write(out.join("expected.txt"), expected).unwrap();
}
