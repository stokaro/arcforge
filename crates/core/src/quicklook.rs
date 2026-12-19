//! Where ArcForge's macOS Quick Look extension stands (#684), read from
//! what `pluginkit` prints and from the registered bundles. Nothing here
//! starts a program or changes a registration; the CLI gathers the input.

use std::path::{Path, PathBuf};

use serde::Serialize;

pub const EXTENSION_ID: &str = "com.stokaro.arcforge.quicklook";
/// The extension point `pluginkit -p` asks for.
pub const EXTENSION_POINT: &str = "com.apple.quicklook.preview";
/// The extension's executable, below its bundle.
pub const EXECUTABLE: &str = "Contents/MacOS/arcforge-quicklook";

/// The mark `pluginkit` puts before a line: what the user chose in System
/// Settings.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Election {
    /// No mark: the user chose nothing, and macOS uses the extension.
    Default,
    On,
    Off,
    Debugger,
    Superseded,
    Unknown,
}

impl Election {
    fn of(line: &str) -> (Self, &str) {
        let election = match line.bytes().next() {
            Some(b'+') => Self::On,
            Some(b'-') => Self::Off,
            Some(b'!') => Self::Debugger,
            Some(b'=') => Self::Superseded,
            Some(b'?') => Self::Unknown,
            _ => return (Self::Default, line),
        };
        (election, &line[1..])
    }

    /// Whether macOS may use an extension with this mark.
    pub fn enabled(self) -> bool {
        matches!(self, Self::Default | Self::On | Self::Debugger)
    }
}

/// One line of `pluginkit -m -A -D -v`.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Registration {
    pub identifier: String,
    pub version: String,
    pub election: Election,
    pub path: PathBuf,
}

/// The registrations `pluginkit -m -A -D -v` printed, or the first line
/// that has another form. An answer that cannot be read must not look like
/// "not registered".
pub fn parse_registrations(text: &str) -> Result<Vec<Registration>, String> {
    text.lines()
        .filter(|line| {
            let line = line.trim();
            !line.is_empty() && line != "(no matches)" && !is_count(line)
        })
        .map(|line| registration(line).ok_or_else(|| line.to_owned()))
        .collect()
}

/// The last line, `(3 plug-ins)`.
fn is_count(line: &str) -> bool {
    line.strip_prefix('(')
        .and_then(|line| line.split_once(" plug-in"))
        .is_some_and(|(count, _)| count.parse::<usize>().is_ok())
}

/// `mark identifier(version) TAB UUID TAB date TAB path`.
fn registration(line: &str) -> Option<Registration> {
    let (election, line) = Election::of(line);
    let mut fields = line.trim_start().splitn(4, '\t');
    let (identifier, version) = fields.next()?.trim_end().split_once('(')?;
    let path = fields.nth(2)?;
    (!identifier.is_empty() && path.starts_with('/')).then(|| Registration {
        identifier: identifier.to_owned(),
        version: version.strip_suffix(')').unwrap_or(version).to_owned(),
        election,
        path: path.into(),
    })
}

/// What the bundle of a registration holds now.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct Bundle {
    pub exists: bool,
    /// Whether [`EXECUTABLE`] is there. Asked only for ArcForge's copies.
    pub executable: bool,
    /// `QLSupportedContentTypes` of its Info.plist, if that can be read.
    pub content_types: Vec<String>,
}

/// A registered copy of ArcForge's extension.
#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct Copy {
    pub path: PathBuf,
    pub version: String,
    pub election: Election,
    pub enabled: bool,
    pub bundle_exists: bool,
    pub executable_exists: bool,
}

/// Another enabled extension for some of ArcForge's content types.
#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct Competitor {
    pub identifier: String,
    pub version: String,
    pub election: Election,
    pub path: PathBuf,
    pub shared_content_types: Vec<String>,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum StepKind {
    OpenApp,
    InstallApp,
    ReinstallApp,
    RemoveStaleCopy,
    RemoveExtraCopy,
    TurnOn,
    TurnOffCompetitor,
}

/// Something the user can do about it.
#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct Step {
    pub kind: StepKind,
    /// The copy or the other extension the step is about.
    pub path: Option<PathBuf>,
    pub message: String,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct Status {
    pub copies: Vec<Copy>,
    /// `None` if ArcForge's content types are unknown: no copy has an
    /// Info.plist that can be read.
    pub competitors: Option<Vec<Competitor>>,
    pub steps: Vec<Step>,
}

