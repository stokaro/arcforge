//! A binary property list writer for the values Finder reads from a
//! `.DS_Store`: dictionaries of booleans, numbers, strings and data.
//!
//! The format is Apple's `bplist00`: a header, the objects, a table of
//! their offsets and a trailer. Dictionary keys are written sorted, so the
//! same value always gives the same bytes.

/// One property list value.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Value {
    Bool(bool),
    Integer(i64),
    Real(f64),
    String(String),
    Data(Vec<u8>),
    Dictionary(Vec<(String, Value)>),
}

/// An object of the flattened tree: its encoding without references, or a
/// dictionary's key and value object numbers.
enum Object {
    Encoded(Vec<u8>),
    Dictionary(Vec<usize>, Vec<usize>),
}

/// The binary property list of `value`.
pub(crate) fn encode(value: &Value) -> Vec<u8> {
    let mut objects = Vec::new();
    flatten(value, &mut objects);
    let reference_size: usize = if objects.len() < 1 << 8 { 1 } else { 2 };
    let mut bytes = b"bplist00".to_vec();
    let mut offsets = Vec::with_capacity(objects.len());
    for object in &objects {
        offsets.push(bytes.len());
        match object {
            Object::Encoded(encoded) => bytes.extend_from_slice(encoded),
            Object::Dictionary(keys, values) => {
                marker(&mut bytes, 0xd, keys.len());
                for reference in keys.iter().chain(values) {
                    bytes.extend_from_slice(&be_bytes(*reference as u64, reference_size));
                }
            }
        }
    }
    let table = bytes.len();
    let offset_size = byte_width(table as u64);
    for offset in offsets {
        bytes.extend_from_slice(&be_bytes(offset as u64, offset_size));
    }
    // The trailer: six unused bytes, the two sizes, the object count, the
    // top object and the offset table's position.
    bytes.extend_from_slice(&[0; 6]);
    bytes.push(offset_size as u8);
    bytes.push(reference_size as u8);
    bytes.extend_from_slice(&(objects.len() as u64).to_be_bytes());
    bytes.extend_from_slice(&0_u64.to_be_bytes());
    bytes.extend_from_slice(&(table as u64).to_be_bytes());
    bytes
}

/// Append `value` and its children, the value first; return its number.
fn flatten(value: &Value, objects: &mut Vec<Object>) -> usize {
    let index = objects.len();
    match value {
        Value::Dictionary(entries) => {
            objects.push(Object::Dictionary(Vec::new(), Vec::new()));
            let mut sorted: Vec<&(String, Value)> = entries.iter().collect();
            sorted.sort_by(|left, right| left.0.cmp(&right.0));
            let keys: Vec<usize> = sorted
                .iter()
                .map(|(key, _)| flatten(&Value::String(key.clone()), objects))
                .collect();
            let values: Vec<usize> = sorted
                .iter()
                .map(|(_, value)| flatten(value, objects))
                .collect();
            objects[index] = Object::Dictionary(keys, values);
        }
        scalar => objects.push(Object::Encoded(encode_scalar(scalar))),
    }
    index
}

fn encode_scalar(value: &Value) -> Vec<u8> {
    let mut bytes = Vec::new();
    match value {
        Value::Bool(false) => bytes.push(0x08),
        Value::Bool(true) => bytes.push(0x09),
        Value::Integer(number) => integer(&mut bytes, *number),
        Value::Real(number) => {
            bytes.push(0x23);
            bytes.extend_from_slice(&number.to_be_bytes());
        }
        Value::String(text) if text.is_ascii() => {
            marker(&mut bytes, 0x5, text.len());
            bytes.extend_from_slice(text.as_bytes());
        }
        Value::String(text) => {
            let units: Vec<u16> = text.encode_utf16().collect();
            marker(&mut bytes, 0x6, units.len());
            for unit in units {
                bytes.extend_from_slice(&unit.to_be_bytes());
            }
        }
        Value::Data(data) => {
            marker(&mut bytes, 0x4, data.len());
            bytes.extend_from_slice(data);
        }
        Value::Dictionary(_) => unreachable!("dictionaries are flattened"),
    }
    bytes
}

/// A type marker with its count: in the low nibble below 15, or as a
/// following integer object.
fn marker(bytes: &mut Vec<u8>, kind: u8, count: usize) {
    if count < 15 {
        bytes.push(kind << 4 | count as u8);
    } else {
        bytes.push(kind << 4 | 0xf);
        integer(bytes, count as i64);
    }
}

/// An integer object: 1, 2, 4 or 8 bytes, big-endian; negative numbers
/// always take eight.
fn integer(bytes: &mut Vec<u8>, number: i64) {
    let width = if number < 0 {
        8
    } else {
        byte_width(number as u64).next_power_of_two()
    };
    bytes.push(0x10 | width.trailing_zeros() as u8);
    bytes.extend_from_slice(&be_bytes(number as u64, width));
}

/// The fewest bytes that hold `number`.
fn byte_width(number: u64) -> usize {
    (8 - number.leading_zeros() as usize / 8).max(1)
}

