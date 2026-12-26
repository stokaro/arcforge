//! The header and the records of the setup data. Strings with their lengths
//! start each record, and fields of a fixed width follow.
use std::ops::Range;

use super::super::model::{CodePage, Item, Kind};
use super::chunks::Codec;
use super::code_page;
use super::layout::{Layout, PasswordFields, Section};
use super::names::Strings;
use super::protection::Check;
use super::{ArchiveError, Opening, bad, u32_at, unsupported};

/// The bytes of the encryption record that stands in front of the header.
pub(super) const ENCRYPTION_BYTES: u64 = 49;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum Encrypts {
    Nothing,
    Files,
    /// The header and the file list too.
    Everything,
}

/// What the installer encrypts, and how it checks a password.
#[derive(Clone, Copy, Debug)]
pub(super) struct Encryption {
    pub encrypts: Encrypts,
    pub check: Check,
}

pub(super) struct Setup {
    pub app: String,
    pub version: String,
    pub codec: Codec,
    pub locations: u32,
    pub slices_per_disk: u32,
    pub encryption: Encryption,
    pub asks_password: bool,
    /// The Windows versions that setup runs on, when it names any.
    pub windows: Option<String>,
    pub script: bool,
    /// What the names of a build without Unicode are most likely in.
    pub code_page: Option<CodePage>,
    /// Each file with data, and the number of its location.
    pub files: Vec<(Item, u32)>,
    /// All of them go to the application folder.
    pub in_app: bool,
    /// File entries whose data is not in the installer.
    pub absent: u64,
    /// What setup does besides copying files, with how many of each.
    pub actions: Vec<(&'static str, u64)>,
    /// The records after the files do not have the lengths of the layout.
    pub uneven: bool,
}

#[derive(Clone)]
struct Cursor<'a> {
    rest: &'a [u8],
}

impl<'a> Cursor<'a> {
    fn take(&mut self, count: usize) -> Result<&'a [u8], ArchiveError> {
        self.rest
            .split_off(..count)
            .ok_or_else(|| bad("a table ends inside a record"))
    }
    fn fixed<const N: usize>(&mut self) -> Result<[u8; N], ArchiveError> {
        let bytes = self.take(N)?;
        Ok(bytes.try_into().expect("taken with this length"))
    }
    fn number(&mut self) -> Result<u32, ArchiveError> {
        self.fixed().map(u32::from_le_bytes)
    }
    fn string(&mut self) -> Result<&'a [u8], ArchiveError> {
        let length = self.number()?;
        self.take(length as usize)
    }
    /// Pass over the strings of a record and give the bytes after them.
    fn record(&mut self, (strings, bytes): (usize, usize)) -> Result<&'a [u8], ArchiveError> {
        for _ in 0..strings {
            self.string()?;
        }
        self.take(bytes)
    }
}

fn bit(options: &[u8], number: usize) -> bool {
    options
        .get(number / 8)
        .is_some_and(|byte| byte >> (number % 8) & 1 == 1)
}

/// Read the record in front of the header, whose checksum was compared.
pub(super) fn encryption(record: &[u8]) -> Result<Encryption, ArchiveError> {
    let mut cursor = Cursor { rest: record };
    let encrypts = match cursor.fixed::<1>()? {
        [0] => Encrypts::Nothing,
        [1] => Encrypts::Files,
        [2] => Encrypts::Everything,
        _ => return Err(unsupported("unknown use of encryption")),
    };
    let salt = cursor.fixed()?;
    let iterations = cursor.number()?;
    let nonce = cursor.fixed()?;
    let test = cursor.fixed()?;
    Ok(Encryption {
        encrypts,
        check: Check::Derived {
            salt,
            iterations,
            nonce,
            test,
        },
    })
}

