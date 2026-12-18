//! The same walk with the candidate crates, through their public API:
//! outlook-pst 1.2.0 and its fork outlook-pst-ost 1.3.0. The ANSI and the
//! Unicode types of both crates have the same methods and no common trait
//! that opens a message, so the walk is a macro.

use sha2::{Digest, Sha256};

macro_rules! candidate {
    ($name:ident, $crate_name:ident, $pst:ident, $store:ident, $message:ident, $file:ident) => {
        pub mod $name {
            use super::*;
            use std::rc::Rc;
            use $crate_name::ltp::prop_context::PropertyValue;
            use $crate_name::messaging::attachment::{AttachmentData, $file};
            use $crate_name::messaging::folder::Folder;
            use $crate_name::messaging::message::{Message, $message};
            use $crate_name::messaging::store::{Store, $store};
            use $crate_name::ndb::node_id::NodeId;

            /// Returns "ID SIZE SHA-256" for each HTML body and attachment, and the counts of folders, messages and errors.
            pub fn walk(path: &str) -> Found {
                let pst = Rc::new($crate_name::$pst::open(path)?);
                let store = $store::read(pst)?;
                let (mut found, mut counts) = (Vec::new(), [0; 3]);
                let root = store.properties().make_entry_id(NodeId::from(0x122))?;
                let folder = store.open_folder(&root)?;
                visit(&store, &folder, &mut found, &mut counts)?;
                Ok((found, counts))
            }

            fn visit(
                store: &Rc<$store>,
                folder: &Rc<dyn Folder>,
                found: &mut Vec<String>,
                counts: &mut [usize; 3],
            ) -> std::io::Result<()> {
                counts[0] += 1;
                if let Some(table) = folder.contents_table() {
                    for row in table.rows_matrix() {
                        counts[1] += 1;
                        let nid = u32::from(row.id());
                        let id = store.properties().make_entry_id(NodeId::from(nid))?;
                        match $message::read(store.clone(), &id, None) {
                            Ok(message) => files(&message, &format!("{nid:#x}"), found, counts)?,
                            Err(error) => {
                                counts[2] += 1;
                                eprintln!("message {nid:#x}: {error}");
                            }
                        }
                    }
                }
                if let Some(table) = folder.hierarchy_table() {
                    for row in table.rows_matrix() {
                        let nid = u32::from(row.id());
                        if nid & 0x1F == 2 {
                            let id = store.properties().make_entry_id(NodeId::from(nid))?;
                            visit(store, &store.clone().open_folder(&id)?, found, counts)?;
                        }
                    }
                }
                Ok(())
            }

            fn files(
                message: &Rc<$message>,
                id: &str,
                found: &mut Vec<String>,
                counts: &mut [usize; 3],
            ) -> std::io::Result<()> {
                for (property, name) in [(0x1013, "html")] {
                    if let Some(PropertyValue::Binary(value)) = message.properties().get(property) {
                        found.push(line(&format!("{id}/{name}"), value.buffer()));
                    }
                }
                let Some(table) = message.attachment_table() else {
                    return Ok(());
                };
                for row in table.rows_matrix() {
                    let nid = u32::from(row.id());
                    let file = match $file::read(message.clone(), NodeId::from(nid), None) {
                        Ok(file) => file,
                        Err(error) => {
                            counts[2] += 1;
                            eprintln!("attachment {id}/{nid:#x}: {error}");
                            continue;
                        }
                    };
                    use $crate_name::messaging::attachment::Attachment;
                    if let Some(AttachmentData::Binary(value)) = file.data() {
                        found.push(line(&format!("{id}/{nid:#x}"), value.buffer()));
                    }
                }
                Ok(())
            }
        }
    };
}

fn line(id: &str, data: &[u8]) -> String {
    format!(
        "{id}\t{}\t{}",
        data.len(),
        crate::hex(&Sha256::digest(data))
    )
}

candidate!(
    upstream_ansi,
    upstream,
    AnsiPstFile,
    AnsiStore,
    AnsiMessage,
    AnsiAttachment
);
candidate!(
    upstream_unicode,
    upstream,
    UnicodePstFile,
    UnicodeStore,
    UnicodeMessage,
    UnicodeAttachment
);
candidate!(
    fork_ansi,
    fork,
    AnsiPstFile,
    AnsiStore,
    AnsiMessage,
    AnsiAttachment
);
candidate!(
    fork_unicode,
    fork,
    UnicodePstFile,
    UnicodeStore,
    UnicodeMessage,
    UnicodeAttachment
);

pub type Found = std::io::Result<(Vec<String>, [usize; 3])>;

pub fn walk(name: &str, ansi: bool, path: &str) -> Option<Found> {
    Some(match (name, ansi) {
        ("outlook-pst", true) => upstream_ansi::walk(path),
        ("outlook-pst", false) => upstream_unicode::walk(path),
        ("outlook-pst-ost", true) => fork_ansi::walk(path),
        ("outlook-pst-ost", false) => fork_unicode::walk(path),
        _ => return None,
    })
}
