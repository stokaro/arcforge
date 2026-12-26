//! Every layout that the reader knows, with the parts of an installer that
//! the 6.0.5 fixtures do not have.
use super::super::*;
use super::build::*;
use crate::archive::package::inno_tools::derived;

/// Each data layout, with and without Unicode where both were released.
const LAYOUTS: [(&str, bool); 20] = [
    ("5.5.0", false),
    ("5.5.0", true),
    ("5.5.6", false),
    ("5.5.6", true),
    ("5.5.7", false),
    ("5.5.7", true),
    ("6.0.0", true),
    ("6.1.0", true),
    ("6.3.0", true),
    ("6.4.0.1", true),
    ("6.4.2", true),
    ("6.4.3", true),
    ("6.5.0", true),
    ("6.5.2", true),
    ("6.6.0", true),
    ("6.6.1", true),
    ("6.7.0", true),
    ("7.0.0.1", true),
    ("7.0.0.3", true),
    ("7.1.1", true),
];

fn place(made: &Made) -> TempArchive {
    let file = TempArchive::new(&made.program);
    for (index, slice) in made.slices.iter().enumerate() {
        let path = file.directory.join(format!("fixture-{}.bin", index + 1));
        fs::write(path, slice).unwrap();
    }
    file
}

pub(super) fn read(file: &TempArchive) -> Result<ArchiveSnapshot, ArchiveError> {
    super::read(file, &Default::default())
}

fn password(text: &str) -> ArchivePassword {
    ArchivePassword::new(text.into()).unwrap()
}

pub(super) fn read_with(file: &TempArchive, text: &str) -> Result<ArchiveSnapshot, ArchiveError> {
    open_archive_with_password(
        &file.path,
        &FilenamePolicy::default(),
        &Default::default(),
        &CancellationToken::new(),
        Some(&password(text)),
    )
}

fn names(doc: &ArchiveSnapshot) -> Vec<&str> {
    doc.entries
        .iter()
        .map(|entry| entry.name.display.as_str())
        .collect()
}

fn preview(doc: &ArchiveSnapshot, id: EntryId) -> Result<Vec<u8>, ArchiveError> {
    preview_entry(doc, id, &Default::default(), &CancellationToken::new())
        .map(|preview| preview.bytes)
}

fn details(doc: &ArchiveSnapshot, entry: Option<EntryId>) -> Vec<(String, String)> {
    doc.session
        .metadata_properties(entry)
        .format_details
        .into_iter()
        .map(|detail| (detail.label.to_string(), detail.value.to_string()))
        .collect()
}

pub(super) fn detail(doc: &ArchiveSnapshot, entry: Option<EntryId>, label: &str) -> Option<String> {
    let found = details(doc, entry);
    found
        .into_iter()
        .find(|(known, _)| known == label)
        .map(|(_, value)| value)
}

/// Read every entry in one pass, and give the bytes decoded in vain.
fn read_all(doc: &ArchiveSnapshot) -> Result<(Vec<Vec<u8>>, u64), ArchiveError> {
    let cancel = CancellationToken::new();
    let mut stream = begin_stream(doc, &StreamLimits::user_started(), &cancel)?;
    let mut files = Vec::new();
    for entry in &doc.entries {
        let mut bytes = Vec::new();
        let report = stream.copy_entry(entry.id, &mut bytes, &mut |_| {})?;
        assert!(report.crc32_verified);
        files.push(bytes);
    }
    Ok((files, stream.finish()?.bytes_discarded))
}

/// Something like a program: many calls whose targets the filter changes.
fn program(length: usize) -> Vec<u8> {
    let mut seed = 5_u32;
    let mut bytes = Vec::new();
    while bytes.len() < length {
        seed = seed.wrapping_mul(1_103_515_245).wrapping_add(12345);
        let near = (seed >> 12) as i16;
        bytes.extend([0x8b, 0xec, 0xe8]);
        bytes.extend(i32::from(near).to_le_bytes());
        bytes.push(0x90);
    }
    bytes.truncate(length);
    bytes
}

const SEVEN: [u8; 10] = [0, 0, 0, 0, 0, 0, 1, 6, 0, 1];
const TEN: [u8; 10] = [0, 0, 0, 0, 0, 0, 0, 10, 0, 0];

