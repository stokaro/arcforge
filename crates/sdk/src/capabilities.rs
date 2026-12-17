use arcforge_core::archive::support::{SupportReport, support_report};

/// What this build of the library does with each format: the records the
/// ArcForge application and `arcforge-cli formats --json` report for the
/// same build, with each operation's status, the providers, and the
/// self-checks of the codec libraries on this machine.
#[derive(Clone, Debug)]
pub struct CapabilityReport {
    report: SupportReport,
}

/// The capability report of this build on this machine.
pub fn capabilities() -> CapabilityReport {
    CapabilityReport {
        report: support_report(),
    }
}

impl CapabilityReport {
    /// The report as a JSON object: the `data` member of
    /// `arcforge-cli formats --json`. Its `schema` and `version` members
    /// say how to read it.
    pub fn to_json(&self) -> String {
        serde_json::to_string(&self.report).unwrap_or_else(|error| {
            // Every member is plain data; this would be a bug.
            format!("{{\"error\":{:?}}}", error.to_string())
        })
    }

    /// The formats with at least one operation this build offers, by their
    /// identities, such as `zip` and `7z`.
    pub fn offered_formats(&self) -> Vec<&str> {
        self.report
            .formats
            .iter()
            .filter(|format| format.summary.offered())
            .map(|format| format.record.id)
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_report_is_the_application_report() {
        let report = capabilities();
        let ours: serde_json::Value = serde_json::from_str(&report.to_json()).expect("JSON");
        let Ok(arcforge_core::CommandResult::Formats(theirs)) =
            arcforge_core::execute(arcforge_core::Command::Formats)
        else {
            panic!("the formats command has a report");
        };
        assert_eq!(ours, serde_json::to_value(&theirs).expect("JSON"));
        assert!(report.offered_formats().contains(&"zip"));
    }
}
