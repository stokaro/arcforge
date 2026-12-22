//! The shared native preview corpus (#99): what a preview of each archive
//! says, for a path as Quick Look opens one and for a lent stream as
//! Explorer does. The native host checks compare what they show with the
//! same file, `tests/fixtures/native-preview-corpus.json`.

use std::io;

use serde_json::{Value, json};

use super::*;

#[path = "../../../../tests/support/native_preview_corpus.rs"]
mod corpus;

struct Lent(Vec<u8>);

impl HostReader for Lent {
    fn read_at(&mut self, offset: u64, buffer: &mut [u8]) -> io::Result<usize> {
        let rest = self.0.get(offset as usize..).unwrap_or_default();
        let count = rest.len().min(buffer.len());
        buffer[..count].copy_from_slice(&rest[..count]);
        Ok(count)
    }

    fn stamp(&mut self) -> io::Result<HostStamp> {
        Ok(HostStamp {
            len: self.0.len() as u64,
            modified: Some(1),
        })
    }
}

fn row(model: &ArchivePreviewModel, index: usize, depth: usize, rows: &mut Vec<Value>) {
    let node = &model.nodes[index];
    let mut row = json!({"name": node.label});
    let mut set = |name: &str, value: Value| {
        row[name] = value;
    };
    if depth > 0 {
        set("depth", depth.into());
    }
    let kind = match &node.record {
        None => "inferred folder",
        Some(record) => match record.kind {
            EntryKind::Directory => "folder",
            EntryKind::File => "file",
            EntryKind::Symlink => "link",
            _ => "special",
        },
    };
    set("kind", kind.into());
    if let Some(record) = &node.record {
        if record.kind != EntryKind::Directory {
            set("size", json!(record.original_size));
        }
        set("modified", json!(record.modified));
        if record.encrypted {
            set("encrypted", true.into());
        }
    }
    if node.hidden {
        set("hidden", true.into());
    }
    rows.push(row);
    for &child in &node.children {
        self::row(model, child, depth + 1, rows);
    }
}

fn said(model: &ArchivePreviewModel) -> Value {
    let summary = model.summary(false);
    let mut rows = Vec::new();
    for &root in &model.roots {
        row(model, root, 0, &mut rows);
    }
    let mut said = json!({"state": model.state});
    if !rows.is_empty() {
        said["items"] = summary.visible.items.into();
        said["bytes"] = summary.visible.original_bytes.into();
        said["hidden"] = (summary.loaded.items - summary.visible.items).into();
        said["unknown_sizes"] = summary.visible.unknown_original_sizes.into();
        said["rows"] = rows.into();
    }
    said
}

#[test]
fn native_preview_corpus() {
    let mut wrong = Vec::new();
    for case in corpus::cases(crate::BuildVariant::CURRENT == crate::BuildVariant::UnpackerFree) {
        let (name, data) = (case.file.as_str(), case.bytes);
        let temporary = TempArchive::new(&data);
        let path = temporary.directory.join(name);
        std::fs::rename(&temporary.path, &path).unwrap();
        let requests = PreviewRequests::new();
        let limits = PreviewLimits::default();
        for (host, source) in [
            ("path", PreviewSource::Path(path.clone())),
            ("stream", {
                let stream = HostStream::new(Box::new(Lent(data.clone())), name).unwrap();
                PreviewSource::Lent(stream)
            }),
        ] {
            let outcome = load_preview(source, &requests.begin(), &limits);
            let found = said(&outcome.model);
            if found != case.preview {
                wrong.push(format!("{name} as a {host}: {found}"));
            }
        }
        // The archive and its folder stay as they were.
        assert_eq!(std::fs::read(&path).unwrap(), data, "{name}");
        assert_eq!(std::fs::read_dir(&temporary.directory).unwrap().count(), 1);
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}
