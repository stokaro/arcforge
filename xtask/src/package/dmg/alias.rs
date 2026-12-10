//! A version 2 alias record, the form in which a `.DS_Store` names the
//! window's background picture (`backgroundImageAlias`).
//!
//! The record has a fixed part of 150 bytes, then tagged items, each a
//! signed 16-bit tag, a 16-bit length and the data padded to an even
//! length, up to the end tag -1. Finder resolves it by the volume's name
//! and creation date with the file's path, falling back to the catalog
//! IDs. All numbers are big-endian; dates count seconds from 1904.

/// Seconds from 1904-01-01, the Mac epoch, to 1970-01-01. Only a mounted
/// volume's dates need it, which Windows never reads.
#[cfg(unix)]
pub(crate) const MAC_EPOCH_OFFSET: u64 = 2_082_844_800;

/// What the record says about a file on a mounted HFS+ volume.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Alias {
    pub volume_name: String,
    /// The volume's creation date, in seconds since 1904.
    pub volume_created: u32,
    /// Where the volume mounts on the user's Mac.
    pub mount_point: String,
    pub file_name: String,
    /// The file's catalog ID.
    pub file_id: u32,
    /// The file's creation date, in seconds since 1904.
    pub file_created: u32,
    pub folder_name: String,
    /// The catalog IDs of the folders above the file, nearest first,
    /// without the volume's root.
    pub folder_ids: Vec<u32>,
    /// The file's path from the volume's root, with a leading slash.
    pub path: String,
}

const KIND_FILE: u16 = 0;
const FIXED_DISK: u16 = 0;

const TAG_FOLDER_NAME: i16 = 0;
const TAG_FOLDER_IDS: i16 = 1;
const TAG_CARBON_PATH: i16 = 2;
const TAG_UNICODE_FILE_NAME: i16 = 14;
const TAG_UNICODE_VOLUME_NAME: i16 = 15;
const TAG_VOLUME_CREATED: i16 = 16;
const TAG_FILE_CREATED: i16 = 17;
const TAG_POSIX_PATH: i16 = 18;
const TAG_MOUNT_POINT: i16 = 19;
const TAG_END: i16 = -1;

impl Alias {
    /// The record. Fails when a name does not fit its fixed field, which
    /// the record cannot otherwise express.
    pub(crate) fn encode(&self) -> crate::Result<Vec<u8>> {
        let carbon = |name: &str| name.replace(':', "/");
        let volume = carbon(&self.volume_name);
        let file = carbon(&self.file_name);
        if volume.len() > 27 || file.len() > 63 {
            return Err(format!(
                "an alias cannot name {} on {}: the names are too long",
                self.file_name, self.volume_name
            )
            .into());
        }
        let parent = self.folder_ids.first().copied().unwrap_or(2);
        let mut bytes = Vec::with_capacity(512);
        bytes.extend_from_slice(&[0; 4]); // No application information.
        bytes.extend_from_slice(&0_u16.to_be_bytes()); // The length, set below.
        bytes.extend_from_slice(&2_u16.to_be_bytes());
        bytes.extend_from_slice(&KIND_FILE.to_be_bytes());
        pascal(&mut bytes, &volume, 27);
        bytes.extend_from_slice(&self.volume_created.to_be_bytes());
        bytes.extend_from_slice(b"H+");
        bytes.extend_from_slice(&FIXED_DISK.to_be_bytes());
        bytes.extend_from_slice(&parent.to_be_bytes());
        pascal(&mut bytes, &file, 63);
        bytes.extend_from_slice(&self.file_id.to_be_bytes());
        bytes.extend_from_slice(&self.file_created.to_be_bytes());
        bytes.extend_from_slice(&[0; 8]); // No type or creator code.
        bytes.extend_from_slice(&(-1_i16).to_be_bytes()); // Levels from the alias.
        bytes.extend_from_slice(&(-1_i16).to_be_bytes()); // Levels to the target.
        bytes.extend_from_slice(&[0; 4 + 2 + 10]); // Attributes, file system, reserved.
        debug_assert_eq!(bytes.len(), 150);

        tag(
            &mut bytes,
            TAG_FOLDER_NAME,
            carbon(&self.folder_name).as_bytes(),
        );
        // Dates again, in 1/65536 seconds.
        tag(
            &mut bytes,
            TAG_VOLUME_CREATED,
            &(u64::from(self.volume_created) << 16).to_be_bytes(),
        );
        tag(
            &mut bytes,
            TAG_FILE_CREATED,
            &(u64::from(self.file_created) << 16).to_be_bytes(),
        );
        let ids: Vec<u8> = self
            .folder_ids
            .iter()
            .flat_map(|id| id.to_be_bytes())
            .collect();
        tag(&mut bytes, TAG_FOLDER_IDS, &ids);
        let components: Vec<String> = self
            .path
            .trim_start_matches('/')
            .split('/')
            .map(carbon)
            .collect();
        tag(
            &mut bytes,
            TAG_CARBON_PATH,
            format!("{volume}:{}", components.join(":")).as_bytes(),
        );
        unicode(&mut bytes, TAG_UNICODE_FILE_NAME, &file);
        unicode(&mut bytes, TAG_UNICODE_VOLUME_NAME, &volume);
        tag(&mut bytes, TAG_POSIX_PATH, self.path.as_bytes());
        tag(&mut bytes, TAG_MOUNT_POINT, self.mount_point.as_bytes());
        bytes.extend_from_slice(&TAG_END.to_be_bytes());
        bytes.extend_from_slice(&0_u16.to_be_bytes());
        let length = u16::try_from(bytes.len()).map_err(|_| "the alias is too long")?;
        bytes[4..6].copy_from_slice(&length.to_be_bytes());
        Ok(bytes)
    }
}