fn sample(id: &'static str, unicode: bool, codec: u8) -> Installer {
    let mut first = Source::new(r"{app}\bin\guide.exe", program(150_000), 0);
    first.calls = true;
    first.version = Some((0x0002_0005, 0x0007_0001));
    first.fields = vec![
        ("Components", "main and not lite".into()),
        ("Tasks", "desktop".into()),
        ("Languages", "en de".into()),
        ("Check", "IsAllowed('x')".into()),
        ("MinVersion", SEVEN.to_vec().into()),
        ("OnlyBelowVersion", TEN.to_vec().into()),
    ];
    let mut second = Source::new(r"{app}\Notes.txt", b"Field notes\n".repeat(40), 0);
    second.time.1 = false;
    let mut outside = Source::new(r"{app}\outside.txt", b"", 0);
    outside.stored = Stored::Nowhere;
    let mut helper = Source::new(r"{tmp}\helper.dll", program(3000), 1);
    helper.options = vec!["foDontCopy"];
    let empty = Source::new(r"{code:Folder|C:\x}\empty.txt", b"", 1);
    let files = vec![first, outside, second, helper, empty];
    let mut installer = Installer::new(id, codec, files);
    installer.unicode = unicode;
    installer.others = true;
    installer.script = true;
    installer.fill = 0x5a;
    installer
}

fn check_sample(doc: &ArchiveSnapshot, installer: &Installer) {
    let paths = [
        "{app}/bin/guide.exe",
        "{app}/Notes.txt",
        "{tmp}/helper.dll",
        "{code:Folder|C:_x}/empty.txt",
    ];
    assert_eq!(names(doc), paths);
    assert_eq!(doc.capabilities().format.id, "inno");
    let (files, discarded) = read_all(doc).unwrap();
    let data = [0, 2, 3, 4].map(|index| &installer.files[index].data);
    assert!(files.iter().eq(data));
    assert_eq!(discarded, 0);
    assert!(doc.warnings.is_empty(), "{:?}", doc.warnings);

    let info: Vec<_> = details(doc, Some(0));
    for (label, value) in [
        ("Destination", r"{app}\bin\guide.exe"),
        ("Components", "main and not lite"),
        ("Tasks", "desktop"),
        ("Languages", "en de"),
        ("Check function", "IsAllowed('x')"),
        (
            "Windows versions",
            "6.1 Service Pack 1 and later, before 10.0",
        ),
        ("File version", "2.5.7.1"),
    ] {
        assert!(
            info.contains(&(label.into(), value.into())),
            "{label}: {info:?}"
        );
    }
    assert_eq!(
        detail(doc, Some(3), "Destination").unwrap(),
        r"{code:Folder|C:\x}\empty.txt"
    );
    assert!(detail(doc, Some(2), "Use").is_some());
    assert!(detail(doc, Some(1), "Components").is_none());
    let time = |index: usize| doc.entries[index].modified_time;
    assert_eq!(time(0).utc_seconds, Some(1_768_566_600));
    assert_eq!(time(1).utc_seconds, None);
    assert_eq!(time(1).dos_seconds, Some(1_768_566_600));

    assert_eq!(detail(doc, None, "Application").unwrap(), "Field Guide");
    assert_eq!(detail(doc, None, "Version").unwrap(), "2.5");
    let format = detail(doc, None, "Format").unwrap();
    assert!(format.contains(installer.id), "{format}");
    assert!(
        detail(doc, None, "Not in the installer")
            .unwrap()
            .starts_with("1 file entry ")
    );
    assert!(detail(doc, None, "Script").is_some());
    assert_eq!(
        detail(doc, None, "Other setup actions").unwrap(),
        "folders: 2, shortcuts: 2, INI entries: 2, registry entries: 2, deletions: 4, programs to run: 4"
    );
}

#[test]
fn every_layout_lists_files_with_conditions_and_reads_them_in_one_pass() {
    for (number, (id, unicode)) in LAYOUTS.into_iter().enumerate() {
        for codec in [LZMA2, [STORED, ZIP, BZIP, LZMA][number % 4]] {
            let mut installer = sample(id, unicode, codec);
            installer.packed = codec == LZMA2;
            let file = place(&installer.make());
            let doc = read(&file).unwrap_or_else(|error| panic!("{id} {unicode}: {error}"));
            check_sample(&doc, &installer);
        }
    }
}

#[test]
fn a_file_shows_only_the_windows_versions_that_its_own_line_names() {
    let file = |name: &str, fields| {
        let mut file = Source::new(name, b"text", 0);
        file.fields = fields;
        file
    };
    for id in ["5.5.7", "7.1.1"] {
        let files = vec![
            file(r"{app}\a.txt", vec![]),
            file(
                r"{app}\b.txt",
                vec![("OnlyBelowVersion", TEN.to_vec().into())],
            ),
            file(r"{app}\c.txt", vec![("MinVersion", TEN.to_vec().into())]),
        ];
        let mut installer = Installer::new(id, STORED, files);
        installer.windows = SEVEN;
        let doc = read(&place(&installer.make())).unwrap();
        let versions = |entry| detail(&doc, entry, "Windows versions");
        assert_eq!(versions(None).unwrap(), "6.1 Service Pack 1 and later");
        assert_eq!(versions(Some(0)), None);
        assert_eq!(versions(Some(1)).unwrap(), "Before 10.0");
        assert_eq!(versions(Some(2)).unwrap(), "10.0 and later");
    }
}

