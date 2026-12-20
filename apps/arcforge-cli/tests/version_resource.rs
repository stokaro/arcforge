//! The Windows version resource that the build scripts of afc and the
//! desktop program write and link (`version_resource.rs`). The functions
//! run on every host; only the linking is Windows-only.

#[path = "../version_resource.rs"]
mod version_resource;

use version_resource::{
    COMPANY, EMPTY_ENTRY, PRODUCT, Program, copyright_line, is_prerelease, numeric_version,
    version_info, with_version,
};

fn arcforge(version: &str) -> Program<'_> {
    Program {
        version,
        description: PRODUCT,
        internal_name: "arcforge",
        original_filename: "arcforge.exe",
        copyright: Some("Copyright (c) 2026 Stokaro"),
    }
}

fn afc(version: &str) -> Program<'_> {
    Program {
        version,
        description: "ArcForge command line",
        internal_name: "afc",
        original_filename: "afc.exe",
        copyright: None,
    }
}

fn u16_at(bytes: &[u8], at: usize) -> u16 {
    u16::from_le_bytes([bytes[at], bytes[at + 1]])
}

fn u32_at(bytes: &[u8], at: usize) -> u32 {
    u32::from_le_bytes([bytes[at], bytes[at + 1], bytes[at + 2], bytes[at + 3]])
}

/// One entry of a resource file, read independently of the writer.
#[derive(Debug)]
struct Entry {
    start: usize,
    kind: u16,
    name: u16,
    memory_flags: u16,
    language: u16,
    data_start: usize,
    data: Vec<u8>,
}

/// The entries of a resource file whose types and names are ordinals.
fn entries(file: &[u8]) -> Vec<Entry> {
    let mut found = Vec::new();
    let mut at = 0;
    while at < file.len() {
        assert_eq!(at % 4, 0, "the entry at {at} is not on four bytes");
        let size = u32_at(file, at) as usize;
        let header = u32_at(file, at + 4) as usize;
        assert_eq!(header, 32, "an entry with ordinals has a 32-byte header");
        assert_eq!(u16_at(file, at + 8), 0xFFFF);
        assert_eq!(u16_at(file, at + 12), 0xFFFF);
        assert_eq!(u32_at(file, at + 16), 0, "data version");
        assert_eq!(u32_at(file, at + 24), 0, "version");
        assert_eq!(u32_at(file, at + 28), 0, "characteristics");
        let data_start = at + header;
        found.push(Entry {
            start: at,
            kind: u16_at(file, at + 10),
            name: u16_at(file, at + 14),
            memory_flags: u16_at(file, at + 20),
            language: u16_at(file, at + 22),
            data_start,
            data: file[data_start..data_start + size].to_vec(),
        });
        at = (data_start + size).next_multiple_of(4);
        assert!(file[data_start + size..at].iter().all(|byte| *byte == 0));
    }
    assert_eq!(at, file.len(), "the file ends inside an entry");
    found
}

/// One node of a `VS_VERSIONINFO` block.
#[derive(Debug)]
struct Node {
    key: String,
    /// 1 for text, 0 for binary.
    kind: u16,
    value: Vec<u8>,
    children: Vec<Node>,
}

impl Node {
    fn text(&self) -> String {
        assert_eq!(self.kind, 1, "{} has no text", self.key);
        let units: Vec<u16> = self.value.chunks(2).map(|pair| u16_at(pair, 0)).collect();
        assert_eq!(
            units.last(),
            Some(&0),
            "{} does not end with a NUL",
            self.key
        );
        String::from_utf16(&units[..units.len() - 1]).expect("UTF-16")
    }

    fn child(&self, key: &str) -> &Node {
        self.children
            .iter()
            .find(|child| child.key == key)
            .unwrap_or_else(|| panic!("{} has no {key}", self.key))
    }
}

/// Read the node at `start` of `block`, checking that it, its value and its
/// children start on four bytes and stay inside it, and that it stays
/// inside `end`.
fn node(block: &[u8], start: usize, end: usize) -> (Node, usize) {
    assert_eq!(start % 4, 0, "a node at {start}");
    let length = usize::from(u16_at(block, start));
    let value_length = usize::from(u16_at(block, start + 2));
    let kind = u16_at(block, start + 4);
    assert!(kind <= 1, "type {kind} at {start}");
    let stop = start + length;
    assert!(
        stop <= end,
        "the node at {start} ends at {stop}, after {end}"
    );
    let mut at = start + 6;
    let mut key = Vec::new();
    loop {
        let unit = u16_at(block, at);
        at += 2;
        if unit == 0 {
            break;
        }
        key.push(unit);
    }
    let key = String::from_utf16(&key).expect("UTF-16 key");
    let bytes = if kind == 1 {
        value_length * 2
    } else {
        value_length
    };
    if bytes > 0 {
        at = at.next_multiple_of(4);
    }
    let value = block[at..at + bytes].to_vec();
    at += bytes;
    let mut children = Vec::new();
    while at.next_multiple_of(4) < stop {
        let (child, next) = node(block, at.next_multiple_of(4), stop);
        children.push(child);
        at = next;
    }
    assert!(at <= stop, "{key} reaches past its length");
    let node = Node {
        key,
        kind,
        value,
        children,
    };
    (node, stop)
}