/// A Pascal string in a field of `capacity` bytes after its length byte.
fn pascal(bytes: &mut Vec<u8>, text: &str, capacity: usize) {
    bytes.push(text.len() as u8);
    bytes.extend_from_slice(text.as_bytes());
    bytes.extend(std::iter::repeat_n(0, capacity - text.len()));
}

fn tag(bytes: &mut Vec<u8>, tag: i16, data: &[u8]) {
    bytes.extend_from_slice(&tag.to_be_bytes());
    bytes.extend_from_slice(&(data.len() as u16).to_be_bytes());
    bytes.extend_from_slice(data);
    if data.len() % 2 == 1 {
        bytes.push(0);
    }
}

/// A Unicode name: its length in UTF-16 units, then the units.
fn unicode(bytes: &mut Vec<u8>, kind: i16, text: &str) {
    let units: Vec<u16> = text.encode_utf16().collect();
    let mut data = (units.len() as u16).to_be_bytes().to_vec();
    for unit in units {
        data.extend_from_slice(&unit.to_be_bytes());
    }
    tag(bytes, kind, &data);
}

#[cfg(test)]
mod tests {
    use super::*;

    pub(crate) fn sample() -> Alias {
        Alias {
            volume_name: "ArcForge 0.1.0 Unsigned".into(),
            volume_created: 3_850_000_000,
            mount_point: "/Volumes/ArcForge 0.1.0 Unsigned".into(),
            file_name: "background.tiff".into(),
            file_id: 22,
            file_created: 3_850_000_100,
            folder_name: ".background".into(),
            folder_ids: vec![21],
            path: "/.background/background.tiff".into(),
        }
    }

    /// Read the tagged items back: tag and data, up to the end tag.
    fn items(bytes: &[u8]) -> Vec<(i16, Vec<u8>)> {
        let mut items = Vec::new();
        let mut offset = 150;
        loop {
            let tag = i16::from_be_bytes([bytes[offset], bytes[offset + 1]]);
            let length = usize::from(u16::from_be_bytes([bytes[offset + 2], bytes[offset + 3]]));
            if tag == TAG_END {
                assert_eq!(length, 0);
                assert_eq!(offset + 4, bytes.len());
                return items;
            }
            items.push((tag, bytes[offset + 4..offset + 4 + length].to_vec()));
            offset += 4 + length + length % 2;
        }
    }

    #[test]
    fn the_fixed_part_names_the_volume_and_the_file() -> crate::Result<()> {
        let bytes = sample().encode()?;
        assert_eq!(&bytes[..4], &[0; 4]);
        assert_eq!(
            usize::from(u16::from_be_bytes([bytes[4], bytes[5]])),
            bytes.len()
        );
        assert_eq!(&bytes[6..10], &[0, 2, 0, 0], "version 2, a file");
        assert_eq!(bytes[10], 23);
        assert_eq!(&bytes[11..34], b"ArcForge 0.1.0 Unsigned");
        assert!(bytes[34..38].iter().all(|&byte| byte == 0));
        assert_eq!(&bytes[38..42], &3_850_000_000_u32.to_be_bytes());
        assert_eq!(&bytes[42..46], b"H+\0\0");
        assert_eq!(&bytes[46..50], &21_u32.to_be_bytes(), "the parent folder");
        assert_eq!(bytes[50], 15);
        assert_eq!(&bytes[51..66], b"background.tiff");
        assert_eq!(&bytes[114..118], &22_u32.to_be_bytes());
        assert_eq!(&bytes[118..122], &3_850_000_100_u32.to_be_bytes());
        assert_eq!(&bytes[130..134], &[0xff; 4], "levels unknown");
        Ok(())
    }

    #[test]
    fn the_tagged_items_carry_paths_ids_and_unicode_names() -> crate::Result<()> {
        let items = items(&sample().encode()?);
        let tags: Vec<i16> = items.iter().map(|(tag, _)| *tag).collect();
        assert_eq!(tags, [0, 16, 17, 1, 2, 14, 15, 18, 19]);
        let data = |tag: i16| items.iter().find(|(t, _)| *t == tag).unwrap().1.clone();
        assert_eq!(data(0), b".background");
        assert_eq!(data(16), (3_850_000_000_u64 << 16).to_be_bytes());
        assert_eq!(data(1), 21_u32.to_be_bytes());
        assert_eq!(
            data(2),
            b"ArcForge 0.1.0 Unsigned:.background:background.tiff"
        );
        let mut file = 15_u16.to_be_bytes().to_vec();
        file.extend("background.tiff".encode_utf16().flat_map(u16::to_be_bytes));
        assert_eq!(data(14), file);
        assert_eq!(data(18), b"/.background/background.tiff");
        assert_eq!(data(19), b"/Volumes/ArcForge 0.1.0 Unsigned");
        Ok(())
    }

    #[test]
    fn names_that_do_not_fit_are_refused_and_colons_become_slashes() -> crate::Result<()> {
        let mut long = sample();
        long.volume_name = "x".repeat(28);
        assert!(long.encode().is_err());
        let mut colon = sample();
        colon.file_name = "a:b.tiff".into();
        let bytes = colon.encode()?;
        assert_eq!(&bytes[51..59], b"a/b.tiff");
        Ok(())
    }
}
