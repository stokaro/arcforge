//! A double-click on a file of another program that is an archive asks how
//! to open it (#1057).

use std::sync::Mutex;

use super::*;
use crate::new_archive::platform_case;
use crate::open_with::{Application, Applications, ChooserFuture};
use crate::row_menu::MenuCommand;

/// The programs of the system: what it lists for a file, and what it was
/// asked to open.
struct Programs {
    list: Result<Vec<Application>, String>,
    opened: Mutex<Vec<(String, Vec<u8>)>>,
}

impl Applications for Programs {
    fn list(&self, _: &str, _: Option<u16>) -> Result<Vec<Application>, String> {
        self.list.clone()
    }

    fn open(&self, path: &Path, _: &str, application: &Application) -> Result<(), String> {
        let bytes = fs::read(path).map_err(|error| error.to_string())?;
        self.opened
            .lock()
            .unwrap()
            .push((application.name.clone(), bytes));
        Ok(())
    }

    fn chooser(&self, _: AlertParent) -> Option<ChooserFuture> {
        None
    }

    fn is_arcforge(&self, application: &Application) -> bool {
        application.name == "ArcForge"
    }
}

fn program(name: &str, default: bool) -> Application {
    Application {
        id: format!("/apps/{name}"),
        name: name.into(),
        default,
        #[cfg(windows)]
        windows_icon: None,
    }
}

/// A window with an archive that holds `entries`, on a system with the
/// programs `list`, whose alerts are recorded and answered with `answers`.
struct Desk {
    _fixture: Fixture,
    context: egui::Context,
    workspace: ArchiveWorkspace,
    programs: Arc<Programs>,
    alerts: Arc<Mutex<Vec<NativeAlert>>>,
}

impl Desk {
    fn new(
        entries: &[(&[u8], &[u8])],
        list: Result<Vec<Application>, String>,
        answers: &[NativeAlertAnswer],
    ) -> Self {
        let fixture = Fixture::new(b"unused.txt");
        fs::write(&fixture.path, stored_zip_entries(entries)).unwrap();
        Self::with(fixture, list, answers)
    }

    /// [`Self::new`] with entries that have to be decoded.
    fn compressed(
        entries: &[(&str, Vec<u8>)],
        list: Result<Vec<Application>, String>,
        answers: &[NativeAlertAnswer],
    ) -> Self {
        let fixture = Fixture::new(b"unused.txt");
        fs::write(&fixture.path, compressed_zip(entries)).unwrap();
        Self::with(fixture, list, answers)
    }

    fn with(
        fixture: Fixture,
        list: Result<Vec<Application>, String>,
        answers: &[NativeAlertAnswer],
    ) -> Self {
        let context = egui::Context::default();
        let mut workspace = opened_workspace(&fixture, &context);
        let programs = Arc::new(Programs {
            list,
            opened: Mutex::default(),
        });
        workspace.set_applications(programs.clone());
        let alerts = Arc::new(Mutex::new(Vec::new()));
        let record = alerts.clone();
        let mut answers = std::collections::VecDeque::from(answers.to_vec());
        workspace.set_native_alerts(Box::new(move |alert, _| {
            record.lock().unwrap().push(alert);
            let answer = answers.pop_front().expect("an alert nobody expected");
            Box::pin(std::future::ready(answer))
        }));
        Self {
            _fixture: fixture,
            context,
            workspace,
            programs,
            alerts,
        }
    }

    fn entry(&self, name: &str) -> EntryId {
        let document = self.workspace.document.as_ref().unwrap();
        let mut entries = document.snapshot.entries.iter();
        entries
            .find(|entry| entry.name.display == name)
            .unwrap_or_else(|| panic!("no entry named {name}"))
            .id
    }

    /// Run what was started until nothing is left to do.
    fn settle(&mut self) {
        self.settle_with(|_| {});
    }

    /// [`Self::settle`], calling `step` after each job.
    fn settle_with(&mut self, mut step: impl FnMut(&mut Self)) {
        for _ in 0..16 {
            finish_job(&mut self.workspace);
            step(self);
            self.workspace
                .service_native_picker(&NoNativeParent, &self.context);
            if self.workspace.current.is_none()
                && self.workspace.password_prompt.is_none()
                && self.workspace.resume_after_unlock.is_none()
                && self.workspace.open_choice.is_none()
                && !self.workspace.memory_prompt_on_screen()
            {
                return;
            }
        }
        panic!("the question did not settle");
    }

    fn double_click(&mut self, name: &str) {
        let entry = self.entry(name);
        self.workspace.open_file(entry, &self.context);
        self.settle();
    }

