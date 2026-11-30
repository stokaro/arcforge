use super::*;

fn apple_double() -> Vec<u8> {
    let mut bytes = vec![0; 26];
    bytes[..8].copy_from_slice(b"\0\x05\x16\x07\0\x02\0\0");
    bytes[24..26].copy_from_slice(&1_u16.to_be_bytes());
    for number in [2_u32, 38, 4] {
        bytes.extend_from_slice(&number.to_be_bytes());
    }
    bytes.extend_from_slice(b"fork");
    bytes
}

#[test]
fn cleanup_proof_rejects_payload_modified_under_unchanged_zip_headers() {
    let metadata = apple_double();
    let bytes = zip_fixture(
        &[
            EntryFixture::stored(b"a.txt", b"document"),
            EntryFixture::stored(b"._a.txt", &metadata),
        ],
        b"comment",
    )
    .bytes;
    let file = TempArchive::new(&bytes);
    let source = file.open();
    let destination = file.directory.join("clean.zip");
    let limits = StreamLimits::default();
    let cancel = CancellationToken::new();
    let mut removed = BTreeSet::new();
    let new_folders = NewFolders::new();
    let renamed = Renames::new();
    let utf8 = Utf8Conversions::new();
    let mut files = StagedFiles::new();
    let plan = plan_portable_cleanup(
        &source,
        ArchiveEdits {
            removed: &removed,
            renamed: &renamed,
            utf8: &utf8,
            archive_comment: None,
            new_folders: &new_folders,
            files: &files,
        },
        &limits,
        &cancel,
    )
    .unwrap();
    assert_eq!(plan.removals.len(), 1);
    plan.stage(&mut removed, &mut files);
    let edits = ArchiveEdits {
        removed: &removed,
        renamed: &renamed,
        utf8: &utf8,
        archive_comment: None,
        new_folders: &new_folders,
        files: &files,
    };
    let stamp = fs::metadata(&file.path).unwrap().modified().unwrap();
    let offset = source.entries[1].local_header_offset as usize + 30 + "._a.txt".len() + 38;
    let result = provider::save_edits_with_publish_hook(
        &file.path,
        &source.policy,
        edits,
        &destination,
        &limits,
        &cancel,
        || {
            let mut changed = OpenOptions::new().write(true).open(&file.path).unwrap();
            changed.seek(SeekFrom::Start(offset as u64)).unwrap();
            changed.write_all(b"user").unwrap();
            changed.sync_all().unwrap();
            changed
                .set_times(FileTimes::new().set_modified(stamp))
                .unwrap();
        },
    );
    assert_eq!(result.unwrap_err(), ArchiveError::SourceChanged);
    assert!(!destination.exists());
    let mut expected = bytes;
    expected[offset..offset + 4].copy_from_slice(b"user");
    assert_eq!(fs::read(&file.path).unwrap(), expected);
}
