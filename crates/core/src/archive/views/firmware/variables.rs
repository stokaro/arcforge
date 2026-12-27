//! The settings that a firmware keeps between starts, as the variable driver
//! of EDK II stores them. The Linux file system efivarfs shows the same names.
use super::{ArchiveError, FormatDetail, Reader, Region, dword, guid, word};
use std::collections::HashSet;

/// Two kinds of storage. The first one also has the time and the key of a
/// signed variable.
const SIGNED: &str = "AAF32C78-947B-439A-A180-2E144EC37792";
const PLAIN: &str = "DDCF3616-3275-4164-98B6-FE85707FFE7D";
/// GUID, size, format, state and reserved bytes.
const STORE: usize = 28;
/// The variable was written and not deleted.
const ADDED: u8 = 0x3f;
/// The same, while a newer value was being written.
const REPLACED: u8 = 0x3e;

struct Variable<'a> {
    name: String,
    path: String,
    state: u8,
    attributes: u32,
    data: Region<'a>,
}

impl Reader<'_, '_> {
    pub(super) fn variables(&mut self, area: Region<'_>, root: &str) -> Result<(), ArchiveError> {
        let bytes = area.bytes();
        let kind = bytes.get(..STORE).and_then(guid);
        let head = match kind.as_deref() {
            Some(SIGNED) => 60,
            Some(PLAIN) => 32,
            _ => {
                self.count_unknown("variable storage of another kind".into());
                self.publish(area, format!("{root}Data.bin"), Vec::new())?;
                return Ok(());
            }
        };
        let path = format!("{root}Variables.bin");
        let len = dword(bytes, 16).unwrap_or(0) as usize;
        let wrong = !(STORE..=area.len).contains(&len);
        let store = area.part(0, if wrong { area.len } else { len })?;
        let id = self.publish(store, path.clone(), Vec::new())?;
        if wrong {
            self.damage(Some(id), &path, "the variable storage has a wrong length");
        }
        let (found, deleted, sound) = self.find_variables(store, head, root)?;
        if !sound {
            self.damage(Some(id), &path, "the records of the variables are wrong");
        }
        let live: HashSet<_> = found
            .iter()
            .filter(|variable| variable.state == ADDED)
            .map(|variable| variable.path.clone())
            .collect();
        for variable in found {
            if variable.state == REPLACED && live.contains(&variable.path) {
                continue;
            }
            self.publish(
                variable.data,
                variable.path,
                vec![
                    FormatDetail::new("Variable", variable.name),
                    FormatDetail::new("Attributes", attributes(variable.attributes)),
                ],
            )?;
        }
        if deleted != 0 {
            let row = self.ix.row_mut(id);
            row.warnings.push(format!(
                "{deleted} deleted {} still in the storage. ArcForge does not list them by name.",
                if deleted == 1 {
                    "value is"
                } else {
                    "values are"
                }
            ));
        }
        let rest = area.rest(store.len);
        if !rest.bytes().iter().all(|byte| *byte == 0xff) {
            // The copy that a write keeps until it is done, for example.
            self.publish(rest, format!("{root}Other data.bin"), Vec::new())?;
        }
        Ok(())
    }

    /// The variables, the number of deleted ones and whether all records are
    /// sound.
    fn find_variables<'b>(
        &mut self,
        store: Region<'b>,
        head: usize,
        root: &str,
    ) -> Result<(Vec<Variable<'b>>, u64, bool), ArchiveError> {
        let bytes = store.bytes();
        let mut found = Vec::new();
        let (mut at, mut deleted) = (STORE, 0);
        while at + head <= bytes.len() && word(bytes, at) == Some(0x55aa) {
            self.ix.check()?;
            let b = &bytes[at..];
            let sizes = head - 24;
            let fields = || {
                Some((
                    dword(b, sizes)?,
                    dword(b, sizes + 4)?,
                    *b.get(2)?,
                    dword(b, 4)?,
                ))
            };
            let Some((name_len, data_len, state, flags)) = fields() else {
                return Ok((found, deleted, false));
            };
            let (name_len, data_len) = (name_len as usize, data_len as usize);
            let end = head.saturating_add(name_len).saturating_add(data_len);
            let Some(name) = b.get(head..end).and_then(|rest| rest.get(..name_len)) else {
                return Ok((found, deleted, false));
            };
            if matches!(state, ADDED | REPLACED) {
                let units = name.as_chunks::<2>().0.iter();
                let units = units.map(|unit| u16::from_le_bytes(*unit));
                let name: String = char::decode_utf16(units.take_while(|unit| *unit != 0))
                    .map(|unit| unit.unwrap_or(char::REPLACEMENT_CHARACTER))
                    .collect();
                let vendor = b.get(head - 16..).and_then(guid).unwrap_or_default();
                let file = format!("{name}-{}.bin", vendor.to_lowercase());
                let file = super::super::disk::text_component(&file);
                self.ix.check_count(found.len() as u64 + 1)?;
                self.ix.retain(128 + (name.len() + file.len()) as u64)?;
                found.push(Variable {
                    name,
                    path: format!("{root}Variables/{file}"),
                    state,
                    attributes: flags,
                    data: store.part(at + head + name_len, data_len)?,
                });
            } else {
                deleted += 1;
            }
            at += end.next_multiple_of(4);
        }
        // Behind the last one the storage is empty.
        let end = bytes.get(at..).unwrap_or_default();
        let empty = end.iter().take(head).all(|byte| *byte == 0xff);
        Ok((found, deleted, empty))
    }
}

fn attributes(bits: u32) -> String {
    let names = [
        (1, "kept"),
        (2, "for the start"),
        (4, "for the system"),
        (8, "for hardware errors"),
        (0x20, "signed with time"),
        (0x40, "append"),
    ];
    let names: Vec<_> = names
        .into_iter()
        .filter(|(bit, _)| bits & bit != 0)
        .map(|(_, name)| name)
        .collect();
    format!("0x{bits:08X} ({})", names.join(", "))
}
