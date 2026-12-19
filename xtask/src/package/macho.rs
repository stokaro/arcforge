//! What a packaged 64-bit Mach-O executable says about where it runs: its
//! CPU, the oldest macOS it runs on, the SDK it was linked against and the
//! libraries it loads, for each slice of a universal file. Read from the
//! headers without Apple's tools, so the release check can inspect macOS
//! bundles on any host.

use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::path::Path;

use crate::Result;

const MAGIC_64: [u8; 4] = [0xcf, 0xfa, 0xed, 0xfe];
const HEADER_SIZE: usize = 32;
/// The header of a universal file, in big-endian words.
const FAT_MAGIC: [u8; 4] = [0xca, 0xfe, 0xba, 0xbe];
const FAT_HEADER_SIZE: usize = 8;
const FAT_ARCH_SIZE: usize = 20;
/// More slices than any universal file has.
const MAX_SLICES: usize = 16;
/// The subtype without its capability bits. The packaged code is the plain
/// x86_64 and arm64, not x86_64h or arm64e.
const SUBTYPE_MASK: u32 = 0x00ff_ffff;
/// Far more than any ArcForge executable's load commands.
const MAX_COMMANDS_SIZE: u32 = 1024 * 1024;
const LC_LOAD_DYLIB: u32 = 0xc;
const LC_LOAD_WEAK_DYLIB: u32 = 0x8000_0018;
const LC_REEXPORT_DYLIB: u32 = 0x8000_001f;
const LC_LAZY_LOAD_DYLIB: u32 = 0x20;
const LC_LOAD_UPWARD_DYLIB: u32 = 0x8000_0023;
const LC_VERSION_MIN_MACOSX: u32 = 0x24;
const LC_BUILD_VERSION: u32 = 0x32;
const LC_SEGMENT_64: u32 = 0x19;
const LC_CODE_SIGNATURE: u32 = 0x1d;
const PLATFORM_MACOS: u32 = 1;

pub(crate) const CPU_ARM64: u32 = 0x0100_000c;
pub(crate) const CPU_X86_64: u32 = 0x0100_0007;

/// The CPUs a macOS target's executables hold, in ascending order.
pub(crate) fn cpus(target: &str) -> &'static [u32] {
    if target == crate::release::UNIVERSAL {
        &[CPU_X86_64, CPU_ARM64]
    } else if target.starts_with("aarch64") {
        &[CPU_ARM64]
    } else {
        &[CPU_X86_64]
    }
}

/// The architecture in a target triple, and in `codesign` and `lipo`.
pub(crate) fn architecture(cpu: u32) -> Result<(&'static str, &'static str)> {
    match cpu {
        CPU_X86_64 => Ok(("x86_64", "x86_64")),
        CPU_ARM64 => Ok(("aarch64", "arm64")),
        other => Err(format!("unknown Mach-O CPU type {other:#x}").into()),
    }
}

/// Where one architecture's code is in a Mach-O file.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) struct Slice {
    pub cpu: u32,
    subtype: u32,
    pub offset: u64,
    pub size: u64,
}

/// Whether a file starts as a Mach-O file, thin or universal. Also true
/// for the kinds ArcForge does not ship (32-bit, byte-swapped, 64-bit
/// offsets), so that none passes for an ordinary file.
pub(crate) fn is_macho(path: &Path) -> Result<bool> {
    let mut magic = [0_u8; 4];
    let mut file = File::open(path).map_err(|error| format!("{}: {error}", path.display()))?;
    match file.read_exact(&mut magic) {
        Ok(()) => {}
        Err(error) if error.kind() == std::io::ErrorKind::UnexpectedEof => return Ok(false),
        Err(error) => return Err(error.into()),
    }
    Ok(matches!(
        magic,
        [0xfe, 0xed, 0xfa, 0xce | 0xcf]
            | [0xce | 0xcf, 0xfa, 0xed, 0xfe]
            | [0xca, 0xfe, 0xba, 0xbe | 0xbf]
            | [0xbe | 0xbf, 0xba, 0xfe, 0xca]
    ))
}

/// The slices of a universal file, or the one a thin file is.
pub(crate) fn slices(path: &Path) -> Result<Vec<Slice>> {
    let mut file = File::open(path).map_err(|error| format!("{}: {error}", path.display()))?;
    let length = file.metadata()?.len();
    let mut header = Vec::new();
    file.by_ref()
        .take((FAT_HEADER_SIZE + MAX_SLICES * FAT_ARCH_SIZE) as u64)
        .read_to_end(&mut header)?;
    parse_slices(&header, length).map_err(|error| format!("{}: {error}", path.display()).into())
}

