//! What `afc help <topic>` shows: the rules that several commands share.

use arcforge_core::archive::preset::PresetFormat;

use super::rules;

/// One piece of a topic.
#[derive(Debug)]
pub(crate) enum Block {
    Title(&'static str),
    Text(&'static str),
    /// Commands or lines of a file, shown as they are.
    Code(&'static [&'static str]),
    /// A word and what it means.
    Items(&'static [(&'static str, &'static str)]),
    /// The formats `create` writes, from this build.
    NewArchiveFormats,
}

#[derive(Debug)]
pub(crate) struct Topic {
    pub name: &'static str,
    pub about: &'static str,
    pub blocks: &'static [Block],
}

pub(crate) fn topic(name: &str) -> Option<&'static Topic> {
    TOPICS.iter().find(|topic| topic.name == name)
}

/// The rows of [`Block::NewArchiveFormats`].
pub(crate) fn new_archive_formats() -> Vec<(String, String)> {
    PresetFormat::writable()
        .into_iter()
        .map(|format| {
            let mut text = match format {
                PresetFormat::Rar(arcforge_core::archive::rar::RarVersion::Rar4) => {
                    format!(
                        "{}. The name does not say it: use --format rar4",
                        format.label()
                    )
                }
                _ => format!("{}. name.{}", format.label(), format.extension()),
            };
            if let Some(levels) = rules::levels(format) {
                text.push_str(&format!(". Level {levels}"));
            }
            (format.name(), text)
        })
        .collect()
}

pub(crate) const TOPICS: &[Topic] = &[
    Topic {
        name: "filters",
        about: "Choose entries or files by name, kind, size and date",
        blocks: &[
            Block::Text(
                "list, test, hash, extract and delete choose entries of the archive by a filter. create and update choose files on disk by the same options.",
            ),
            Block::Code(&[
                "afc extract photos.zip -o restored --include '*.jpg' --exclude 'draft*'",
                "afc list photos.zip --larger-than 10m --list-affected",
                "afc create backup.zip photos/ --newer-than 7d",
            ]),
            Block::Title("Patterns"),
            Block::Text(
                "Put a pattern in quotes, or the shell replaces it with the names of files.",
            ),
            Block::Items(&[
                ("*.jpg", "Every name that ends in .jpg, in any folder"),
                ("IMG_????.jpg", "? is any one character"),
                ("[a-c]*", "Names that start with a, b or c"),
                ("*.{jpg,png}", "Either of the two"),
                (
                    "photos/*.jpg",
                    "With a slash, the whole path: files directly in photos",
                ),
                ("photos/**/*.jpg", "** is any number of folders"),
                ("cache/", "With a slash at the end, folders only"),
            ]),
            Block::Text(
                "Capital and small letters are the same unless you add --match-case. The form in which Unicode letters are stored makes no difference.",
            ),
            Block::Title("How rules combine"),
            Block::Text(
                "Several --include options select what matches any of them. Kinds work the same way. Names, kinds, sizes and dates must all match. --exclude then takes away from the result, and --exclude alone takes away from everything. A folder that is selected brings what is in it.",
            ),
            Block::Title("Sizes and dates"),
            Block::Items(&[
                ("10m", "10,000,000 bytes. k, m and g are powers of 1,000"),
                (
                    "10MiB",
                    "10,485,760 bytes. KiB, MiB and GiB are powers of 1,024",
                ),
                ("12h, 30d, 2w", "An age: hours, days or weeks before now"),
                ("2026-01-31", "The start of that day"),
            ]),
            Block::Text(
                "An entry without the name, size or date that a rule asks about is not selected, and the command says how many there were.",
            ),
            Block::Title("Check first"),
            Block::Text(
                "--list-affected shows the entries a filter selects and stops. For create and update use --dry-run. When a filter selects nothing, test, hash and extract fail with exit code 4, and delete changes nothing.",
            ),
            Block::Title("A rules file"),
            Block::Text(
                "--filter reads rules from a JSON file, such as one that the desktop exported. It replaces the other filter options.",
            ),
            Block::Title("Git"),
            Block::Text(
                "With create and update, --gitignore leaves out .git and what .gitignore files name. A file you name yourself goes in all the same.",
            ),
        ],
    },
    Topic {
        name: "filenames",
        about: "Read names with a legacy encoding and choose between names",
        blocks: &[
            Block::Text(
                "Old ZIP programs saved names without saying in which encoding. ArcForge then shows them as CP437 and marks them. Choose the right encoding with --filename-encoding. This changes how names are read, never the archive.",
            ),
            Block::Code(&[
                "afc names preview photos.zip --filename-encoding cp866",
                "afc extract photos.zip -o restored --filename-encoding cp866",
            ]),
            Block::Title("Which names change"),
            Block::Items(&[
                ("--filename-encoding", "Names that declare no encoding"),
                (
                    "--filename-encoding-mode force",
                    "All names, also those that declare one. For archives that declare a wrong one",
                ),
                (
                    "--entry-encoding id=encoding",
                    "One entry, when it declares no encoding",
                ),
                (
                    "--recover-entry id=encoding",
                    "One entry, whatever it declares",
                ),
                (
                    "--entry-name id=candidate",
                    "One of the names the entry has. 'afc list --json' shows them",
                ),
            ]),
            Block::Text(
                "The options with an entry ID need --metadata-revision, because an ID is good for one version of the archive. 'afc info' shows the revision. It covers the names and other metadata, not the content of the files.",
            ),
            Block::Title("Use the same choice again"),
            Block::Text(
                "'afc names export-profile' saves the options in a file, and --filename-profile reads it. The profile belongs to that archive. The choices of the desktop are never used here.",
            ),
            Block::Title("Make it permanent"),
            Block::Text(
                "'afc names convert' saves a ZIP with UTF-8 names. Look at --dry-run first.",
            ),
            Block::Code(&[
                "afc names convert photos.zip --filename-encoding cp866 --dry-run",
                "afc names convert photos.zip --filename-encoding cp866 -o utf8.zip",
            ]),
            Block::Text(
                "A name that cannot be decoded is not extracted until you choose an encoding for it.",
            ),
        ],
    },
    Topic {
        name: "passwords",
        about: "Open and write encrypted archives",
        blocks: &[
            Block::Text(
                "A password is never an argument or an environment variable, because other programs can read those. It comes from the terminal or from standard input.",
            ),
            Block::Items(&[
                (
                    "--ask-password",
                    "Ask at the terminal, without showing what you type",
                ),
                (
                    "--password-stdin",
                    "Read the first line of standard input, which must be a pipe or a file",
                ),
            ]),
            Block::Title("Open"),
            Block::Text(
                "With --ask-password you are asked only when the archive needs a password, and up to three times. Without one of the two options nothing is asked: the command fails with exit code 15. A wrong password gives 14. In a format that cannot check a password, such as RAR 4, damage looks the same as a wrong password.",
            ),
            Block::Code(&["afc extract private.zip -o restored --ask-password"]),
            Block::Title("Create"),
            Block::Text(
                "With create the same options encrypt the new archive, and --ask-password asks twice. ZIP, 7z and RAR 5 use AES-256, RAR 4 uses AES-128. --encrypt-names hides the names too, in RAR and 7z. The names in a ZIP can always be read.",
            ),
            Block::Code(&["afc create private.zip photos/ --ask-password"]),
            Block::Title("Change"),
            Block::Text(
                "'afc password' sets a new password or removes it. The other commands that change an encrypted archive need its password and keep it. Files added to an encrypted ZIP are encrypted with AES-256 and the same password.",
            ),
            Block::Title("Scripts"),
            Block::Text(
                "Send the password through a pipe from the program that keeps it. 'afc password' can read two: the first line for --password-stdin, the second for --new-password-stdin.",
            ),
            Block::Text(
                "An --inner archive that needs another password asks for its own with --ask-password. With --password-stdin the same one is tried.",
            ),
        ],
    },
    Topic {
        name: "post-actions",
        about: "Run a program, or move the sources, after the work",
        blocks: &[
            Block::Text(
                "The --after options of create, extract and the commands that save an archive. They run only after the archive work succeeded, and none is on by default. They are shown before the work starts, and by --dry-run.",
            ),
            Block::Code(&[
                "afc create photos.zip photos/ --after-trash-sources",
                "afc extract photos.zip -o restored --after-run ./index.sh --after-run-argument '{result}'",
            ]),
            Block::Title("The sources"),
            Block::Text(
                "With create and update the sources are the files and folders that went into the archive. With extract they are the archive and its volumes. A source moves only after the new archive was read back and compared with it, or after everything in the archive was extracted. An --entry selection or a skipped file keeps the archive where it is, and a source that changed meanwhile stays. Nothing is deleted for good.",
            ),
            Block::Title("A program"),
            Block::Text(
                "--after-run takes a path. It is not looked up in PATH, and no shell is used. Each --after-run-argument is one argument. Three stand for a value when they are the whole argument:",
            ),
            Block::Items(&[
                ("{archive}", "The archive"),
                ("{result}", "What was written: the archive or the folder"),
                ("{operation}", "create, extract or edit"),
            ]),
            Block::Text(
                "The program gets a JSON document about the operation on standard input. It is ended after 600 seconds, or after --after-run-limit. The sources move only when it exits with 0. Never put a password into an argument or a plan.",
            ),
            Block::Title("Several programs"),
            Block::Text(
                "--after-plan reads all of this from a JSON file instead. docs/automation.md in ArcForge's source describes it.",
            ),
            Block::Title("When an action fails"),
            Block::Text(
                "The exit code is 19. The archive work is done and stays, and the output says which action was not.",
            ),
        ],
    },
    Topic {
        name: "output",
        about: "JSON, CSV, quiet output, color and progress",
        blocks: &[
            Block::Text(
                "A result goes to standard output. Errors, notes and progress go to standard error, so a result can be sent to another program.",
            ),
            Block::Text(
                "The text and CSV output of 'afc info', 'afc list' and 'afc test' is followed by the warnings about the archive, such as a missing volume, on standard error. After ten warnings there is a count of the others. They do not change the exit code. With --json they are in data.warnings of 'afc info' and 'afc list'.",
            ),
            Block::Title("JSON"),
            Block::Text(
                "With --json standard output is one document with kind, data and schema_version. A failure is one document on one line of standard error, with kind error and the exit code in data.exit_code. Notes are documents too. A command written wrong gives the reason, the option and the next step.",
            ),
            Block::Code(&["afc list photos.zip --json"]),
            Block::Text(
                "A document gets new members without notice. When a member is removed or means something else, schema_version changes. docs/automation.md in ArcForge's source has the contract, and 'afc commands --json' lists the commands and options of this version.",
            ),
            Block::Title("CSV"),
            Block::Text(
                "'afc list --csv' writes CSV while the archive is read. 'afc export listing' writes a file that is complete or does not exist.",
            ),
            Block::Title("Less and more"),
            Block::Items(&[
                (
                    "-q, --quiet",
                    "No notes, no progress and no confirmation of a save. Errors, warnings and reports stay",
                ),
                (
                    "-v, --verbose",
                    "Notes about how the archive was opened and how long it took",
                ),
                ("--no-progress", "No progress line"),
                (
                    "--color when",
                    "auto, always or never. auto uses color on a terminal unless NO_COLOR is set",
                ),
            ]),
            Block::Text(
                "Progress is shown on a terminal only, for work that takes longer than a moment. Nothing asks a question unless you use --ask-password or --ask-new-password.",
            ),
        ],
    },
    Topic {
        name: "exit-codes",
        about: "What the exit code of afc means",
        blocks: &[
            Block::Items(&[
                ("0", "Success"),
                (
                    "1",
                    "Output could not be written, or a system program failed",
                ),
                (
                    "2",
                    "The command was written wrong. Nothing was opened or written",
                ),
                ("4", "The archive work failed"),
                ("5", "The file is empty"),
                ("6", "The file is not an archive"),
                ("7", "This build does not read the format"),
                ("8", "The archive is incomplete. --scan-entries may list it"),
                ("9", "The archive is damaged. --scan-entries may list it"),
                (
                    "10",
                    "test, hash or volumes check found damage, or a digest in the list of hash --check differs",
                ),
                (
                    "11",
                    "test, hash, extract, create, update or convert worked, but could not read or check everything, or left something out",
                ),
                ("12", "A limit stopped test or hash"),
                (
                    "13",
                    "The reader of the format does not work on this computer",
                ),
                ("14", "The password is wrong"),
                ("15", "A password is needed and none was given"),
                (
                    "16",
                    "The file can be read in more than one way. Choose with --open-as, or with --inner id=interpretation",
                ),
                (
                    "17",
                    "A file that the archive needs beside it is missing, such as a volume. Name it with --sidecar",
                ),
                (
                    "18",
                    "A file that the archive refers to was refused: it is outside the folder, a link, a device or a cycle",
                ),
                (
                    "19",
                    "The archive work succeeded and an --after action did not",
                ),
                (
                    "129, 130, 143",
                    "The command was stopped: the terminal closed, Ctrl+C, or SIGTERM",
                ),
            ]),
            Block::Text(
                "Ctrl+C stops a command at its next check. It then removes its private files and reports what it kept. A second Ctrl+C ends it at once.",
            ),
            Block::Text(
                "On Linux and macOS the process ends by the signal, which a shell shows as that code. On Windows Ctrl+C, Ctrl+Break and closing the console give 130. JSON has the same number in data.exit_code. A program that stops reading the output early, such as head, does not change the code.",
            ),
        ],
    },
    Topic {
        name: "formats",
        about: "The formats of new archives and how the name chooses one",
        blocks: &[
            Block::Text(
                "The longest suffix that ArcForge can write chooses the format of a new archive:",
            ),
            Block::Items(&[
                ("photos.zip", "A ZIP"),
                ("src.tar.gz, src.tgz", "A TAR in gzip"),
                ("notes.txt.gz", "One file in gzip"),
                ("photos.rar", "A RAR 5"),
            ]),
            Block::Text(
                "--format wins over the name and over a preset. It is needed for a name without a suffix that ArcForge knows, such as app.jar, and for RAR 4. When the name ends in the suffix of another format, the command stops before it writes: there is never a ZIP in a file called .7z.",
            ),
            Block::Title("New archives"),
            Block::NewArchiveFormats,
            Block::Text(
                "The formats for one file take one input, or with --each any number. 'afc convert' writes ZIP, 7z and TAR.",
            ),
            Block::Title("Existing archives"),
            Block::Text(
                "An existing archive is read by its content, whatever its name is. 'afc formats' shows every format that this version reads, and what it can do with each. When a file can be read in more than one way, 'afc info' shows how, and --open-as chooses.",
            ),
        ],
    },
    Topic {
        name: "presets",
        about: "Use saved settings with create and extract",
        blocks: &[
            Block::Text(
                "A preset is a set of settings with a name. You make presets in the desktop and manage them with 'afc preset'. A preset is used only when you name it. The default preset of the desktop does nothing here.",
            ),
            Block::Code(&[
                "afc create photos.7z photos/ --preset Photos --dry-run",
                "afc extract photos.zip --preset 'To the archive folder'",
            ]),
            Block::Title("What wins"),
            Block::Text(
                "An option beside the preset, then the preset, then the settings of the desktop, then the defaults of ArcForge. --dry-run shows each value and where it is from. For the format of a new archive: --format, then the preset, then the name. A name that ends in the suffix of another format is an error, also when the preset chose the format.",
            ),
            Block::Title("The folder"),
            Block::Text(
                "With create the first argument is the new archive. To use the folder in the preset, add --preset-destination; then every argument is an input. With extract the preset's folder is used when you give neither -o nor --into.",
            ),
            Block::Title("Passwords and programs"),
            Block::Text(
                "A preset has no password in it. It can say that one is needed, or where the system's credential store has it. Without a terminal use --password-stdin. The programs of a preset from somebody else run only after you approved them in the desktop, or with --allow-programs.",
            ),
            Block::Title("When a preset does not fit"),
            Block::Text(
                "A preset that cannot be used here, such as one whose folder is gone, stops the command with exit code 2, and each setting is named. The settings are in settings.json in ArcForge's folder of your configuration, or in the folder that ARCFORGE_PORTABLE_HOME names.",
            ),
        ],
    },
    Topic {
        name: "limits",
        about: "Stop a command at a size, a time or an amount of memory",
        blocks: &[
            Block::Text(
                "A command has no limit of its own on entries, sizes, reads or time, because you can stop it with Ctrl+C. test and hash are the exception: they read at most four times the archive and 8 GiB more. Set limits for archives you do not trust, or for a script.",
            ),
            Block::Items(&[
                ("--max-entries", "Entries to open and work on"),
                ("--max-entry-bytes", "Uncompressed bytes of one entry"),
                ("--max-total-bytes", "Uncompressed bytes of all entries"),
                (
                    "--max-read-bytes",
                    "Bytes read from the archive file by the whole command",
                ),
                ("--time-limit-seconds", "Seconds for the whole command"),
                ("--max-memory-bytes", "Memory of one decoder"),
            ]),
            Block::Text(
                "One read or time limit is for everything: opening, every --inner level and the work. A limit that was reached ends the command with exit code 4, and test and hash with 12.",
            ),
            Block::Title("Memory"),
            Block::Text(
                "Without --max-memory-bytes a decoder takes what the data needs while that much memory is free. Where that cannot be measured it takes up to 256 MiB. A RAR dictionary takes up to 4 GiB.",
            ),
            Block::Title("Disk space"),
            Block::Text(
                "Extraction and private copies stop while the volume still has 256 MiB free, or 5% of a volume under 5 GiB.",
            ),
            Block::Title("Writing a ZIP"),
            Block::Text(
                "--zip-write-limits chooses a set of limits for create and for the commands that save a ZIP: no-limits, standard or large-archives. A --max option changes one value of the set. The sets are for ZIP only.",
            ),
        ],
    },
    Topic {
        name: "nested",
        about: "Work on an archive inside another archive",
        blocks: &[
            Block::Text(
                "--inner opens an entry as an archive and runs the command on that one. Take the ID from list. Repeat it to go one archive deeper each time.",
            ),
            Block::Code(&[
                "afc list backup.zip",
                "afc list backup.zip --inner 3",
                "afc extract backup.zip --inner 3 --inner 1 -o restored",
            ]),
            Block::Text(
                "Only the chosen entry is decoded, into a private copy that is removed when the command ends, also after Ctrl+C. An archive inside another is read-only: to change it, extract it, change it, and put it back with update.",
            ),
            Block::Title("Several ways to read a file"),
            Block::Text(
                "A file is read by what is at its start. A program with one ZIP or RAR after it opens as that archive. When a file can be read in more than one way, the command fails with exit code 16 and shows the choices. Name one with --open-as, or for an entry with --inner id=interpretation.",
            ),
            Block::Code(&[
                "afc list setup.exe --open-as zip@4096",
                "afc list backup.zip --inner 3=gzip",
            ]),
            Block::Text(
                "A PDF is a document and not an archive. Name the format to list the attachments, scripts and images in it.",
            ),
            Block::Code(&["afc list report.pdf --open-as pdf"]),
        ],
    },
];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_formats_of_new_archives_come_from_the_build() {
        let rows = new_archive_formats();
        assert_eq!(rows.len(), PresetFormat::writable().len());
        let text = |name: &str| {
            &rows
                .iter()
                .find(|(format, _)| format == name)
                .unwrap_or_else(|| panic!("{name} is missing"))
                .1
        };
        assert_eq!(text("zip"), "ZIP. name.zip. Level 1 to 9, default 6");
        assert!(text("rar4").contains("--format rar4"));
    }
}