#[test]
fn both_forms_of_the_layout_5_5_7_are_even() {
    for unicode in [false, true] {
        let mut installer = sample("5.5.7", unicode, ZIP);
        installer.image_lists = true;
        let file = place(&installer.make());
        check_sample(&read(&file).unwrap(), &installer);
    }
}

#[test]
fn unknown_settings_after_the_files_are_a_note_and_no_damage() {
    let mut installer = sample("6.1.0", true, LZMA2);
    installer.extra = b"more".to_vec();
    let doc = read(&place(&installer.make())).unwrap();
    assert_eq!(doc.entries.len(), 4);
    assert_eq!(doc.warnings.len(), 1);
    assert_eq!(doc.session.damage(), None);
}

/// A name of 200,000 letters whose braces nothing closes. To look for the end
/// of each one on its own takes minutes.
#[test]
fn a_name_full_of_braces_opens_in_time() {
    let braces = "{a".repeat(100_000);
    for end in ["", "}"] {
        let files = vec![Source::new(&format!(r"{{app}}\{braces}{end}"), b"text", 0)];
        let file = place(&Installer::new("6.1.0", ZIP, files).make());
        let limits = ArchiveLimits {
            operation_timeout: std::time::Duration::from_secs(10),
            ..Default::default()
        };
        let doc = super::read(&file, &limits).unwrap();
        assert_eq!(names(&doc), [format!("{braces}{end}")]);
        assert_eq!(preview(&doc, 0).unwrap(), b"text");
    }
}

#[test]
fn a_doubled_brace_is_one_brace_and_no_constant() {
    // The compiler doubles each brace of a file that a wildcard finds.
    let file = |name: &str| Source::new(name, b"text", 0);
    let files = vec![file(r"{app}\{{0F2A}.dat"), file(r"{app}\{{{{x\{{app}\a")];
    let made = Installer::new("7.1.1", ZIP, files).make();
    let doc = read(&place(&made)).unwrap();
    assert_eq!(names(&doc), ["{0F2A}.dat", "{{x/{app}/a"]);
    assert_eq!(
        detail(&doc, Some(0), "Destination").unwrap(),
        r"{app}\{{0F2A}.dat"
    );

    let files = vec![file(r"{app}\a.txt"), file(r"{{app}\z.txt")];
    let made = Installer::new("7.1.1", ZIP, files).make();
    let doc = read(&place(&made)).unwrap();
    assert_eq!(names(&doc), ["{app}/a.txt", "{app}/z.txt"]);
    let note = detail(&doc, None, "File paths").unwrap();
    assert!(note.starts_with("The first folder is"), "{note}");
}

#[test]
fn an_unknown_release_is_unsupported_and_named() {
    for id in ["5.4.2", "7.2.0"] {
        let mut made = sample("6.4.3", true, STORED).make().program;
        let at = super::position(&made, b"(6.4.3)");
        made[at + 1..at + 6].copy_from_slice(id.as_bytes());
        let error = super::read(&TempArchive::new(&made), &Default::default())
            .err()
            .unwrap();
        assert!(
            matches!(&error, ArchiveError::Unsupported(why) if why.contains(id)),
            "{error:?}"
        );
    }
}

/// The set of the bytes that start a character of two bytes.
fn lead_bytes(bytes: impl IntoIterator<Item = usize>) -> Vec<u8> {
    let mut lead = vec![0; 32];
    for byte in bytes {
        lead[byte / 8] |= 1 << (byte % 8);
    }
    lead
}

fn japanese() -> Vec<u8> {
    lead_bytes((0x81..=0x9f).chain(0xe0..=0xfc))
}

/// A name in Windows-1251.
const HELLO: &[u8] = b"\xcf\xf0\xe8\xe2\xe5\xf2.txt";

