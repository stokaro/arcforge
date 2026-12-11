//! A native path in a plan's JSON: text when it is valid Unicode, so a
//! person can write the file by hand, and otherwise the tagged bytes the
//! archive inventory uses, so no name is lost.

use std::ffi::OsString;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Deserializer, Serialize, Serializer};

#[derive(Deserialize)]
#[serde(untagged)]
enum Stored {
    Text(String),
    Native(Native),
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Native {
    encoding: String,
    hex: String,
}

pub(in crate::archive) fn serialize<S: Serializer>(
    path: &Path,
    serializer: S,
) -> Result<S::Ok, S::Error> {
    match path.to_str() {
        Some(text) => text.serialize(serializer),
        None => crate::archive::inventory::native_name(path.as_os_str(), serializer),
    }
}

pub(in crate::archive) fn deserialize<'de, D: Deserializer<'de>>(
    deserializer: D,
) -> Result<PathBuf, D::Error> {
    match Stored::deserialize(deserializer)? {
        Stored::Text(text) => Ok(PathBuf::from(text)),
        Stored::Native(native) => decode(&native)
            .map(PathBuf::from)
            .map_err(serde::de::Error::custom),
    }
}

fn decode(native: &Native) -> Result<OsString, String> {
    let digits = native.hex.as_bytes();
    if !digits.len().is_multiple_of(2) {
        return Err("a native path has an odd number of hexadecimal digits".into());
    }
    let bytes = digits
        .as_chunks::<2>()
        .0
        .iter()
        .map(|pair| {
            let high = char::from(pair[0]).to_digit(16)?;
            let low = char::from(pair[1]).to_digit(16)?;
            u8::try_from(high * 16 + low).ok()
        })
        .collect::<Option<Vec<u8>>>()
        .ok_or("a native path has a character that is not a hexadecimal digit")?;
    from_native(&native.encoding, bytes)
}

#[cfg(unix)]
fn from_native(encoding: &str, bytes: Vec<u8>) -> Result<OsString, String> {
    use std::os::unix::ffi::OsStringExt;
    if encoding != "unix-bytes" {
        return Err(foreign(encoding));
    }
    Ok(OsString::from_vec(bytes))
}

#[cfg(windows)]
fn from_native(encoding: &str, bytes: Vec<u8>) -> Result<OsString, String> {
    use std::os::windows::ffi::OsStringExt;
    if encoding != "windows-utf16le" {
        return Err(foreign(encoding));
    }
    if !bytes.len().is_multiple_of(2) {
        return Err("a native path ends in half a character".into());
    }
    let units: Vec<u16> = bytes
        .as_chunks::<2>()
        .0
        .iter()
        .map(|pair| u16::from_le_bytes(*pair))
        .collect();
    Ok(OsString::from_wide(&units))
}

#[cfg(not(any(unix, windows)))]
fn from_native(encoding: &str, _bytes: Vec<u8>) -> Result<OsString, String> {
    Err(foreign(encoding))
}

fn foreign(encoding: &str) -> String {
    format!("a native path in the encoding {encoding:?} is not a path of this system")
}