/// Read the first table: the header, the files and what else there is.
pub(super) fn parse(
    opening: &Opening<'_>,
    layout: Layout,
    outer: Option<Encryption>,
    bytes: &[u8],
) -> Result<Setup, ArchiveError> {
    let mut cursor = Cursor { rest: bytes };
    let texts = (0..layout.header_strings())
        .map(|_| cursor.string())
        .collect::<Result<Vec<_>, _>>()?;
    // The license, the texts before and after the installation, and the
    // compiled script.
    for _ in 0..3 {
        cursor.string()?;
    }
    let script = !cursor.string()?.is_empty();
    let lead = if layout.unicode {
        None
    } else {
        Some(cursor.take(32)?)
    };
    let mut counts = [0; Section::ALL.len()];
    for (count, section) in counts.iter_mut().zip(Section::ALL) {
        if layout.has(section) {
            *count = cursor.number()?;
        }
    }
    let count = |section: Section| counts[section as usize];
    cursor.take(layout.after_counts())?;
    let versions = Versions {
        from: cursor.fixed()?,
        below: cursor.fixed()?,
    };
    cursor.take(layout.wizard_bytes())?;
    let check = match layout.password() {
        PasswordFields::Sha1 => Some(Check::Sha1 {
            hash: cursor.fixed()?,
            salt: cursor.fixed()?,
            unicode: layout.unicode,
        }),
        PasswordFields::Derived => {
            let test = cursor.fixed()?;
            Some(Check::Derived {
                salt: cursor.fixed()?,
                iterations: cursor.number()?,
                nonce: cursor.fixed()?,
                test,
            })
        }
        PasswordFields::Separate => None,
    };
    // The space that setup needs besides the files.
    cursor.take(8)?;
    let slices_per_disk = cursor.number()?;
    cursor.take(layout.before_method())?;
    let codec = Codec::from_id(cursor.fixed::<1>()?[0])?;
    cursor.take(layout.after_method())?;
    let options = cursor.take(layout.header_options())?;
    let encryption = match (check, outer) {
        (Some(check), _) => Encryption {
            encrypts: match layout.encryption_option() {
                Some(option) if bit(options, option) => Encrypts::Files,
                _ => Encrypts::Nothing,
            },
            check,
        },
        (None, Some(outer)) => outer,
        (None, None) => return Err(bad("the encryption record is missing")),
    };

    opening.count_members(u64::from(count(Section::Files)))?;
    let stored = Section::ALL
        .into_iter()
        .filter(|section| *section != Section::Locations && layout.has(*section));
    let mut languages = Vec::new();
    let mut files = Vec::new();
    let mut in_app = true;
    let mut absent = 0;
    for section in stored.clone().take_while(|s| *s != Section::Files) {
        for _ in 0..count(section) {
            opening.check()?;
            let fields = cursor.record(layout.record(section))?;
            if section == Section::Languages && lead.is_some() {
                opening.charge(size_of::<(u32, u32)>() as u64)?;
                languages.push((u32_at(fields, 0), u32_at(fields, 4)));
            }
        }
    }
    let code_page = lead.map(|lead| code_page::guess(lead, &languages));
    let strings = Strings::new(layout, lead, code_page);
    for _ in 0..count(Section::Files) {
        opening.check()?;
        let offset = (bytes.len() - cursor.rest.len()) as u64;
        let Some(mut found) = file(opening, layout, &strings, versions, &mut cursor)? else {
            absent += 1;
            continue;
        };
        if found.location >= count(Section::Locations) {
            return Err(bad("a file names a location that does not exist"));
        }
        found.item.offset = offset;
        in_app &= found.in_app;
        files.push((found.item, found.location));
    }

    // Nothing after the files changes the list. What does not fit there is
    // worth a note and no more.
    let library = layout
        .library_string()
        .is_some_and(|index| !texts[index].is_empty());
    let libraries = usize::from(matches!(codec, Codec::Zip | Codec::Bzip))
        + usize::from(
            encryption.encrypts != Encrypts::Nothing && layout.stores_decryption_library(),
        )
        + usize::from(library);
    let mut rest = cursor;
    let mut walk = || -> Result<bool, ArchiveError> {
        for section in stored.clone().skip_while(|s| *s != Section::Files).skip(1) {
            for _ in 0..count(section) {
                opening.check()?;
                rest.record(layout.record(section))?;
            }
        }
        Ok(
            layout.single_images() && ends(opening, rest.clone(), 2 + libraries, 0)?
                || layout.counts_images()
                    && ends(opening, rest.clone(), libraries, layout.image_lists())?,
        )
    };
    let uneven = match walk() {
        Ok(even) => !even,
        Err(ArchiveError::InvalidArchive(_)) => true,
        Err(error) => return Err(error),
    };
    let mut actions: Vec<(&'static str, u64)> = Vec::new();
    for section in Section::ALL {
        if let Some(label) = section.actions().filter(|_| count(section) > 0) {
            let more = u64::from(count(section));
            match actions.iter_mut().find(|(known, _)| *known == label) {
                Some((_, number)) => *number += more,
                None => actions.push((label, more)),
            }
        }
    }
    Ok(Setup {
        app: strings.text(texts[0], &mut || opening.check())?,
        version: strings.text(texts[9], &mut || opening.check())?,
        codec,
        locations: count(Section::Locations),
        slices_per_disk,
        encryption,
        asks_password: bit(options, layout.password_option()),
        windows: versions.text(),
        script,
        code_page,
        files,
        in_app,
        absent,
        actions,
        uneven,
    })
}

/// Whether `lists` counted lists of images and `blobs` further strings are
/// all that is left. A count of -1 stands for the images of another list.
fn ends(
    opening: &Opening<'_>,
    mut cursor: Cursor<'_>,
    blobs: usize,
    lists: usize,
) -> Result<bool, ArchiveError> {
    let mut read = || -> Result<(), ArchiveError> {
        for _ in 0..lists {
            let count = cursor.number()?;
            for _ in 0..if count == u32::MAX { 0 } else { count } {
                opening.check()?;
                cursor.string()?;
            }
        }
        for _ in 0..blobs {
            cursor.string()?;
        }
        Ok(())
    };
    match read() {
        Ok(()) => Ok(cursor.rest.is_empty()),
        Err(ArchiveError::InvalidArchive(_)) => Ok(false),
        Err(error) => Err(error),
    }
}

/// A file entry whose data is in the installer.
struct Found {
    item: Item,
    location: u32,
    in_app: bool,
}

/// Read one file entry.
fn file(
    opening: &Opening<'_>,
    layout: Layout,
    strings: &Strings<'_>,
    setup: Versions,
    cursor: &mut Cursor<'_>,
) -> Result<Option<Found>, ArchiveError> {
    const DO_NOT_COPY: usize = 19;
    const FOR_32_BIT: usize = 26;
    const FOR_64_BIT: usize = 27;
    let mut texts: [&[u8]; 16] = [&[]; 16];
    for text in &mut texts[..layout.file_strings()] {
        *text = cursor.string()?;
    }
    let [
        _,
        destination,
        _,
        _,
        components,
        tasks,
        languages,
        check,
        ..,
    ] = texts;
    cursor.take(layout.file_verification())?;
    let versions = Versions {
        from: cursor.fixed()?,
        below: cursor.fixed()?,
    };
    let location = cursor.number()?;
    // Attributes, the size of an external file, and permissions.
    cursor.take(14)?;
    let bitness = if layout.file_bitness() {
        Some(cursor.fixed::<1>()?[0])
    } else {
        None
    };
    let options = cursor.take(layout.file_options())?;
    cursor.take(1)?;
    if location == u32::MAX {
        return Ok(None);
    }

    let conditions = [
        ("Destination", destination),
        ("Components", components),
        ("Tasks", tasks),
        ("Languages", languages),
        ("Check function", check),
    ];
    let taken: usize = conditions.iter().map(|(_, text)| text.len()).sum();
    // The name, the text of each condition for Info, and the place of each
    // brace while the constants are looked for.
    let braces = destination.iter().filter(|byte| **byte == b'{').count();
    opening
        .charge((2 * (destination.len() + taken) + braces * size_of::<Range<usize>>()) as u64)?;
    let mut poll = || opening.check();
    let path = strings.path(&strings.bytes(destination, &mut poll)?, &mut poll)?;
    let mut item = Item::new(path.names, Kind::File);
    item.utf8 = layout.unicode;
    let mut facts = Vec::new();
    for (label, text) in conditions {
        if label == "Destination" || !text.is_empty() {
            facts.push((label, strings.text(text, &mut poll)?));
        }
    }
    if let Some(versions) = versions.beside(setup).text() {
        facts.push(("Windows versions", versions));
    }
    let program = match bitness {
        Some(1) => Some("32-bit"),
        Some(2) => Some("64-bit"),
        Some(3) => Some("That of the computer"),
        Some(4) => Some("That of the setup program"),
        Some(_) => None,
        None if bit(options, FOR_32_BIT) => Some("32-bit"),
        None if bit(options, FOR_64_BIT) => Some("64-bit"),
        None => None,
    };
    if let Some(program) = program {
        facts.push(("Installed as", program.into()));
    }
    if bit(options, DO_NOT_COPY) {
        facts.push(("Use", "For the setup itself; it is not installed".into()));
    }
    item.facts = facts;
    Ok(Some(Found {
        item,
        location,
        in_app: path.in_app,
    }))
}

/// The Windows versions that setup or an entry is for: the version of the old
/// line of Windows, that of Windows NT, and its service pack.
#[derive(Clone, Copy)]
struct Versions {
    from: [u8; 10],
    below: [u8; 10],
}

impl Versions {
    /// Without what is the same for the whole setup. The compiler copies that
    /// into each entry whose script line names no version.
    fn beside(self, setup: Self) -> Self {
        let own = |field: [u8; 10], setup: [u8; 10]| {
            if field[4..] == setup[4..] {
                [0; 10]
            } else {
                field
            }
        };
        Self {
            from: own(self.from, setup.from),
            below: own(self.below, setup.below),
        }
    }

    fn text(self) -> Option<String> {
        let version = |field: [u8; 10]| {
            let number = u32_at(&field, 4);
            let pack = field[9];
            (number != 0).then(|| {
                let mut text = format!("{}.{}", number >> 24, number >> 16 & 0xff);
                if number & 0xffff != 0 {
                    text += &format!(".{}", number & 0xffff);
                }
                if pack != 0 {
                    text += &format!(" Service Pack {pack}");
                }
                text
            })
        };
        match (version(self.from), version(self.below)) {
            (None, None) => None,
            (Some(from), None) => Some(format!("{from} and later")),
            (None, Some(below)) => Some(format!("Before {below}")),
            (Some(from), Some(below)) => Some(format!("{from} and later, before {below}")),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn windows_versions_are_named_as_the_script_writes_them() {
        let none = [0; 10];
        let seven = [0, 0, 0, 0, 0xb1, 0x1d, 1, 6, 0, 1];
        let ten = [0, 0, 0, 0, 0, 0, 0, 10, 0, 0];
        let windows = |from, below| Versions { from, below }.text();
        assert_eq!(windows(none, none), None);
        assert_eq!(
            windows(seven, none).unwrap(),
            "6.1.7601 Service Pack 1 and later"
        );
        assert_eq!(windows(none, ten).unwrap(), "Before 10.0");
        assert_eq!(windows(ten, ten).unwrap(), "10.0 and later, before 10.0");
    }
}