/// The app that contains an extension.
pub fn containing_app(extension: &Path) -> Option<&Path> {
    extension
        .ancestors()
        .find(|path| path.extension().is_some_and(|extension| extension == "app"))
}

/// The state of ArcForge's extension among `registrations`. `bundled` is
/// the extension in the app this program is part of, registered or not.
pub fn status(
    registrations: &[Registration],
    bundled: Option<&Path>,
    bundle: impl Fn(&Path) -> Bundle,
) -> Status {
    let mut content_types = Vec::new();
    let mut copies = Vec::new();
    for found in registrations {
        if found.identifier != EXTENSION_ID {
            continue;
        }
        let bundle = bundle(&found.path);
        copies.push(Copy {
            path: found.path.clone(),
            version: found.version.clone(),
            election: found.election,
            enabled: found.election.enabled(),
            bundle_exists: bundle.exists,
            executable_exists: bundle.executable,
        });
        content_types.extend(bundle.content_types);
    }
    let bundled = bundled.map(|path| (path, bundle(path)));
    if content_types.is_empty()
        && let Some((_, bundle)) = &bundled
    {
        content_types.clone_from(&bundle.content_types);
    }
    let competitors = (!content_types.is_empty()).then(|| {
        registrations
            .iter()
            .filter(|found| found.identifier != EXTENSION_ID && found.election.enabled())
            .filter_map(|found| {
                let mut shared = bundle(&found.path).content_types;
                shared.retain(|content_type| content_types.contains(content_type));
                (!shared.is_empty()).then(|| Competitor {
                    identifier: found.identifier.clone(),
                    version: found.version.clone(),
                    election: found.election,
                    path: found.path.clone(),
                    shared_content_types: shared,
                })
            })
            .collect::<Vec<_>>()
    });
    let steps = steps(
        &copies,
        competitors.as_deref().unwrap_or_default(),
        bundled.map(|(path, bundle)| (path, bundle.executable)),
    );
    Status {
        copies,
        competitors,
        steps,
    }
}

/// `bundled` is the extension in the app this program is part of, and whether
/// its executable is there.
fn steps(copies: &[Copy], competitors: &[Competitor], bundled: Option<(&Path, bool)>) -> Vec<Step> {
    let step = |kind, path: Option<&Path>, message: String| Step {
        kind,
        path: path.map(Path::to_owned),
        message,
    };
    let app = |extension: &Path| {
        containing_app(extension)
            .unwrap_or(extension)
            .display()
            .to_string()
    };
    let reinstall = |extension: &Path| {
        step(
            StepKind::ReinstallApp,
            Some(extension),
            format!(
                "{} is incomplete. Install ArcForge again: drag it onto Applications, choose Replace and open it once.",
                app(extension)
            ),
        )
    };
    let mut steps = Vec::new();
    let (working, broken): (Vec<_>, Vec<_>) =
        copies.iter().partition(|copy| copy.executable_exists);
    for copy in &broken {
        steps.push(if copy.bundle_exists {
            reinstall(&copy.path)
        } else {
            step(
                StepKind::RemoveStaleCopy,
                Some(&copy.path),
                format!(
                    "macOS lists a copy that is gone. Remove it from the list: pluginkit -r {}",
                    shell_quoted(&copy.path)
                ),
            )
        });
    }
    if working.is_empty() && broken.iter().all(|copy| !copy.bundle_exists) {
        steps.push(match bundled {
            // macOS can take an incomplete copy off its list.
            Some((bundled, false)) => reinstall(bundled),
            Some((bundled, true)) => step(
                StepKind::OpenApp,
                containing_app(bundled),
                format!(
                    "Open {} once. macOS registers the extension then.",
                    app(bundled)
                ),
            ),
            None => step(
                StepKind::InstallApp,
                None,
                "Install ArcForge.app in /Applications and open it once. macOS registers the extension then.".into(),
            ),
        });
    }
    // The copy in /Applications stays, or else the first one.
    let kept = working
        .iter()
        .find(|copy| copy.path.starts_with("/Applications"))
        .or(working.first());
    for copy in &working {
        if kept.is_some_and(|kept| kept.path != copy.path) {
            steps.push(step(
                StepKind::RemoveExtraCopy,
                Some(&copy.path),
                format!(
                    "macOS lists more than one ArcForge. Move the one you do not use to the Trash, such as {}.",
                    app(&copy.path)
                ),
            ));
        }
    }
    if !working.is_empty() && working.iter().all(|copy| !copy.enabled) {
        steps.push(step(
            StepKind::TurnOn,
            kept.map(|copy| copy.path.as_path()),
            "Turn ArcForge's Quick Look extension on in System Settings > General > Login Items & Extensions (macOS 13 and 14: System Settings > Privacy & Security > Extensions > Quick Look; macOS 11 and 12: System Preferences > Extensions > Quick Look).".into(),
        ));
    }
    if working.iter().any(|copy| copy.enabled) {
        for other in competitors {
            steps.push(step(
                StepKind::TurnOffCompetitor,
                Some(&other.path),
                format!(
                    "If Space shows the preview of {} and you want ArcForge's, turn that app's Quick Look extension off in System Settings.",
                    app(&other.path)
                ),
            ));
        }
    }
    steps
}

