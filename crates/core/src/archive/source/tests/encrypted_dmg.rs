//! Encrypted DMG images (#1230). The images in the repository are from
//! `hdiutil create -encryption`: one of macOS 15, which protects the key with
//! Triple DES, and one of macOS 27, which uses AES. `seal` writes the other
//! cases around the plain images.
use super::filesystems::{JOURNAL, image};
use super::*;
use crate::archive::{ArchivePassword, PasswordEvidence, PasswordStatus};
use aes::cipher::{BlockModeEncrypt, KeyIvInit, array::Array};
use sha1::{Digest, Sha1};

const DES_ZLIB: &[u8] =
    include_bytes!("../../../../../../tests/fixtures/disk/encrypted-des-zlib.dmg.gz");
const AES_LZFSE: &[u8] =
    include_bytes!("../../../../../../tests/fixtures/disk/encrypted-aes-lzfse.dmg.gz");
const CERTIFICATE: &[u8] =
    include_bytes!("../../../../../../tests/fixtures/disk/encrypted-certificate.dmg.gz");
const UDZO: &[u8] = include_bytes!("../../../../../../tests/fixtures/disk/udzo.dmg");
const ULMO: &[u8] = include_bytes!("../../../../../../tests/fixtures/disk/ulmo.dmg");

/// Where `seal` puts the data.
const START: usize = 8192;
const SLOT: usize = 96;

fn hmac(key: &[u8], text: &[u8]) -> [u8; 20] {
    let mut block = [0; 64];
    block[..key.len()].copy_from_slice(key);
    let inner = Sha1::new_with_prefix(block.map(|byte| byte ^ 0x36)).chain_update(text);
    Sha1::new_with_prefix(block.map(|byte| byte ^ 0x5c))
        .chain_update(inner.finalize())
        .finalize()
        .into()
}

#[derive(Clone, Copy)]
struct Seal {
    bits: u32,
    triple_des: bool,
    block: usize,
    /// Whether the mark of macOS follows the keys.
    marked: bool,
}

const PLAIN: Seal = Seal {
    bits: 256,
    triple_des: false,
    block: 512,
    marked: true,
};

/// `plain` as an image that the password `open` opens, after one iteration.
fn seal(plain: &[u8], how: Seal) -> Vec<u8> {
    let salt = [7; 20];
    let wrap: Vec<u8> = (1_u32..=2)
        .flat_map(|part| hmac(b"open", &[&salt[..], &part.to_be_bytes()].concat()))
        .take(24)
        .collect();
    let size = how.bits as usize / 8;
    let key: Vec<u8> = (0..size as u8).map(|n| n.wrapping_mul(37)).collect();
    let mac = [0x5a; 20];
    let mut keys = [&key[..], &mac].concat();
    if how.marked {
        keys.extend(b"CKIE\0");
    }
    let unit = if how.triple_des { 8 } else { 16 };
    let padding = unit - keys.len() % unit;
    keys.extend(std::iter::repeat_n(padding as u8, padding));
    let wrap = Array::try_from(&wrap[..]).unwrap();
    if how.triple_des {
        cbc::Encryptor::<des::TdesEde3>::new(&wrap, &[9; 8].into())
            .encrypt_blocks(Array::slice_as_chunks_mut(&mut keys).0);
    } else {
        let mut vector = [0; 16];
        vector[..8].fill(9);
        cbc::Encryptor::<aes::Aes192>::new(&wrap, &vector.into())
            .encrypt_blocks(Array::slice_as_chunks_mut(&mut keys).0);
    }

    let mut out = b"encrcdsa".to_vec();
    for value in [2, 16, 5, 0x8000_0001, how.bits, 91, 160] {
        out.extend(value.to_be_bytes());
    }
    out.extend([3; 16]);
    out.extend((how.block as u32).to_be_bytes());
    out.extend((plain.len() as u64).to_be_bytes());
    out.extend((START as u64).to_be_bytes());
    out.extend([0, 0, 0, 1, 0, 0, 0, 1]);
    out.extend((SLOT as u64).to_be_bytes());
    out.extend(616_u64.to_be_bytes());
    for value in [103, 0, 1, salt.len() as u32] {
        out.extend(value.to_be_bytes());
    }
    out.extend(salt);
    out.resize(SLOT + 48, 0);
    out.extend([0, 0, 0, 8]);
    out.extend([9; 8]);
    out.resize(SLOT + 84, 0);
    let wrapping = if how.triple_des { 17 } else { 0x8000_0001 };
    for value in [192, wrapping, 7, 6, keys.len() as u32] {
        out.extend(value.to_be_bytes());
    }
    out.extend(keys);
    out.resize(START, 0);
    for (number, block) in (0_u32..).zip(plain.chunks(how.block)) {
        let mut block = block.to_vec();
        block.resize(how.block, 0);
        let hash = hmac(&mac, &number.to_be_bytes());
        let vector = Array::try_from(&hash[..16]).unwrap();
        let blocks = Array::slice_as_chunks_mut(&mut block).0;
        if how.bits == 128 {
            let key = Array::try_from(&key[..]).unwrap();
            cbc::Encryptor::<aes::Aes128>::new(&key, &vector).encrypt_blocks(blocks);
        } else {
            let key = Array::try_from(&key[..]).unwrap();
            cbc::Encryptor::<aes::Aes256>::new(&key, &vector).encrypt_blocks(blocks);
        }
        out.extend(block);
    }
    out
}