    /// Double-click `name` and count the copies for other programs after
    /// each job, up to the end.
    fn copies_while_opening(&mut self, name: &str) -> Vec<usize> {
        let entry = self.entry(name);
        self.workspace.open_file(entry, &self.context);
        let mut counts = Vec::new();
        self.settle_with(|desk| counts.push(desk.copies(name).len()));
        counts
    }

    fn asked(&self) -> usize {
        self.alerts.lock().unwrap().len()
    }

    fn opened(&self) -> Vec<(String, Vec<u8>)> {
        self.programs.opened.lock().unwrap().clone()
    }

    /// What the system's own opener was given for the file `name`.
    fn system_opened(&self, name: &str) -> Vec<Vec<u8>> {
        crate::open_file::system_opened(name)
    }

    /// The copies for other programs that this window holds of `name`.
    fn copies(&mut self, name: &str) -> Vec<PathBuf> {
        let session = self.workspace.temporary.session().unwrap();
        files_named(session.path(), name)
    }

    fn depth(&self) -> usize {
        self.workspace.levels.depth()
    }
}

/// The files called `name` under `folder`.
fn files_named(folder: &Path, name: &str) -> Vec<PathBuf> {
    let mut found = Vec::new();
    let mut pending = vec![folder.to_path_buf()];
    while let Some(folder) = pending.pop() {
        for entry in fs::read_dir(&folder).into_iter().flatten().flatten() {
            let path = entry.path();
            if path.is_dir() {
                pending.push(path);
            } else if entry.file_name() == *name {
                found.push(path);
            }
        }
    }
    found
}

fn inner() -> Vec<u8> {
    stored_zip_entries(&[(b"manifest.json", b"{}")])
}

fn labels(alert: &NativeAlert) -> Vec<String> {
    alert
        .actions
        .iter()
        .map(|action| action.label.to_string())
        .collect()
}

const ARCHIVE: NativeAlertAnswer = NativeAlertAnswer::Action(0);
const PROGRAM: NativeAlertAnswer = NativeAlertAnswer::Action(1);

#[test]
fn an_archive_of_another_program_is_asked_about_and_opens_here() {
    let name = "ask-window.xapk";
    let mut desk = Desk::compressed(
        &[(name, inner())],
        Ok(vec![program("Player", false), program("Emulator", true)]),
        &[ARCHIVE],
    );

    desk.double_click(name);

    let alerts = desk.alerts.lock().unwrap().clone();
    let [alert] = alerts.as_slice() else {
        panic!("one question: {alerts:?}");
    };
    assert!(alert.question.contains(name), "{}", alert.question);
    let archive = platform_case("Open as Archive");
    assert_eq!(labels(alert), [archive.clone(), "Open in Emulator".into()]);
    // The text says what each button does, by its name.
    assert!(alert.detail.contains(&archive), "{}", alert.detail);
    assert!(
        alert.detail.contains("Open in Emulator"),
        "{}",
        alert.detail
    );
    assert_eq!(alert.dismiss, crate::lifecycle::Dismiss::Cancel);
    assert_eq!(alert.kind, AlertKind::Question);
    assert_eq!(alert.default_action(), Some(0));

    assert_eq!(desk.depth(), 1, "{:?}", desk.workspace.error);
    let document = desk.workspace.document.as_ref().unwrap();
    assert_eq!(document.snapshot.entries[0].name.display, "manifest.json");
    assert!(desk.opened().is_empty(), "no program started");
    assert!(desk.workspace.temporary.copies().is_empty());
    assert!(desk.copies(name).is_empty(), "{:?}", desk.copies(name));
    // The archive reads its own private copy, which goes with its level.
    let private = arcforge_core::archive::temporary::process_session().unwrap();
    assert_eq!(files_named(private.path(), name).len(), 1);
    desk.workspace
        .dispatch_command(WorkspaceCommand::GoBack, &desk.context);
    finish_job(&mut desk.workspace);
    assert_eq!(desk.depth(), 0);
    assert!(files_named(private.path(), name).is_empty());
}

#[test]
fn the_program_gets_the_copy_that_was_looked_at() {
    let name = "ask-program.xapk";
    let mut desk = Desk::compressed(
        &[(name, inner())],
        Ok(vec![program("Emulator", true)]),
        &[PROGRAM],
    );

    desk.double_click(name);

    assert_eq!(desk.asked(), 1);
    assert_eq!(desk.opened(), [("Emulator".to_owned(), inner())]);
    assert_eq!(desk.depth(), 0);
    assert_eq!(desk.workspace.temporary.copies().len(), 1);
    assert_eq!(desk.copies(name).len(), 1, "one copy, not two");
    assert_eq!(
        desk.workspace.status,
        format!("Opened {name} in Emulator · Temporary copy")
    );
}

