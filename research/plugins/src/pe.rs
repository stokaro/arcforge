//! The processor a Windows library is for, read from its header without
//! loading it.

use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Machine {
    X86,
    X86_64,
    Aarch64,
}

impl Machine {
    /// The machine this code is built for.
    pub const CURRENT: Option<Self> = if cfg!(target_arch = "x86") {
        Some(Self::X86)
    } else if cfg!(target_arch = "x86_64") {
        Some(Self::X86_64)
    } else if cfg!(target_arch = "aarch64") {
        Some(Self::Aarch64)
    } else {
        None
    };

    /// As Rust names it.
    pub const fn name(self) -> &'static str {
        match self {
            Self::X86 => "x86",
            Self::X86_64 => "x86_64",
            Self::Aarch64 => "aarch64",
        }
    }
}

const IS_LIBRARY: u16 = 0x2000;

pub fn library_machine(file: &[u8]) -> Result<Machine, String> {
    let not = || "it is not a Windows library".to_owned();
    let word = |at: usize| {
        let bytes = file.get(at..at.checked_add(2)?)?;
        Some(u16::from_le_bytes([bytes[0], bytes[1]]))
    };
    if !file.starts_with(b"MZ") {
        return Err(not());
    }
    let (low, high) = (word(0x3c).ok_or_else(not)?, word(0x3e).ok_or_else(not)?);
    let header = usize::from(high) << 16 | usize::from(low);
    if file
        .get(header..)
        .is_none_or(|rest| !rest.starts_with(b"PE\0\0"))
    {
        return Err(not());
    }
    if word(header + 22).ok_or_else(not)? & IS_LIBRARY == 0 {
        return Err(not());
    }
    match word(header + 4).ok_or_else(not)? {
        0x014c => Ok(Machine::X86),
        0x8664 => Ok(Machine::X86_64),
        0xaa64 => Ok(Machine::Aarch64),
        other => Err(format!(
            "it is for the machine {other:#06x}, which has no worker"
        )),
    }
}
