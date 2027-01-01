use super::*;

fn destination() -> PathBuf {
    #[cfg(unix)]
    {
        use std::ffi::OsString;
        use std::os::unix::ffi::OsStringExt;
        PathBuf::from(OsString::from_vec(b"/tmp/native-\xff/output".to_vec()))
    }
    #[cfg(windows)]
    {
        use std::ffi::OsString;
        use std::os::windows::ffi::OsStringExt;
        let mut units: Vec<u16> = r"C:\native-".encode_utf16().collect();
        units.push(0xd800);
        units.extend(r"\output".encode_utf16());
        PathBuf::from(OsString::from_wide(&units))
    }
    #[cfg(not(any(unix, windows)))]
    {
        PathBuf::from("native/output")
    }
}

#[test]
fn extraction_sheet_progress_and_reports_keep_native_path_units() {
    let target = destination();
    // Mac progress redacts the destination if the owner is unknown. Use
    // a real public document to exercise the exact native path.
    #[cfg(target_os = "macos")]
    let fixture = Fixture::new(b"public.txt");
    let mut workspace = ArchiveWorkspace {
        #[cfg(target_os = "macos")]
        document: opened_workspace(&fixture, &egui::Context::default())
            .document
            .take(),
        extraction: ExtractionDialog {
            open: true,
            destination: target.clone(),
            name_input: "output".into(),
            placement: Placement::NewDirectory,
            placement_chosen: true,
            ..Default::default()
        },
        ..Default::default()
    };
    let parent = native_path::display(target.parent().unwrap());
    let text = frame(&mut workspace);
    assert!(text.contains(&parent), "{text}");
    assert!(!text.contains('\u{fffd}'), "{text}");

    let shown = native_path::display(&target);
    for state in [
        ExtractionState::Running {
            progress: None,
            cancel_requested: false,
        },
        ExtractionState::Finished(Ok(Box::new(extraction_report(ExtractionStatus::Completed)))),
        ExtractionState::Interrupted("worker stopped".into()),
    ] {
        workspace.extraction.state = state;
        let text = frame(&mut workspace);
        assert!(text.contains(&shown), "{text}");
        assert!(!text.contains('\u{fffd}'), "{text}");
        assert!(
            !text.contains("new-output"),
            "the report's lossy label was used: {text}"
        );
    }
    assert_eq!(workspace.extraction.target(), target);
}

#[test]
fn saved_but_unavailable_view_reports_the_native_destination() {
    let path = destination();
    let report = arcforge_core::archive::EditReport {
        destination: "lossy report label".into(),
        metadata_policy: None,
        publication: arcforge_core::archive::Publication::NewFile,
        entries_removed: 1,
        entries_renamed: 0,
        entries_converted: 0,
        folders_created: 0,
        archive_comment_changed: false,
        files_added: 0,
        files_replaced: 0,
        folders_added: 0,
        entries_copied: 0,
        entries_retained: 0,
        encryption: None,
        bytes_written: 22,
        retained_crc32_verified: true,
        retained_copied: 0,
        retained_unverified: 0,
        source_revalidated: false,
        post_commit_warnings: Vec::new(),
    };
    let mut workspace = ArchiveWorkspace::default();
    workspace.apply_save(report, &path, Err(ArchiveError::Io("view failed".into())));
    assert_eq!(
        workspace.status,
        format!("Saved {}", native_path::display(&path))
    );
    assert_eq!(
        workspace.error.as_deref(),
        Some("Could not display the saved archive: archive I/O failed: view failed")
    );
}

#[test]
fn native_path_errors_reach_the_status_bar_without_a_second_escape() {
    let ticket = Ticket {
        generation: 1,
        request: 1,
    };
    let path = if cfg!(windows) {
        r"C:\folder\locked.zip"
    } else {
        r"/tmp/folder\locked.zip"
    };
    let mut workspace = ArchiveWorkspace {
        current: Some(ticket),
        generation: ticket.generation,
        ..Default::default()
    };
    workspace.apply(Reply {
        ticket,
        result: Err(ArchiveError::DestinationNotWritable {
            path: path.into(),
            reason: "locked\nnow".into(),
        }),
    });
    let text = frame(&mut workspace);
    assert!(
        text.contains(&format!(
            "cannot replace {}: locked\\nnow",
            native_path::display(Path::new(path))
        )),
        "{text}"
    );
}

#[cfg(unix)]
#[test]
fn unix_folder_headings_keep_literal_backslashes_in_the_folder_name() {
    assert_eq!(
        extract_into::folder_name(Path::new(r"/tmp/folder\name/")),
        r"folder\\name"
    );
    assert_eq!(extract_into::folder_name(Path::new("/")), "/");
}

#[cfg(windows)]
#[test]
fn windows_folder_headings_keep_drive_and_unc_roots_readable() {
    assert_eq!(extract_into::folder_name(Path::new(r"C:\")), r"C:\");
    assert_eq!(
        extract_into::folder_name(Path::new(r"\\server\share\")),
        r"\\server\share\"
    );
}
