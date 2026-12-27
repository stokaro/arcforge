//! Images from the programs that usually write them, by
//! `research/disk-fixtures/unread.py`.
use super::*;
use std::io::Read as _;

macro_rules! images {
    ($($file:literal => $name:literal,)*) => {
        [$((
            $file,
            $name,
            &include_bytes!(concat!("../../../../../tests/fixtures/disk/unread/", $file, ".gz"))[..],
        )),*]
    };
}

fn all() -> [(&'static str, &'static str, &'static [u8]); 32] {
    images![
        "btrfs" => "Btrfs file system",
        "xfs" => "XFS file system",
        "erofs" => "EROFS file system",
        "f2fs" => "F2FS file system",
        "reiserfs" => "ReiserFS file system",
        "jfs" => "JFS file system",
        "nilfs2" => "NILFS2 file system",
        "minix1" => "Minix file system",
        "minix2" => "Minix file system",
        "minix3" => "Minix file system",
        "ufs1" => "UFS file system",
        "ufs2" => "UFS file system",
        "romfs" => "romfs file system",
        "jffs2" => "JFFS2 file system",
        "jffs2-big" => "JFFS2 file system",
        "ubifs" => "UBIFS file system",
        "ubi" => "UBI image",
        "swap" => "Linux swap space",
        "swap-64k" => "Linux swap space",
        "luks1" => "LUKS encrypted volume",
        "luks2" => "LUKS encrypted volume",
        "android-sparse" => "Android sparse image",
        "android-boot0" => "Android boot image",
        "android-boot2" => "Android boot image",
        "android-boot3" => "Android boot image",
        "android-boot4" => "Android boot image",
        "uboot" => "U-Boot image",
        "device-tree" => "device tree",
        "chd" => "CHD disk image",
        "encase" => "EnCase disk image",
        "qed" => "QED disk image",
        "parallels" => "Parallels disk image",
    ]
}

fn inflated(packed: &[u8]) -> Vec<u8> {
    let mut bytes = Vec::new();
    flate2::read::GzDecoder::new(packed)
        .read_to_end(&mut bytes)
        .unwrap();
    assert!(bytes.len() <= HEAD);
    bytes
}

#[test]
fn images_of_the_usual_programs_have_their_names() {
    for (file, wanted, packed) in all() {
        assert_eq!(name(&inflated(packed)), Some(wanted), "{file}");
    }
}

/// The label that pvcreate writes, which needs the device mapper to run.
#[test]
fn a_label_of_lvm_has_a_name() {
    for sector in 0..4usize {
        let mut head = vec![0; HEAD];
        let at = sector * 512;
        head[at..at + 8].copy_from_slice(b"LABELONE");
        head[at + 8..at + 16].copy_from_slice(&(sector as u64).to_le_bytes());
        head[at + 24..at + 32].copy_from_slice(b"LVM2 001");
        assert_eq!(name(&head), Some("LVM physical volume"));
        head[at + 8] = 9;
        assert_eq!(name(&head), None);
    }
}

/// Every name needs a second sign beside the magic number, so other data with
/// the same bytes in the same place has none.
#[test]
fn a_magic_number_alone_has_no_name() {
    for (file, at, len) in [
        ("btrfs", 0x10040, 8),
        ("xfs", 0, 4),
        ("erofs", 1024, 4),
        ("f2fs", 1024, 4),
        ("reiserfs", 0x10034, 10),
        ("jfs", 0x8000, 4),
        ("nilfs2", 1030, 2),
        ("minix1", 1040, 2),
        ("minix2", 1040, 2),
        ("minix3", 1048, 2),
        ("ufs1", 0x2000 + 1372, 4),
        ("ufs2", 0x2000 + 1372, 4),
        ("romfs", 0, 8),
        ("jffs2", 0, 2),
        ("jffs2-big", 0, 2),
        ("ubifs", 0, 4),
        ("ubi", 0, 4),
        ("swap", 4086, 10),
        ("swap-64k", 65526, 10),
        ("luks1", 0, 6),
        ("android-sparse", 0, 4),
        ("android-boot0", 0, 8),
        ("uboot", 0, 4),
        ("device-tree", 0, 4),
        ("chd", 0, 8),
        ("encase", 0, 8),
        ("qed", 0, 4),
        ("parallels", 0, 16),
    ] {
        let packed = all()
            .into_iter()
            .find(|(name, ..)| *name == file)
            .unwrap()
            .2;
        let image = inflated(packed);
        for fill in [0, 0xff] {
            let mut other = vec![fill; HEAD];
            other[at..at + len].copy_from_slice(&image[at..at + len]);
            assert_eq!(name(&other), None, "{file} in {fill:#x}");
        }
        // A cut head never reads behind its end.
        for len in [0, 1, at, at + len, image.len() / 2] {
            let _ = name(&image[..len.min(image.len())]);
        }
    }
}
