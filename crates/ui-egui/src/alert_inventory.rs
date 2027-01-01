//! Every alert the tests raise passes here on its way to the presenter
//! (#210). The buttons Return and Escape choose are checked for each one,
//! and `ARCFORGE_ALERT_INVENTORY` names a file that collects them as JSON
//! lines, which `scripts/check_plasma_alerts.py` shows on a real desktop.

use std::collections::BTreeSet;
use std::fmt::Write as _;
use std::fs::OpenOptions;
use std::io::Write as _;

use arcforge_core::settings::Appearance;

use super::lifecycle::Prompt;
use super::lifecycle::{AlertKind, Dismiss, NativeAlert};

/// Check `alert` and add it to the inventory, if one is collected.
pub(super) fn record(alert: &NativeAlert) {
    check(alert);
    let Some(path) = std::env::var_os("ARCFORGE_ALERT_INVENTORY") else {
        return;
    };
    let mut line = line(alert);
    line.push('\n');
    // One write each, so the lines of parallel tests stay whole.
    OpenOptions::new()
        .create(true)
        .append(true)
        .open(path)
        .and_then(|mut file| file.write_all(line.as_bytes()))
        .expect("add the alert to the inventory");
}

/// Check an alert that `scroll` lays out for a native form. Only the alert
/// of a presenter without one goes into the inventory.
pub(super) fn record_offered(alert: &NativeAlert, scroll: bool) {
    if scroll {
        check(alert);
    } else {
        record(alert);
    }
}

/// The rules of `NativeAlert` that keep the user's work: Return never loses
/// it, and each button is told apart by its label and access key.
fn check(alert: &NativeAlert) {
    // Alert text and button captions can include user input.
    assert!(!alert.question.trim().is_empty(), "empty alert question");
    assert!(
        alert.destructive.is_none() || alert.default_action() != alert.destructive,
        "Return selects the destructive action"
    );
    assert!(
        !alert.loses_data || alert.default_action().is_none(),
        "Return must dismiss a data loss warning"
    );
    assert!(
        alert
            .destructive
            .is_none_or(|index| index < alert.actions.len()),
        "destructive action index is out of range"
    );
    let mut labels = BTreeSet::from([alert.dismiss.label()]);
    for (index, action) in alert.actions.iter().enumerate() {
        assert!(
            labels.insert(&action.label),
            "duplicate label at action {index}"
        );
        assert!(
            action
                .label
                .to_lowercase()
                .contains(&action.access_key.to_lowercase().to_string()),
            "action {index} is missing its access key"
        );
    }
}

fn line(alert: &NativeAlert) -> String {
    let mut line = format!(
        "{{\"question\":{},\"detail\":{},\"details\":{},\"actions\":[",
        quoted(&alert.question),
        quoted(&alert.detail),
        alert.details.as_deref().map_or("null".into(), quoted),
    );
    for (index, action) in alert.actions.iter().enumerate() {
        if index > 0 {
            line.push(',');
        }
        let _ = write!(
            line,
            "{{\"label\":{},\"access_key\":{}}}",
            quoted(&action.label),
            quoted(&action.access_key.to_string())
        );
    }
    let _ = write!(
        line,
        "],\"loses_data\":{},\"destructive\":{},\"document_close\":{},\"kind\":\"{}\",\"dismiss\":\"{}\",\"appearance\":\"{}\",\"default\":{}}}",
        alert.loses_data,
        alert
            .destructive
            .map_or("null".into(), |index| index.to_string()),
        alert.document_close,
        match alert.kind {
            AlertKind::Question => "question",
            AlertKind::Information => "information",
            AlertKind::Warning => "warning",
            AlertKind::Error => "error",
        },
        match alert.dismiss {
            Dismiss::Cancel => "cancel",
            Dismiss::Ok => "ok",
            Dismiss::Done => "done",
            Dismiss::KeepWriting => "keep_writing",
        },
        match alert.appearance {
            Appearance::System => "system",
            Appearance::Light => "light",
            Appearance::Dark => "dark",
        },
        quoted(&alert.default_label()),
    );
    line
}

/// `text` as a JSON string.
fn quoted(text: &str) -> String {
    let mut quoted = String::from("\"");
    for character in text.chars() {
        match character {
            '"' => quoted.push_str("\\\""),
            '\\' => quoted.push_str("\\\\"),
            '\n' => quoted.push_str("\\n"),
            control if u32::from(control) < 0x20 => {
                let _ = write!(quoted, "\\u{:04x}", u32::from(control));
            }
            other => quoted.push(other),
        }
    }
    quoted.push('"');
    quoted
}

#[test]
fn discard_and_revert_keep_the_edits_on_return() {
    for source_changed in [false, true] {
        for prompt in [
            Prompt::Discard { source_changed },
            Prompt::Revert { source_changed },
        ] {
            let alert = prompt.native_alert("report.zip");
            assert_eq!(alert.default_action(), None);
            record(&alert);
        }
    }
}

#[test]
fn forgetting_every_password_keeps_them_on_return() {
    use arcforge_core::archive::credentials::StoreKind;

    for kind in [
        StoreKind::Keychain,
        StoreKind::CredentialManager,
        StoreKind::SecretService,
    ] {
        let alert = super::credentials::forget_all_alert(kind, Appearance::System);
        assert_eq!(alert.default_action(), None);
        record(&alert);
    }
}

#[test]
fn clearing_the_activity_log_keeps_it_on_return() {
    let alert = super::forms::clear_alert(Appearance::System);
    assert_eq!(alert.default_action(), None);
    record(&alert);
}

#[test]
fn an_inventory_line_is_one_json_object() {
    let alert = NativeAlert {
        question: "Discard “a\\b”?".into(),
        detail: "One\nTwo\t\"three\"".into(),
        details: None,
        actions: vec![super::lifecycle::AlertAction {
            label: "Discard".into(),
            access_key: 'D',
        }],
        loses_data: true,
        destructive: Some(0),
        document_close: false,
        kind: AlertKind::Warning,
        dismiss: Dismiss::Cancel,
        appearance: Appearance::Dark,
        close_requested: None,
    };
    check(&alert);
    assert_eq!(
        line(&alert),
        "{\"question\":\"Discard “a\\\\b”?\",\"detail\":\"One\\nTwo\\u0009\\\"three\\\"\",\"details\":null,\
         \"actions\":[{\"label\":\"Discard\",\"access_key\":\"D\"}],\"loses_data\":true,\"destructive\":0,\
         \"document_close\":false,\"kind\":\"warning\",\"dismiss\":\"cancel\",\"appearance\":\"dark\",\
         \"default\":\"Cancel\"}"
    );
}