/// The program that the alert names is asked for each time: nothing is
/// remembered, whatever the answer was.
#[test]
fn cancel_opens_nothing_and_the_next_double_click_asks_again() {
    let name = "ask-again.xapk";
    let mut desk = Desk::compressed(
        &[(name, inner())],
        Ok(vec![program("Emulator", true)]),
        &[NativeAlertAnswer::Cancel, PROGRAM, ARCHIVE],
    );

    desk.double_click(name);
    assert_eq!((desk.asked(), desk.depth()), (1, 0));
    assert!(desk.opened().is_empty());
    assert!(desk.copies(name).is_empty(), "{:?}", desk.copies(name));
    assert!(desk.workspace.error.is_none(), "{:?}", desk.workspace.error);
    assert_eq!(desk.workspace.status, format!("“{name}” was not opened."));

    desk.double_click(name);
    assert_eq!((desk.asked(), desk.opened().len()), (2, 1));
    desk.double_click(name);
    assert_eq!((desk.asked(), desk.depth()), (3, 1));
}

/// The contents decide: a file that is no archive opens in its program at
/// once, whatever its name says, from its only copy.
#[test]
fn a_file_that_is_no_archive_opens_in_its_program_without_a_question() {
    let mut desk = Desk::new(
        &[
            (b"plain-notes-1057.txt", b"notes"),
            (b"damaged-1057.apk", b"not an archive"),
        ],
        Ok(vec![program("Editor", true)]),
        &[],
    );
    for (name, bytes) in [
        ("plain-notes-1057.txt", b"notes".as_slice()),
        ("damaged-1057.apk", b"not an archive"),
    ] {
        desk.double_click(name);
        assert_eq!(
            desk.system_opened(name),
            [bytes.to_vec()],
            "{:?}",
            desk.workspace.error
        );
        assert_eq!(desk.copies(name).len(), 1, "{name}");
    }
    assert_eq!((desk.asked(), desk.depth()), (0, 0));
}

/// A plain archive opens in the window at once, also when another program
/// is the system's choice for it.
#[test]
fn a_plain_archive_is_never_asked_about() {
    let mut desk = Desk::new(
        &[(b"inner.zip", &inner())],
        Ok(vec![program("Other Archiver", true)]),
        &[],
    );
    desk.double_click("inner.zip");
    assert_eq!((desk.asked(), desk.depth()), (0, 1));
    assert!(desk.opened().is_empty());
}

/// A file that is an archive inside and that Settings lists as a document,
/// or whose kind has an editor, still opens in its program.
#[test]
fn documents_and_kinds_with_an_editor_are_never_asked_about() {
    let mut desk = Desk::new(
        &[(b"report-1057.docx", &inner()), (b"game.xapk", &inner())],
        Ok(vec![program("Writer", true), program("Tool", false)]),
        &[],
    );
    let settings = desk._fixture.directory.join("settings.json");
    arcforge_core::settings::update(&settings, |settings| {
        settings.set_preferred_editor("xapk", Some("/apps/Tool"));
    })
    .unwrap();
    desk.workspace.load_settings(settings, &desk.context);
    for name in ["report-1057.docx", "game.xapk"] {
        desk.double_click(name);
    }
    assert_eq!(desk.system_opened("report-1057.docx"), [inner()]);
    assert_eq!(desk.opened(), [("Tool".to_owned(), inner())]);
    assert_eq!((desk.asked(), desk.depth()), (0, 0));
}

/// With no program for the file, or with ArcForge as its program, there is
/// nothing to choose between.
#[test]
fn an_archive_that_no_other_program_opens_is_shown_without_a_question() {
    for list in [vec![], vec![program("ArcForge", true)]] {
        let mut desk = Desk::new(&[(b"game.xapk", &inner())], Ok(list), &[]);
        desk.double_click("game.xapk");
        assert_eq!(
            (desk.asked(), desk.depth()),
            (0, 1),
            "{:?}",
            desk.workspace.error
        );
        assert!(desk.opened().is_empty());
    }
}

/// A system that cannot name the program still has one.
#[test]
fn a_program_without_a_known_name_is_the_default_app() {
    let mut desk = Desk::new(
        &[(b"game.xapk", &inner())],
        Err("no desktop portal".into()),
        &[NativeAlertAnswer::Cancel],
    );
    desk.double_click("game.xapk");
    let alerts = desk.alerts.lock().unwrap().clone();
    assert_eq!(
        labels(&alerts[0]),
        [
            platform_case("Open as Archive"),
            platform_case("Open in Default App")
        ]
    );
}

