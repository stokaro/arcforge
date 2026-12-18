use std::fmt::Write as _;
use std::path::Path;

use super::super::extfs::QualifiedLaunch;
use super::discovery::Profile;
use super::ownership::{Edit, Tag, hash};
use super::{Change, display, escape, outcome, read_first, storage};

pub(super) const FILE: &str = "mc.ext.ini";
const SECTION: &str = "ArcForge prepared view";
const TAG: Tag = Tag {
    label: "AFVIEW",
    conflict: "the ArcForge-owned association was modified; restore it from an ArcForge backup or remove the block manually",
};

pub(super) fn configure(
    profile: &Profile,
    qualification: Option<(&Path, &Path)>,
    apply: bool,
) -> Result<String, String> {
    let launch = qualification
        .map(|(host, report)| QualifiedLaunch::validate(host, report))
        .transpose()
        .map_err(|error| error.to_string())?;
    let target = profile.config.join(FILE);
    let existing = storage::read_user(&profile.config, FILE)
        .map_err(|error| format!("could not inspect {}: {error}", target.display()))?;
    let fallback = if launch.is_some() && existing.is_none() {
        Some(
            read_first(
                profile.system.iter().map(|directory| directory.join(FILE)),
                |_| true,
            )?
            .ok_or("could not find the full stock mc.ext.ini; restore it from the MC package")?,
        )
    } else {
        None
    };
    let edit = plan(
        existing.as_ref().map(|snapshot| snapshot.bytes.as_slice()),
        fallback.as_ref().map_or(&[], |(_, bytes)| bytes),
        launch.as_ref(),
    )?;
    let backup = storage::backup_name(&profile.config, FILE, existing.as_ref(), &edit)
        .map_err(|error| error.to_string())?;
    let mut text = format!(
        "Midnight Commander profile ({})\nUser associations at {}\n",
        escape(&profile.version),
        display(&target),
    );
    if let Some((source, _)) = &fallback {
        let _ = writeln!(
            text,
            "Preserve the complete stock associations from {}",
            display(source)
        );
    }
    if let Some(launch) = &launch {
        let _ = writeln!(
            text,
            "ArcForge descriptors will open in the qualified host at {}",
            display(&launch.host)
        );
        let _ = writeln!(
            text,
            "Launcher {} with report {}",
            display(&launch.cli),
            display(&launch.report)
        );
    }
    if let Some(backup) = &backup {
        let label = if apply {
            "Backup at"
        } else {
            "A backup would be at"
        };
        let _ = writeln!(text, "{label} {}", display(&profile.config.join(backup)));
    }
    let change = match edit {
        Edit::None => None,
        Edit::Write(_) if launch.is_some() => Some(Change {
            done: "Wrote the ArcForge rule for prepared views and kept the other associations.",
            planned: "Would write the ArcForge rule for prepared views and keep the other associations.",
        }),
        Edit::Write(_) => Some(Change {
            done: "Removed the ArcForge rule for prepared views and kept the other associations.",
            planned: "Would remove the ArcForge rule for prepared views and keep the other associations.",
        }),
        Edit::Remove => Some(Change {
            done: "Removed the file that only ArcForge had written. The stock associations are in use again.",
            planned: "Would remove the file that only ArcForge wrote. The stock associations would be in use again.",
        }),
    };
    if apply {
        storage::apply(
            &profile.config,
            FILE,
            existing.as_ref(),
            &edit,
            backup.as_deref(),
        )
        .map_err(|error| format!("could not update Midnight Commander associations: {error}"))?;
    }
    let next = "Restart Midnight Commander to load the updated file associations.";
    Ok(outcome(text, change.as_ref(), apply, next))
}

