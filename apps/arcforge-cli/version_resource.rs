//! The Windows version resource of `afc.exe` and `arcforge.exe`: the name,
//! publisher and version that Windows shows for a program. The notification
//! settings and a notification's sender, Task Manager and the Details page of
//! a file's Properties read the name from it; Windows Installer compares the
//! numeric version when an upgrade replaces the file.
//!
//! The build scripts write it from the Cargo version into a resource file
//! (`.res`), which the MSVC linker and lld-link take as an input, so the
//! build host needs no resource compiler. The file is in the CLI crate
//! because that crate is published on crates.io, and its package must hold
//! every file its build script compiles; the desktop program's build script
//! compiles the same file with `#[path]`.
//!
//! The layout is that of the Win32 documentation ("Resource File Formats",
//! `VS_VERSIONINFO`), byte for byte as llvm-rc writes it from a `VERSIONINFO`
//! statement; `tests/version_resource.rs` compares the two.

/// The publisher, as the Windows installer names it (`Manufacturer` in
/// `release/windows/ArcForge.wxs`).
pub const COMPANY: &str = "Stokaro";
/// The product both programs belong to.
pub const PRODUCT: &str = "ArcForge";

/// A resource file starts with this entry, which has no data. It tells a
/// 32-bit resource file from a 16-bit one.
pub const EMPTY_ENTRY: [u8; 32] = [
    0, 0, 0, 0, 32, 0, 0, 0, 0xFF, 0xFF, 0, 0, 0xFF, 0xFF, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0,
    0, 0, 0, 0, 0,
];

/// `RT_VERSION`, the resource type of a version resource.
const VERSION_TYPE: u16 = 16;
/// `VS_VERSION_INFO`, the name of the only version resource of a file.
const VERSION_NAME: u16 = 1;
/// English (United States), the language of the strings.
const LANGUAGE: u16 = 0x0409;
/// Unicode (UTF-16LE), the code page of the strings.
const CODE_PAGE: u16 = 1200;
/// `MOVEABLE | PURE`, the memory flags resource compilers give it.
const MEMORY_FLAGS: u16 = 0x0030;
/// `VS_FF_PRERELEASE` and the mask of all `VS_FF_*` flags.
const PRERELEASE: u32 = 0x2;
const FLAGS_MASK: u32 = 0x3F;
/// `VOS_NT_WINDOWS32` and `VFT_APP`.
const OPERATING_SYSTEM: u32 = 0x0004_0004;
const APPLICATION: u32 = 0x1;

/// What the version resource says about one program.
pub struct Program<'a> {
    /// The Cargo version, such as `0.2.0-dev`.
    pub version: &'a str,
    /// The program's name for the user: Windows shows it as the sender of
    /// a notification, in the notification settings and in Task Manager.
    pub description: &'a str,
    /// The file name without its extension.
    pub internal_name: &'a str,
    /// The file name the program is built with.
    pub original_filename: &'a str,
    /// The copyright line of the program's license or notice.
    pub copyright: Option<&'a str>,
}

/// The major, minor and patch numbers of a Cargo version. Windows has 16
/// bits for each.
pub fn numeric_version(version: &str) -> Result<[u16; 3], String> {
    let release = version.split(['-', '+']).next().unwrap_or_default();
    let mut numbers = [0; 3];
    let mut parts = release.split('.');
    for number in &mut numbers {
        let part = parts.next().unwrap_or_default();
        if part.is_empty() || !part.bytes().all(|byte| byte.is_ascii_digit()) {
            return Err(format!("{version} is not major.minor.patch"));
        }
        *number = part.parse().map_err(|_| {
            format!("{version}: {part} does not fit the 16 bits Windows has for it")
        })?;
    }
    if parts.next().is_some() {
        return Err(format!("{version} is not major.minor.patch"));
    }
    Ok(numbers)
}

/// Whether the version has a pre-release part, such as `-dev`.
pub fn is_prerelease(version: &str) -> bool {
    version.split('+').next().unwrap_or_default().contains('-')
}

/// The first copyright line of a license or notice.
pub fn copyright_line(text: &str) -> Option<&str> {
    text.lines()
        .map(str::trim)
        .find(|line| line.starts_with("Copyright"))
}

/// The `VS_VERSIONINFO` block of a program: the numbers in its fixed part,
/// and the strings in English, in UTF-16.
pub fn version_info(program: &Program<'_>) -> Result<Vec<u8>, String> {
    let [major, minor, patch] = numeric_version(program.version)?;
    let most = (u32::from(major) << 16) | u32::from(minor);
    let least = u32::from(patch) << 16;
    let flags = if is_prerelease(program.version) {
        PRERELEASE
    } else {
        0
    };
    let fixed: Vec<u8> = [
        0xFEEF_04BD, // signature
        0x0001_0000, // structure version 1.0
        most,        // file version
        least,
        most, // product version
        least,
        FLAGS_MASK,
        flags,
        OPERATING_SYSTEM,
        APPLICATION,
        0, // subtype
        0, // date
        0,
    ]
    .iter()
    .flat_map(|field: &u32| field.to_le_bytes())
    .collect();

    let mut strings = vec![
        ("CompanyName", COMPANY),
        ("FileDescription", program.description),
        ("FileVersion", program.version),
        ("InternalName", program.internal_name),
    ];
    if let Some(copyright) = program.copyright {
        strings.push(("LegalCopyright", copyright));
    }
    strings.extend([
        ("OriginalFilename", program.original_filename),
        ("ProductName", PRODUCT),
        ("ProductVersion", program.version),
    ]);
    let table = format!("{LANGUAGE:04X}{CODE_PAGE:04X}");
    let translation: Vec<u8> = [LANGUAGE, CODE_PAGE]
        .iter()
        .flat_map(|field| field.to_le_bytes())
        .collect();

    let mut block = Vec::new();
    node(
        &mut block,
        "VS_VERSION_INFO",
        Value::Binary(&fixed),
        |block| {
            node(block, "StringFileInfo", Value::None, |block| {
                node(block, &table, Value::None, |block| {
                    for (key, text) in &strings {
                        node(block, key, Value::Text(text), |_| Ok(()))?;
                    }
                    Ok(())
                })
            })?;
            node(block, "VarFileInfo", Value::None, |block| {
                node(
                    block,
                    "Translation",
                    Value::Binary(&translation),
                    |_| Ok(()),
                )
            })
        },
    )?;
    Ok(block)
}

