//! Ren'Py RPA 1.0 (with a .rpi index), 2.0 and 3.0. The index is a zlib
//! stream that holds a Python pickle. It is parsed, never unpickled: only the
//! opcodes that a dict of lists of tuples needs are known. Python 3 writes a
//! bytes value in protocols 0 to 2 as a call of one of two functions, so
//! those two forms are read as data. Any other name ends the parse.

use std::collections::HashMap;
use std::io::Read;
use std::rc::Rc;

use crate::{Body, Check, Entry, Error, Fields, Files, Limits, Result, bad};

pub fn open(files: &mut Files, limits: &Limits) -> Result<(String, Vec<Entry>, Vec<String>)> {
    let head = files.bytes(0, 0, files.len(0).min(40), 40)?;
    let hex = |from: usize, to: usize| -> Result<u64> {
        let text = head
            .get(from..to)
            .and_then(|b| std::str::from_utf8(b).ok())
            .unwrap_or("");
        u64::from_str_radix(text.trim_end(), 16)
            .map_err(|_| Error::Malformed("the header has no number".into()))
    };
    let (version, at, key, data) = match head.get(..8).unwrap_or_default() {
        b"RPA-3.0 " => ("3.0", hex(8, 24)?, hex(25, 33)?, 0),
        b"RPA-2.0 " => ("2.0", hex(8, 24)?, 0, 0),
        [b'R', b'P', b'A', b'-', ..] => {
            return Err(Error::Unsupported(
                String::from_utf8_lossy(&head[..7]).into_owned(),
            ));
        }
        // RPA-1.0: the selected .rpi is the index and the .rpa the data.
        _ => {
            let stem = files
                .path
                .file_stem()
                .and_then(|s| s.to_str())
                .unwrap_or("")
                .to_owned();
            ("1.0", 0, 0, files.sidecar(&format!("{stem}.rpa"))?)
        }
    };
    let Some(len) = files.len(0).checked_sub(at) else {
        return bad("the index is outside the file");
    };
    let mut index = Vec::new();
    let stream = flate2::read::ZlibDecoder::new(files.range(0, at, len)?);
    stream
        .take(limits.metadata as u64 + 1)
        .read_to_end(&mut index)?;
    if index.len() > limits.metadata {
        return Err(Error::Limit("metadata"));
    }
    let Value::Dict(rows) = parse(&index, limits)? else {
        return bad("the index is not a dict");
    };
    let mut out = Vec::new();
    for (name, value) in rows {
        let (name, Value::List(pieces)) = (text(name)?, value) else {
            return bad("an index value is not a list");
        };
        let (mut parts, mut size, mut start) = (Vec::new(), 0_u64, false);
        for piece in pieces {
            let Value::Tuple(piece) = piece else {
                return bad("a piece is not a tuple");
            };
            let [Value::Int(at), Value::Int(len), rest @ ..] = &piece[..] else {
                return bad("a piece has no offset and length");
            };
            let (at, len) = (*at as u64 ^ key, *len as u64 ^ key);
            start |= matches!(rest, [Value::Bytes(b), ..] if !b.is_empty());
            files.range(data, at, len)?;
            size = size
                .checked_add(len)
                .ok_or(Error::Malformed("a size overflows".into()))?;
            parts.push((data, at, len));
        }
        // Ren'Py versions disagree on whether the length counts these bytes,
        // and no known writer stores any.
        let body = if start {
            Body::Refused("bytes in the index, with no agreed meaning")
        } else {
            Body::Plain {
                head: Vec::new(),
                parts,
            }
        };
        out.push(Entry {
            name: Some(name),
            size: Some(size),
            check: Check::None,
            body,
        });
    }
    Ok((format!("Ren'Py RPA {version}"), out, Vec::new()))
}

fn text(value: Value) -> Result<String> {
    match value {
        Value::Bytes(bytes) => Ok(String::from_utf8_lossy(&bytes).into_owned()),
        _ => bad("a name is not a string"),
    }
}

#[derive(Clone, Debug)]
enum Value {
    None,
    Int(i64),
    /// str and bytes: the index uses both for the same things.
    Bytes(Rc<[u8]>),
    /// `bytes`, which takes ().
    MakeBytes,
    /// `_codecs.encode`, which takes a text and "latin1".
    Encode,
    Tuple(Vec<Value>),
    List(Vec<Value>),
    Dict(Vec<(Value, Value)>),
    Mark,
    /// Pushed to the memo and not used again by any known writer.
    Shared,
}