fn unlock(path: &Path, password: Option<&str>) -> Result<ArchiveSnapshot, ArchiveError> {
    let password = password.and_then(|text| ArchivePassword::new(text.into()));
    let (policy, limits, budget) = (
        FilenamePolicy::default(),
        ArchiveLimits::default(),
        budget(),
    );
    let mut request = OpenRequest::new(&policy, &limits, &budget);
    request.password = password.as_ref();
    builtin_registry().open_request(path, &request)
}

fn fact(doc: &ArchiveSnapshot, name: &str) -> Option<String> {
    let details = doc.session.metadata_properties(None).format_details;
    let detail = details.into_iter().find(|detail| detail.label == name)?;
    Some(detail.value)
}

#[test]
fn images_that_hdiutil_encrypts_open_with_their_password_down_to_their_files() {
    for (input, password, cipher) in [
        (DES_ZLIB, "Field-Notes-1", "AES-128"),
        (AES_LZFSE, "Пароль é ключ", "AES-256"),
    ] {
        let t = Folder::new();
        let path = t.write("Field.dmg", &image(input));
        assert!(matches!(
            unlock(&path, None),
            Err(ArchiveError::PasswordRequired { entry_id: None })
        ));
        assert!(matches!(
            unlock(&path, Some("another")),
            Err(ArchiveError::WrongPassword {
                entry_id: None,
                evidence: PasswordEvidence::CheckValue
            })
        ));
        let doc = unlock(&path, Some(password)).unwrap();
        assert_eq!(doc.capabilities().format.id, "dmg");
        assert_eq!(doc.entries.len(), 1);
        assert_eq!(fact(&doc, "Encryption").as_deref(), Some(cipher));
        assert_eq!(doc.password_status(), PasswordStatus::Checked);
        // What is in it is as secret as the list of an encrypted archive.
        assert!(doc.names_encrypted());
        let text = format!("{:?}", doc.session);
        assert!(!text.contains(password), "{text}");
        let volume = nested(&doc, entry(&doc, "Logical disk.img"), &budget(), None).unwrap();
        assert_eq!(volume.capabilities().format.id, "hfsplus");
        let notes = entry(&volume, "Documents/Field notes.txt");
        assert_eq!(read_entry(&volume, notes).unwrap(), b"Field notes\n");
        let numbers: String = (1..=2000).map(|n| format!("{n}\n")).collect();
        let id = entry(&volume, "numbers.txt");
        assert!(read_entry(&volume, id).unwrap() == numbers.as_bytes());
    }
}