/// [`slices`], from the file's first bytes and its length.
pub(crate) fn parse_slices(header: &[u8], length: u64) -> Result<Vec<Slice>> {
    let word = |offset: usize| -> Result<u32> {
        Ok(u32::from_be_bytes(
            header
                .get(offset..offset + 4)
                .ok_or("truncated universal header")?
                .try_into()?,
        ))
    };
    if !header.starts_with(&FAT_MAGIC) {
        if !header.starts_with(&MAGIC_64) || header.len() < HEADER_SIZE {
            return Err("not a 64-bit Mach-O executable".into());
        }
        return Ok(vec![Slice {
            cpu: word(4)?.swap_bytes(),
            subtype: word(8)?.swap_bytes() & SUBTYPE_MASK,
            offset: 0,
            size: length,
        }]);
    }
    let count = word(4)? as usize;
    if count == 0 || count > MAX_SLICES {
        return Err(format!("a universal header with {count} slices").into());
    }
    let mut end = (FAT_HEADER_SIZE + count * FAT_ARCH_SIZE) as u64;
    let mut slices = Vec::new();
    for index in 0..count {
        let entry = FAT_HEADER_SIZE + index * FAT_ARCH_SIZE;
        slices.push(Slice {
            cpu: word(entry)?,
            subtype: word(entry + 4)? & SUBTYPE_MASK,
            offset: u64::from(word(entry + 8)?),
            size: u64::from(word(entry + 12)?),
        });
    }
    let mut ordered = slices.clone();
    ordered.sort_by_key(|slice| slice.offset);
    for slice in ordered {
        if slice.offset < end {
            return Err("overlapping slices in the universal header".into());
        }
        end = slice.offset + slice.size;
    }
    if end > length {
        return Err(format!(
            "the file is truncated: its universal header places a slice up to byte {end}, but the file has {length} bytes"
        )
        .into());
    }
    if end < length {
        return Err(format!("the file has {} bytes after its last slice", length - end).into());
    }
    Ok(slices)
}

/// Hold a Mach-O file to exactly the target's architectures.
pub(crate) fn verify_architectures(path: &Path, target: &str) -> Result<()> {
    let slices = slices(path)?;
    let mut found: Vec<u32> = slices.iter().map(|slice| slice.cpu).collect();
    found.sort_unstable();
    // CPU_SUBTYPE_X86_64_ALL and CPU_SUBTYPE_ARM64_ALL.
    let plain = slices
        .iter()
        .all(|slice| slice.subtype == if slice.cpu == CPU_X86_64 { 3 } else { 0 });
    if found == cpus(target) && plain {
        return Ok(());
    }
    let names: Vec<_> = slices
        .iter()
        .map(|slice| match architecture(slice.cpu) {
            Ok((_, name)) if plain => name.to_owned(),
            Ok((_, name)) => format!("{name} subtype {}", slice.subtype),
            Err(_) => format!("CPU type {:#x}", slice.cpu),
        })
        .collect();
    Err(format!(
        "{} is not a {target} executable: it holds {}",
        path.display(),
        names.join(", ")
    )
    .into())
}

/// One slice's bytes.
pub(crate) fn read_slice(path: &Path, slice: Slice) -> Result<Vec<u8>> {
    let mut file = File::open(path)?;
    file.seek(SeekFrom::Start(slice.offset))?;
    let mut bytes = Vec::new();
    file.take(slice.size).read_to_end(&mut bytes)?;
    if bytes.len() as u64 != slice.size {
        return Err(format!("{} ends inside a slice", path.display()).into());
    }
    Ok(bytes)
}

