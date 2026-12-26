//! What differs between the releases of Inno Setup that ArcForge reads.
//!
//! The author's compiler names a release's data layout by an ID, and a new ID
//! means that a record changed. This is the one description of all of them.
//! It follows the structure units of Inno Setup at the tags 5.5.0 to 7.1.1;
//! `THIRD_PARTY_NOTICES.md` has their license.
use super::super::digest::Algorithm;
use super::{ArchiveError, bad, unsupported};

/// The bytes before the version in an ID, and the room an ID has.
const PREFIX: &str = "Inno Setup Setup Data (";
pub(super) const ID_BYTES: u64 = 64;

/// A data layout, by the release that brought it.
#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub(super) enum Release {
    V5_5_0,
    V5_5_6,
    V5_5_7,
    V6_0_0,
    V6_1_0,
    V6_3_0,
    V6_4_0,
    V6_4_2,
    V6_4_3,
    V6_5_0,
    V6_5_2,
    V6_6_0,
    V6_6_1,
    V6_7_0,
    V7_0_0_1,
    V7_0_0_3,
    V7_1_1,
}
use Release::*;

const RELEASES: [(&str, Release); 17] = [
    ("5.5.0", V5_5_0),
    ("5.5.6", V5_5_6),
    ("5.5.7", V5_5_7),
    ("6.0.0", V6_0_0),
    ("6.1.0", V6_1_0),
    ("6.3.0", V6_3_0),
    ("6.4.0.1", V6_4_0),
    ("6.4.2", V6_4_2),
    ("6.4.3", V6_4_3),
    ("6.5.0", V6_5_0),
    ("6.5.2", V6_5_2),
    ("6.6.0", V6_6_0),
    ("6.6.1", V6_6_1),
    ("6.7.0", V6_7_0),
    ("7.0.0.1", V7_0_0_1),
    ("7.0.0.3", V7_0_0_3),
    ("7.1.1", V7_1_1),
];

/// The kinds of records, in the order the header counts them. All but the
/// locations follow the header in this order.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum Section {
    Languages,
    Messages,
    Permissions,
    Types,
    Components,
    Tasks,
    Folders,
    SignatureKeys,
    Files,
    Locations,
    Icons,
    IniEntries,
    RegistryEntries,
    InstallDelete,
    UninstallDelete,
    Run,
    UninstallRun,
}

impl Section {
    pub(super) const ALL: [Self; 17] = [
        Self::Languages,
        Self::Messages,
        Self::Permissions,
        Self::Types,
        Self::Components,
        Self::Tasks,
        Self::Folders,
        Self::SignatureKeys,
        Self::Files,
        Self::Locations,
        Self::Icons,
        Self::IniEntries,
        Self::RegistryEntries,
        Self::InstallDelete,
        Self::UninstallDelete,
        Self::Run,
        Self::UninstallRun,
    ];

    /// What Info calls the actions of a section that has no files. `None`
    /// for what only describes the setup itself.
    pub(super) const fn actions(self) -> Option<&'static str> {
        Some(match self {
            Self::Folders => "folders",
            Self::Icons => "shortcuts",
            Self::IniEntries => "INI entries",
            Self::RegistryEntries => "registry entries",
            Self::InstallDelete | Self::UninstallDelete => "deletions",
            Self::Run | Self::UninstallRun => "programs to run",
            _ => return None,
        })
    }
}

/// How the setup data checks and derives passwords.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum PasswordFields {
    /// A salted SHA-1, and ARC4 for the files.
    Sha1,
    /// PBKDF2 and XChaCha20, with the values in the header.
    Derived,
    /// The same, with the values in a record of their own before the header,
    /// which can be encrypted too.
    Separate,
}

/// The bits of a file location's flags.
#[derive(Clone, Copy)]
pub(super) struct LocationFlags {
    pub version: u16,
    pub utc: u16,
    pub calls: u16,
    pub encrypted: u16,
    pub compressed: u16,
}

#[derive(Clone, Copy, Debug)]
pub(super) struct Layout {
    pub release: Release,
    /// Strings are UTF-16. The builds up to 5.6.1 without Unicode keep them
    /// in the code page of the computer that made the installer.
    pub unicode: bool,
}

impl Layout {
    /// The layout that `id` names.
    pub(super) fn of(id: &[u8]) -> Result<Self, ArchiveError> {
        // Old extended editions put their own name first.
        if ![&b"Inno Setup"[..], b"My Inno Setup Extensions"]
            .iter()
            .any(|name| id.starts_with(name))
        {
            return Err(bad("missing setup signature"));
        }
        let text: String = id
            .iter()
            .take_while(|byte| **byte != 0)
            .map(|byte| char::from(*byte))
            .collect();
        let unknown = || {
            unsupported(&format!(
                "the setup data is “{}”. ArcForge reads the layouts 5.5.0 to 7.1.1",
                text.trim_end().escape_debug()
            ))
        };
        let (version, mark) = text
            .strip_prefix(PREFIX)
            .and_then(|rest| rest.split_once(')'))
            .ok_or_else(unknown)?;
        let unicode = match mark {
            "" => false,
            " (u)" | " (U)" => true,
            _ => return Err(unknown()),
        };
        let release = RELEASES
            .iter()
            .find(|(name, _)| *name == version)
            .map(|(_, release)| *release)
            // The mark ended with the builds that did not need it.
            .filter(|release| unicode == (V6_0_0..V6_3_0).contains(release) || *release < V6_0_0)
            .ok_or_else(unknown)?;
        Ok(Self {
            release,
            unicode: unicode || release >= V6_0_0,
        })
    }

