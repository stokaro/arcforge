//! The messages of a store as a list of mail files (#1043): the folders of
//! the store with one `.eml` for each message. The extraction writes them as
//! it writes the files of any archive, with its rules for names, free space,
//! progress and Cancel.

use std::sync::Arc;

use super::charset::Reader;
use super::database::{Database, WORKSPACE};
use super::eml::Rebuild;
use super::rtf;
use super::session::Pass;
use super::store::{Content, Item, Store};
use crate::archive::members::{CHUNK, Costs, Decoded, MemberFormat, MemberSession, entries, hex};
use crate::archive::message_export::{MessageList, RebuildLog, RebuiltMessage};
use crate::archive::provider::BudgetReader;
use crate::archive::source::ReadSource;
use crate::archive::views::mail::{Names, title_name};
use crate::archive::{
    ArchiveEntry, ArchiveError, CancellationToken, EntryFacts, EntryId, ExtractionSelection,
    FilenamePolicy, FormatDetail, OpenProgressSink, ProviderMetadataProperties, derived,
};

#[derive(Debug)]
struct File {
    /// The message, or the entry that says why messages cannot be read.
    item: usize,
    path: String,
}

#[derive(Debug)]
pub(super) struct Messages {
    store: Arc<Store>,
    files: Vec<File>,
    /// How the user reads text without a recorded encoding.
    policy: FilenamePolicy,
    log: Arc<RebuildLog>,
}

/// The messages in `selection`, below the folder that has all of it.
pub(super) fn list(
    store: &Arc<Store>,
    source: &Arc<dyn ReadSource>,
    selection: &ExtractionSelection,
    policy: &FilenamePolicy,
    cancel: &CancellationToken,
) -> Result<MessageList, ArchiveError> {
    let mut chosen = vec![matches!(selection, ExtractionSelection::All); store.items.len()];
    if let ExtractionSelection::Entries(ids) | ExtractionSelection::ExactEntries(ids) = selection {
        for &id in ids {
            let place = usize::try_from(id).ok().and_then(|id| chosen.get_mut(id));
            *place.ok_or(ArchiveError::EntryNotFound(id))? = true;
        }
    }
    let whole_folders = matches!(selection, ExtractionSelection::Entries(_));
    // Whether an entry is in a message that is written, which has all of it.
    let mut inside = vec![false; chosen.len()];
    let mut found = Vec::new();
    let mut parts = 0;
    let mut around: Option<Vec<u32>> = None;
    for (index, item) in store.items.iter().enumerate() {
        if index % 4096 == 0 {
            cancel.check()?;
        }
        if let Some(parent) = item.parent.map(|parent| parent as usize) {
            let is_message = matches!(store.items[parent].content, Content::Message(_));
            inside[index] = inside[parent] || is_message && chosen[parent];
            chosen[index] |= whole_folders && !is_message && chosen[parent];
        }
        if !chosen[index] || inside[index] {
            continue;
        }
        match item.content {
            Content::Folder { .. } => continue,
            Content::Message(_) => {}
            Content::Unread { .. } if !in_message(store, item) => {}
            Content::Unread { .. } | Content::File(..) => {
                parts += 1;
                continue;
            }
        }
        found.push(index);
        // The folder of the topmost entry that is chosen with this one.
        let mut above = folders(store, item);
        while above.last().is_some_and(|&folder| chosen[folder as usize]) {
            above.pop();
        }
        around = Some(match around {
            None => above,
            Some(mut common) => {
                let same = common
                    .iter()
                    .zip(&above)
                    .take_while(|(one, other)| one == other)
                    .count();
                common.truncate(same);
                common
            }
        });
    }
    let above = around.map_or(0, |folders| folders.len());
    let paths: Vec<String> = found
        .iter()
        .map(|&index| {
            let choice = policy.choice_for(index as EntryId);
            let name = store.resolve(&store.items[index], choice).display;
            // Names have no slash.
            name.splitn(above + 1, '/')
                .last()
                .unwrap_or_default()
                .into()
        })
        .collect();
    let mut names = Names::default();
    let mut last = "";
    for path in &paths {
        let folder = path.rsplit_once('/').map_or("", |(folder, _)| folder);
        // The messages of a folder follow each other.
        if folder != last {
            for (end, _) in path.match_indices('/') {
                names.reserve(&path[..end]);
            }
            last = folder;
        }
    }
    let name = match found[..] {
        [one] => proposed(store, one, policy),
        _ => None,
    };
    let files: Vec<File> = found
        .into_iter()
        .zip(paths)
        .map(|(item, path)| {
            let (folder, name) = match path.rsplit_once('/') {
                Some((folder, name)) => (format!("{folder}/"), name),
                None => (String::new(), &*path),
            };
            let name = match store.items[item].content {
                Content::Message(_) => format!("{name}.eml"),
                _ => name.to_owned(),
            };
            let (name, _) = names.take(&folder, &name);
            File {
                item,
                path: folder + &name,
            }
        })
        .collect();
    let log = Arc::new(RebuildLog::default());
    let format = Messages {
        store: Arc::clone(store),
        files,
        policy: policy.clone(),
        log: Arc::clone(&log),
    };
    Ok(MessageList {
        entries: entries(&format, policy, cancel, &OpenProgressSink::default())?,
        session: Arc::new(MemberSession::new(Arc::clone(source), format, 0)),
        log,
        parts,
        name,
    })
}

