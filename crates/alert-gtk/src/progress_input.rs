//! Progress samples from the ArcForge owner on the helper's private pipe.

use std::io::{self, BufRead, Read};

use serde::Deserialize;

const MAX_RECORD_BYTES: u64 = 16 * 1024;

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct ProgressSample {
    pub(crate) heading: String,
    pub(crate) destination: String,
    pub(crate) phase: String,
    pub(crate) fraction: Option<u16>,
    pub(crate) counts: Option<String>,
    pub(crate) item: Option<String>,
    pub(crate) notice: String,
    pub(crate) can_cancel: bool,
    pub(crate) can_background: bool,
}

impl ProgressSample {
    /// One UTF-8 JSON record per line, or EOF when the owner withdraws the
    /// presentation. Reject a partial record even if it is valid JSON.
    pub(crate) fn read(input: &mut impl BufRead) -> io::Result<Option<Self>> {
        let mut record = Vec::new();
        input
            .take(MAX_RECORD_BYTES + 1)
            .read_until(b'\n', &mut record)?;
        if record.is_empty() {
            return Ok(None);
        }
        if record.len() as u64 > MAX_RECORD_BYTES || record.pop() != Some(b'\n') {
            return Err(io::Error::other(
                "incomplete or oversized extraction progress record",
            ));
        }
        let sample: Self = serde_json::from_slice(&record)?;
        if sample.fraction.is_some_and(|fraction| fraction > 1000)
            || [
                Some(sample.heading.as_str()),
                Some(sample.destination.as_str()),
                Some(sample.phase.as_str()),
                sample.counts.as_deref(),
                sample.item.as_deref(),
                Some(sample.notice.as_str()),
            ]
            .into_iter()
            .flatten()
            .any(|value| value.contains('\0'))
        {
            return Err(io::Error::other("invalid extraction progress value"));
        }
        Ok(Some(sample))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAMPLE: &str = r#"{"heading":"Extracting…","destination":"/tmp/Foo\nBar","phase":"Writing and checking files","fraction":16,"counts":"1 of 14 entries","item":"Documents/Été.txt","notice":"Cancel retains written files.","can_cancel":true,"can_background":true}"#;

    #[test]
    fn progress_records_keep_text_completion_and_available_actions() {
        let payload = format!("{SAMPLE}\n");
        let mut bytes = payload.as_bytes();
        let sample = ProgressSample::read(&mut bytes).unwrap().unwrap();
        assert_eq!(sample.heading, "Extracting…");
        assert_eq!(sample.destination, "/tmp/Foo\nBar");
        assert_eq!(sample.phase, "Writing and checking files");
        assert_eq!(sample.fraction, Some(16));
        assert_eq!(sample.counts.as_deref(), Some("1 of 14 entries"));
        assert_eq!(sample.item.as_deref(), Some("Documents/Été.txt"));
        assert_eq!(sample.notice, "Cancel retains written files.");
        assert!(sample.can_cancel && sample.can_background);
        assert!(ProgressSample::read(&mut bytes).unwrap().is_none());
    }

    #[test]
    fn the_helper_refuses_bad_progress_records_instead_of_showing_them() {
        let missing_end = SAMPLE.as_bytes().to_vec();
        let too_long = vec![b'x'; MAX_RECORD_BYTES as usize + 1];
        let impossible = format!(
            "{}\n",
            SAMPLE.replace("\"fraction\":16", "\"fraction\":1001")
        )
        .into_bytes();
        let embedded_nul = format!("{}\n", SAMPLE.replace("Bar", "\\u0000Bar")).into_bytes();
        for record in [missing_end, too_long, impossible, embedded_nul] {
            assert!(ProgressSample::read(&mut record.as_slice()).is_err());
        }
    }
}