/// An old Word document has parts that ArcForge lists, and nobody calls it
/// an archive: its program opens it. It shows here when no program does.
#[test]
fn a_file_with_parts_goes_to_its_program_and_opens_here_without_one() {
    let compound = include_bytes!("../../../../tests/fixtures/compound/storage-v3.cfb");
    let name = "letter-1057.doc";
    let entries: [(&[u8], &[u8]); 1] = [(name.as_bytes(), compound)];
    let mut desk = Desk::new(&entries, Ok(vec![program("Writer", true)]), &[]);
    desk.double_click(name);
    assert_eq!((desk.asked(), desk.depth()), (0, 0));
    assert_eq!(desk.system_opened(name).len(), 1);

    let mut desk = Desk::new(&entries, Ok(vec![]), &[]);
    desk.double_click(name);
    assert_eq!((desk.asked(), desk.depth()), (0, 1));
    assert_eq!(desk.system_opened(name).len(), 1, "only the first one");
}

/// Go > Open, and Return with it, does what a double-click does.
#[test]
fn go_open_asks_like_a_double_click() {
    let mut desk = Desk::new(
        &[
            (b"game.xapk", &inner()),
            (b"inner.zip", &inner()),
            (b"go-open-1057.txt", b"notes"),
        ],
        Ok(vec![program("Emulator", true)]),
        &[PROGRAM],
    );
    let go_open = |desk: &mut Desk, name: &str| {
        let key = RowKey::Entry(desk.entry(name));
        desk.workspace
            .select_row_key(&key, egui::Modifiers::NONE, &desk.context);
        finish_job(&mut desk.workspace);
        assert!(desk.workspace.toolbar_state().can_open_selected_folder);
        desk.workspace
            .dispatch_command(WorkspaceCommand::OpenSelectedFolder, &desk.context);
        desk.settle();
    };
    go_open(&mut desk, "game.xapk");
    assert_eq!((desk.asked(), desk.opened().len()), (1, 1));
    go_open(&mut desk, "go-open-1057.txt");
    assert_eq!(desk.system_opened("go-open-1057.txt"), [b"notes"]);
    go_open(&mut desk, "inner.zip");
    assert_eq!((desk.asked(), desk.depth()), (1, 1));
}

/// The commands of the row menu say what they do, so they do not ask.
#[test]
fn the_row_menu_opens_without_a_question() {
    let mut desk = Desk::new(
        &[(b"game.xapk", &inner())],
        Ok(vec![program("Emulator", true)]),
        &[],
    );
    let entry = desk.entry("game.xapk");
    desk.workspace.run_menu_command(
        MenuCommand::OpenWith {
            entry,
            application: program("Emulator", true),
        },
        &desk.context,
    );
    desk.settle();
    assert_eq!(desk.opened().len(), 1);
    desk.workspace
        .run_menu_command(MenuCommand::OpenArchive(entry), &desk.context);
    desk.settle();
    assert_eq!((desk.asked(), desk.depth()), (0, 1));
}

/// An archive inside opens from the saved file only, so with staged changes
/// the program is the one way to open the file.
#[test]
fn with_staged_changes_the_program_opens_the_file() {
    let name = "staged-1057.xapk";
    let mut desk = Desk::new(
        &[(name.as_bytes(), &inner())],
        Ok(vec![program("Emulator", true)]),
        &[],
    );
    desk.workspace
        .edit(EditAction::Comment("A note".into()), &desk.context);
    finish_job(&mut desk.workspace);
    desk.double_click(name);
    assert_eq!((desk.asked(), desk.depth()), (0, 0));
    assert_eq!(desk.system_opened(name), [inner()]);
}

/// The answer to a question about an archive that the window no longer
/// shows opens nothing, and the copy goes.
#[test]
fn a_question_ends_with_the_archive_it_is_about() {
    let name = "ask-stale.xapk";
    let mut desk = Desk::compressed(
        &[(name, inner())],
        Ok(vec![program("Emulator", true)]),
        &[PROGRAM],
    );
    let entry = desk.entry(name);
    desk.workspace.open_file(entry, &desk.context);
    finish_job(&mut desk.workspace);
    assert!(desk.workspace.open_choice.is_some());
    assert!(!desk.workspace.workspace_idle(), "the question is modal");
    assert_eq!(desk.copies(name).len(), 1);
    desk.workspace.generation += 1;
    desk.settle();
    assert!(desk.opened().is_empty());
    assert_eq!(desk.depth(), 0);
    assert!(desk.copies(name).is_empty());
}

