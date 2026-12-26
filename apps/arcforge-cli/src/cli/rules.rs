//! Which options of `create` belong to which format: one answer for the
//! checks before a create and for `afc create --format rar --help`.

use arcforge_core::archive::preset::{PresetFormat, PresetLevel, PresetSetting};
use arcforge_core::archive::rar::RarVersion;

/// Whether `option`, a long name of `create`, does something for `format`.
pub(crate) fn applies(option: &str, format: PresetFormat) -> bool {
    use PresetSetting as Setting;
    match option {
        // A preset keeps the method of a ZIP; a WIM takes one on the command line.
        "compression" => format.takes(Setting::Compression) || format == PresetFormat::Wim,
        "size" => format.takes(Setting::Zip64),
        "zip-write-limits" => format.takes(Setting::ZipWriteLimits),
        "level" => format.takes(Setting::Level),
        "tar-format" => format.takes(Setting::TarFormat),
        "solid" => format.takes(Setting::Solid),
        "dictionary-size" => format.takes(Setting::DictionarySize),
        "threads" => format.takes(Setting::Threads),
        "solid-block-size" => format.takes(Setting::SolidBlockSize),
        "volume-size" => format.takes(Setting::VolumeSize),
        "volume-kind" => format.takes(Setting::VolumeKind),
        "recovery-record" => format.takes(Setting::RecoveryRecord),
        "recovery-volumes" => format.takes(Setting::RecoveryVolumes),
        "ask-password" | "password-stdin" => format.takes(Setting::Password),
        "encrypt-names" => format.takes(Setting::EncryptNames),
        "self-extracting" => format == PresetFormat::SevenZip,
        "each" => format.writes_each(),
        _ => true,
    }
}

/// The formats `option` does something for, by name.
pub(crate) fn formats(option: &str) -> Vec<String> {
    PresetFormat::writable()
        .into_iter()
        .filter(|format| applies(option, *format))
        .map(PresetFormat::name)
        .collect()
}

/// The levels of `format` in a few words, such as "0 to 5, default 3".
pub(crate) fn levels(format: PresetFormat) -> Option<String> {
    let levels = format.levels()?;
    let mut text = format!("{} to {}", levels.start(), levels.end());
    if let Some(PresetLevel::Number(default)) = format.default_level() {
        text.push_str(&format!(", default {default}"));
    }
    if format == PresetFormat::Rar(RarVersion::Rar5) {
        text.push_str(", or smallest, which is smaller than 5 and several times slower");
    }
    Some(text)
}

/// Names as a sentence has them: "a", "a and b", "a, b and c".
pub(crate) fn listed(names: &[String], last: &str) -> String {
    match names {
        [] => String::new(),
        [one] => one.clone(),
        [first @ .., end] => format!("{} {last} {end}", first.join(", ")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn format(name: &str) -> PresetFormat {
        PresetFormat::parse(name).unwrap()
    }

    #[test]
    fn an_option_belongs_to_the_formats_that_can_do_it() {
        assert_eq!(formats("solid"), ["7z", "rar", "rar4"]);
        assert_eq!(formats("recovery-volumes"), ["rar"]);
        assert_eq!(formats("size"), ["zip"]);
        assert!(applies("level", format("tar.gz")));
        assert!(!applies("level", format("tar")));
        assert!(applies("each", format("gzip")));
        assert!(!applies("each", format("7z")));
        assert!(applies("dry-run", format("cab")));
    }

    #[test]
    fn levels_say_their_range_and_default() {
        assert_eq!(levels(format("zip")).unwrap(), "1 to 9, default 6");
        assert_eq!(levels(format("zstd")).unwrap(), "1 to 3, default 1");
        assert!(levels(format("rar")).unwrap().contains("smallest"));
        assert!(!levels(format("rar4")).unwrap().contains("smallest"));
        assert_eq!(levels(format("cab")), None);
    }
}