/// Protocols 0 (text) to 5, for the types above. The memo gives back strings
/// and numbers only. A short reference can repeat a long string, so the total
/// length of the strings pushed is bounded, not only the pickle's.
fn parse(data: &[u8], limits: &Limits) -> Result<Value> {
    let mut fields = Fields::new(data);
    let mut stack: Vec<Value> = Vec::new();
    let mut memo: HashMap<u64, Value> = HashMap::new();
    let (mut steps, mut used) = (0, 0);
    let mut bytes = |value: Rc<[u8]>| {
        used += value.len();
        if used > limits.metadata {
            Err(Error::Limit("pickle strings"))
        } else {
            Ok(Value::Bytes(value))
        }
    };
    loop {
        steps += 1;
        if steps > limits.entries * 16 {
            return Err(Error::Limit("pickle steps"));
        }
        let op = fields.take(1)?[0];
        match op {
            0x80 => drop(fields.take(1)?), // PROTO
            0x95 => drop(fields.take(8)?), // FRAME
            b'.' => break,
            b'(' => stack.push(Value::Mark),
            b'N' => stack.push(Value::None),
            b'}' => stack.push(Value::Dict(Vec::new())),
            b']' => stack.push(Value::List(Vec::new())),
            b')' => stack.push(Value::Tuple(Vec::new())),
            b'K' => stack.push(Value::Int(fields.take(1)?[0].into())),
            b'M' => stack.push(Value::Int(fields.u16()?.into())),
            b'J' => stack.push(Value::Int((fields.u32()? as i32).into())),
            0x8A => {
                // LONG1: little-endian two's complement
                let n = fields.take(1)?[0] as usize;
                if n > 8 {
                    return bad("a number is longer than 64 bits");
                }
                let digits = fields.take(n)?;
                let fill = if digits.last().is_some_and(|b| b & 0x80 != 0) {
                    0xFF
                } else {
                    0
                };
                let mut wide = [fill; 8];
                wide[..n].copy_from_slice(digits);
                stack.push(Value::Int(i64::from_le_bytes(wide)));
            }
            b'I' | b'L' => {
                let line = line(&mut fields)?;
                let digits = line.strip_suffix("L").unwrap_or(line);
                stack.push(Value::Int(
                    digits
                        .parse()
                        .map_err(|_| Error::Malformed("a number does not parse".into()))?,
                ));
            }
            // SHORT_BINSTRING, SHORT_BINBYTES, SHORT_BINUNICODE
            b'U' | b'C' | 0x8C => {
                let n = fields.take(1)?[0] as usize;
                stack.push(bytes(fields.take(n)?.into())?);
            }
            // BINSTRING, BINBYTES, BINUNICODE
            b'T' | b'B' | b'X' => {
                let n = fields.u32()? as usize;
                stack.push(bytes(fields.take(n)?.into())?);
            }
            // BINPUT, LONG_BINPUT, MEMOIZE, PUT
            b'q' | b'r' | 0x94 | b'p' => {
                let slot = match op {
                    b'q' => fields.take(1)?[0].into(),
                    b'r' => fields.u32()?.into(),
                    0x94 => memo.len() as u64,
                    _ => line(&mut fields)?
                        .parse()
                        .map_err(|_| Error::Malformed("a memo slot does not parse".into()))?,
                };
                let value = match stack.last() {
                    Some(
                        value
                        @ (Value::Int(_) | Value::Bytes(_) | Value::MakeBytes | Value::Encode),
                    ) => value.clone(),
                    _ => Value::Shared,
                };
                memo.insert(slot, value);
            }
            // BINGET, LONG_BINGET, GET
            b'h' | b'j' | b'g' => {
                let slot = match op {
                    b'h' => fields.take(1)?[0].into(),
                    b'j' => fields.u32()?.into(),
                    _ => line(&mut fields)?
                        .parse()
                        .map_err(|_| Error::Malformed("a memo slot does not parse".into()))?,
                };
                match memo.get(&slot) {
                    Some(Value::Bytes(value)) => stack.push(bytes(value.clone())?),
                    Some(value @ (Value::Int(_) | Value::MakeBytes | Value::Encode)) => {
                        stack.push(value.clone())
                    }
                    _ => return bad("the index shares a list, a tuple or a dict"),
                }
            }
            0x85..=0x87 => {
                // TUPLE1 to TUPLE3
                let Some(from) = stack.len().checked_sub(op as usize - 0x84) else {
                    return bad("the stack is empty");
                };
                let items = stack.split_off(from);
                stack.push(Value::Tuple(items));
            }
            b't' | b'l' => {
                let items = to_mark(&mut stack)?;
                stack.push(if op == b't' {
                    Value::Tuple(items)
                } else {
                    Value::List(items)
                });
            }
            b'd' => {
                let items = to_mark(&mut stack)?;
                stack.push(Value::Dict(pairs(items)?));
            }
            b'a' | b'e' => {
                let items = if op == b'a' {
                    vec![pop(&mut stack)?]
                } else {
                    to_mark(&mut stack)?
                };
                let Some(Value::List(list)) = stack.last_mut() else {
                    return bad("append to something else");
                };
                list.extend(items);
            }
            b's' | b'u' => {
                let items = if op == b'u' {
                    to_mark(&mut stack)?
                } else {
                    let (value, key) = (pop(&mut stack)?, pop(&mut stack)?);
                    vec![key, value]
                };
                let Some(Value::Dict(dict)) = stack.last_mut() else {
                    return bad("a key for something else");
                };
                dict.extend(pairs(items)?);
            }
            b'c' => stack.push(match (line(&mut fields)?, line(&mut fields)?) {
                ("__builtin__" | "builtins", "bytes") => Value::MakeBytes,
                ("_codecs", "encode") => Value::Encode,
                (module, name) => return bad(format!("the index names {module}.{name}")),
            }),
            b'R' => {
                let (args, call) = (pop(&mut stack)?, pop(&mut stack)?);
                let Value::Tuple(args) = args else {
                    return bad("a call has no arguments");
                };
                stack.push(match (call, &args[..]) {
                    (Value::MakeBytes, []) => bytes(Rc::from([]))?,
                    (Value::Encode, [Value::Bytes(text), Value::Bytes(codec)])
                        if **codec == *b"latin1" =>
                    {
                        let text = std::str::from_utf8(text)
                            .map_err(|_| Error::Malformed("a text is not UTF-8".into()))?;
                        let narrow: Option<Vec<u8>> = text
                            .chars()
                            .map(|c| u8::try_from(u32::from(c)).ok())
                            .collect();
                        bytes(
                            narrow
                                .ok_or(Error::Malformed("a text is not Latin-1".into()))?
                                .into(),
                        )?
                    }
                    _ => return bad("a call in the index is not allowed"),
                });
            }
            _ => return bad(format!("pickle opcode 0x{op:02x} is not allowed")),
        }
    }
    pop(&mut stack)
}

fn line<'a>(fields: &mut Fields<'a>) -> Result<&'a str> {
    let mut probe = Fields { ..*fields };
    let mut n = 0;
    while probe.take(1)?[0] != b'\n' {
        n += 1;
        if n > 32 {
            return bad("a number is too long");
        }
    }
    let text = fields.take(n)?;
    fields.take(1)?;
    std::str::from_utf8(text).map_err(|_| Error::Malformed("a number is not text".into()))
}

fn pop(stack: &mut Vec<Value>) -> Result<Value> {
    stack
        .pop()
        .ok_or(Error::Malformed("the stack is empty".into()))
}

fn to_mark(stack: &mut Vec<Value>) -> Result<Vec<Value>> {
    let Some(at) = stack.iter().rposition(|v| matches!(v, Value::Mark)) else {
        return bad("there is no mark");
    };
    let items = stack.split_off(at + 1);
    stack.pop();
    Ok(items)
}

fn pairs(items: Vec<Value>) -> Result<Vec<(Value, Value)>> {
    if !items.len().is_multiple_of(2) {
        return bad("a key has no value");
    }
    let mut items = items.into_iter();
    Ok(std::iter::from_fn(|| Some((items.next()?, items.next()?))).collect())
}