fn encrypted_desk(
    name: &str,
    contents: &[u8],
    answers: &[NativeAlertAnswer],
) -> (Desk, Arc<Mutex<usize>>) {
    use arcforge_core::archive::{
        ArchivePassword, CreateOptions, InputLimits, NewArchiveEncryption, StreamLimits,
        create_archive_encrypted, plan_new_archive_inputs,
    };
    let fixture = Fixture::new(b"unused.txt");
    let input = fixture.directory.join(name);
    fs::write(&input, contents).unwrap();
    let cancel = CancellationToken::new();
    let inputs = plan_new_archive_inputs(
        std::slice::from_ref(&input),
        &InputLimits::from(&StreamLimits::user_started()),
        &cancel,
    )
    .unwrap();
    fs::remove_file(&fixture.path).unwrap();
    create_archive_encrypted(
        &inputs,
        &fixture.path,
        &CreateOptions::default(),
        Some(&NewArchiveEncryption {
            password: ArchivePassword::new("outer-1057".into()).unwrap(),
            encrypt_names: false,
        }),
        &StreamLimits::user_started(),
        &cancel,
        &mut |_| {},
    )
    .unwrap();
    let mut desk = Desk::with(fixture, Ok(vec![program("Emulator", true)]), answers);
    let passwords = Arc::new(Mutex::new(0));
    let count = passwords.clone();
    desk.workspace
        .set_native_password_prompt(Box::new(move |_, _| {
            *count.lock().unwrap() += 1;
            Box::pin(std::future::ready(crate::PasswordAnswer::Typed {
                password: crate::Zeroizing::new("outer-1057".to_owned()),
                confirmation: None,
                remember: false,
            }))
        }));
    (desk, passwords)
}

#[test]
fn windows_requires_consent_before_another_app_receives_a_decrypted_copy() {
    let name = "private-guide.txt";
    let (mut desk, prompts) = encrypted_desk(
        name,
        b"test contents",
        &[NativeAlertAnswer::Cancel, NativeAlertAnswer::Action(0)],
    );
    desk.workspace.windows_workspace = true;
    desk.double_click(name);
    assert_eq!(desk.asked(), 1);
    assert!(desk.system_opened(name).is_empty());
    assert!(desk.opened().is_empty());
    assert!(desk.copies(name).is_empty());
    assert!(desk.workspace.temporary.copies().is_empty());
    let alert = desk.alerts.lock().unwrap()[0].clone();
    assert!(alert.question.contains("decrypted"));
    assert!(!format!("{alert:?}").contains(name));
    assert_eq!(alert.dismiss, crate::lifecycle::Dismiss::Cancel);
    assert_eq!(labels(&alert), ["Open"]);
    let entry = desk.entry(name);
    desk.workspace.open_file_in(
        entry,
        crate::open_file::OpenTarget::Application(program("Editor", false)),
        &desk.context,
    );
    desk.settle();
    assert_eq!(desk.asked(), 2);
    assert_eq!(*prompts.lock().unwrap(), 1);
    assert_eq!(
        desk.opened(),
        [("Editor".to_owned(), b"test contents".to_vec())]
    );
    assert_eq!(desk.workspace.temporary.copies().len(), 1);
}

#[test]
fn windows_cannot_share_a_decrypted_copy_after_the_archive_changes() {
    let name = "stale-private.txt";
    let (mut desk, _) = encrypted_desk(name, b"private", &[NativeAlertAnswer::Action(0)]);
    desk.workspace.windows_workspace = true;
    desk.workspace.open_file(desk.entry(name), &desk.context);
    desk.settle_with(|desk| {
        if desk.workspace.open_choice.is_some() {
            desk.workspace.generation += 1;
        }
    });
    assert!(desk.opened().is_empty());
    assert!(desk.system_opened(name).is_empty());
    assert!(desk.copies(name).is_empty());
    assert!(desk.workspace.temporary.copies().is_empty());
}

#[test]
fn windows_can_inspect_a_protected_archive_here_without_sharing_it() {
    let name = "private.xapk";
    let (mut desk, _) = encrypted_desk(
        name,
        &inner(),
        &[PROGRAM, NativeAlertAnswer::Cancel, ARCHIVE],
    );
    desk.workspace.windows_workspace = true;
    desk.double_click(name);
    assert_eq!(desk.asked(), 2);
    assert!(desk.opened().is_empty());
    assert!(desk.copies(name).is_empty());
    desk.double_click(name);
    assert_eq!(desk.asked(), 3);
    assert_eq!(desk.depth(), 1);
    assert!(desk.opened().is_empty());
}