/// An installer without Unicode, with one file.
fn ansi(id: &'static str, name: &[u8], languages: &[(u64, u64)]) -> Installer {
    let mut file = Source::new("", b"text", 0);
    file.destination = [&br"{app}\"[..], name].concat().into();
    let mut installer = Installer::new(id, STORED, vec![file]);
    installer.unicode = false;
    installer.languages = languages.to_vec();
    installer
}

#[test]
fn ansi_names_are_read_in_the_code_page_of_the_languages() {
    const ENGLISH: (u64, u64) = (1033, 0);
    const RUSSIAN: (u64, u64) = (1049, 1251);
    const JAPANESE: (u64, u64) = (1041, 932);
    const KOREAN: (u64, u64) = (1042, 949);
    type Languages<'a> = &'a [(u64, u64)];
    use NameState::{Provisional, Resolved};
    // The bytes that start a character of two bytes are those of the
    // computer that made the installer.
    let single = Vec::new();
    let japanese = japanese();
    let double = lead_bytes(0x81..=0xfe);
    let cases: [(Languages<'_>, &[u8], u32, NameState); 16] = [
        (&[RUSSIAN], &single, 1251, Resolved),
        (&[ENGLISH, RUSSIAN], &single, 1251, Provisional),
        (&[ENGLISH, (1045, 1250)], &single, 1250, Provisional),
        (&[ENGLISH], &single, 1252, Provisional),
        (&[], &single, 1252, Provisional),
        // A language without a code page has the one of its number.
        (&[(1049, 0)], &single, 1251, Resolved),
        // No computer of the time had UTF-8 as its code page.
        (&[(1092, 65001)], &single, 1251, Resolved),
        (&[(1033, 1251)], &single, 1251, Resolved),
        (&[(0, 0), ENGLISH], &single, 1252, Provisional),
        (&[(1036, 1252), RUSSIAN], &single, 1252, Provisional),
        (&[JAPANESE], &japanese, 932, Resolved),
        (&[ENGLISH, RUSSIAN], &japanese, 932, Provisional),
        (&[JAPANESE, RUSSIAN], &single, 1251, Provisional),
        (&[JAPANESE], &single, 1252, Provisional),
        (&[JAPANESE, KOREAN], &double, 949, Provisional),
        (&[ENGLISH], &double, 936, Provisional),
    ];
    for (number, (languages, lead, page, state)) in cases.into_iter().enumerate() {
        let (name, display) = match page {
            1250 => (&b"\xb9.txt"[..], "ą.txt"),
            1251 => (HELLO, "Привет.txt"),
            1252 => (HELLO, "Ïðèâåò.txt"),
            932 => (&b"\x95\x5c\x83\x5c.txt"[..], "表ソ.txt"),
            949 => (&b"\xc7\xd1.txt"[..], "한.txt"),
            _ => (&b"\xd6\xd0.txt"[..], "中.txt"),
        };
        let id = ["5.5.0", "5.5.6", "5.5.7"][number % 3];
        let mut installer = ansi(id, name, languages);
        installer.lead_bytes = lead.to_vec();
        let doc = read(&place(&installer.make())).unwrap();
        let found = &doc.entries[0].name;
        assert_eq!(found.display, display, "{number}");
        assert_eq!(found.provenance, NameProvenance::DetectedEncoding);
        assert_eq!(found.state, state, "{number}");
        let page = format!("code page {page}, ");
        assert!(found.diagnostics[0].contains(&page), "{number}: {found:?}");
        let destination = detail(&doc, Some(0), "Destination").unwrap();
        assert_eq!(destination, format!(r"{{app}}\{display}"), "{number}");
    }
}

#[test]
fn languages_do_not_change_the_names_of_a_build_with_unicode() {
    for id in ["5.5.7", "6.1.0"] {
        let files = vec![Source::new(r"{app}\Été.txt", b"text", 0)];
        let mut installer = Installer::new(id, STORED, files);
        installer.languages = vec![(1033, 0), (1049, 0)];
        let doc = read(&place(&installer.make())).unwrap();
        let name = &doc.entries[0].name;
        assert_eq!(name.display, "Été.txt");
        assert_eq!(name.state, NameState::Resolved);
        assert!(name.diagnostics.is_empty(), "{name:?}");
    }
}

#[test]
fn names_of_a_build_without_unicode_use_the_chosen_encoding() {
    // Shift JIS, where the second byte of a character can be a backslash.
    // The choice goes before the language.
    let mut installer = ansi("5.5.7", b"\x95\x5c\\\x83\x5c.txt", &[(1049, 1251)]);
    installer.lead_bytes = japanese();
    let file = place(&installer.make());
    let policy = FilenamePolicy {
        archive: FilenameChoice {
            encoding: Some(FilenameEncoding::ShiftJis),
            ..Default::default()
        },
        ..Default::default()
    };
    let doc = open_archive(
        &file.path,
        &policy,
        &Default::default(),
        &CancellationToken::new(),
    )
    .unwrap();
    assert_eq!(names(&doc), ["\u{8868}/\u{30bd}.txt"]);
}

#[test]
fn files_with_the_same_data_do_not_start_the_decoder_again() {
    let text = b"A page of the guide.\n".repeat(500);
    let mut files = vec![
        Source::new(r"{app}\a.txt", text.clone(), 0),
        Source::new(r"{app}\b.txt", b"other".repeat(300), 0),
    ];
    // The entry order is not that of the data.
    for name in [r"{app}\copy.txt", r"{app}\a.txt"] {
        let mut copy = Source::new(name, text.clone(), 0);
        copy.stored = Stored::Same(0);
        files.push(copy);
    }
    let file = place(&Installer::new("6.5.2", LZMA2, files).make());
    let doc = read(&file).unwrap();
    assert_eq!(names(&doc), ["a.txt", "copy.txt", "a.txt", "b.txt"]);
    let (data, discarded) = read_all(&doc).unwrap();
    assert_eq!(data[..3], [text.clone(), text.clone(), text]);
    assert_eq!(data[3], b"other".repeat(300));
    assert_eq!(discarded, 0);
}

#[test]
fn a_large_dictionary_takes_only_the_memory_of_the_data() {
    for codec in [LZMA, LZMA2] {
        let mut installer = sample("6.4.3", true, codec);
        installer.dictionary = 1 << 30;
        let made = installer.make();
        let file = place(&made);
        let limits = ArchiveLimits {
            decoder_memory: DecoderMemory::Allowed(16 << 20),
            ..Default::default()
        };
        let doc = super::read(&file, &limits).unwrap();
        check_sample(&doc, &installer);
        let small = ArchiveLimits {
            decoder_memory: DecoderMemory::Allowed(64 * 1024),
            ..Default::default()
        };
        let result = preview_entry(&doc, 0, &small, &CancellationToken::new());
        assert!(
            matches!(result, Err(ArchiveError::MemoryNeeded { .. })),
            "{:?}",
            result.err()
        );
    }
}

// Data files ----------------------------------------------------------------

/// Bytes that do not compress.
fn noise(length: usize) -> Vec<u8> {
    let mut seed = 11_u32;
    let next = |_| {
        seed = seed.wrapping_mul(1_103_515_245).wrapping_add(12345);
        (seed >> 16) as u8
    };
    (0..length).map(next).collect()
}

fn sliced(id: &'static str, codec: u8, per_disk: u32) -> Installer {
    let files = vec![
        Source::new(r"{app}\first.bin", noise(5000), 0),
        Source::new(r"{app}\second.txt", b"small".to_vec(), 1),
        Source::new(r"{app}\third.bin", noise(2500), 1),
    ];
    let mut installer = Installer::new(id, codec, files);
    installer.slices = Some((2000, per_disk));
    installer
}

#[test]
fn a_chunk_goes_on_in_the_next_data_files() {
    for id in ["5.5.7", "6.1.0", "6.5.2", "7.1.1"] {
        for codec in [STORED, LZMA, LZMA2] {
            for secret in [None, Some(("open sesame", Secret::Files))] {
                let mut installer = sliced(id, codec, 1);
                installer.password = secret;
                let made = installer.make();
                assert!(made.slices.len() > 3);
                let file = place(&made);
                let doc = match secret {
                    None => read(&file),
                    Some((text, _)) => read_with(&file, text),
                }
                .unwrap();
                let (files, _) = read_all(&doc).unwrap();
                assert!(files.iter().eq(installer.files.iter().map(|f| &f.data)));
                // In any order.
                for index in [2, 0, 1] {
                    assert_eq!(
                        preview(&doc, index as EntryId).unwrap(),
                        installer.files[index].data
                    );
                }
                assert_eq!(
                    detail(&doc, None, "Media").unwrap(),
                    format!("{} data files", made.slices.len())
                );
                let volumes = doc.session.metadata_properties(None).volume_count;
                assert_eq!(volumes, Some(made.slices.len() as u32));
            }
        }
    }
}

#[test]
fn files_of_one_disk_have_letters() {
    let mut installer = sliced("6.0.0", ZIP, 3);
    installer.files[2].data = noise(4000);
    let made = installer.make();
    let file = TempArchive::new(&made.program);
    let names = ["1a", "1b", "1c", "2a", "2b"];
    assert_eq!(made.slices.len(), names.len());
    for (name, slice) in names.iter().zip(&made.slices) {
        fs::write(file.directory.join(format!("fixture-{name}.bin")), slice).unwrap();
    }
    let (files, _) = read_all(&read(&file).unwrap()).unwrap();
    assert!(files.iter().eq(installer.files.iter().map(|f| &f.data)));
}

#[test]
fn a_missing_or_wrong_data_file_is_named() {
    let made = sliced("6.4.3", STORED, 1).make();
    let file = place(&made);
    let second = file.directory.join("fixture-2.bin");
    fs::remove_file(&second).unwrap();
    let error = read(&file).err().unwrap();
    assert!(
        matches!(&error, ArchiveError::MissingSidecar { reference, .. } if reference == "fixture-2.bin"),
        "{error:?}"
    );
    // A data file of another length, and one of another installer.
    fs::write(&second, &made.slices[1][..1999]).unwrap();
    let error = read(&file).err().unwrap();
    assert!(
        matches!(&error, ArchiveError::InvalidArchive(why) if why.contains("data file 2")),
        "{error:?}"
    );
    let mut other = made.slices[1].clone();
    other[500] ^= 1;
    fs::write(&second, other).unwrap();
    let doc = read(&file).unwrap();
    assert!(matches!(
        preview(&doc, 0),
        Err(ArchiveError::InvalidArchive(_))
    ));
    assert_eq!(preview(&doc, 1).unwrap(), b"small");
    // A change after the open.
    fs::write(&second, b"changed").unwrap();
    assert!(matches!(preview(&doc, 0), Err(ArchiveError::SourceChanged)));
}

// Passwords -----------------------------------------------------------------

const SECRET: &str = "Gr\u{fc}n 42";

fn secret_sample(id: &'static str, unicode: bool, secret: Secret) -> Installer {
    let mut installer = sample(id, unicode, LZMA);
    installer.password = Some((SECRET, secret));
    installer
}

#[test]
fn encrypted_files_need_the_right_password() {
    for (id, unicode) in LAYOUTS {
        let mut installer = secret_sample(id, unicode, Secret::Files);
        installer.open_chunks = vec![1];
        let file = place(&installer.make());
        let doc = read(&file).unwrap_or_else(|error| panic!("{id} {unicode}: {error}"));
        let marks: Vec<_> = doc.entries.iter().map(|entry| entry.encrypted).collect();
        assert_eq!(marks, [true, true, false, false], "{id}");
        assert_eq!(doc.password_status(), PasswordStatus::Missing);
        assert_eq!(detail(&doc, None, "Password").unwrap(), "Not given");
        assert_eq!(preview(&doc, 2).unwrap(), installer.files[3].data);
        assert_eq!(
            preview(&doc, 1).unwrap_err(),
            ArchiveError::PasswordRequired { entry_id: Some(1) }
        );
        let out = file.directory.join("extracted");
        let extract = |doc: &ArchiveSnapshot| {
            extract_archive(
                doc,
                &ExtractionSelection::All,
                &out,
                &Default::default(),
                &CancellationToken::new(),
                &mut |_| {},
            )
        };
        assert!(matches!(
            extract(&doc),
            Err(ArchiveError::PasswordRequired { entry_id: Some(0) })
        ));
        assert!(!out.exists());

        let cancel = CancellationToken::new();
        assert_eq!(
            doc.unlock(&password("green 42"), Some(1), &cancel),
            Err(refused(Some(1)))
        );
        assert_eq!(doc.password_status(), PasswordStatus::Missing);
        doc.unlock(&password(SECRET), Some(1), &cancel).unwrap();
        assert_eq!(doc.password_status(), PasswordStatus::Checked);
        check_sample(&doc, &installer);
        assert_eq!(extract(&doc).unwrap().status, ExtractionStatus::Completed);
        assert_eq!(
            fs::read(out.join("{app}/Notes.txt")).unwrap(),
            installer.files[2].data
        );
        doc.forget_password();
        assert!(preview(&doc, 0).is_err());

        // A password that comes with the open.
        let doc = read_with(&file, SECRET).unwrap();
        assert_eq!(doc.password_status(), PasswordStatus::Checked);
        check_sample(&doc, &installer);
        assert_eq!(
            read_with(&file, "green 42").map(|_| ()),
            Err(refused(None)),
            "{id}"
        );
    }
}

fn refused(entry: Option<EntryId>) -> ArchiveError {
    ArchiveError::WrongPassword {
        entry_id: entry,
        evidence: PasswordEvidence::CheckValue,
    }
}

#[test]
fn a_password_gives_one_key_for_all_chunks() {
    let files = (0..12)
        .map(|number| Source::new(&format!(r"{{app}}\{number}.txt"), noise(90), number))
        .collect();
    let mut installer = Installer::new("6.4.3", LZMA2, files);
    installer.password = Some((SECRET, Secret::Files));
    let file = place(&installer.make());
    let mut last = derived();
    let mut more = || {
        let before = std::mem::replace(&mut last, derived());
        last - before
    };

    let error = read_with(&file, "green 42").map(|_| ());
    assert_eq!(more(), 1);
    assert_eq!(error, Err(refused(None)));

    let doc = read(&file).unwrap();
    let cancel = CancellationToken::new();
    let unlock = |text| doc.unlock(&password(text), Some(1), &cancel);
    for _ in 0..3 {
        assert_eq!(unlock("green 42"), Err(refused(Some(1))));
    }
    assert_eq!(more(), 1);
    unlock(SECRET).unwrap();
    read_all(&doc).unwrap();
    assert_eq!(more(), 1);
    // A refused one does not take the place of the right one.
    assert_eq!(unlock("green 42"), Err(refused(Some(1))));
    read_all(&doc).unwrap();
    unlock(SECRET).unwrap();
    assert_eq!(more(), 0);
}

#[test]
fn damage_in_an_encrypted_file_is_no_wrong_password() {
    for id in ["6.1.0", "6.7.0"] {
        let mut made = secret_sample(id, true, Secret::Files).make();
        made.program[1024 + 600] ^= 1;
        let file = place(&made);
        let doc = read_with(&file, SECRET).unwrap();
        let error = preview(&doc, 0).unwrap_err();
        assert!(
            matches!(error, ArchiveError::InvalidArchive(_)),
            "{error:?}"
        );
    }
}

#[test]
fn an_encrypted_list_opens_only_with_the_password() {
    for (id, _) in LAYOUTS.into_iter().skip(12) {
        let installer = secret_sample(id, true, Secret::Everything);
        let file = place(&installer.make());
        assert_eq!(
            read(&file).err().unwrap(),
            ArchiveError::PasswordRequired { entry_id: None },
            "{id}"
        );
        assert_eq!(read_with(&file, "green 42").map(|_| ()), Err(refused(None)));
        let doc = read_with(&file, SECRET).unwrap();
        assert_eq!(
            doc.session.metadata_properties(None).header_encrypted,
            Some(true)
        );
        check_sample(&doc, &installer);
        let info = format!("{:?} {doc:?}", details(&doc, None));
        assert!(!info.contains(SECRET) && !info.contains("Gr\\u{fc}n"));
    }
}

#[test]
fn an_installer_that_only_asks_for_a_password_opens_without_one() {
    for (id, unicode) in LAYOUTS {
        let installer = secret_sample(id, unicode, Secret::Asked);
        let file = place(&installer.make());
        for doc in [read(&file).unwrap(), read_with(&file, "green 42").unwrap()] {
            assert_eq!(doc.password_status(), PasswordStatus::NotNeeded);
            assert!(doc.entries.iter().all(|entry| !entry.encrypted));
            let note = detail(&doc, None, "Password").unwrap();
            assert!(note.contains("open without it"), "{note}");
            check_sample(&doc, &installer);
        }
    }
}

// Damage --------------------------------------------------------------------

/// A listing, or files that pass their checks, must be those of the
/// installer. Anything else is an error, and nothing panics.
fn check_changed(program: &[u8], installer: &Installer, what: &str) {
    let limits = ArchiveLimits {
        max_entries: 100,
        max_metadata_bytes: 1 << 20,
        max_read_bytes: 4 << 20,
        decoder_memory: DecoderMemory::Allowed(8 << 20),
        ..Default::default()
    };
    let cancel = CancellationToken::new();
    let file = TempArchive::new(program);
    let opened = open_archive_with_password(
        &file.path,
        &FilenamePolicy::default(),
        &limits,
        &cancel,
        Some(&password(SECRET)),
    );
    let Ok(doc) = opened else { return };
    if doc.capabilities().format.id != "inno" {
        return;
    }
    for entry in &doc.entries {
        if let Ok(preview) = preview_entry(&doc, entry.id, &limits, &cancel) {
            assert!(
                installer
                    .files
                    .iter()
                    .any(|file| file.data == preview.bytes),
                "{what}: {} has other data",
                entry.name.display
            );
        }
    }
}

#[test]
fn cut_and_changed_installers_never_give_other_data() {
    for (id, secret, codec) in [
        ("5.5.7", None, ZIP),
        ("6.3.0", Some(Secret::Files), LZMA),
        ("7.1.1", Some(Secret::Everything), LZMA2),
    ] {
        let mut same = Source::new(r"{app}\b.txt", b"notes ".repeat(9), 0);
        same.stored = Stored::Same(0);
        let mut call = Source::new(r"{tmp}\c.dll", program(60), 1);
        call.calls = true;
        let files = vec![
            Source::new(r"{app}\a.txt", b"notes ".repeat(9), 0),
            same,
            call,
        ];
        let mut installer = Installer::new(id, codec, files);
        installer.password = secret.map(|secret| (SECRET, secret));
        installer.dictionary = 1 << 16;
        let made = installer.make().program;
        for cut in (0..made.len()).step_by(17) {
            check_changed(&made[..cut], &installer, &format!("{id} cut at {cut}"));
        }
        for at in (0x200..0x2a0).chain(1024..made.len()).step_by(3) {
            let mut changed = made.clone();
            changed[at] ^= 1 << (at % 8);
            check_changed(&changed, &installer, &format!("{id} changed at {at}"));
        }
    }
}

/// Changes that a checksum does not catch, because it is made again.
#[test]
fn tables_with_any_changed_field_never_give_other_data() {
    for id in ["5.5.0", "6.1.0", "6.5.2"] {
        let mut installer = sample(id, true, STORED);
        installer.files[0].data.truncate(300);
        installer.files[3].data.truncate(300);
        installer.packed = false;
        let made = installer.make().program;
        let first = super::position(&made, b"Inno Setup Setup Data")
            + 64
            + if id == "6.5.2" { 53 } else { 0 };
        let second = first + 9 + super::number(&made, first + 4);
        for (table, step) in [(first, 23), (second, 3)] {
            let end = table + 9 + super::number(&made, table + 4);
            for at in (table + 13..end.min(table + 9 + 4100)).step_by(step) {
                for value in [0, 0xff] {
                    let mut changed = made.clone();
                    changed[at] = value;
                    let packet = table + 9..end.min(table + 9 + 4100);
                    let sum = crc32fast::hash(&changed[packet.start + 4..packet.end]);
                    changed[packet.start..packet.start + 4].copy_from_slice(&sum.to_le_bytes());
                    check_changed(&changed, &installer, &format!("{id} {value} at {at}"));
                }
            }
        }
    }
}

/// The installer in `tests/fixtures/inno/encrypted.bin`.
fn encrypted_fixture() -> Installer {
    let mut call = Source::new(r"{app}\bin\guide.exe", program(3000), 0);
    call.calls = true;
    call.version = Some((0x0002_0005, 0x0007_0001));
    let notes = Source::new(r"{app}\Notes.txt", b"Field notes\n".repeat(40), 0);
    let open = Source::new(r"{app}\Read me.txt", b"This file is open.\n", 1);
    let mut installer = Installer::new("6.1.0", LZMA2, vec![call, notes, open]);
    installer.password = Some((SECRET, Secret::Files));
    installer.open_chunks = vec![1];
    installer
}

#[test]
fn the_encrypted_fixture_is_the_one_that_the_tests_make() {
    let fixture = include_bytes!("../../../../../../tests/fixtures/inno/encrypted.bin");
    let installer = encrypted_fixture();
    // Encoders can change, so the files are compared and not the bytes.
    let file = TempArchive::new(fixture);
    let doc = read_with(&file, SECRET).unwrap();
    assert_eq!(names(&doc), ["bin/guide.exe", "Notes.txt", "Read me.txt"]);
    let (files, _) = read_all(&doc).unwrap();
    assert!(files.iter().eq(installer.files.iter().map(|f| &f.data)));
}

/// Write installers and their files for another reader. innoextract 1.9
/// reads the layouts up to 6.1.0:
/// `innoextract --extract --password "$(cat password)" 6.1.0-zip.exe`.
#[test]
#[ignore = "writes installers into the folder ARCFORGE_INNO_OUT for another reader"]
fn write_installers_for_another_reader() {
    let folder = PathBuf::from(std::env::var_os("ARCFORGE_INNO_OUT").unwrap());
    let write = |name: String, installer: &Installer| {
        let made = installer.make();
        fs::write(folder.join(format!("{name}.exe")), &made.program).unwrap();
        for (index, slice) in made.slices.iter().enumerate() {
            fs::write(folder.join(format!("{name}-{}.bin", index + 1)), slice).unwrap();
        }
        let files = folder.join(format!("{name}-files"));
        fs::create_dir(&files).unwrap();
        for (index, file) in installer.files.iter().enumerate() {
            fs::write(files.join(index.to_string()), &file.data).unwrap();
        }
    };
    fs::write(folder.join("password"), SECRET).unwrap();
    let encrypted = encrypted_fixture();
    fs::write(folder.join("encrypted.bin"), encrypted.make().program).unwrap();
    for (id, unicode) in LAYOUTS {
        let build = if unicode { "" } else { "-ansi" };
        for (codec, name) in [
            (STORED, "stored"),
            (ZIP, "zip"),
            (BZIP, "bzip"),
            (LZMA, "lzma"),
            (LZMA2, "lzma2"),
        ] {
            let mut installer = sample(id, unicode, codec);
            installer.fill = 0;
            write(format!("{id}{build}-{name}"), &installer);
        }
        let mut installer = secret_sample(id, unicode, Secret::Files);
        installer.fill = 0;
        write(format!("{id}{build}-secret"), &installer);
        let mut installer = sliced(id, LZMA2, 1);
        installer.unicode = unicode;
        write(format!("{id}{build}-sliced"), &installer);
        if !unicode {
            let installer = ansi(id, HELLO, &[(1049, 1251)]);
            write(format!("{id}{build}-russian"), &installer);
        }
    }
}
