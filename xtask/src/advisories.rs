//! `cargo xtask advisories`: the security notices of RustSec for the locked
//! dependencies.
//!
//! cargo-deny finds them, with the settings in `deny.toml`. An exception there
//! needs a reason, and a day after which it counts no more: cargo-deny itself
//! would keep it for good. The command reads the notices from GitHub, so it is
//! not part of `cargo xtask check`; CI runs it each week and for each change
//! of `Cargo.lock`.

use std::fs;
use std::path::Path;

use jiff::civil::Date;

use crate::Result;

const SETTINGS: &str = "deny.toml";
/// `.github/workflows/advisories.yml` installs the same version.
const VERSION: &str = "0.22.3";

pub fn run(root: &Path) -> Result<()> {
    let settings = fs::read_to_string(root.join(SETTINGS))?;
    let now = jiff::tz::TimeZone::UTC.to_datetime(jiff::Timestamp::now());
    check_exceptions(&settings, now.date())?;
    let version = crate::cargo(root).args(["deny", "--version"]).output()?;
    let version = String::from_utf8_lossy(&version.stdout).trim().to_owned();
    if version != format!("cargo-deny {VERSION}") {
        return Err(format!(
            "this needs cargo-deny {VERSION}, not {version:?}: \
             cargo install cargo-deny --version {VERSION} --locked"
        )
        .into());
    }
    let mut check = crate::cargo(root);
    crate::run(check.args(["deny", "--locked", "check", "advisories", "bans"]))
}

/// Each exception has the form `YYYY-MM-DD: reason`, with the last day on
/// which it counts.
fn check_exceptions(settings: &str, today: Date) -> Result<()> {
    let settings: toml::Table = settings.parse()?;
    let exceptions = settings
        .get("advisories")
        .and_then(|advisories| advisories.get("ignore"))
        .and_then(toml::Value::as_array)
        .ok_or("deny.toml has no list of exceptions, advisories.ignore")?;
    let mut problems = Vec::new();
    for exception in exceptions {
        let text = |key| exception.get(key).and_then(toml::Value::as_str);
        let id = text("id").unwrap_or("an exception without an id");
        let reason = text("reason").and_then(|reason| reason.split_once(": "));
        let end = reason.and_then(|(date, _)| date.parse::<Date>().ok());
        match (end, reason) {
            (Some(end), Some((_, reason))) if !reason.trim().is_empty() => {
                if end < today {
                    problems.push(format!("{id}: the exception ended on {end}; look again"));
                }
            }
            _ => problems.push(format!(
                "{id}: write the last day of the exception and its reason, as in \
                 `reason = \"2027-01-31: why\"`"
            )),
        }
    }
    if problems.is_empty() {
        Ok(())
    } else {
        Err(problems.join("\n").into())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn check(exceptions: &str) -> std::result::Result<(), String> {
        let settings = format!("[advisories]\nignore = [{exceptions}]\n");
        check_exceptions(&settings, jiff::civil::date(2027, 1, 31))
            .map_err(|error| error.to_string())
    }

    #[test]
    fn an_exception_needs_a_reason_and_ends_after_its_day() {
        assert_eq!(check(""), Ok(()));
        let dated = |day| check(&format!("{{ id = \"A\", reason = \"{day}: no release\" }}"));
        assert_eq!(dated("2027-01-31"), Ok(()));
        let ended = "A: the exception ended on 2027-01-30; look again".to_owned();
        assert_eq!(dated("2027-01-30"), Err(ended));
        for incomplete in [
            "\"A\"",
            "{ id = \"A\" }",
            "{ id = \"A\", reason = \"no release\" }",
            "{ id = \"A\", reason = \"later: no release\" }",
            "{ id = \"A\", reason = \"2027-02-01: \" }",
        ] {
            let error = check(incomplete).unwrap_err();
            assert!(error.contains("last day"), "{incomplete}: {error}");
        }
    }

    /// The day itself is not checked here: a build must not fail by the clock.
    #[test]
    fn the_exceptions_of_this_repository_are_complete() {
        let settings = include_str!("../../deny.toml");
        check_exceptions(settings, jiff::civil::date(2026, 1, 1)).unwrap();
    }

    #[test]
    fn ci_installs_the_same_version() {
        let workflow = include_str!("../../.github/workflows/advisories.yml");
        let line = format!("CARGO_DENY: {VERSION}");
        assert!(workflow.lines().any(|it| it.trim() == line));
    }
}
