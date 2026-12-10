//! What a packaged 64-bit Mach-O executable says about where it runs: its
//! CPU, the oldest macOS it runs on, the SDK it was linked against and the
//! libraries it loads. Read from the load commands without Apple's tools,
//! so the release check can inspect macOS bundles on any host.

use std::fs::File;
use std::io::Read;
use std::path::Path;

use crate::Result;

const MAGIC_64: [u8; 4] = [0xcf, 0xfa, 0xed, 0xfe];
const HEADER_SIZE: usize = 32;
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
    /// The end of the last segment or code signature in the file.
    pub extent: u64,
}

impl MachO {
    pub(crate) fn read(path: &Path) -> Result<Self> {
        let invalid = || {
            format!(
                "{} has an invalid Mach-O load command table",
                path.display()
            )
        };
        let mut file = File::open(path).map_err(|error| format!("{}: {error}", path.display()))?;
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
            || HEADER_SIZE as u64 + u64::from(size) > file.metadata()?.len()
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
        let macho = MachO::read(&path)?;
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
        assert!(MachO::read(&path).is_err());
        let mut overlong = bytes;
        overlong[HEADER_SIZE + 4..HEADER_SIZE + 8].copy_from_slice(&4096_u32.to_le_bytes());
        std::fs::write(&path, &overlong)?;
        assert!(MachO::read(&path).is_err());
        std::fs::write(&path, b"#!/bin/sh\n")?;
        assert!(MachO::read(&path).is_err());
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
}
