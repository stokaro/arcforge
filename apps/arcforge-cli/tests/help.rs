//! Help as a user gets it from the program: it needs nothing around it, its
//! examples work, and the completion scripts work in the shells.

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};
use std::sync::atomic::{AtomicU64, Ordering};

use arcforge_core::settings::PORTABLE_HOME;
use serde_json::{Value, json};

static SEQUENCE: AtomicU64 = AtomicU64::new(0);

struct Folder(PathBuf);

impl Folder {
    fn new() -> Self {
        let folder = std::env::temp_dir().join(format!(
            "arcforge-cli-help-{}-{}",
            std::process::id(),
            SEQUENCE.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir(&folder).unwrap();
        Self(fs::canonicalize(folder).unwrap())
    }

    fn path(&self, name: &str) -> PathBuf {
        self.0.join(name)
    }

    fn write(&self, name: &str, data: &[u8]) {
        let path = self.path(name);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, data).unwrap();
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn afc() -> Command {
    let mut command = Command::new(env!("CARGO_BIN_EXE_afc"));
    command.stdin(Stdio::null());
    command
}

/// The paths of all commands, from the program.
fn commands() -> Vec<String> {
    let output = afc().args(["commands", "--json"]).output().unwrap();
    let list: Value = serde_json::from_slice(&output.stdout).unwrap();
    list["data"]["commands"]
        .as_array()
        .unwrap()
        .iter()
        .map(|command| command["path"].as_str().unwrap().to_owned())
        .collect()
}

fn topics() -> Vec<String> {
    let output = afc().args(["commands", "--json"]).output().unwrap();
    let list: Value = serde_json::from_slice(&output.stdout).unwrap();
    list["data"]["topics"]
        .as_array()
        .unwrap()
        .iter()
        .map(|topic| topic["name"].as_str().unwrap().to_owned())
        .collect()
}

/// Help with no standard input, an empty PATH, no home, no display and no
/// settings. It exits with 0, writes only to standard output and leaves the
/// folder as it was.
#[test]
fn help_needs_nothing_and_changes_nothing() {
    let folder = Folder::new();
    let mut lines: Vec<String> = vec![String::new(), "-h".into(), "--help".into(), "help".into()];
    for path in commands() {
        lines.push(format!("{path} -h"));
        lines.push(format!("{path} --help"));
        lines.push(format!("help {path}"));
    }
    lines.extend(topics().iter().map(|topic| format!("help {topic}")));
    // A missing archive, a missing Midnight Commander and wrong options do
    // not matter to somebody who asks for help.
    for line in [
        "extract no-such.zip -h",
        "extract no-such.zip --help",
        "create --format rar --help",
        "names convert no-such.zip -h",
    ] {
        lines.push(line.into());
    }
    for line in lines {
        let mut command = Command::new(env!("CARGO_BIN_EXE_afc"));
        command
            .args(line.split_whitespace())
            .current_dir(&folder.0)
            .env_clear()
            .env("PATH", "");
        // Windows starts no program without it.
        if let Some(root) = std::env::var_os("SystemRoot") {
            command.env("SystemRoot", root);
        }
        let output = without_stdin(command);
        assert_eq!(
            output.status.code(),
            Some(0),
            "afc {line}: {}",
            String::from_utf8_lossy(&output.stderr)
        );
        assert!(output.stderr.is_empty(), "afc {line}");
        let text = String::from_utf8(output.stdout).unwrap();
        assert!(text.ends_with('\n') && text.len() > 100, "afc {line}");
        assert!(!text.contains('\u{1b}'), "afc {line}");
    }
    assert_eq!(fs::read_dir(&folder.0).unwrap().count(), 0);
}

/// Run with standard input closed, not only empty.
#[cfg(unix)]
fn without_stdin(command: Command) -> Output {
    let mut shell = Command::new("/bin/sh");
    shell
        .arg("-c")
        .arg("exec \"$0\" \"$@\" <&-")
        .arg(command.get_program())
        .args(command.get_args())
        .current_dir(command.get_current_dir().unwrap())
        .env_clear()
        .envs(
            command
                .get_envs()
                .filter_map(|(name, value)| Some((name, value?))),
        );
    shell.output().unwrap()
}

#[cfg(not(unix))]
fn without_stdin(mut command: Command) -> Output {
    command.stdin(Stdio::null()).output().unwrap()
}

/// The lines below "Examples" of a page that is wide enough for them.
fn examples(path: &str) -> Vec<String> {
    let output = afc()
        .arg("help")
        .args(path.split(' '))
        .env("COLUMNS", "120")
        .output()
        .unwrap();
    let text = String::from_utf8(output.stdout).unwrap();
    text.lines()
        .skip_while(|line| *line != "Examples")
        .skip(1)
        .take_while(|line| !line.is_empty())
        .map(|line| line.trim().to_owned())
        .collect()
}

/// A command line as a POSIX shell reads it: quotes, `$name`, and where its
/// output goes.
fn shell(line: &str, values: &BTreeMap<&str, String>) -> (Vec<String>, Option<String>) {
    let mut words: Vec<String> = Vec::new();
    let mut word: Option<String> = None;
    let mut quote = None;
    for character in line.chars() {
        match (character, quote) {
            ('\'' | '"', None) => {
                quote = Some(character);
                word.get_or_insert_default();
            }
            (character, Some(open)) if character == open => quote = None,
            (' ', None) => words.extend(word.take()),
            _ => word.get_or_insert_default().push(character),
        }
    }
    words.extend(word);
    let mut words: Vec<_> = words
        .into_iter()
        .map(|word| match word.strip_prefix('$') {
            Some(name) => values
                .get(name)
                .unwrap_or_else(|| panic!("{line} needs ${name}"))
                .clone(),
            None => word,
        })
        .collect();
    let mut target = None;
    if let Some(place) = words.iter().position(|word| word == ">") {
        target = Some(words.remove(place + 1));
        words.remove(place);
    }
    (words, target)
}

/// Bytes that do not compress, so a size in an example is about right.
fn noise(length: usize) -> Vec<u8> {
    let mut state = 0x2545_f491_4f6c_dd1d_u64;
    std::iter::repeat_with(|| {
        state ^= state << 13;
        state ^= state >> 7;
        state ^= state << 17;
        (state >> 32) as u8
    })
    .take(length)
    .collect()
}

/// The folder the examples are about.
fn fixture() -> Folder {
    let folder = Folder::new();
    folder.write("photos/first.jpg", &noise(150_000));
    folder.write("photos/second.jpg", &noise(120_000));
    folder.write("photos/notes.txt", b"Summer\n");
    folder.write("src/main.rs", b"fn main() {}\n");
    let preset = json!({
        "version": 1,
        "presets": [{
            "name": "Photos",
            "preset": { "version": 1, "kind": "create", "format": "zip", "level": 9 }
        }]
    });
    folder.write("photos.preset.json", preset.to_string().as_bytes());
    folder
}

fn run(folder: &Folder, args: &[String]) -> Output {
    afc()
        .args(args)
        .current_dir(&folder.0)
        .env(PORTABLE_HOME, folder.path("settings"))
        .output()
        .unwrap()
}

/// Run an example that asks for a password where nobody can answer it: on
/// Windows without a console, which is the terminal there, and elsewhere only
/// when this test has no terminal either. A developer's terminal would wait.
fn run_unasked(folder: &Folder, args: &[String]) -> Option<Output> {
    #[cfg(unix)]
    if fs::File::open("/dev/tty").is_ok() {
        eprintln!("a terminal is here; afc {} is not run", args.join(" "));
        return None;
    }
    let mut command = afc();
    command
        .args(args)
        .current_dir(&folder.0)
        .env(PORTABLE_HOME, folder.path("settings"));
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt as _;
        const DETACHED_PROCESS: u32 = 0x0000_0008;
        command.creation_flags(DETACHED_PROCESS);
    }
    Some(command.output().unwrap())
}

fn good(folder: &Folder, line: &str) -> Vec<u8> {
    let (words, _) = shell(line, &BTreeMap::new());
    let output = run(folder, &words);
    assert!(
        output.status.success(),
        "afc {line}: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    output.stdout
}

/// What a file with this name must start with.
fn signature(name: &str) -> Option<&'static [u8]> {
    Some(match name.rsplit_once('.')?.1 {
        "zip" => b"PK\x03\x04",
        "7z" => b"7z\xbc\xaf\x27\x1c",
        "rar" => b"Rar!\x1a\x07",
        "gz" => b"\x1f\x8b",
        _ => return None,
    })
}

/// Every example of every page, in the order of the page, in a folder that
/// has the files they name. Left out is what needs a terminal, Midnight
/// Commander or macOS itself; other tests are about those.
#[test]
fn the_examples_work() {
    let mut failures = Vec::new();
    for path in commands() {
        if path.starts_with("mc ") && path != "mc view prepare" && path != "mc view prune"
            || path.starts_with("quicklook")
        {
            continue;
        }
        let examples = examples(&path);
        assert!(!examples.is_empty(), "{path}");
        let folder = fixture();
        let mut values = BTreeMap::new();
        // What exists before the first example, unless that example makes it.
        if path != "create" {
            good(&folder, "create photos.zip photos/");
        }
        match path.split(' ').next().unwrap() {
            "cleanup" => {
                folder.write("photos/.DS_Store", &desktop_store());
                fs::remove_file(folder.path("photos.zip")).unwrap();
                good(&folder, "create photos.zip photos/");
                let plan = good(&folder, "cleanup photos.zip --dry-run --json");
                let plan: Value = serde_json::from_slice(&plan).unwrap();
                values.insert("plan", text(&plan["data"]["id"]));
            }
            "export" => {
                let inventory = good(&folder, "inventory photos.zip");
                let inventory: Value = serde_json::from_slice(&inventory).unwrap();
                values.insert("revision", text(&inventory["view_revision"]));
                if path == "export message" {
                    let store = "../../tests/fixtures/outlook/export.pst";
                    let store = Path::new(env!("CARGO_MANIFEST_DIR")).join(store);
                    fs::copy(store, folder.path("mail.pst")).unwrap();
                    fs::create_dir(folder.path("inbox")).unwrap();
                }
            }
            "repair" => {
                good(&folder, "create photos.rar photos/ --recovery-record 10");
            }
            "volumes" => {
                good(
                    &folder,
                    "create photos.rar photos/ --volume-size 100k --recovery-volumes 1",
                );
                if path == "volumes rebuild" {
                    fs::remove_file(folder.path("photos.part02.rar")).unwrap();
                    fs::create_dir(folder.path("rebuilt")).unwrap();
                }
            }
            "preset" => {
                good(&folder, "preset import photos.preset.json");
                fs::copy(
                    folder.path("photos.preset.json"),
                    folder.path("presets.json"),
                )
                .unwrap();
                if path == "preset export" {
                    fs::remove_file(folder.path("presets.json")).unwrap();
                }
            }
            "mc" if path == "mc view prune" => views(&folder),
            "mount" => {
                good(&folder, "create source.tar src");
            }
            "create" => fs::create_dir(folder.path("packed")).unwrap(),
            _ => {}
        }
        for example in examples {
            if example == "mkdir -m 700 views" {
                views(&folder);
                continue;
            }
            let (words, target) = shell(&example, &values);
            assert_eq!(words[0], "afc", "{example}");
            if example.contains("--ask-") {
                // It is accepted, and stops only because nobody can be asked.
                if let Some(output) = run_unasked(&folder, &words[1..]) {
                    let error = String::from_utf8_lossy(&output.stderr);
                    assert!(matches!(output.status.code(), Some(2 | 15)), "{example}");
                    assert!(error.contains("terminal"), "{example}: {error}");
                }
                continue;
            }
            if path == "mount" {
                // Exercise the noninteractive commands through opening the real archive,
                // without ever mounting on the developer's desktop.
                let output = afc()
                    .args(&words[1..])
                    .current_dir(&folder.0)
                    .env_remove("XDG_RUNTIME_DIR")
                    .env(PORTABLE_HOME, folder.path("settings"))
                    .output()
                    .unwrap();
                let error = String::from_utf8_lossy(&output.stderr);
                assert!(
                    !output.status.success() && output.stdout.is_empty(),
                    "{example}"
                );
                assert!(error.contains("XDG_RUNTIME_DIR"), "{example}: {error}");
                continue;
            }
            let output = run(&folder, &words[1..]);
            let error = String::from_utf8_lossy(&output.stderr);
            if !output.status.success() || error.contains("error") {
                failures.push(format!("{path}: {example}: {error}"));
                continue;
            }
            if let Some(target) = target {
                assert!(!output.stdout.is_empty(), "{example}");
                fs::write(folder.path(&target), &output.stdout).unwrap();
            }
            let dry = words.iter().any(|word| word == "--dry-run");
            if let Some(place) = words.iter().position(|word| word == "-o") {
                assert_eq!(
                    folder.path(&words[place + 1]).exists(),
                    !dry,
                    "{path}: {example}"
                );
            }
        }
        for file in fs::read_dir(&folder.0).unwrap() {
            let file = file.unwrap();
            let name = file.file_name().into_string().unwrap();
            if let Some(start) = signature(&name) {
                assert!(
                    fs::read(file.path()).unwrap().starts_with(start),
                    "{path}: {name}"
                );
            }
        }
    }
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

fn text(value: &Value) -> String {
    value
        .as_str()
        .unwrap_or_else(|| panic!("{value}"))
        .to_owned()
}

fn views(folder: &Folder) {
    let views = folder.path("views");
    fs::create_dir(&views).unwrap();
    private(&views);
}

#[cfg(unix)]
fn private(folder: &Path) {
    use std::os::unix::fs::PermissionsExt as _;
    fs::set_permissions(folder, fs::Permissions::from_mode(0o700)).unwrap();
}

#[cfg(not(unix))]
fn private(_: &Path) {}

/// A .DS_Store with one record, as small as Finder writes it.
fn desktop_store() -> Vec<u8> {
    const NAMES: usize = 4100 + 8 + 1024;
    let mut data = vec![0; 4 + 4096 + 2048];
    for (place, value) in [
        (0, 1_u32),
        (8, 4096),
        (12, 2048),
        (16, 4096),
        (36, 2),
        (44, 1),
        (48, 1),
        (52, 4096),
        (136, 1),
        (4100, 3),
        (4108, 4096 | 11),
        (4112, 32 | 5),
        (4116, 128 | 7),
        (NAMES, 1),
        (NAMES + 9, 1),
    ] {
        data[place..place + 4].copy_from_slice(&value.to_be_bytes());
    }
    for (place, bytes) in [
        (4, b"Bud1".as_slice()),
        (140, b"\0\0\0\x01\0xvSrnlong\0\0\0\x01"),
        (NAMES + 4, b"\x04DSDB"),
    ] {
        data[place..place + bytes.len()].copy_from_slice(bytes);
    }
    data
}

/// Whether `shell` is here. CI names the shells that must be, so a test that
/// looks for one that nobody installed does not pass there.
fn available(shell: &str) -> bool {
    let found = Command::new(shell)
        .arg(if shell.starts_with("p") {
            "-Help"
        } else {
            "--version"
        })
        .stdin(Stdio::null())
        .output()
        .is_ok_and(|output| output.status.success());
    let required = std::env::var("ARCFORGE_REQUIRED_SHELLS").unwrap_or_default();
    assert!(
        found || !required.split(',').any(|name| name == shell),
        "{shell} is not installed"
    );
    if !found {
        eprintln!("{shell} is not installed; its completion script is not tested");
    }
    found
}

fn completion(folder: &Folder, shell: &str, file: &str) {
    let script = good(folder, &format!("completion {shell}"));
    folder.write(file, &script);
}

/// What the shells must offer: the line before the cursor, some answers, and
/// some that would be wrong.
const COMPLETIONS: &[(&str, &[&str], &[&str])] = &[
    (
        "afc ex",
        &["extract", "export"],
        &["create", "editor-saved"],
    ),
    ("afc mc view in", &["install"], &["prepare"]),
    (
        "afc mc view install --ho",
        &["--host"],
        &["--qualification", "--output"],
    ),
    (
        "afc create photos.zip photos --tar-",
        &["--tar-format"],
        &["--output", "--type"],
    ),
    (
        "afc create photos.zip photos --format tar.",
        &["tar.gz", "tar.xz"],
        &["zip", "rar"],
    ),
    (
        "afc extract photos.zip --if-exists keep",
        &["keep-both", "keep-newer"],
        &["stop"],
    ),
    ("afc names con", &["convert"], &["preview"]),
    #[cfg(windows)]
    (
        "afc create --format 7z --self-extracting=x",
        &["--self-extracting=x64"],
        &["x64", "native"],
    ),
    #[cfg(windows)]
    (
        "afc create --format 7z --self-extracting x",
        &[],
        &["x64", "native"],
    ),
];

/// Ask `complete` for each line and compare.
fn completes(shell: &str, complete: impl Fn(&str) -> Output) {
    for (line, wanted, unwanted) in COMPLETIONS {
        if cfg!(windows) && line.starts_with("afc mc ") {
            continue;
        }
        // Only PowerShell expands --option=value into a single token here.
        if line.contains("--self-extracting") && !matches!(shell, "pwsh" | "powershell") {
            continue;
        }
        let output = complete(line);
        let offered = String::from_utf8_lossy(&output.stdout).into_owned();
        let offered: Vec<_> = offered.split_whitespace().collect();
        let error = String::from_utf8_lossy(&output.stderr);
        for word in *wanted {
            assert!(
                offered.contains(word),
                "{shell}: {line}: no {word} in {offered:?}: {error}"
            );
        }
        for word in *unwanted {
            assert!(
                !offered.contains(word),
                "{shell}: {line}: {word} in {offered:?}"
            );
        }
    }
}

#[test]
fn completion_works_in_bash() {
    if !available("bash") {
        return;
    }
    let folder = Folder::new();
    completion(&folder, "bash", "afc.bash");
    completes("bash", |line| {
        Command::new("bash")
            .args(["--noprofile", "--norc", "-c"])
            .arg(
                "source ./afc.bash || exit\n\
                 read -ra COMP_WORDS <<< \"$1\"\n\
                 COMP_CWORD=$((${#COMP_WORDS[@]} - 1))\n\
                 COMP_LINE=$1 COMP_POINT=${#1}\n\
                 _afc afc \"${COMP_WORDS[COMP_CWORD]}\" \"${COMP_WORDS[COMP_CWORD - 1]}\"\n\
                 printf '%s\\n' \"${COMPREPLY[@]}\"",
            )
            .args(["bash", line])
            .current_dir(&folder.0)
            .stdin(Stdio::null())
            .output()
            .unwrap()
    });
}

/// Zsh completes only at a prompt, so this types into one.
#[cfg(unix)]
#[test]
fn completion_works_in_zsh() {
    if !available("zsh") {
        return;
    }
    let folder = Folder::new();
    completion(&folder, "zsh", "functions/_afc");
    folder.write(
        "ask.zsh",
        br#"zmodload zsh/zpty || exit 3
TERM=dumb zpty -b prompt zsh -f -i
print -r -- 'PS1=; unsetopt zle_bracketed_paste 2>/dev/null; unset zle_bracketed_paste
fpath=($PWD/functions $fpath); autoload -Uz compinit; compinit -u -D
LISTMAX=0
compadd() {
    local -a kept
    builtin compadd -O kept "$@"
    print -rl -- " kept:"$^kept
    builtin compadd "$@"
}
print read"y"' > setup.zsh
zpty -w prompt "source ./setup.zsh"
zpty -r -m prompt seen '*ready*' || exit 4
zpty -w -n prompt "$1"$'\t'
seen=
quiet=0
repeat 200; do
    sleep 0.05
    if zpty -r -t prompt more; then
        seen+=$more quiet=0
    elif [[ $seen == *kept:* ]] && (( ++quiet > 5 )); then
        break
    fi
done
print -r -- ${seen//kept:/ }
"#,
    );
    completes("zsh", |line| {
        Command::new("zsh")
            .args(["-f", "ask.zsh", line])
            .current_dir(&folder.0)
            .env("HOME", &folder.0)
            .env("TERM", "dumb")
            .stdin(Stdio::null())
            .output()
            .unwrap()
    });
}

#[test]
fn completion_works_in_fish() {
    if !available("fish") {
        return;
    }
    let folder = Folder::new();
    completion(&folder, "fish", "afc.fish");
    completes("fish", |line| {
        Command::new("fish")
            .args([
                "--no-config",
                "-c",
                "source ./afc.fish; complete -C $argv[1] | string split -f1 \\t",
                line,
            ])
            .current_dir(&folder.0)
            .env("HOME", &folder.0)
            .stdin(Stdio::null())
            .output()
            .unwrap()
    });
}

#[test]
fn completion_works_in_powershell() {
    for shell in ["pwsh", "powershell"] {
        if shell == "powershell" && !cfg!(windows) || !available(shell) {
            continue;
        }
        let folder = Folder::new();
        completion(&folder, "powershell", "afc.ps1");
        completes(shell, |line| {
            Command::new(shell)
                .args(["-NoProfile", "-NonInteractive", "-ExecutionPolicy", "Bypass"])
                .arg("-Command")
                .arg(format!(
                    ". ./afc.ps1; \
                     [System.Management.Automation.CommandCompletion]::CompleteInput('{line}', {}, $null)\
                     .CompletionMatches.CompletionText",
                    line.len()
                ))
                .current_dir(&folder.0)
                .env("HOME", &folder.0)
                .stdin(Stdio::null())
                .output()
                .unwrap()
        });
    }
}