fn be_bytes(number: u64, width: usize) -> Vec<u8> {
    number.to_be_bytes()[8 - width..].to_vec()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample() -> Value {
        Value::Dictionary(vec![
            ("ShowToolbar".into(), Value::Bool(false)),
            ("labelOnBottom".into(), Value::Bool(true)),
            ("iconSize".into(), Value::Real(128.0)),
            ("viewOptionsVersion".into(), Value::Integer(1)),
            ("large".into(), Value::Integer(70_000)),
            ("negative".into(), Value::Integer(-2)),
            (
                "WindowBounds".into(),
                Value::String("{{200, 120}, {640, 428}}".into()),
            ),
            ("unicode".into(), Value::String("Ärger".into())),
            (
                "backgroundImageAlias".into(),
                Value::Data((0..40).collect()),
            ),
        ])
    }

    #[test]
    fn the_encoding_has_the_bplist_layout_and_is_deterministic() {
        let bytes = encode(&sample());
        assert!(bytes.starts_with(b"bplist00"));
        assert_eq!(bytes, encode(&sample()));
        let trailer = &bytes[bytes.len() - 32..];
        let objects = u64::from_be_bytes(trailer[8..16].try_into().unwrap());
        // The dictionary, nine keys and nine values.
        assert_eq!(objects, 19);
        assert_eq!(trailer[7], 1, "one-byte references");
        let table = u64::from_be_bytes(trailer[24..32].try_into().unwrap()) as usize;
        let offset_size = usize::from(trailer[6]);
        assert_eq!(table + offset_size * objects as usize, bytes.len() - 32);
        // The top object is a dictionary of nine entries.
        assert_eq!(bytes[8], 0xd9);
        // Keys are sorted, so their order does not change the bytes.
        let Value::Dictionary(mut entries) = sample() else {
            unreachable!()
        };
        entries.reverse();
        assert_eq!(encode(&Value::Dictionary(entries)), bytes);
    }

    #[test]
    fn scalars_use_the_smallest_encoding() {
        assert_eq!(encode_scalar(&Value::Integer(1)), [0x10, 1]);
        assert_eq!(encode_scalar(&Value::Integer(300)), [0x11, 1, 44]);
        assert_eq!(
            encode_scalar(&Value::Integer(70_000)),
            [0x12, 0, 1, 0x11, 0x70]
        );
        assert_eq!(
            encode_scalar(&Value::Integer(-1)),
            [0x13, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff]
        );
        assert_eq!(
            encode_scalar(&Value::String("abc".into())),
            [0x53, b'a', b'b', b'c']
        );
        assert_eq!(encode_scalar(&Value::String("é".into())), [0x61, 0, 0xe9]);
        let long = "x".repeat(20);
        let encoded = encode_scalar(&Value::String(long.clone()));
        assert_eq!(&encoded[..3], &[0x5f, 0x10, 20]);
        assert_eq!(&encoded[3..], long.as_bytes());
        assert_eq!(encode_scalar(&Value::Real(1.5))[0], 0x23);
    }

    /// The system's parser reads the encoding back to the same values.
    #[cfg(target_os = "macos")]
    #[test]
    fn plutil_reads_the_encoding() -> crate::Result<()> {
        use std::process::{Command, Stdio};
        let directory = crate::release::unpack::Directory::new()?;
        let convert = |value: &Value, format: &str| -> crate::Result<Vec<u8>> {
            let path = directory.0.join(format!("{format}.plist"));
            std::fs::write(&path, encode(value))?;
            let output = Command::new("plutil")
                .args(["-convert", format, "-o", "-"])
                .arg(&path)
                .stdin(Stdio::null())
                .output()?;
            assert!(
                output.status.success(),
                "{}",
                String::from_utf8_lossy(&output.stderr)
            );
            Ok(output.stdout)
        };
        // JSON has no data type: check the rest as JSON, the data as XML.
        let Value::Dictionary(mut entries) = sample() else {
            unreachable!()
        };
        entries.retain(|(_, value)| !matches!(value, Value::Data(_)));
        let value: serde_json::Value =
            serde_json::from_slice(&convert(&Value::Dictionary(entries), "json")?)?;
        assert_eq!(value["ShowToolbar"], false);
        assert_eq!(value["labelOnBottom"], true);
        assert_eq!(value["iconSize"], 128.0);
        assert_eq!(value["viewOptionsVersion"], 1);
        assert_eq!(value["large"], 70_000);
        assert_eq!(value["negative"], -2);
        assert_eq!(value["unicode"], "Ärger");
        assert_eq!(value["WindowBounds"], "{{200, 120}, {640, 428}}");
        let xml = String::from_utf8(convert(&sample(), "xml1")?)?;
        // Bytes 0 to 39, base64.
        assert!(
            xml.contains("<key>backgroundImageAlias</key>\n\t<data>\n\tAAECAwQFBgcICQoLDA0ODxAREhMUFRYXGBkaGxwdHh8gISIjJCUmJw==\n\t</data>"),
            "{xml}"
        );
        Ok(())
    }
}
