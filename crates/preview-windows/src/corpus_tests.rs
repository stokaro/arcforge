//! What the Explorer preview shows for the shared corpus (#99). The Quick
//! Look extension has the same test.

#[path = "../../../tests/support/native_preview_corpus.rs"]
mod corpus;

use arcforge_core::archive::PreviewLimits;

use crate::columns::Column;
use crate::outline::{Outline, Sort};
use crate::testing::{Plain, model_of_named};
use crate::text::{Formats, Source, cell, message, summary};

#[test]
fn the_shared_corpus_shows_its_rows_summary_and_states() {
    for case in corpus::cases(
        arcforge_core::BuildVariant::CURRENT == arcforge_core::BuildVariant::UnpackerFree,
    ) {
        let (name, expected) = (&case.file, &case.preview);
        let length = case.bytes.len() as u64;
        let source = Source {
            length: Some(length),
            copy_limit: arcforge_core::archive::LENT_COPY_BYTES,
            in_place: Source::read_in_place(name),
        };
        let limits = PreviewLimits::default();
        let (model, diagnostic) = model_of_named(name, case.bytes, length, &limits);
        let Some(rows) = expected["rows"].as_array() else {
            let shown = message(model.state, diagnostic.as_deref(), &source, &Plain)
                .unwrap_or_else(|| panic!("{name} has no message"));
            let title = match expected["state"]["reason"]["kind"].as_str() {
                None => "This archive is empty",
                Some("corrupt") => "This archive is damaged and can't be read",
                Some("password_required") => "This archive is protected by a password",
                Some("unsupported") => "ArcForge can't preview this file",
                Some(other) => panic!("{name}: {other}"),
            };
            assert_eq!(shown.title, title, "{name}");
            assert_eq!(model.nodes.len(), 0, "{name}");
            continue;
        };

        let mut outline = Outline::new(true, Sort::default());
        outline.expand_everything(&model, &Plain);
        let mut shown: Vec<_> = outline
            .rows()
            .iter()
            .map(|row| {
                let node = &model.nodes[row.node];
                let text = |column| cell(node, column, &Plain);
                (
                    row.depth as u64,
                    text(Column::Name),
                    text(Column::Size),
                    !text(Column::Modified).is_empty(),
                )
            })
            .collect();
        let mut wanted: Vec<_> = rows
            .iter()
            .map(|row| {
                (
                    row["depth"].as_u64().unwrap_or(0),
                    row["name"].as_str().unwrap().to_owned(),
                    row["size"]
                        .as_u64()
                        .map_or_else(String::new, |size| Plain.size_column(size)),
                    row["modified"].is_string(),
                )
            })
            .collect();
        shown.sort();
        wanted.sort();
        assert_eq!(shown, wanted, "{name}");

        let number = |field: &str| expected[field].as_u64().unwrap();
        let encrypted = rows.iter().filter(|row| row["encrypted"] == true).count();
        let mut line = match number("items") {
            1 => "1 item, ".to_owned(),
            items => format!("{items} items, "),
        };
        line += &match number("unknown_sizes") {
            0 => Plain.size(number("bytes")),
            _ => "size unknown".to_owned(),
        };
        if number("hidden") > 0 {
            line += &format!(", {} hidden", number("hidden"));
        }
        if encrypted > 0 {
            line += &format!(", {encrypted} encrypted");
        }
        assert_eq!(summary(&model, false, &Plain), line, "{name}");
    }
}