/// An encrypted file asks for the password once, before the question; the
/// answer needs no second one.
#[test]
fn an_encrypted_file_asks_for_the_password_once() {
    #[cfg(target_os = "macos")]
    let decisions = [
        (ARCHIVE, false, false),
        (PROGRAM, false, false),
        (PROGRAM, true, false),
        (PROGRAM, false, true),
    ];
    #[cfg(not(target_os = "macos"))]
    let decisions = [(ARCHIVE, false, false), (PROGRAM, false, false)];
    for (answer, changed, replaced) in decisions {
        let program_chosen = matches!(answer, PROGRAM);
        let (mut desk, passwords) = encrypted_desk("secret.xapk", &inner(), &[answer]);
        let entry = desk.entry("secret.xapk");
        desk.workspace.open_file(entry, &desk.context);
        desk.settle_with(|desk| {
            if desk.workspace.open_choice.is_some() {
                if changed {
                    desk.workspace.source_changed = true;
                }
                if replaced {
                    fs::write(
                        &desk._fixture.path,
                        stored_zip(b"other.txt", b"replacement"),
                    )
                    .unwrap();
                }
            }
        });
        #[cfg(target_os = "macos")]
        {
            let alerts = desk.alerts.lock().unwrap();
            let [alert] = alerts.as_slice() else {
                panic!("expected a single decision")
            };
            assert!(
                !alert.question.contains("secret.xapk") && !alert.detail.contains("secret.xapk")
            );
            assert!(alert.detail.contains("unencrypted"));
            assert_eq!(alert.default_action(), None);
        }
        assert_eq!(
            *passwords.lock().unwrap(),
            1,
            "{} {:?}",
            desk.workspace.status,
            desk.workspace.error
        );
        assert_eq!(desk.asked(), 1);
        if changed || replaced {
            assert!(desk.workspace.source_changed);
            assert!(desk.opened().is_empty());
            assert!(desk.workspace.temporary.copies().is_empty());
            assert!(desk.copies("secret.xapk").is_empty());
            continue;
        }
        assert_eq!(
            (desk.depth(), desk.opened().len()),
            if program_chosen { (0, 1) } else { (1, 0) },
            "{:?}",
            desk.workspace.error
        );
    }
}

fn unpacked(bytes: &[u8]) -> Vec<u8> {
    let mut output = Vec::new();
    std::io::copy(&mut flate2::read::GzDecoder::new(bytes), &mut output).unwrap();
    output
}

/// A partition or a volume of a disk image is no file that somebody packed.
/// It opens here where it is, whatever app takes disk images, and nothing
/// of it is copied.
#[test]
fn a_partition_opens_here_without_a_question_or_a_copy() {
    let fixture = Fixture::new(b"unused.txt");
    let disk = include_bytes!("../../../../tests/fixtures/disk/qcow2-v2.img.gz");
    fs::write(&fixture.path, unpacked(disk)).unwrap();
    let mut desk = Desk::with(fixture, Ok(vec![program("Disk Tool", true)]), &[]);
    for (depth, name) in ["Logical disk.img", "Partition 1.img"].iter().enumerate() {
        let copies = desk.copies_while_opening(name);
        assert!(copies.iter().all(|&count| count == 0), "{name}: {copies:?}");
        assert_eq!(
            (desk.asked(), desk.depth()),
            (0, depth + 1),
            "{name}: {:?}",
            desk.workspace.error
        );
    }
    let private = arcforge_core::archive::temporary::process_session().unwrap();
    for name in ["Logical disk.img", "Partition 1.img"] {
        assert!(files_named(private.path(), name).is_empty(), "{name}");
    }
    assert!(desk.opened().is_empty());
}

/// A plain TAR with the file `name`.
fn tar_with(name: &str, bytes: &[u8]) -> Vec<u8> {
    let mut header = [0_u8; 512];
    header[..name.len()].copy_from_slice(name.as_bytes());
    header[100..108].copy_from_slice(b"0000644\0");
    header[108..116].copy_from_slice(b"0000000\0");
    header[116..124].copy_from_slice(b"0000000\0");
    header[124..136].copy_from_slice(format!("{:011o}\0", bytes.len()).as_bytes());
    header[136..148].copy_from_slice(b"00000000000\0");
    header[148..156].fill(b' ');
    header[156] = b'0';
    header[257..265].copy_from_slice(b"ustar\x0000");
    let sum: u32 = header.iter().map(|&byte| u32::from(byte)).sum();
    header[148..156].copy_from_slice(format!("{sum:06o}\0 ").as_bytes());
    let mut tar = header.to_vec();
    tar.extend_from_slice(bytes);
    tar.resize(tar.len().next_multiple_of(512) + 1024, 0);
    tar
}