/// A resource file that holds the entries of `file`, a resource file
/// without a version resource, and the program's version resource.
pub fn with_version(file: &[u8], program: &Program<'_>) -> Result<Vec<u8>, String> {
    check_resource_file(file)?;
    let mut out = file.to_vec();
    let data = version_info(program)?;
    let size = u32::try_from(data.len()).map_err(|_| "the version resource is too large")?;
    for field in [size, 32] {
        out.extend(field.to_le_bytes());
    }
    for field in [0xFFFF, VERSION_TYPE, 0xFFFF, VERSION_NAME] {
        out.extend(u16::to_le_bytes(field));
    }
    out.extend(0u32.to_le_bytes()); // data version
    out.extend(MEMORY_FLAGS.to_le_bytes());
    out.extend(LANGUAGE.to_le_bytes());
    out.extend(0u32.to_le_bytes()); // version
    out.extend(0u32.to_le_bytes()); // characteristics
    out.extend(&data);
    align(&mut out);
    Ok(out)
}

/// Refuse a resource file that does not start with the empty entry, that
/// ends inside an entry, or that has a version resource already.
fn check_resource_file(file: &[u8]) -> Result<(), String> {
    if !file.starts_with(&EMPTY_ENTRY) {
        return Err("the resource file does not start with an empty entry".into());
    }
    let word = |at: usize| -> Result<u32, String> {
        file.get(at..at + 4)
            .map(|bytes| u32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]))
            .ok_or_else(|| format!("the resource file ends inside the entry at {at}"))
    };
    let mut at = 0;
    while at < file.len() {
        let size = usize::try_from(word(at)?).map_err(|_| "entry too large")?;
        let header = usize::try_from(word(at + 4)?).map_err(|_| "entry too large")?;
        // The type is an ordinal, 0xFFFF and its number, or a string.
        if word(at + 8)? == (u32::from(VERSION_TYPE) << 16) | 0xFFFF {
            return Err(format!("the resource file has a version resource at {at}"));
        }
        let end = at
            .checked_add(header)
            .and_then(|end| end.checked_add(size))
            .filter(|end| *end <= file.len() && header >= EMPTY_ENTRY.len())
            .ok_or_else(|| format!("the entry at {at} goes past the end of the file"))?;
        at = end.next_multiple_of(4);
    }
    if at != file.len() {
        return Err("the resource file ends without the padding of its last entry".into());
    }
    Ok(())
}

/// The value of a node of the version resource.
enum Value<'a> {
    None,
    /// UTF-16 text, which ends with a NUL.
    Text(&'a str),
    Binary(&'a [u8]),
}

/// Write one node: its length, the length and kind of its value, its key,
/// the value and the children. The key, the value and each child start at
/// a multiple of four bytes from the start of the block; the length leaves
/// out the padding after the node's last byte.
fn node(
    out: &mut Vec<u8>,
    key: &str,
    value: Value<'_>,
    children: impl FnOnce(&mut Vec<u8>) -> Result<(), String>,
) -> Result<(), String> {
    align(out);
    let start = out.len();
    let (value_length, kind) = match value {
        Value::None => (0, 1),
        // In characters, the final NUL included.
        Value::Text(text) => (text.encode_utf16().count() + 1, 1),
        Value::Binary(bytes) => (bytes.len(), 0),
    };
    let value_length =
        u16::try_from(value_length).map_err(|_| format!("the value of {key} is too long"))?;
    out.extend(0u16.to_le_bytes());
    out.extend(value_length.to_le_bytes());
    out.extend(u16::to_le_bytes(kind));
    utf16(out, key)?;
    match value {
        Value::None => {}
        Value::Text(text) => {
            align(out);
            utf16(out, text)?;
        }
        Value::Binary(bytes) => {
            align(out);
            out.extend(bytes);
        }
    }
    children(out)?;
    let length =
        u16::try_from(out.len() - start).map_err(|_| format!("the node {key} is too long"))?;
    out[start..start + 2].copy_from_slice(&length.to_le_bytes());
    Ok(())
}

/// `text` in UTF-16LE with a final NUL.
fn utf16(out: &mut Vec<u8>, text: &str) -> Result<(), String> {
    if text.contains('\0') {
        return Err(format!("{text:?} has a NUL character"));
    }
    out.extend(text.encode_utf16().chain([0]).flat_map(u16::to_le_bytes));
    Ok(())
}

fn align(out: &mut Vec<u8>) {
    out.resize(out.len().next_multiple_of(4), 0);
}