fn shell_quoted(path: &Path) -> String {
    format!("'{}'", path.display().to_string().replace('\'', r"'\''"))
}

#[cfg(test)]
mod tests {
    use super::*;

    const INSTALLED: &str = "/Applications/ArcForge.app/Contents/PlugIns/ArcForgeQuickLook.appex";
    const OTHER: &str = "/Applications/BetterZip.app/Contents/PlugIns/Quick Look Extension.appex";

    /// A line as macOS 15 and 26 print it
    /// (screenshots/quicklook-lifecycle/*/*/report.json).
    fn line(mark: char, identifier: &str, path: &str) -> String {
        format!(
            "{mark}    {identifier}(0.1.0)\tB6DF7BF4-095C-44FC-B836-2066DAE94ECD\t2026-12-10 13:07:59 +0000\t{path}\n"
        )
    }

    fn own(mark: char, path: &str) -> String {
        line(mark, EXTENSION_ID, path)
    }

    /// The status for `text`, with every bundle there except `missing`,
    /// and `incomplete` ones without an executable.
    fn report(text: &str, bundled: Option<&str>, missing: &[&str], incomplete: &[&str]) -> Status {
        let registrations = parse_registrations(text).unwrap();
        status(&registrations, bundled.map(Path::new), |path| {
            let is = |paths: &[&str]| paths.iter().any(|other| path == Path::new(other));
            if is(missing) {
                return Bundle::default();
            }
            let types: &[&str] = if path == Path::new(OTHER) {
                &["public.zip-archive", "com.example.comic"]
            } else if path.to_string_lossy().contains("ArcForge") {
                &["public.zip-archive", "public.tar-archive"]
            } else {
                &["public.image"]
            };
            Bundle {
                exists: true,
                executable: !is(incomplete),
                content_types: types.iter().map(|&text| text.into()).collect(),
            }
        })
    }

    fn kinds(status: &Status) -> Vec<StepKind> {
        status.steps.iter().map(|step| step.kind).collect()
    }

    #[test]
    fn reads_every_mark_and_a_path_with_spaces() {
        let text = format!(
            "{}{}{}{}{}{} (6 plug-ins)\n",
            own(' ', INSTALLED),
            own('+', INSTALLED),
            line('-', "com.example.other", OTHER),
            own('=', INSTALLED),
            own('!', INSTALLED),
            own('?', INSTALLED),
        );
        let found = parse_registrations(&text).unwrap();
        let elections: Vec<_> = found.iter().map(|found| found.election).collect();
        assert_eq!(
            elections,
            [
                Election::Default,
                Election::On,
                Election::Off,
                Election::Superseded,
                Election::Debugger,
                Election::Unknown,
            ]
        );
        assert_eq!(found[2].identifier, "com.example.other");
        assert_eq!(found[2].version, "0.1.0");
        assert_eq!(found[2].path, Path::new(OTHER));
    }

    #[test]
    fn an_answer_in_another_form_is_an_error_and_not_an_empty_list() {
        assert_eq!(parse_registrations("  (no matches)\n"), Ok(Vec::new()));
        assert_eq!(parse_registrations(""), Ok(Vec::new()));
        for text in [
            "pkd is not responding\n",
            "     com.stokaro.arcforge.quicklook(0.1.0)\n",
        ] {
            assert_eq!(
                parse_registrations(text),
                Err(text.trim_end().to_owned()),
                "{text:?}"
            );
        }
    }

    #[test]
    fn one_enabled_copy_needs_nothing() {
        let status = report(&own(' ', INSTALLED), None, &[], &[]);
        assert_eq!(status.copies.len(), 1);
        assert!(status.copies[0].enabled && status.copies[0].executable_exists);
        assert_eq!(status.competitors, Some(Vec::new()));
        assert_eq!(status.steps, []);
    }

