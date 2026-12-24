//! Opens any bytes as an archive, reads every file, changes the archive, and
//! reads the new one back. An archive that opened and took a change must give
//! back what was kept.

#![no_main]

use std::io::{Cursor, Read as _};

use arcforge_asar::{Archive, Changes, Data, Error, Header, Limits};
use libfuzzer_sys::fuzz_target;

fn contents(archive: &Archive, bytes: &[u8], index: usize) -> Option<Vec<u8>> {
    let mut data = Vec::new();
    archive
        .read(index, Cursor::new(bytes))
        .ok()?
        .read_to_end(&mut data)
        .ok()?;
    Some(data)
}

fuzz_target!(|input: &[u8]| {
    let Some((&choice, bytes)) = input.split_first() else {
        return;
    };
    // Most inputs would fail at the lengths, so those are put right.
    let built;
    let bytes = if choice & 1 == 0 {
        let json = (choice as usize * 4).min(bytes.len());
        let mut whole = Vec::new();
        for word in [4, json + 8, json + 4, json] {
            whole.extend((word as u32).to_le_bytes());
        }
        whole.extend(bytes);
        built = whole;
        &built[..]
    } else {
        bytes
    };
    let limits = Limits::default();
    let Ok(header) = Header::read(Cursor::new(bytes), &limits) else {
        return;
    };
    assert!(Header::recognizes(bytes));
    let Ok(archive) = Archive::open(Cursor::new(bytes)) else {
        return;
    };
    assert_eq!(archive.header_sha256(), header.sha256());
    let count = archive.entries().len();
    for index in 0..count {
        contents(&archive, bytes, index);
        assert!(archive.path(index).is_some());
        assert!(archive.below(index).is_some());
    }

    let mut changes = Changes::new();
    let picked = (choice as usize / 2) % (count + 1);
    if picked < count {
        match choice % 3 {
            0 => {
                changes.remove(picked);
                for index in archive.below(picked).unwrap() {
                    changes.remove(index);
                }
            }
            1 => {
                changes.rename(picked, "moved/here");
            }
            _ => {
                changes.replace(picked, 3, &b"new"[..]);
            }
        }
    }
    changes.add_file("added/one", 5, true, &b"added"[..]);
    let plan = match archive.plan(changes, Cursor::new(bytes)) {
        Ok(plan) => plan,
        Err(error) => {
            assert!(!matches!(error, Error::Changed | Error::Io(_)), "{error}");
            return;
        }
    };
    let length = plan.len();
    let mut new = Cursor::new(Vec::new());
    let written = plan
        .write(&mut new, |data, output| output.write_all(data))
        .unwrap();
    assert_eq!(new.get_ref().len() as u64, length);
    let changed = Archive::open(&mut new).unwrap();
    written.verify(&changed, &mut new).unwrap();
    assert_eq!(changed.read_only(), None);
    let new = new.into_inner();
    for index in 0..count {
        let path = archive.path(index).unwrap();
        if index == picked
            || !matches!(archive.data(index), Some(Data::Inside(_)))
            || archive.below(picked).is_some_and(|below| below.contains(&index))
        {
            continue;
        }
        let place = (0..changed.entries().len())
            .find(|&index| changed.path(index).as_ref() == Some(&path))
            .unwrap();
        assert_eq!(
            contents(&archive, bytes, index),
            contents(&changed, &new, place)
        );
    }
});
