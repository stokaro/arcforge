//! What the Quick Look preview shows for the shared corpus (#99). The
//! Explorer preview handler has the same test.

#[path = "../../../tests/support/native_preview_corpus.rs"]
mod corpus;

use arcforge_core::archive::{ArchivePreviewModel, PreviewRequests};

use crate::columns::ItemKind;
use crate::outline::VisibleTree;
use crate::text::{Formats, date, plain_date, size, state_message, summary};

struct Plain;

impl Formats for Plain {
    fn count(&self, value: u64) -> String {
        value.to_string()
    }
    fn bytes(&self, value: u64) -> String {
        format!("{value} bytes")
    }
    fn bytes_in_sentence(&self, value: u64) -> String {
        self.bytes(value)
    }
    fn date(&self, clock: i64) -> String {
        plain_date(clock)
    }
    fn local(&self, utc_seconds: i64) -> i64 {
        utc_seconds
    }
    fn kind(&self, kind: ItemKind<'_>) -> String {
        format!("{kind:?}")
    }
}

type Row = (u64, String, String, String);

fn rows(
    model: &ArchivePreviewModel,
    tree: &VisibleTree,
    parent: Option<usize>,
    depth: u64,
    shown: &mut Vec<Row>,
) {
    for &index in tree.children(parent) {
        let node = &model.nodes[index];
        shown.push((
            depth,
            node.label.clone(),
            size(node, &Plain),
            date(node, &Plain),
        ));
        rows(model, tree, Some(index), depth + 1, shown);
    }
}

/// The packaged Finder check uses this independent list for its Free
/// expectations. Check the content detector on the same bytes, including
/// the non-archive with a 7z suffix and the ZIP-based Android packages.
#[test]
fn free_quick_look_declines_only_recognized_formats_above_the_level() {
    use arcforge_core::archive::{CancellationToken, builtin_registry};

    if arcforge_core::BuildVariant::CURRENT == arcforge_core::BuildVariant::UnpackerFree {
        return;
    }
    let folder = tempfile::tempdir().unwrap();
    let mut declined = Vec::new();
    for case in corpus::cases(false) {
        let path = folder.path().join(&case.file);
        std::fs::write(&path, &case.bytes).unwrap();
        if builtin_registry().is_above_level(
            arcforge_core::Level::Free,
            &path,
            &CancellationToken::new(),
        ) {
            declined.push(case.file);
        }
    }
    assert_eq!(
        declined,
        include_str!("../../../tests/fixtures/quicklook-free-declines.txt")
            .lines()
            .collect::<Vec<_>>(),
    );
}

#[test]
fn the_shared_corpus_shows_its_rows_summary_and_states() {
    let folder = tempfile::tempdir().unwrap();
    for case in corpus::cases(
        arcforge_core::BuildVariant::CURRENT == arcforge_core::BuildVariant::UnpackerFree,
    ) {
        let (name, expected) = (&case.file, &case.preview);
        let path = folder.path().join(name);
        std::fs::write(&path, &case.bytes).unwrap();
        // This corpus describes every format compiled into the extension.
        // No purchases or preferences of the developer should affect its rows.
        let model = crate::load::at_level(
            path,
            &PreviewRequests::new().begin(),
            arcforge_core::Level::Ultimate,
            &[],
        )
        .model;
        let Some(wanted) = expected["rows"].as_array() else {
            let shown = state_message(model.state).unwrap_or_else(|| panic!("{name}"));
            let title = match expected["state"]["reason"]["kind"].as_str() {
                None => "Empty Archive",
                Some("corrupt") => "Damaged Archive",
                Some("password_required") => "Encrypted Archive",
                Some("unsupported") => "Can’t Preview This Archive",
                Some(other) => panic!("{name}: {other}"),
            };
            assert_eq!(shown.title, title, "{name}");
            assert_eq!(model.nodes.len(), 0, "{name}");
            continue;
        };

        let mut shown = Vec::new();
        rows(&model, &VisibleTree::new(&model, true), None, 0, &mut shown);
        let wanted: Vec<Row> = wanted
            .iter()
            .map(|row| {
                (
                    row["depth"].as_u64().unwrap_or(0),
                    row["name"].as_str().unwrap().to_owned(),
                    row["size"]
                        .as_u64()
                        .map_or_else(|| "--".to_owned(), |size| Plain.bytes(size)),
                    row["modified"].as_str().unwrap_or("--").to_owned(),
                )
            })
            .collect();
        assert_eq!(shown, wanted, "{name}");

        let number = |field: &str| expected[field].as_u64().unwrap();
        let encrypted = expected["rows"].as_array().unwrap().iter();
        let encrypted = encrypted.filter(|row| row["encrypted"] == true).count();
        let mut line = match number("items") {
            1 => "1 item, ".to_owned(),
            items => format!("{items} items, "),
        };
        line += &match number("unknown_sizes") {
            0 => Plain.bytes(number("bytes")),
            _ => "size unknown".to_owned(),
        };
        if number("hidden") > 0 {
            line += &format!(", {} hidden", number("hidden"));
        }
        if encrypted > 0 {
            line += &format!(", {encrypted} encrypted");
        }
        let tree = VisibleTree::new(&model, false);
        assert_eq!(summary(&model, &tree, false, &Plain), line, "{name}");
    }
}