fn tree(block: &[u8]) -> Node {
    let (root, end) = node(block, 0, block.len());
    assert_eq!(end, block.len(), "the block is longer than its root node");
    root
}

/// The strings of the English table, in order.
fn strings(root: &Node) -> Vec<(String, String)> {
    let tables = &root.child("StringFileInfo").children;
    assert_eq!(tables.len(), 1);
    assert_eq!(tables[0].key, "040904B0");
    tables[0]
        .children
        .iter()
        .map(|string| (string.key.clone(), string.text()))
        .collect()
}

/// The fixed part, `VS_FIXEDFILEINFO`, as its thirteen fields.
fn fixed(root: &Node) -> [u32; 13] {
    assert_eq!(root.key, "VS_VERSION_INFO");
    assert_eq!(root.kind, 0);
    assert_eq!(root.value.len(), 52);
    std::array::from_fn(|index| u32_at(&root.value, index * 4))
}

#[test]
fn the_file_is_the_one_llvm_rc_writes_from_the_same_statement() {
    // tests/version_resource/*.rc hold the statements.
    let desktop = with_version(&EMPTY_ENTRY, &arcforge("0.2.0-dev")).expect("resource file");
    assert_eq!(desktop, include_bytes!("version_resource/arcforge.res"));
    let cli = with_version(&EMPTY_ENTRY, &afc("1.10.65535")).expect("resource file");
    assert_eq!(cli, include_bytes!("version_resource/afc.res"));
}

#[test]
fn the_fixed_part_holds_the_numbers_and_the_prerelease_flag() {
    let fields = fixed(&tree(&version_info(&arcforge("0.2.0-dev")).unwrap()));
    assert_eq!(
        fields,
        [
            0xFEEF_04BD, // signature
            0x0001_0000, // structure version
            0x0000_0002, // file version 0.2
            0x0000_0000, // .0.0
            0x0000_0002, // product version
            0x0000_0000,
            0x3F,        // the mask of the flags
            0x2,         // VS_FF_PRERELEASE
            0x0004_0004, // VOS_NT_WINDOWS32
            0x1,         // VFT_APP
            0,
            0,
            0,
        ]
    );
    for (version, flags) in [("3.4.5", 0), ("3.4.5+build.7", 0), ("3.4.5-rc.1+build", 2)] {
        let fields = fixed(&tree(&version_info(&afc(version)).unwrap()));
        assert_eq!(
            fields[2..6],
            [0x0003_0004, 0x0005_0000, 0x0003_0004, 0x0005_0000]
        );
        assert_eq!(fields[7], flags, "{version}");
    }
    let fields = fixed(&tree(&version_info(&afc("65535.1.65535")).unwrap()));
    assert_eq!(fields[2..4], [0xFFFF_0001, 0xFFFF_0000]);
}

#[test]
fn the_strings_name_the_product_and_the_program() {
    let root = tree(&version_info(&arcforge("0.2.0-dev")).unwrap());
    let expected = [
        ("CompanyName", COMPANY),
        ("FileDescription", "ArcForge"),
        ("FileVersion", "0.2.0-dev"),
        ("InternalName", "arcforge"),
        ("LegalCopyright", "Copyright (c) 2026 Stokaro"),
        ("OriginalFilename", "arcforge.exe"),
        ("ProductName", "ArcForge"),
        ("ProductVersion", "0.2.0-dev"),
    ]
    .map(|(key, text)| (key.to_owned(), text.to_owned()));
    assert_eq!(strings(&root), expected);
    assert_eq!(COMPANY, "Stokaro");

    // Without a copyright line there is no LegalCopyright.
    let root = tree(&version_info(&afc("0.2.0-dev")).unwrap());
    let keys: Vec<String> = strings(&root).into_iter().map(|(key, _)| key).collect();
    assert!(!keys.iter().any(|key| key == "LegalCopyright"), "{keys:?}");
    assert_eq!(strings(&root)[1].1, "ArcForge command line");

    // English (United States) in Unicode, the table the strings are in.
    let translation = root.child("VarFileInfo").child("Translation");
    assert_eq!(translation.kind, 0);
    assert_eq!(translation.value, [0x09, 0x04, 0xB0, 0x04]);
}