/// An image that can be written has the disk itself behind the encryption, so
/// its partitions are read where they are.
#[test]
fn a_writable_image_opens_without_a_decrypted_copy() {
    let disk = image(JOURNAL);
    for how in [
        PLAIN,
        Seal { bits: 128, ..PLAIN },
        Seal {
            triple_des: true,
            marked: false,
            ..PLAIN
        },
        Seal {
            bits: 128,
            triple_des: true,
            block: 4096,
            marked: false,
        },
    ] {
        let t = Folder::new();
        let path = t.write("Field.dmg", &seal(&disk, how));
        let doc = unlock(&path, Some("open")).unwrap();
        assert_eq!(doc.capabilities().format.id, "dmg");
        assert_eq!(
            fact(&doc, "Disk format").as_deref(),
            Some("DMG (read/write)")
        );
        let id = entry(&doc, "Logical disk.img");
        assert!(read_entry(&doc, id).unwrap() == disk);
        let b = budget();
        let table = nested(&doc, id, &b, Some(0)).unwrap();
        assert_eq!(table.capabilities().format.id, "mbr");
        let guest = nested(&table, entry(&table, "Partition 1.img"), &b, Some(0)).unwrap();
        let notes = entry(&guest, "Documents/Field notes.txt");
        assert_eq!(read_entry(&guest, notes).unwrap(), b"Blue notes.\n");
        assert_eq!(b.usage().temp_bytes, 0);
        // The change of the file behind it is noticed.
        replace(&path, &fs::read(&path).unwrap());
        assert!(matches!(
            read_entry(&guest, notes),
            Err(ArchiveError::SourceChanged)
        ));
    }
}

#[test]
fn an_encrypted_image_has_the_disk_and_the_damage_of_the_plain_one() {
    let t = Folder::new();
    for input in [UDZO, ULMO] {
        let plain = open(&t.write("plain.dmg", input), &budget(), None).unwrap();
        let sealed = unlock(&t.write("sealed.dmg", &seal(input, PLAIN)), Some("open")).unwrap();
        assert!(read_entry(&sealed, 0).unwrap() == read_entry(&plain, 0).unwrap());
        // One damaged byte changes its block, which the checksum shows.
        let mut damaged = seal(input, PLAIN);
        damaged[START + 20] ^= 1;
        let doc = unlock(&t.write("damaged.dmg", &damaged), Some("open")).unwrap();
        assert!(read_entry(&doc, 0).is_err());
        assert!(nested(&doc, 0, &budget(), None).is_err());
    }
}