/// A thin Mach-O image without its code signature, to compare code that was
/// signed again. Signing replaces the signature, which is the end of the
/// image, and with it exactly three numbers: the signature's size in
/// LC_CODE_SIGNATURE, and the file and memory sizes of the __LINKEDIT
/// segment, which the signature ends. Those are set to zero here and the
/// signature is cut off; every other byte stays.
pub(crate) fn without_signature(mut image: Vec<u8>) -> Result<Vec<u8>> {
    const INVALID: &str = "an invalid Mach-O load command table";
    const LINKEDIT: &[u8; 16] = b"__LINKEDIT\0\0\0\0\0\0";
    let word = |image: &[u8], offset: usize| -> Result<u32> {
        Ok(u32::from_le_bytes(
            image.get(offset..offset + 4).ok_or(INVALID)?.try_into()?,
        ))
    };
    let long = |image: &[u8], offset: usize| -> Result<u64> {
        Ok(u64::from_le_bytes(
            image.get(offset..offset + 8).ok_or(INVALID)?.try_into()?,
        ))
    };
    if !image.starts_with(&MAGIC_64) {
        return Err("not a 64-bit Mach-O image".into());
    }
    let mut signature = None;
    let mut linkedit = None;
    let mut offset = HEADER_SIZE;
    for _ in 0..word(&image, 16)? {
        let length = word(&image, offset + 4)? as usize;
        if length < 8 {
            return Err(INVALID.into());
        }
        match word(&image, offset)? {
            LC_CODE_SIGNATURE if signature.replace(offset).is_some() => {
                return Err("two code signatures in one Mach-O image".into());
            }
            LC_SEGMENT_64 if image.get(offset + 8..offset + 24) == Some(LINKEDIT) => {
                linkedit = Some(offset);
            }
            _ => {}
        }
        offset = offset.checked_add(length).ok_or(INVALID)?;
    }
    let Some(signature) = signature else {
        return Ok(image);
    };
    let linkedit = linkedit.ok_or("a signed Mach-O image without a __LINKEDIT segment")?;
    let start = u64::from(word(&image, signature + 8)?);
    let end = start + u64::from(word(&image, signature + 12)?);
    let segment = long(&image, linkedit + 40)?
        .checked_add(long(&image, linkedit + 48)?)
        .ok_or(INVALID)?;
    if end != image.len() as u64 || segment != end || start < offset as u64 {
        return Err("the code signature is not the end of the Mach-O image".into());
    }
    image.truncate(usize::try_from(start)?);
    image[signature + 12..signature + 16].fill(0);
    image[linkedit + 32..linkedit + 40].fill(0);
    image[linkedit + 48..linkedit + 56].fill(0);
    Ok(image)
}

/// A packed `xxxx.yy.zz` version, as load commands store it.
#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub(crate) struct Version(pub u32);

impl Version {
    /// `major.minor`, or `major.minor.patch` when the patch is not zero.
    pub(crate) fn parse(text: &str) -> Option<Self> {
        let mut parts = text.split('.');
        let mut number = |limit: u32| -> Option<u32> {
            match parts.next() {
                None => Some(0),
                Some(part)
                    if !part.is_empty() && part.bytes().all(|byte| byte.is_ascii_digit()) =>
                {
                    part.parse().ok().filter(|value| *value <= limit)
                }
                Some(_) => None,
            }
        };
        let (major, minor, patch) = (number(0xffff)?, number(0xff)?, number(0xff)?);
        if parts.next().is_some() || !text.contains('.') {
            return None;
        }
        Some(Self(major << 16 | minor << 8 | patch))
    }
}

impl std::fmt::Display for Version {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let (major, minor, patch) = (self.0 >> 16, (self.0 >> 8) & 0xff, self.0 & 0xff);
        if patch == 0 {
            write!(formatter, "{major}.{minor}")
        } else {
            write!(formatter, "{major}.{minor}.{patch}")
        }
    }
}

#[derive(Debug, Eq, PartialEq)]
pub(crate) struct MachO {
    pub cpu: u32,
    /// The deployment target: the oldest macOS the code runs on.
    pub minimum: Option<Version>,
    pub sdk: Option<Version>,
    /// Install names of the libraries and frameworks the code loads.
    pub libraries: Vec<String>,
    /// The end of the last segment or code signature, from the start of the
    /// slice.
    pub extent: u64,
}

impl MachO {
    /// Every slice of a file, in the order the file lists them.
    pub(crate) fn read_all(path: &Path) -> Result<Vec<(Slice, Self)>> {
        slices(path)?
            .into_iter()
            .map(|slice| {
                let image = Self::read(path, slice)?;
                if image.cpu != slice.cpu {
                    return Err(format!(
                        "{}: the universal header names another CPU than the slice",
                        path.display()
                    )
                    .into());
                }
                Ok((slice, image))
            })
            .collect()
    }