/// A disk image that is stored without compression is looked at where it
/// is. It is copied once, for the app the user chose.
#[test]
fn a_stored_image_is_copied_after_the_answer_only() {
    let image = unpacked(include_bytes!(
        "../../../../tests/fixtures/disk/optical-plain.iso.gz"
    ));
    for (name, tar) in [("stored-1057.iso", false), ("stored-tar-1057.iso", true)] {
        let archive = if tar {
            tar_with(name, &image)
        } else {
            stored_zip_entries(&[(name.as_bytes(), &image)])
        };
        for answer in [ARCHIVE, PROGRAM, NativeAlertAnswer::Cancel] {
            let fixture = Fixture::new(b"unused.txt");
            fs::write(&fixture.path, &archive).unwrap();
            let mut desk = Desk::with(
                fixture,
                Ok(vec![program("Disk Tool", true)]),
                std::slice::from_ref(&answer),
            );
            let entry = desk.entry(name);
            desk.workspace.open_file(entry, &desk.context);
            finish_job(&mut desk.workspace);
            assert!(
                desk.workspace.open_choice.is_some(),
                "{name}: {:?}",
                desk.workspace.error
            );
            assert!(desk.copies(name).is_empty(), "{:?}", desk.copies(name));
            let private = arcforge_core::archive::temporary::process_session().unwrap();
            assert!(files_named(private.path(), name).is_empty());

            desk.settle();
            let (opened, depth) = match answer {
                ARCHIVE => (vec![], 1),
                PROGRAM => (vec![("Disk Tool".to_owned(), image.clone())], 0),
                _ => (vec![], 0),
            };
            assert_eq!(desk.asked(), 1);
            assert_eq!(desk.depth(), depth, "{name}: {:?}", desk.workspace.error);
            assert_eq!(desk.copies(name).len(), opened.len());
            assert!(desk.opened() == opened, "{name}: {answer:?}");
        }
    }
}

/// ArcForge asks the system for an app before it makes a copy, so a type
/// that only ArcForge opens is not copied for nobody.
#[test]
fn no_copy_is_made_for_a_type_that_no_program_opens() {
    let name = "nobody-1057.iso";
    for list in [vec![], vec![program("ArcForge", true)]] {
        let mut desk = Desk::compressed(&[(name, inner())], Ok(list), &[]);
        let copies = desk.copies_while_opening(name);
        assert!(copies.iter().all(|&count| count == 0), "{copies:?}");
        assert_eq!((desk.asked(), desk.depth()), (0, 1));
    }
}

/// A ZIP with `entries`, each compressed.
fn compressed_zip(entries: &[(&str, Vec<u8>)]) -> Vec<u8> {
    use std::io::Write as _;
    let folder = Fixture::new(b"unused.txt");
    let inputs: Vec<PathBuf> = entries
        .iter()
        .map(|(name, bytes)| {
            let path = folder.directory.join(name);
            fs::File::create(&path).unwrap().write_all(bytes).unwrap();
            path
        })
        .collect();
    let output = folder.directory.join("compressed.zip");
    let cancel = CancellationToken::new();
    let limits = arcforge_core::archive::StreamLimits::user_started();
    let inputs = arcforge_core::archive::plan_new_archive_inputs(
        &inputs,
        &arcforge_core::archive::InputLimits::from(&limits),
        &cancel,
    )
    .unwrap();
    arcforge_core::archive::create_archive(
        &inputs,
        &output,
        &arcforge_core::archive::CreateOptions::default(),
        &limits,
        &cancel,
        &mut |_| {},
    )
    .unwrap();
    fs::read(&output).unwrap()
}