#[test]
fn every_node_starts_on_four_bytes_whatever_the_lengths_of_its_texts() {
    // Keys and texts of odd and even lengths, and characters outside the
    // Basic Multilingual Plane, which take two UTF-16 units.
    for description in ["A", "Ab", "Abc", "Abcd", "Abcde", "Ärc 𝔉orge", "アーク"] {
        for copyright in [
            None,
            Some("C"),
            Some("Co"),
            Some("Copyright (c) 2026 Stokaro"),
        ] {
            let program = Program {
                version: "10.20.30-alpha.1",
                description,
                internal_name: description,
                original_filename: "x.exe",
                copyright,
            };
            let block = version_info(&program).unwrap();
            let root = tree(&block);
            let found = strings(&root);
            assert_eq!(
                found[1],
                ("FileDescription".to_owned(), description.to_owned())
            );
            assert_eq!(found.len(), 7 + usize::from(copyright.is_some()));
            let file = with_version(&EMPTY_ENTRY, &program).unwrap();
            assert_eq!(file.len() % 4, 0);
            assert_eq!(entries(&file)[1].data, block);
        }
    }
}

#[test]
fn the_version_is_major_minor_patch_with_a_prerelease_part_or_build_metadata() {
    for (version, numbers) in [
        ("0.2.0-dev", [0, 2, 0]),
        ("0.2.0", [0, 2, 0]),
        ("1.2.3+build.5", [1, 2, 3]),
        ("1.2.3-rc.1+build-5", [1, 2, 3]),
        ("65535.65535.65535", [65535, 65535, 65535]),
    ] {
        assert_eq!(numeric_version(version), Ok(numbers), "{version}");
    }
    for version in [
        "",
        "1",
        "1.2",
        "1.2.3.4",
        "1..3",
        "1.2.",
        "a.b.c",
        "+1.2.3",
        "1.+2.3",
        "1.2.-3",
        " 1.2.3",
        "1.2.65536",
        "70000.0.0",
    ] {
        assert!(numeric_version(version).is_err(), "{version:?}");
        assert!(version_info(&afc(version)).is_err(), "{version:?}");
    }
    assert!(is_prerelease("0.2.0-dev"));
    assert!(is_prerelease("0.2.0-dev+build"));
    assert!(!is_prerelease("0.2.0"));
    assert!(!is_prerelease("0.2.0+build-5"));
}

#[test]
fn the_version_resource_follows_the_entries_of_the_icons() {
    // An entry with five bytes of data: the next starts after three of
    // padding.
    let mut icons = EMPTY_ENTRY.to_vec();
    icons.extend(5u32.to_le_bytes());
    icons.extend(32u32.to_le_bytes());
    icons.extend([0xFF, 0xFF, 14, 0, 0xFF, 0xFF, 1, 0]);
    icons.extend(0u32.to_le_bytes());
    icons.extend([0x30, 0x10, 0x09, 0x04]);
    icons.extend([0; 8]);
    icons.extend([1, 2, 3, 4, 5, 0, 0, 0]);
    let program = arcforge("0.2.0-dev");
    let file = with_version(&icons, &program).unwrap();
    assert!(file.starts_with(&icons));
    let found = entries(&file);
    assert_eq!(found.len(), 3);
    assert_eq!(
        (found[0].kind, found[0].name, found[0].data.len()),
        (0, 0, 0)
    );
    assert_eq!((found[1].kind, found[1].name), (14, 1));
    assert_eq!(found[1].data, [1, 2, 3, 4, 5]);
    let version = &found[2];
    assert_eq!(version.start, icons.len());
    assert_eq!(version.data_start % 4, 0);
    assert_eq!(
        (version.kind, version.name),
        (16, 1),
        "RT_VERSION, VS_VERSION_INFO"
    );
    assert_eq!(version.memory_flags, 0x0030);
    assert_eq!(version.language, 0x0409);
    assert_eq!(version.data, version_info(&program).unwrap());
}

#[test]
fn a_damaged_file_or_a_second_version_resource_is_refused() {
    let program = afc("0.2.0-dev");
    let once = with_version(&EMPTY_ENTRY, &program).unwrap();
    let twice = with_version(&once, &program).unwrap_err();
    assert!(twice.contains("has a version resource"), "{twice}");
    assert!(with_version(&[], &program).is_err());
    assert!(with_version(&EMPTY_ENTRY[..31], &program).is_err());
    assert!(with_version(&once[..once.len() - 1], &program).is_err());
    let mut padded = EMPTY_ENTRY.to_vec();
    padded.extend([0, 0]);
    assert!(with_version(&padded, &program).is_err());
    let mut other = EMPTY_ENTRY.to_vec();
    other[4] = 0;
    assert!(with_version(&other, &program).is_err());
    let nul = Program {
        description: "Arc\0Forge",
        ..afc("0.2.0-dev")
    };
    assert!(version_info(&nul).is_err());
}

#[test]
fn the_copyright_is_the_line_the_license_states() {
    assert_eq!(
        copyright_line(include_str!("../LICENSE")),
        Some("Copyright (c) 2026 Stokaro")
    );
    assert_eq!(
        copyright_line("ArcForge\n  Copyright (c) 2026 Stokaro  \n\nCopyright others"),
        Some("Copyright (c) 2026 Stokaro")
    );
    assert_eq!(
        copyright_line("MIT License\n\nPermission is hereby granted"),
        None
    );
}