fn plan(
    existing: Option<&[u8]>,
    fallback: &[u8],
    launch: Option<&QualifiedLaunch>,
) -> Result<Edit, String> {
    let active = existing.unwrap_or(fallback);
    let managed = TAG.find(active)?;
    if existing.is_none() && managed.is_some() {
        return Err("the stock associations already contain an ArcForge-owned rule".into());
    }
    let outside = managed
        .as_ref()
        .map_or_else(|| active.to_vec(), |block| block.without(active));
    if launch.is_none() {
        if unmanaged_section(&outside) {
            return Err(TAG.conflict.into());
        }
        return Ok(managed.map_or(Edit::None, |block| block.remove(active)));
    }
    let launch = launch.expect("checked installation");
    validate_source(&outside)?;
    let rule = render(launch)?;
    let seed = match &managed {
        Some(block) => block.seed.map(str::to_owned),
        None => existing.is_none().then(|| hash(active)),
    };
    // MC gives earlier matching groups priority, including user regexes
    // whose relationship to .afview cannot be inferred from the text.
    let mut written = outside;
    let pad = (!written.ends_with(b"\n")).then(|| hash(&written));
    if pad.is_some() {
        written.push(b'\n');
    }
    TAG.append(
        &mut written,
        rule.as_bytes(),
        seed.as_deref(),
        pad.as_deref(),
    );
    if existing == Some(written.as_slice()) {
        Ok(Edit::None)
    } else {
        Ok(Edit::Write(written))
    }
}

fn unmanaged_section(bytes: &[u8]) -> bool {
    bytes.split(|&byte| byte == b'\n').any(|line| {
        line.trim_ascii()
            .strip_prefix(b"[")
            .and_then(|line| line.strip_suffix(b"]"))
            == Some(SECTION.as_bytes())
    })
}

fn validate_source(bytes: &[u8]) -> Result<(), String> {
    let invalid = "the active mc.ext.ini is not a complete UTF-8 configuration; repair it or restore the stock file";
    let source = std::str::from_utf8(bytes).map_err(|_| invalid)?;
    let mut group = None;
    let mut metadata = false;
    if source.contains('\0') {
        return Err(invalid.into());
    }
    if unmanaged_section(bytes) {
        return Err(TAG.conflict.into());
    }
    for line in source.lines().map(str::trim_ascii) {
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        if let Some(section) = line
            .strip_prefix('[')
            .and_then(|line| line.strip_suffix(']'))
        {
            if section.is_empty()
                || section.contains(['[', ']'])
                || section.chars().any(char::is_control)
            {
                return Err(invalid.into());
            }
            metadata |= section == FILE;
            group = Some(section);
            continue;
        }
        let (key, value) = line.split_once('=').ok_or(invalid)?;
        let key = key.trim_ascii();
        if group.is_none() || !valid_key(key) {
            return Err(invalid.into());
        }
        if matches!(key, "Shell" | "Regex") && value.to_ascii_lowercase().contains("afview") {
            return Err("an existing rule handles .afview; preserve or remove it manually before installing the ArcForge association".into());
        }
    }
    if metadata {
        Ok(())
    } else {
        Err(invalid.into())
    }
}

fn valid_key(key: &str) -> bool {
    if key.is_empty() || key.chars().any(char::is_control) {
        return false;
    }
    match key.split_once('[') {
        Some((base, locale)) => {
            !base.is_empty()
                && !base.ends_with(' ')
                && !base.contains(']')
                && locale.strip_suffix(']').is_some_and(|locale| {
                    locale.chars().all(|character| {
                        character.is_alphanumeric() || matches!(character, '-' | '_' | '.' | '@')
                    })
                })
        }
        None => !key.contains(']'),
    }
}

fn render(launch: &QualifiedLaunch) -> Result<String, String> {
    let cli = quote(&launch.cli)?;
    let host = quote(&launch.host)?;
    let report = quote(&launch.report)?;
    Ok(format!(
        "[{SECTION}]\nRegex=\\\\Aarcforge-v1-[0-9a-f]{{64}}[.]afview\\\\z\nOpen={cli} mc view open %p --host {host} --qualification {report}\n"
    ))
}

fn quote(path: &Path) -> Result<String, String> {
    let path = path
        .to_str()
        .filter(|path| !path.chars().any(char::is_control))
        .ok_or("association paths must be UTF-8 with no control characters")?;
    let mut quoted = String::from("'");
    for character in path.chars() {
        match character {
            // GLib decodes INI escapes, MC expands percent macros, then sh
            // evaluates the command. Protect literals in all three layers.
            '\\' => quoted.push_str("\\\\"),
            '%' => quoted.push_str("%%"),
            '\'' => quoted.push_str("'\\\\''"),
            other => quoted.push(other),
        }
    }
    quoted.push('\'');
    Ok(quoted)
}