#[test]
fn an_image_that_no_password_can_open_is_refused_before_one_is_asked_for() {
    let t = Folder::new();
    let refusal = |bytes: &[u8]| unlock(&t.write("image.dmg", bytes), None).unwrap_err();
    let error = refusal(&image(CERTIFICATE));
    assert!(
        matches!(&error, ArchiveError::Unsupported(why) if why.contains("certificate")),
        "{error}"
    );
    let good = seal(UDZO, PLAIN);
    assert!(matches!(
        refusal(&good),
        ArchiveError::PasswordRequired { .. }
    ));
    // The version, the ciphers, the block size, the length and the place of
    // the data, the number and the place of the keys, then the key's record.
    for (at, value, unsupported) in [
        (11, 1, true),
        (19, 1, true),
        (23, 17, true),
        (27, 192, true),
        (31, 92, true),
        (55, 3, false),
        (56, 1, false),
        (64, 1, false),
        (71, 40, false),
        (75, 0, false),
        (75, 200, false),
        (80, 1, false),
        (94, 255, false),
        (SLOT + 3, 1, true),
        (SLOT + 7, 1, true),
        (SLOT + 11, 0, false),
        (SLOT + 8, 4, true),
        (SLOT + 15, 33, false),
        (SLOT + 51, 20, false),
        (SLOT + 87, 1, true),
        (SLOT + 103, 7, false),
        (SLOT + 102, 200, false),
    ] {
        let mut bytes = good.clone();
        bytes[at] = value;
        if at == 71 {
            // Inside the header.
            bytes[70] = 0;
        }
        match refusal(&bytes) {
            ArchiveError::Unsupported(_) if unsupported => {}
            ArchiveError::InvalidArchive(_) if !unsupported => {}
            error => panic!("byte {at}: {error}"),
        }
    }
    let mut large = good.clone();
    large[52..56].copy_from_slice(&(64_u32 << 10).to_be_bytes());
    assert!(matches!(refusal(&large), ArchiveError::InvalidArchive(_)));
    assert!(matches!(
        refusal(&good[..good.len() - 1]),
        ArchiveError::InvalidArchive(_)
    ));
    let sparse = [&b"sprs"[..], &[0; 2044]].concat();
    let error = unlock(&t.write("sparse.dmg", &seal(&sparse, PLAIN)), Some("open")).unwrap_err();
    assert!(
        matches!(&error, ArchiveError::Unsupported(why) if why.contains("Sparse")),
        "{error}"
    );
}

/// A password can belong to a key that ArcForge cannot read. Then it is not
/// called wrong, and the disk in an image can end with the letters of a trailer.
#[test]
fn an_unknown_key_and_data_like_a_trailer_are_told_apart() {
    let t = Folder::new();
    let mut bytes = seal(UDZO, PLAIN);
    // A second key, of which only the derivation is unknown.
    let record = bytes[SLOT..SLOT + 616].to_vec();
    bytes[75] = 2;
    let second = SLOT + 20 + 616;
    bytes.copy_within(SLOT..SLOT + 616, SLOT + 20);
    bytes[second..second + 616].copy_from_slice(&record);
    bytes[second + 3] = 1;
    for (slot, place) in [(76, SLOT + 20), (96, second)] {
        bytes[slot..slot + 4].copy_from_slice(&1_u32.to_be_bytes());
        bytes[slot + 4..slot + 12].copy_from_slice(&(place as u64).to_be_bytes());
        bytes[slot + 12..slot + 20].copy_from_slice(&616_u64.to_be_bytes());
    }
    let path = t.write("two.dmg", &bytes);
    assert!(unlock(&path, Some("open")).is_ok());
    assert!(matches!(
        unlock(&path, Some("another")),
        Err(ArchiveError::Unsupported(_))
    ));

    let mut disk = image(JOURNAL);
    let last = disk.len() - 512;
    disk[last..last + 8].copy_from_slice(b"koly\0\0\0\x05");
    let doc = unlock(&t.write("disk.dmg", &seal(&disk, PLAIN)), Some("open")).unwrap();
    assert!(read_entry(&doc, 0).unwrap() == disk);
}

/// The image says how long the key takes, so the limit must stop it.
#[test]
fn deriving_the_key_stops_at_the_time_limit() {
    let t = Folder::new();
    let mut bytes = seal(UDZO, PLAIN);
    bytes[SLOT + 8..SLOT + 12].copy_from_slice(&(1_u32 << 26).to_be_bytes());
    let path = t.write("slow.dmg", &bytes);
    let password = ArchivePassword::new("open".into()).unwrap();
    let limits = ArchiveLimits {
        operation_timeout: std::time::Duration::from_millis(300),
        ..ArchiveLimits::default()
    };
    let (policy, budget) = (FilenamePolicy::default(), budget());
    let mut request = OpenRequest::new(&policy, &limits, &budget);
    request.password = Some(&password);
    assert!(matches!(
        builtin_registry().open_request(&path, &request),
        Err(ArchiveError::LimitExceeded(_))
    ));
}