    pub(super) fn label(self) -> String {
        let name = RELEASES
            .iter()
            .find(|(_, release)| *release == self.release)
            .map_or("", |(name, _)| name);
        let build = match (self.unicode, self.release < V6_0_0) {
            (false, _) => " ANSI",
            (true, true) => " Unicode",
            (true, false) => "",
        };
        format!("Inno Setup {name}{build}")
    }

    fn since(self, release: Release) -> bool {
        self.release >= release
    }

    /// The width of the stored size in front of a table.
    pub(super) fn wide_blocks(self) -> bool {
        self.since(V6_7_0)
    }

    pub(super) fn has(self, section: Section) -> bool {
        section != Section::SignatureKeys || self.since(V6_5_0)
    }

    /// The number of strings that start a record, and of the bytes after
    /// them. Files and their locations are read field by field instead.
    pub(super) fn record(self, section: Section) -> (usize, usize) {
        match section {
            Section::Languages if self.since(V6_6_0) => (8, 19),
            Section::Languages if self.unicode => (10, 21),
            Section::Languages => (10, 25),
            Section::Messages => (2, 4),
            Section::Permissions => (1, 0),
            Section::Types => (4, 30),
            Section::Components => (5, if self.since(V6_7_0) { 39 } else { 42 }),
            Section::Tasks => (6, if self.since(V6_7_0) { 23 } else { 26 }),
            Section::Folders => (7, 27),
            Section::SignatureKeys => (3, 0),
            Section::Files => (self.file_strings(), self.file_bytes()),
            Section::Locations => (0, self.location_bytes()),
            Section::Icons => (13, if self.since(V6_1_0) { 48 } else { 32 }),
            Section::IniEntries => (10, 21),
            Section::RegistryEntries => (9, if self.since(V7_0_0_3) { 30 } else { 29 }),
            Section::InstallDelete | Section::UninstallDelete => (7, 21),
            Section::Run | Section::UninstallRun => match self.release {
                release if release >= V7_0_0_3 => (14, 28),
                V7_0_0_1 => (14, 27),
                _ => (13, 27),
            },
        }
    }

    // The header ---------------------------------------------------------

    pub(super) fn header_strings(self) -> usize {
        match self.release {
            V5_5_0 => 27,
            V5_5_6 | V5_5_7 => 28,
            V6_0_0 | V6_1_0 => 30,
            V6_3_0 | V6_4_0 => 32,
            V6_4_2 | V6_4_3 => 33,
            V6_5_0 | V6_5_2 | V6_6_0 | V6_6_1 => 34,
            V6_7_0 | V7_0_0_1 | V7_0_0_3 => 39,
            V7_1_1 => 38,
        }
    }

    /// The string that names the 7-Zip library, which is stored when it is
    /// not empty.
    pub(super) fn library_string(self) -> Option<usize> {
        match self.release {
            V7_1_1 => Some(32),
            release if release >= V6_5_0 => Some(33),
            _ => None,
        }
    }

    /// Bytes between the counts and the two Windows versions.
    pub(super) fn after_counts(self) -> usize {
        if self.since(V7_0_0_3) { 4 } else { 0 }
    }

    /// Bytes of colors and wizard settings after the Windows versions.
    pub(super) fn wizard_bytes(self) -> usize {
        match self.release {
            V5_5_0 | V5_5_6 => 12,
            V5_5_7 => 9,
            V6_0_0 | V6_1_0 | V6_3_0 | V6_5_2 => 18,
            V6_4_0 | V6_4_2 | V6_4_3 | V6_5_0 => 10,
            V6_6_0 => 26,
            V6_6_1 => 27,
            V6_7_0 | V7_0_0_1 | V7_0_0_3 | V7_1_1 => 37,
        }
    }

    pub(super) fn password(self) -> PasswordFields {
        match self.release {
            release if release >= V6_5_0 => PasswordFields::Separate,
            release if release >= V6_4_0 => PasswordFields::Derived,
            _ => PasswordFields::Sha1,
        }
    }

    /// Bytes between the number of files per disk and the compression method.
    pub(super) fn before_method(self) -> usize {
        if self.since(V6_0_0) { 6 } else { 5 }
    }

    /// Bytes between the compression method and the options.
    pub(super) fn after_method(self) -> usize {
        if self.since(V6_3_0) { 10 } else { 12 }
    }

    pub(super) fn header_options(self) -> usize {
        match self.release {
            release if release >= V6_7_0 => 8,
            V6_3_0 => 7,
            _ => 6,
        }
    }

    /// The option "setup asks for a password".
    pub(super) fn password_option(self) -> usize {
        if self.since(V6_4_0) { 6 } else { 10 }
    }

