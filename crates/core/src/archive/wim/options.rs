//! The choices for a new WIM, in every build: the create command and presets
//! name them also where WIM is left out.

use serde::Serialize;

/// How a new WIM compresses its data, each chunk of 32 KiB alone.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum WimCompression {
    /// Data as it is.
    Stored,
    /// Faster to write and read than LZX, and larger.
    Xpress,
    /// What DISM writes with `/Compress:max`.
    #[default]
    Lzx,
}

impl WimCompression {
    pub const ALL: [Self; 3] = [Self::Lzx, Self::Xpress, Self::Stored];

    /// The name options and presets use.
    pub const fn id(self) -> &'static str {
        match self {
            Self::Stored => "stored",
            Self::Xpress => "xpress",
            Self::Lzx => "lzx",
        }
    }

    pub const fn label(self) -> &'static str {
        match self {
            Self::Stored => "Stored",
            Self::Xpress => "XPRESS",
            Self::Lzx => "LZX",
        }
    }

    pub fn from_id(id: &str) -> Option<Self> {
        Self::ALL
            .into_iter()
            .find(|compression| compression.id() == id)
    }
}

/// What a new WIM is written with.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Serialize)]
pub struct WimWriteOptions {
    pub compression: WimCompression,
}