    fn read(path: &Path, slice: Slice) -> Result<Self> {
        let invalid = || {
            format!(
                "{} has an invalid Mach-O load command table",
                path.display()
            )
        };
        let mut file = File::open(path).map_err(|error| format!("{}: {error}", path.display()))?;
        file.seek(SeekFrom::Start(slice.offset))?;
        let mut header = [0_u8; HEADER_SIZE];
        file.read_exact(&mut header)
            .map_err(|_| format!("{} is not a 64-bit Mach-O executable", path.display()))?;
        if header[..4] != MAGIC_64 {
            return Err(format!("{} is not a 64-bit Mach-O executable", path.display()).into());
        }
        let word = |bytes: &[u8], offset: usize| -> Option<u32> {
            Some(u32::from_le_bytes(
                bytes.get(offset..offset + 4)?.try_into().ok()?,
            ))
        };
        let cpu = word(&header, 4).ok_or_else(invalid)?;
        let count = word(&header, 16).ok_or_else(invalid)?;
        let size = word(&header, 20).ok_or_else(invalid)?;
        if size > MAX_COMMANDS_SIZE
            || u64::from(count) * 8 > u64::from(size)
            || HEADER_SIZE as u64 + u64::from(size) > slice.size
        {
            return Err(invalid().into());
        }
        let mut commands = vec![0_u8; size as usize];
        file.read_exact(&mut commands)?;
        let mut result = Self {
            cpu,
            minimum: None,
            sdk: None,
            libraries: Vec::new(),
            extent: HEADER_SIZE as u64 + u64::from(size),
        };
        let mut offset = 0_usize;
        for _ in 0..count {
            let kind = word(&commands, offset).ok_or_else(invalid)?;
            let length = word(&commands, offset + 4).ok_or_else(invalid)? as usize;
            let Some(command) = commands.get(offset..offset.saturating_add(length)) else {
                return Err(invalid().into());
            };
            if length < 8 {
                return Err(invalid().into());
            }
            match kind {
                LC_BUILD_VERSION => {
                    if length < 24 {
                        return Err(invalid().into());
                    }
                    if word(command, 8) == Some(PLATFORM_MACOS) && result.minimum.is_none() {
                        result.minimum = word(command, 12).map(Version);
                        result.sdk = word(command, 16).map(Version);
                    }
                }
                // Apple's linker uses this command for older Intel
                // deployment targets; it records the SDK too.
                LC_VERSION_MIN_MACOSX => {
                    if length != 16 {
                        return Err(invalid().into());
                    }
                    if result.minimum.is_none() {
                        result.minimum = word(command, 8).map(Version);
                        result.sdk = word(command, 12).map(Version);
                    }
                }
                LC_LOAD_DYLIB | LC_LOAD_WEAK_DYLIB | LC_REEXPORT_DYLIB | LC_LAZY_LOAD_DYLIB
                | LC_LOAD_UPWARD_DYLIB => {
                    let name = word(command, 8).ok_or_else(invalid)? as usize;
                    let bytes = command.get(name..).ok_or_else(invalid)?;
                    let end = bytes
                        .iter()
                        .position(|byte| *byte == 0)
                        .ok_or_else(invalid)?;
                    result
                        .libraries
                        .push(String::from_utf8(bytes[..end].to_vec()).map_err(|_| invalid())?);
                }
                LC_SEGMENT_64 => {
                    let long = |at: usize| -> Option<u64> {
                        Some(u64::from_le_bytes(
                            command.get(at..at + 8)?.try_into().ok()?,
                        ))
                    };
                    let (start, size) = long(40).zip(long(48)).ok_or_else(invalid)?;
                    let end = start.checked_add(size).ok_or_else(invalid)?;
                    result.extent = result.extent.max(end);
                }
                LC_CODE_SIGNATURE => {
                    let (start, size) = word(command, 8)
                        .zip(word(command, 12))
                        .ok_or_else(invalid)?;
                    result.extent = result.extent.max(u64::from(start) + u64::from(size));
                }
                _ => {}
            }
            offset += length;
        }
        Ok(result)
    }
}

/// Whether a library is in macOS's own locations, rather than something a
/// user would have to install. It does not tell which release added it.
pub(crate) fn system_library(name: &str) -> bool {
    (name.starts_with("/usr/lib/") || name.starts_with("/System/Library/"))
        && !name.contains("/../")
}

