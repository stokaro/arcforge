//! Names whose encoding a volume does not say: the short names of FAT, and
//! the names of an old disc. Only one part of a path can be such a name, so
//! each part is read by its own bytes, and the path is put together again.
use super::super::names::{
    HeaderNameEvidence, NameOrigin, NameProvenance, NameResolution, NameState, in_code_page,
    resolve_names_from,
};
use super::super::{ArchiveEntry, EntryId, FilenamePolicy};
use std::collections::BTreeMap;

const NONE: u32 = u32::MAX;

/// What makes the shown name of the text of a stored one, such as without the
/// version number of ISO 9660.
pub(super) type Shape = fn(&str) -> String;

/// The stored bytes of one name.
#[derive(Clone, Debug)]
struct Stored {
    raw: Vec<u8>,
    shape: Shape,
}

/// The names of a volume that need an encoding, by their entries.
#[derive(Clone, Debug, Default)]
pub(super) struct Names {
    /// The folder of each entry, which comes before it.
    folders: Vec<u32>,
    stored: BTreeMap<EntryId, Stored>,
    /// The volume comes from DOS or Windows, whose programs write such names
    /// in a code page.
    code_page_system: bool,
}

impl Names {
    /// What one entry takes here.
    pub const ENTRY: u64 = 2 * size_of::<u32>() as u64;

    pub fn is_empty(&self) -> bool {
        self.stored.is_empty()
    }

    /// Entry `id` is in `folder`, or at the top.
    pub fn place(&mut self, id: EntryId, folder: Option<EntryId>) {
        self.folders.resize(id as usize + 1, NONE);
        self.folders[id as usize] = folder.map_or(NONE, |folder| folder as u32);
    }

    /// The name of entry `id` is `raw` in an encoding that nothing says.
    pub fn store(&mut self, id: EntryId, raw: Vec<u8>, shape: Shape, dos: bool) {
        self.stored.insert(id, Stored { raw, shape });
        self.code_page_system |= dos;
    }

    /// Read the names again as `policy` says.
    pub fn apply(&self, entries: &mut [ArchiveEntry], policy: &FilenamePolicy) {
        let origin = NameOrigin {
            code_page_system: self.code_page_system,
            other_encoding: self
                .stored
                .values()
                .any(|name| in_code_page(evidence(&name.raw))),
        };
        // Whether the path of an entry has such a name.
        let mut changed = vec![false; entries.len()];
        for at in 0..entries.len() {
            let id = at as EntryId;
            let folder = self
                .folders
                .get(at)
                .map(|folder| *folder as usize)
                .filter(|folder| *folder < at);
            let above = folder.filter(|folder| changed[*folder]);
            let own = self.stored.get(&id).map(|name| {
                let mut found =
                    resolve_names_from(evidence(&name.raw), None, policy.choice_for(id), origin);
                if found.state != NameState::Invalid {
                    found.display = shaped(name, &found.display);
                }
                for candidate in &mut found.candidates {
                    candidate.display = shaped(name, &candidate.display);
                }
                found
            });
            if own.is_none() && above.is_none() {
                continue;
            }
            changed[at] = true;
            let mut name = own.unwrap_or_else(|| {
                let mut name = entries[at].name.clone();
                name.display = name.display.rsplit('/').next().unwrap_or_default().into();
                name
            });
            if let Some(folder) = folder {
                name = below(&entries[folder].name, name);
            }
            entries[at].name = name;
        }
    }
}

fn evidence(raw: &[u8]) -> HeaderNameEvidence<'_> {
    HeaderNameEvidence {
        raw,
        flags: 0,
        extra: &[],
    }
}

fn shaped(name: &Stored, text: &str) -> String {
    super::disk::text_component(&(name.shape)(text))
}

/// The path of `name` in the folder `above`. The part that is less sure says
/// how sure the path is.
fn below(above: &NameResolution, mut name: NameResolution) -> NameResolution {
    let escaped = |name: &NameResolution| name.provenance == NameProvenance::EscapedBytes;
    // Bytes that no encoding reads are shown as they are, and then the rest of
    // the path is escaped for display, too.
    let either = escaped(above) || escaped(&name);
    let shown = |name: &NameResolution| {
        if either {
            name.shown()
        } else {
            name.display.clone()
        }
    };
    let folder = shown(above);
    for candidate in &mut name.candidates {
        candidate.display = format!("{}/{}", above.display, candidate.display);
    }
    let display = format!("{folder}/{}", shown(&name));
    let worse = |state: NameState| match state {
        NameState::Resolved => 0,
        NameState::Provisional => 1,
        NameState::Conflict => 2,
        NameState::Invalid => 3,
    };
    if worse(above.state) > worse(name.state) || name.encoding.is_none() {
        name.encoding = above.encoding;
        name.provenance = above.provenance;
        name.state = above.state;
        name.diagnostics.clone_from(&above.diagnostics);
    }
    name.display = display;
    name
}

/// The first text of a name, until all names are known.
pub(super) fn first_guess(raw: &[u8], shape: Shape, policy: &FilenamePolicy) -> String {
    let origin = NameOrigin::default();
    let text = resolve_names_from(evidence(raw), None, policy.archive, origin).display;
    super::disk::text_component(&shape(&text))
}

#[cfg(test)]
mod tests {
    use super::super::super::names::escape_display;
    use super::*;

    #[test]
    fn a_name_that_cannot_be_read_is_escaped_once() {
        let name = |display: &str, provenance, state| NameResolution {
            display: display.into(),
            encoding: None,
            provenance,
            state,
            diagnostics: Vec::new(),
            candidates: Vec::new(),
            selected_candidate: None,
        };
        let folder = name(r"\xff", NameProvenance::EscapedBytes, NameState::Invalid);
        let file = name("a\nb", NameProvenance::SourceName, NameState::Resolved);
        let path = below(&folder, file);
        assert_eq!(path.shown(), format!(r"\xff/{}", escape_display("a\nb")));
        assert_eq!(path.state, NameState::Invalid);
    }
}
