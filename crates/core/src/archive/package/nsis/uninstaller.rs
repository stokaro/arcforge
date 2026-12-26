//! The uninstaller is a program that the installer writes: the installer's
//! own program with other icons, and a data block behind it.

/// The icon data of all uninstallers together. No icon is near this size.
pub(super) const MAX_ICONS: u64 = 16 * 1024 * 1024;
/// The changes for one uninstaller. It has one for each picture of an icon.
const MAX_CHANGES: usize = 4096;

/// The changes to a program of `length` bytes, as the installer makes them:
/// a size, an offset in the program and the bytes, until a zero byte. `None`
/// when they do not fit it.
pub(super) fn changes(mut data: &[u8], length: u64) -> Option<Vec<(u64, Vec<u8>)>> {
    let mut changes = Vec::new();
    while data.first().is_some_and(|byte| *byte != 0) {
        let (head, rest) = data.split_first_chunk::<8>()?;
        let [size, offset] = [0, 4].map(|at| super::u32_at(head, at));
        let (bytes, rest) = rest.split_at_checked(size as usize)?;
        if u64::from(offset) + u64::from(size) > length || changes.len() == MAX_CHANGES {
            return None;
        }
        changes.push((offset.into(), bytes.to_vec()));
        data = rest;
    }
    Some(changes)
}

#[cfg(test)]
mod tests {
    use super::changes;

    #[test]
    fn only_changes_inside_the_program_are_taken() {
        let one = |size: u32, offset: u32, bytes: &[u8]| {
            [&size.to_le_bytes(), &offset.to_le_bytes(), bytes].concat()
        };
        let two = [one(2, 8, b"ab"), one(1, 0, b"c"), vec![0; 4]].concat();
        assert_eq!(
            changes(&two, 10).unwrap(),
            [(8, b"ab".to_vec()), (0, b"c".to_vec())]
        );
        assert!(changes(&two, 9).is_none());
        assert!(changes(&two[..9], 10).is_none());
        assert!(changes(&two[..3], 10).is_none());
        assert_eq!(changes(&[], 10).unwrap(), []);
        assert!(changes(&one(3, u32::MAX, b"abc"), u64::from(u32::MAX)).is_none());
        assert!(changes(&one(1, 0, b"a").repeat(5000), 10).is_none());
    }
}