fn in_message(store: &Store, item: &Item) -> bool {
    item.parent
        .is_some_and(|parent| matches!(store.items[parent as usize].content, Content::Message(_)))
}

/// What the entry is in, from the top.
fn folders(store: &Store, item: &Item) -> Vec<u32> {
    let mut folders = Vec::new();
    let mut at = item.parent;
    while let Some(parent) = at {
        folders.push(parent);
        at = store.items[parent as usize].parent;
    }
    folders.reverse();
    folders
}

/// The name for a file that has one message: its subject, without the number
/// that it has in the list.
fn proposed(store: &Store, entry: usize, policy: &FilenamePolicy) -> Option<String> {
    let item = &store.items[entry];
    let reading = store.reading(policy.choice_for(entry as EntryId));
    match &item.content {
        Content::Message(message) => {
            let name = title_name(&message.subject.read(reading).0)
                .unwrap_or_else(|| item.name.read(reading).0.into_owned());
            Some(format!("{name}.eml"))
        }
        _ => None,
    }
}

impl Messages {
    fn file(&self, id: EntryId) -> Option<(&File, &Item)> {
        let file = self.files.get(usize::try_from(id).ok()?)?;
        Some((file, &self.store.items[file.item]))
    }
}

impl MemberFormat for Messages {
    const NAME: &'static str = "Outlook message";
    const CHECKSUMS: bool = false;
    type State = Pass;

    fn costs(&self, id: EntryId) -> Option<Costs> {
        self.file(id)?;
        Some(Costs {
            size: None,
            packed: 0,
            memory: WORKSPACE + rtf::WORKSPACE,
            before: 0,
        })
    }

    fn is_directory(&self, _id: EntryId) -> bool {
        false
    }

    fn refusal(&self, id: EntryId) -> Option<&str> {
        match &self.file(id)?.1.content {
            Content::Unread { reason, .. } => Some(reason),
            _ => None,
        }
    }

    fn damaged(&self, id: EntryId) -> bool {
        self.file(id)
            .is_some_and(|(_, item)| matches!(item.content, Content::Unread { damaged: true, .. }))
    }

    fn decode(
        &self,
        id: EntryId,
        state: &mut Pass,
        reader: &mut BudgetReader,
        output: &mut dyn Decoded,
    ) -> Result<(), ArchiveError> {
        let (file, _) = self.file(id).ok_or(ArchiveError::EntryNotFound(id))?;
        reader.check()?;
        let db = Database {
            header: &self.store.header,
            cache: &mut state.cache,
            reader,
        };
        let mut size = 0;
        let mut write = |bytes: &[u8]| {
            size += bytes.len() as u64;
            for part in bytes.chunks(CHUNK) {
                output.take(part)?;
            }
            Ok(())
        };
        // The files of a message are read as the message is.
        let choice = self.policy.choice_for(file.item as EntryId);
        state.texts.reader = Reader::new(self.store.reading(choice));
        let rebuilt = Rebuild::new(&self.store, db, &mut state.texts, &mut write).run(file.item);
        let notes = match rebuilt {
            Ok(notes) => notes,
            Err(error) => {
                self.log.add(id, Err(&error));
                return Err(error);
            }
        };
        self.log.add(
            id,
            Ok(RebuiltMessage {
                entry_id: file.item as EntryId,
                path: file.path.clone(),
                bytes_written: size,
                kind: notes.kind,
                made_headers: notes.made_headers,
                missing: notes.missing,
                guessed: notes.guessed,
                damaged: notes.damaged,
            }),
        );
        Ok(())
    }

    fn properties(&self, entry: Option<EntryId>) -> ProviderMetadataProperties {
        let reason = entry.and_then(|id| self.refusal(id));
        ProviderMetadataProperties {
            format_details: reason
                .map(|reason| FormatDetail::new("Not read", reason.into()))
                .into_iter()
                .collect(),
            ..ProviderMetadataProperties::default()
        }
    }

    fn checks(&self) -> Vec<String> {
        Vec::new()
    }

    fn count(&self) -> usize {
        self.files.len()
    }

    fn entry(&self, id: EntryId, _policy: &FilenamePolicy) -> Option<ArchiveEntry> {
        let (file, item) = self.file(id)?;
        let raw = hex(file.path.as_bytes());
        let mut entry = derived::entry(id, file.path.clone(), raw, 0, false, 0);
        entry.container = EntryFacts {
            size: None,
            packed_size: None,
            checksums: Vec::new(),
            codec: None,
        };
        if let Some(seconds) = item.time {
            entry.modified_time.utc_seconds = Some(seconds);
            entry.modified = entry.modified_time.in_zone(&jiff::tz::TimeZone::UTC);
        }
        if let Content::Unread { reason, .. } = &item.content {
            entry.warnings.push(reason.clone());
        }
        Some(entry)
    }
}