    #[test]
    fn without_a_copy_the_app_has_to_be_opened_or_installed() {
        let status = report("  (no matches)\n", Some(INSTALLED), &[], &[]);
        assert_eq!(kinds(&status), [StepKind::OpenApp]);
        assert!(
            status.steps[0]
                .message
                .contains("/Applications/ArcForge.app once")
        );
        assert_eq!(status.competitors, Some(Vec::new()));

        let status = report("", None, &[], &[]);
        assert_eq!(kinds(&status), [StepKind::InstallApp]);
        assert_eq!(status.competitors, None, "ArcForge's types are unknown");
    }

    #[test]
    fn a_copy_that_is_off_can_be_turned_on() {
        let text = own('-', INSTALLED) + &line(' ', "com.example.other", OTHER);
        let status = report(&text, None, &[], &[]);
        assert!(!status.copies[0].enabled);
        assert_eq!(kinds(&status), [StepKind::TurnOn]);
        assert_eq!(status.competitors.unwrap().len(), 1);
        // Each release keeps the switch elsewhere (#666): macOS 12 has no
        // System Settings, and 13 and 14 list Quick Look under Extensions.
        let message = &status.steps[0].message;
        assert!(message.contains("System Settings > General > Login Items & Extensions"));
        assert!(message.contains(
            "macOS 13 and 14: System Settings > Privacy & Security > Extensions > Quick Look"
        ));
        assert!(message.contains("macOS 11 and 12: System Preferences > Extensions > Quick Look"));
    }

    #[test]
    fn an_incomplete_copy_is_installed_again_and_a_gone_one_is_unlisted() {
        let status = report(&own('+', INSTALLED), None, &[], &[INSTALLED]);
        assert_eq!(kinds(&status), [StepKind::ReinstallApp]);

        // macOS does not always keep the incomplete one on its list (#808).
        let status = report("  (no matches)\n", Some(INSTALLED), &[], &[INSTALLED]);
        assert_eq!(kinds(&status), [StepKind::ReinstallApp]);
        assert_eq!(status.steps[0].path.as_deref(), Some(Path::new(INSTALLED)));

        let gone = "/Users/me/It's old/ArcForge.app/Contents/PlugIns/ArcForgeQuickLook.appex";
        let status = report(&(own(' ', INSTALLED) + &own(' ', gone)), None, &[gone], &[]);
        assert_eq!(kinds(&status), [StepKind::RemoveStaleCopy]);
        assert!(
            status.steps[0].message.ends_with(
                r"pluginkit -r '/Users/me/It'\''s old/ArcForge.app/Contents/PlugIns/ArcForgeQuickLook.appex'"
            ),
            "{}",
            status.steps[0].message
        );

        let status = report(&own(' ', gone), Some(INSTALLED), &[gone], &[]);
        assert_eq!(
            kinds(&status),
            [StepKind::RemoveStaleCopy, StepKind::OpenApp]
        );
    }

    #[test]
    fn the_copy_in_applications_is_kept() {
        let extra = "/Users/me/Downloads/ArcForge.app/Contents/PlugIns/ArcForgeQuickLook.appex";
        let text = own(' ', extra) + &own(' ', INSTALLED);
        let status = report(&text, None, &[], &[]);
        assert_eq!(kinds(&status), [StepKind::RemoveExtraCopy]);
        assert_eq!(status.steps[0].path.as_deref(), Some(Path::new(extra)));
    }

    #[test]
    fn only_enabled_extensions_for_the_same_types_compete() {
        let text = [
            own(' ', INSTALLED),
            line('+', "com.example.zip", OTHER),
            line('-', "com.example.off", OTHER),
            line('=', "com.example.old", OTHER),
            line(
                ' ',
                "com.example.images",
                "/Applications/Images.app/Q.appex",
            ),
        ]
        .concat();
        let status = report(&text, None, &[], &[]);
        let competitors = status.competitors.as_ref().unwrap();
        assert_eq!(competitors.len(), 1);
        assert_eq!(competitors[0].identifier, "com.example.zip");
        assert_eq!(competitors[0].shared_content_types, ["public.zip-archive"]);
        assert_eq!(kinds(&status), [StepKind::TurnOffCompetitor]);
        assert!(
            status.steps[0]
                .message
                .contains("/Applications/BetterZip.app")
        );
    }
}