/// A copy that needs more memory than is available asks with the memory
/// alert and goes on by itself, for a file that is looked at and for one
/// that only goes to its app. What the user agreed to for the archive is
/// not asked about again. The capture-only memory source stands in for a
/// machine short of memory.
#[cfg(feature = "native-capture")]
#[test]
fn a_copy_past_the_memory_available_asks_and_goes_on() {
    use arcforge_core::archive::memory::capture_memory;
    let _memory = super::hold_capture_memory();
    // One raw block in a frame with a 512 MiB window and no content size:
    // its decoder needs the whole window.
    let wide = |bytes: &[u8]| {
        let mut frame = vec![0x28, 0xb5, 0x2f, 0xfd, 0x00, 19 << 3];
        frame.extend_from_slice(&(1 | (bytes.len() as u32) << 3).to_le_bytes()[..3]);
        frame.extend_from_slice(bytes);
        frame
    };
    for (name, bytes, choice) in [
        ("wide-1057.xapk", inner(), true),
        ("wide-1057.txt", b"notes".to_vec(), false),
    ] {
        let mut fixture = Fixture::new(b"unused.txt");
        fixture.path = fixture.directory.join(format!("{name}.zst"));
        fs::write(&fixture.path, wide(&bytes)).unwrap();
        // The memory alert, then the question about the archive.
        let answers = [NativeAlertAnswer::Action(0), PROGRAM, PROGRAM];
        capture_memory::set(Some(64 << 30));
        let mut desk = Desk::with(fixture, Ok(vec![program("Tool", true)]), &answers);
        let document = desk.workspace.document.clone().unwrap();
        capture_memory::set(Some(64 << 20));

        let opened = |desk: &Desk| {
            let mut copies = desk.system_opened(name);
            copies.extend(desk.opened().into_iter().map(|(_, bytes)| bytes));
            copies
        };
        desk.double_click(name);
        let questions: Vec<String> = desk
            .alerts
            .lock()
            .unwrap()
            .iter()
            .map(|alert| alert.question.clone())
            .collect();
        assert_eq!(
            questions.len(),
            1 + usize::from(choice),
            "{name}: {questions:?} {} {:?}",
            desk.workspace.status,
            desk.workspace.error
        );
        assert!(questions[0].contains("of memory"), "{questions:?}");
        assert!(document.agreed_memory().is_some());
        assert_eq!(opened(&desk), std::slice::from_ref(&bytes), "{name}");
        assert!(desk.workspace.error.is_none(), "{:?}", desk.workspace.error);

        desk.double_click(name);
        assert_eq!(desk.asked(), 1 + 2 * usize::from(choice), "{name}");
        assert_eq!(opened(&desk), [bytes.clone(), bytes]);
    }
}

/// Cancel in the memory alert opens nothing, and no error stays behind.
#[cfg(feature = "native-capture")]
#[test]
fn a_copy_the_user_gives_no_memory_to_is_not_made() {
    use arcforge_core::archive::memory::capture_memory;
    let _memory = super::hold_capture_memory();
    let name = "wide-canceled-1057.txt";
    let mut fixture = Fixture::new(b"unused.txt");
    fixture.path = fixture.directory.join(format!("{name}.zst"));
    let mut frame = vec![0x28, 0xb5, 0x2f, 0xfd, 0x00, 19 << 3];
    frame.extend_from_slice(&(1_u32 | 5 << 3).to_le_bytes()[..3]);
    frame.extend_from_slice(b"notes");
    fs::write(&fixture.path, frame).unwrap();
    capture_memory::set(Some(64 << 30));
    let mut desk = Desk::with(fixture, Ok(vec![]), &[NativeAlertAnswer::Cancel]);
    capture_memory::set(Some(64 << 20));
    desk.double_click(name);
    assert_eq!(desk.asked(), 1);
    assert!(desk.system_opened(name).is_empty());
    assert!(desk.copies(name).is_empty());
    assert!(desk.workspace.error.is_none(), "{:?}", desk.workspace.error);
    assert!(
        desk.workspace.status.starts_with("Nothing was written"),
        "{}",
        desk.workspace.status
    );
}

/// The temporary volume keeps no download mark, so no app may get the copy
/// of a downloaded file. The window may still show it: an archive opens
/// here at once, and any other file says why its app does not get it.
#[test]
fn a_copy_without_its_download_mark_opens_here_and_goes_to_no_program() {
    let archive = "unmarked-1057.xapk";
    let text = "unmarked-1057.txt";
    let entries = [(archive, inner()), (text, b"notes".to_vec())];
    let mut desk = Desk::compressed(&entries, Ok(vec![program("Tool", true)]), &[]);

    desk.double_click(text);
    let error = desk.workspace.error.clone().unwrap_or_default();
    assert!(error.contains("downloaded-from-the-internet"), "{error}");
    assert!(desk.system_opened(text).is_empty());
    assert!(desk.copies(text).is_empty());

    desk.double_click(archive);
    assert_eq!(
        (desk.asked(), desk.depth()),
        (0, 1),
        "{:?}",
        desk.workspace.error
    );
    assert!(desk.opened().is_empty());
    assert!(desk.copies(archive).is_empty());
}

/// A stored file is asked about before its copy exists, so the refusal
/// comes with the choice of the app. The archive can still open here.
#[test]
fn a_program_chosen_for_a_file_without_its_download_mark_is_refused() {
    let name = "unmarked-stored-1057.xapk";
    let mut desk = Desk::new(
        &[(name.as_bytes(), &inner())],
        Ok(vec![program("Tool", true)]),
        &[PROGRAM, ARCHIVE],
    );
    desk.double_click(name);
    let error = desk.workspace.error.clone().unwrap_or_default();
    assert!(error.contains("downloaded-from-the-internet"), "{error}");
    assert_eq!((desk.opened().len(), desk.depth()), (0, 0));
    assert!(desk.copies(name).is_empty());
    desk.double_click(name);
    assert_eq!((desk.asked(), desk.depth()), (2, 1));
}