/// Synthetic Mach-O files for the tests of the packager and the verifier.
#[cfg(test)]
pub(crate) mod fixtures {
    use super::*;

    fn words(words: &[u32]) -> Vec<u8> {
        words.iter().flat_map(|word| word.to_le_bytes()).collect()
    }

    /// An image for macOS 11.0 that holds `code`, signed with `signature`
    /// at its end, as the linker and codesign lay it out.
    pub(crate) fn signed(cpu: u32, code: &[u8], signature: &[u8]) -> Vec<u8> {
        signed_for(cpu, 0x000b_0000, code, signature)
    }

    /// The same for the minimum macOS `minimum`, encoded as in the load
    /// command (`0x000f_0000` for 15.0).
    pub(crate) fn signed_for(cpu: u32, minimum: u32, code: &[u8], signature: &[u8]) -> Vec<u8> {
        const COMMANDS: usize = 24 + 72 + 16;
        let start = (HEADER_SIZE + COMMANDS) as u64;
        let code_end = start + code.len() as u64;
        let linkedit = code.len() as u64 + signature.len() as u64;
        let subtype = if cpu == CPU_X86_64 { 3 } else { 0 };
        let mut image = words(&[0xfeed_facf, cpu, subtype, 2, 3, COMMANDS as u32, 0, 0]);
        image.extend(words(&[
            LC_BUILD_VERSION,
            24,
            PLATFORM_MACOS,
            minimum,
            0x001a_0200,
            0,
        ]));
        image.extend(words(&[LC_SEGMENT_64, 72]));
        image.extend(b"__LINKEDIT\0\0\0\0\0\0");
        for value in [0, linkedit.next_multiple_of(0x4000), start, linkedit] {
            image.extend(value.to_le_bytes());
        }
        image.extend(words(&[1, 1, 0, 0]));
        image.extend(words(&[
            LC_CODE_SIGNATURE,
            16,
            code_end as u32,
            signature.len() as u32,
        ]));
        image.extend(code);
        image.extend(signature);
        image
    }

