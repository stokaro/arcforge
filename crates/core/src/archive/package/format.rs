//! Format names and support records, without the package readers.

/// The provider of the archive formats, in descriptors and support records.
pub const CONTAINER_PROVIDER: &str = "container-rs";
/// The provider of the package formats.
pub const PACKAGE_PROVIDER: &str = "package-rs";

/// A format of this module. The IDs are the support record IDs in
/// `docs/formats.md`.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum PackageFormat {
    Ar,
    Cpio,
    Xar,
    Deb,
    Rpm,
    Pkg,
    Nsis,
}

impl PackageFormat {
    pub const ALL: [Self; 7] = [
        Self::Ar,
        Self::Cpio,
        Self::Xar,
        Self::Deb,
        Self::Rpm,
        Self::Pkg,
        Self::Nsis,
    ];

    pub const fn id(self) -> &'static str {
        match self {
            Self::Ar => "ar",
            Self::Cpio => "cpio",
            Self::Xar => "xar",
            Self::Deb => "deb",
            Self::Rpm => "rpm",
            Self::Pkg => "pkg",
            Self::Nsis => "nsis",
        }
    }

    pub const fn label(self) -> &'static str {
        match self {
            Self::Ar => "AR",
            Self::Cpio => "CPIO",
            Self::Xar => "XAR",
            Self::Deb => "DEB",
            Self::Rpm => "RPM",
            Self::Pkg => "PKG",
            Self::Nsis => "NSIS installer",
        }
    }

    /// Whether the format is a package: files to install, with data about
    /// them, in a container format of its own.
    pub const fn is_package(self) -> bool {
        matches!(self, Self::Deb | Self::Rpm | Self::Pkg | Self::Nsis)
    }

    /// Whether a part that is decoded from its start holds several entries.
    pub const fn solid(self) -> bool {
        !matches!(self, Self::Ar | Self::Xar)
    }

    pub fn from_id(id: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|format| format.id() == id)
    }
}
