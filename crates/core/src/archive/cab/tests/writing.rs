use std::fs;

use super::fixtures::Folder;

use crate::archive::provider::test_file_system::{self, Lacks};
use crate::archive::{
    ArchiveError, CancellationToken, CreateFormat, CreateOptions, CreatePhase, DecoderMemory,
    InputLimits, StreamLimits, create_archive, plan_new_archive_inputs,
};

#[test]
fn the_published_cab_session_reads_each_file_across_stored_blocks() {
    for mode in [
        Lacks::Nothing,
        Lacks::HardLinks,
        Lacks::HardLinksAndExclusiveRename,
        #[cfg(unix)]
        Lacks::OneNumberForAFile,
    ] {
        let _filesystem = test_file_system::lack(mode);
        let fixture = Folder::new();
        let docs = fixture.0.join("Docs");
        fs::create_dir(&docs).unwrap();
        let large: Vec<_> = (0..35_001).map(|offset| (offset % 239) as u8).collect();
        fs::write(docs.join("Café.bin"), &large).unwrap();
        fs::write(docs.join("Empty.txt"), []).unwrap();
        fs::write(docs.join("Notes.txt"), b"small file").unwrap();
        let output = fixture.0.join("Documents.cab");
        let cancel = CancellationToken::new();
        let plan = plan_new_archive_inputs(&[docs], &InputLimits::default(), &cancel).unwrap();
        let options = CreateOptions {
            format: CreateFormat::Cab,
            ..CreateOptions::default()
        };
        let limits = StreamLimits::user_started();
        let created =
            create_archive(&plan, &output, &options, &limits, &cancel, &mut |_| {}).unwrap();
        assert_eq!(created.report.files, 3);
        assert!(
            created.report.post_commit_warnings.is_empty(),
            "{:?}",
            created.report
        );
        assert_eq!(
            created.report.bytes_written,
            fs::metadata(&output).unwrap().len()
        );
        let snapshot = created.snapshot;
        let mut reader = snapshot
            .session
            .begin_stream(&snapshot.policy, &limits, &cancel)
            .unwrap();
        for entry in &snapshot.entries {
            let mut found = Vec::new();
            reader
                .copy_entry(entry.id, &mut found, &mut |_| {})
                .unwrap();
            let expected = match entry.name.display.as_str() {
                "Docs/Café.bin" => large.as_slice(),
                "Docs/Empty.txt" => &[],
                "Docs/Notes.txt" => b"small file",
                unexpected => panic!("unexpected CAB path {unexpected}"),
            };
            assert_eq!(found, expected, "{}", entry.name.display);
        }
        reader.finish().unwrap();
    }
}

#[test]
fn cab_creation_leaves_the_destination_vacant_when_verification_stops() {
    let fixture = Folder::new();
    let input = fixture.0.join("Notes.txt");
    fs::write(&input, b"notes before creation").unwrap();
    let output = fixture.0.join("Notes.cab");
    let cancel = CancellationToken::new();
    let plan = plan_new_archive_inputs(
        std::slice::from_ref(&input),
        &InputLimits::default(),
        &cancel,
    )
    .unwrap();
    let options = CreateOptions {
        format: CreateFormat::Cab,
        ..CreateOptions::default()
    };
    let limited = StreamLimits {
        decoder_memory: DecoderMemory::Allowed(1),
        ..StreamLimits::user_started()
    };
    let result = create_archive(&plan, &output, &options, &limited, &cancel, &mut |_| {});
    assert!(
        matches!(result, Err(ArchiveError::MemoryNeeded { .. })),
        "{result:?}"
    );
    assert!(!output.exists());
    let result = create_archive(
        &plan,
        &output,
        &options,
        &StreamLimits::user_started(),
        &cancel,
        &mut |at| {
            if at.phase == CreatePhase::Verifying {
                cancel.cancel();
            }
        },
    );
    assert!(matches!(result, Err(ArchiveError::Cancelled)), "{result:?}");
    assert_eq!(fs::read(input).unwrap(), b"notes before creation");
    assert_eq!(fs::read_dir(fixture.0.as_path()).unwrap().count(), 1);
}