    /// A universal file of the given images, as `lipo -create` writes it.
    pub(crate) fn universal(images: &[Vec<u8>]) -> Vec<u8> {
        const ALIGNMENT: usize = 64;
        let mut file = FAT_MAGIC.to_vec();
        file.extend((images.len() as u32).to_be_bytes());
        let mut offset = FAT_HEADER_SIZE + images.len() * FAT_ARCH_SIZE;
        let mut body = Vec::new();
        for image in images {
            let start = offset.next_multiple_of(ALIGNMENT);
            body.resize(body.len() + start - offset, 0);
            body.extend(image);
            offset = start + image.len();
            file.extend(image[4..8].iter().rev());
            file.extend(image[8..12].iter().rev());
            for word in [start as u32, image.len() as u32, 6] {
                file.extend(word.to_be_bytes());
            }
        }
        file.extend(body);
        file
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A Mach-O header with the given load commands.
    pub(crate) fn fixture(cpu: u32, commands: &[Vec<u8>]) -> Vec<u8> {
        let size: usize = commands.iter().map(Vec::len).sum();
        let mut bytes = vec![0_u8; HEADER_SIZE];
        bytes[..4].copy_from_slice(&MAGIC_64);
        bytes[4..8].copy_from_slice(&cpu.to_le_bytes());
        bytes[16..20].copy_from_slice(&(commands.len() as u32).to_le_bytes());
        bytes[20..24].copy_from_slice(&(size as u32).to_le_bytes());
        for command in commands {
            bytes.extend_from_slice(command);
        }
        bytes
    }

    pub(crate) fn build_version(minimum: u32, sdk: u32) -> Vec<u8> {
        [LC_BUILD_VERSION, 24, PLATFORM_MACOS, minimum, sdk, 0]
            .iter()
            .flat_map(|word| word.to_le_bytes())
            .collect()
    }

    pub(crate) fn load(name: &str) -> Vec<u8> {
        let mut command = Vec::new();
        let padded = (24 + name.len() + 1).next_multiple_of(8);
        for word in [LC_LOAD_DYLIB, padded as u32, 24, 2, 0x10000, 0x10000] {
            command.extend_from_slice(&word.to_le_bytes());
        }
        command.extend_from_slice(name.as_bytes());
        command.resize(padded, 0);
        command
    }

    fn read(path: &Path) -> Result<MachO> {
        let mut images = MachO::read_all(path)?;
        assert_eq!(images.len(), 1);
        Ok(images.remove(0).1)
    }

    #[test]
    fn versions_parse_and_print_as_apple_writes_them() {
        assert_eq!(Version::parse("11.0"), Some(Version(0x000b_0000)));
        assert_eq!(Version::parse("10.15.7"), Some(Version(0x000a_0f07)));
        assert_eq!(Version(0x000b_0000).to_string(), "11.0");
        assert_eq!(Version(0x000a_0f07).to_string(), "10.15.7");
        for invalid in ["", "11", "11.", "11.0.0.0", "eleven.0", "11.256", "-1.0"] {
            assert_eq!(Version::parse(invalid), None, "{invalid}");
        }
    }

    #[test]
    fn the_reader_finds_the_target_sdk_and_libraries() -> Result<()> {
        let directory = crate::release::unpack::Directory::new()?;
        let path = directory.0.join("arcforge");
        let bytes = fixture(
            CPU_ARM64,
            &[
                load("/usr/lib/libSystem.B.dylib"),
                build_version(0x000b_0000, 0x001a_0200),
                load("/System/Library/Frameworks/AppKit.framework/Versions/C/AppKit"),
            ],
        );
        std::fs::write(&path, &bytes)?;
        let macho = read(&path)?;
        assert_eq!(macho.cpu, CPU_ARM64);
        assert_eq!(macho.minimum, Version::parse("11.0"));
        assert_eq!(macho.sdk, Version::parse("26.2"));
        assert_eq!(
            macho.libraries,
            [
                "/usr/lib/libSystem.B.dylib",
                "/System/Library/Frameworks/AppKit.framework/Versions/C/AppKit"
            ]
        );
        assert!(macho.libraries.iter().all(|name| system_library(name)));
        // A table longer than the file, or a command past its end.
        let mut truncated = bytes.clone();
        truncated.truncate(bytes.len() - 4);
        std::fs::write(&path, &truncated)?;
        assert!(read(&path).is_err());
        let mut overlong = bytes;
        overlong[HEADER_SIZE + 4..HEADER_SIZE + 8].copy_from_slice(&4096_u32.to_le_bytes());
        std::fs::write(&path, &overlong)?;
        assert!(read(&path).is_err());
        std::fs::write(&path, b"#!/bin/sh\n")?;
        assert!(read(&path).is_err());
        Ok(())
    }

    #[test]
    fn only_libraries_of_macos_itself_count_as_system() {
        assert!(system_library("/usr/lib/libc++.1.dylib"));
        assert!(system_library(
            "/System/Library/Frameworks/Security.framework/Versions/A/Security"
        ));
        for foreign in [
            "/opt/homebrew/lib/libzstd.1.dylib",
            "/usr/local/lib/liblzma.5.dylib",
            "@rpath/libarchive.dylib",
            "@executable_path/../Frameworks/x.dylib",
            "/usr/lib/../../opt/x.dylib",
        ] {
            assert!(!system_library(foreign), "{foreign}");
        }
    }
    #[test]
    fn a_universal_file_holds_exactly_the_targets_architectures() -> Result<()> {
        let directory = crate::release::unpack::Directory::new()?;
        let path = directory.0.join("arcforge");
        let intel = fixtures::signed(CPU_X86_64, b"intel code", b"signature");
        let arm = fixtures::signed(CPU_ARM64, b"arm code", b"signature");
        let verify = |bytes: &[u8], target: &str| -> Result<()> {
            std::fs::write(&path, bytes)?;
            verify_architectures(&path, target)
        };
        let refused = |bytes: &[u8], target: &str, expected: &str| {
            let error = verify(bytes, target)
                .err()
                .unwrap_or_else(|| panic!("accepted: {expected}"))
                .to_string();
            assert!(error.contains(expected), "{expected}: {error}");
        };
        let universal = crate::release::UNIVERSAL;
        let both = fixtures::universal(&[intel.clone(), arm.clone()]);
        verify(&both, universal)?;
        // The order of the slices does not matter.
        verify(
            &fixtures::universal(&[arm.clone(), intel.clone()]),
            universal,
        )?;
        verify(&both, universal)?;
        let images = MachO::read_all(&path)?;
        assert_eq!(images.len(), 2);
        for ((slice, image), original) in images.iter().zip([&intel, &arm]) {
            assert_eq!(slice.cpu, image.cpu);
            assert_eq!(image.minimum, Version::parse("11.0"));
            assert_eq!(image.extent, slice.size);
            assert_eq!(&read_slice(&path, *slice)?, original);
        }

        // One slice missing, also as a thin file, and one too many.
        refused(&intel, universal, "it holds x86_64");
        refused(
            &fixtures::universal(std::slice::from_ref(&arm)),
            universal,
            "it holds arm64",
        );
        refused(
            &fixtures::universal(&[intel.clone(), arm.clone(), arm.clone()]),
            universal,
            "it holds x86_64, arm64, arm64",
        );
        let mut powerpc = arm.clone();
        powerpc[4..8].copy_from_slice(&18_u32.to_le_bytes());
        refused(
            &fixtures::universal(&[intel.clone(), arm.clone(), powerpc]),
            universal,
            "CPU type 0x12",
        );
        // arm64e is another architecture, for which macOS prefers other code.
        let mut arm64e = arm.clone();
        arm64e[8..12].copy_from_slice(&0x8000_0002_u32.to_le_bytes());
        refused(
            &fixtures::universal(&[intel.clone(), arm64e]),
            universal,
            "arm64 subtype 2",
        );
        // A universal file is not a per-architecture one.
        refused(
            &both,
            "x86_64-apple-darwin",
            "is not a x86_64-apple-darwin executable",
        );
        verify(&intel, "x86_64-apple-darwin")?;

        // Headers that do not describe the file.
        refused(&both[..both.len() - 1], universal, "is truncated");
        refused(
            &[both.clone(), vec![0]].concat(),
            universal,
            "after its last slice",
        );
        let mut overlapping = both.clone();
        let first = overlapping[16..20].to_vec();
        overlapping[36..40].copy_from_slice(&first);
        refused(&overlapping, universal, "overlapping slices");
        let mut swapped = both.clone();
        swapped[8..12].copy_from_slice(&CPU_ARM64.to_be_bytes());
        swapped[12..16].fill(0);
        swapped[28..32].copy_from_slice(&CPU_X86_64.to_be_bytes());
        std::fs::write(&path, &swapped)?;
        let error = MachO::read_all(&path).unwrap_err().to_string();
        assert!(error.contains("another CPU"), "{error}");
        refused(&both[..20], universal, "truncated universal header");
        refused(
            &[0xca, 0xfe, 0xba, 0xbe, 0, 0, 1, 0],
            universal,
            "256 slices",
        );
        // 64-bit offsets: a Mach-O file, but not one ArcForge ships.
        refused(
            &[0xca, 0xfe, 0xba, 0xbf, 0, 0, 0, 2],
            universal,
            "not a 64-bit Mach-O",
        );
        assert!(is_macho(&path)?);
        std::fs::write(&path, b"notes")?;
        assert!(!is_macho(&path)?);
        std::fs::write(&path, b"")?;
        assert!(!is_macho(&path)?);
        Ok(())
    }

    #[test]
    fn signing_again_changes_only_what_the_comparison_ignores() -> Result<()> {
        let original = fixtures::signed(CPU_ARM64, b"the linked code", b"short");
        let again = fixtures::signed(CPU_ARM64, b"the linked code", &[7; 20_000]);
        assert_ne!(original.len(), again.len());
        let code = without_signature(original.clone())?;
        assert!(code.ends_with(b"the linked code"));
        assert_eq!(code, without_signature(again)?);

        // Any other byte counts: the code, and the load commands.
        let other = fixtures::signed(CPU_ARM64, b"the linked c0de", b"short");
        assert_ne!(code, without_signature(other)?);
        let mut minimum = original.clone();
        minimum[HEADER_SIZE + 12] ^= 1;
        assert_ne!(code, without_signature(minimum)?);

        // Bytes after the signature could hide a change.
        let mut trailing = original.clone();
        trailing.push(0);
        let error = without_signature(trailing).unwrap_err().to_string();
        assert!(error.contains("not the end"), "{error}");
        // An unsigned image compares as it is.
        let unsigned = fixture(CPU_ARM64, &[build_version(0x000b_0000, 0x001a_0200)]);
        assert_eq!(without_signature(unsigned.clone())?, unsigned);
        assert!(without_signature(b"text".to_vec()).is_err());
        Ok(())
    }
}
