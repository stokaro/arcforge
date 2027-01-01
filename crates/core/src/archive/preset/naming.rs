//! A preset controls one generated filename, never the enclosing path.

use unicode_normalization::UnicodeNormalization;

use crate::archive::escape_display;
use crate::archive::extraction::{ExtractionLimits, validate_portable_path};

const TOKEN: &str = "{name}";

/// A literal prefix and suffix around a single input-derived name.
/// The writer, not the pattern, supplies the archive extension.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct NamePattern(String);

impl NamePattern {
    pub fn parse(text: &str) -> Result<Self, &'static str> {
        let Some((before, after)) = text.split_once(TOKEN) else {
            return Err("include {name} once, for example Weekly-{name}");
        };
        if before.contains(['{', '}']) || after.contains(['{', '}']) {
            return Err("use only one {name} and no other braces");
        }
        check_leaf(text)?;
        Ok(Self(text.to_owned()))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }

    /// Show a concrete example using the same validation as the writer.
    #[cfg(target_os = "macos")]
    pub fn example_filename(&self, extension: &str) -> Result<String, &'static str> {
        self.filename("Photos", extension)
    }

    pub(in crate::archive) fn filename(
        &self,
        name: &str,
        extension: &str,
    ) -> Result<String, &'static str> {
        // Input can contain braces too. Substitute only in the template.
        // Batch inputs use NFC member names. Match that spelling for a
        // combined archive before checking the final byte budget.
        let mut stem = self.0.replacen(TOKEN, &name.nfc().collect::<String>(), 1);
        check_leaf(&stem)?;
        stem.push('.');
        stem.push_str(extension);
        check_leaf(&stem)?;
        Ok(stem)
    }
}

fn check_leaf(leaf: &str) -> Result<(), &'static str> {
    if leaf.len() > 255 {
        return Err("the generated filename must fit in 255 bytes including its extension");
    }
    if leaf.contains('/')
        || leaf.trim() != leaf
        || escape_display(leaf) != leaf
        || validate_portable_path(0, leaf, &ExtractionLimits::default()).is_err()
    {
        return Err(
            "use one portable filename without a path, reserved characters or trailing spaces",
        );
    }
    Ok(())
}