    /// The option "files are encrypted".
    pub(super) fn encryption_option(self) -> Option<usize> {
        match self.release {
            release if release >= V6_5_0 => None,
            release if release >= V6_4_0 => Some(31),
            release if release >= V6_0_0 => Some(36),
            _ => Some(37),
        }
    }

    /// The images after the last record: how many lists there are. The
    /// layout 5.5.7 was used with one image each and, from 5.6.0 on, with
    /// lists.
    pub(super) fn image_lists(self) -> usize {
        match self.release {
            release if release >= V6_7_0 => 6,
            release if release >= V6_6_0 => 4,
            _ => 2,
        }
    }

    pub(super) fn counts_images(self) -> bool {
        self.since(V5_5_7)
    }

    pub(super) fn single_images(self) -> bool {
        self.release <= V5_5_7
    }

    /// Whether the library that decrypts is stored with encrypted files.
    pub(super) fn stores_decryption_library(self) -> bool {
        self.release < V6_4_0
    }

    // Files --------------------------------------------------------------

    pub(super) fn file_strings(self) -> usize {
        if self.since(V6_5_0) { 16 } else { 10 }
    }

    /// Bytes of a digest for a download, before the Windows versions.
    pub(super) fn file_verification(self) -> usize {
        if self.since(V6_5_0) { 33 } else { 0 }
    }

    /// The program that a file is for has a field of its own.
    pub(super) fn file_bitness(self) -> bool {
        self.since(V7_0_0_3)
    }

    pub(super) fn file_options(self) -> usize {
        match self.release {
            release if release >= V6_7_0 => 8,
            release if release >= V6_5_0 => 5,
            _ => 4,
        }
    }

    fn file_bytes(self) -> usize {
        self.file_verification() + 38 + usize::from(self.file_bitness()) + self.file_options() + 1
    }

    // Locations ----------------------------------------------------------

    pub(super) fn wide_offsets(self) -> bool {
        self.since(V6_5_2)
    }

    pub(super) fn digest(self) -> (Algorithm, usize) {
        if self.since(V6_4_0) {
            (Algorithm::Sha256, 32)
        } else {
            (Algorithm::Sha1, 20)
        }
    }

    /// The width of the flags, and of what follows them.
    pub(super) fn location_flags(self) -> (usize, usize, LocationFlags) {
        if self.since(V6_4_3) {
            let flags = LocationFlags {
                version: 1,
                utc: 1 << 1,
                calls: 1 << 2,
                encrypted: 1 << 3,
                compressed: 1 << 4,
            };
            return (1, 0, flags);
        }
        let flags = LocationFlags {
            version: 1,
            utc: 1 << 2,
            calls: 1 << 4,
            encrypted: 1 << 6,
            compressed: 1 << 7,
        };
        (2, usize::from(self.since(V6_3_0)), flags)
    }

    pub(super) fn location_bytes(self) -> usize {
        let (flags, after, _) = self.location_flags();
        let offset = if self.wide_offsets() { 8 } else { 4 };
        8 + offset + 24 + self.digest().1 + 16 + flags + after
    }

    /// The first bytes of a data file, and whether its length after them is
    /// eight bytes.
    pub(super) fn slice(self) -> (&'static [u8; 8], bool) {
        if self.since(V6_5_2) {
            (b"idskb32\x1a", true)
        } else {
            (b"idska32\x1a", false)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn id(text: &str) -> [u8; 64] {
        let mut id = [0; 64];
        id[..text.len()].copy_from_slice(text.as_bytes());
        id
    }

    #[test]
    fn an_id_names_the_release_and_the_build() {
        for (text, label) in [
            ("(5.5.0)", "Inno Setup 5.5.0 ANSI"),
            ("(5.5.7) (u)", "Inno Setup 5.5.7 Unicode"),
            ("(5.5.7) (U)", "Inno Setup 5.5.7 Unicode"),
            ("(6.1.0) (u)", "Inno Setup 6.1.0"),
            ("(6.4.0.1)", "Inno Setup 6.4.0.1"),
            ("(7.1.1)", "Inno Setup 7.1.1"),
        ] {
            let layout = Layout::of(&id(&format!("Inno Setup Setup Data {text}"))).unwrap();
            assert_eq!(layout.label(), label);
        }
    }

    #[test]
    fn an_unknown_release_is_named() {
        for text in [
            "Inno Setup Setup Data (5.4.2) (u)",
            "Inno Setup Setup Data (4.0.0a)",
            "Inno Setup Setup Data (6.0.0)",
            "Inno Setup Setup Data (7.2.0)",
            "Inno Setup Setup Data (3.0.3) with ISX (3.0.0)",
            "My Inno Setup Extensions Setup Data (3.0.4)",
            "Inno Setup Messages (5.5.3)",
        ] {
            let error = Layout::of(&id(text)).unwrap_err();
            assert!(
                matches!(&error, ArchiveError::Unsupported(why) if why.contains(text)),
                "{error:?}"
            );
        }
        assert!(matches!(
            Layout::of(&id("rDlPtS")),
            Err(ArchiveError::InvalidArchive(_))
        ));
    }
}
