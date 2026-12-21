//! Windows file icon preferences for the existing installer-owned ProgIDs.
pub use arcforge_form::ArchiveIconStyle as Style;

#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) struct Registration {
    pub(crate) command: String,
    pub(crate) icon: String,
}

pub(crate) trait UserClasses {
    fn read(&self, class: &str) -> Result<Option<Registration>, String>;
    /// Only write if the existing registration still matches.
    fn replace(&mut self, class: &str, before: &Registration, icon: &str) -> Result<(), String>;
    fn notify(&self);
}

const CATALOG: &str = include_str!("../../../assets/brand/documents.txt");
const NOT_INSTALLED: &str = "Install ArcForge for your account to change these icons.";

struct Change {
    class: String,
    before: Registration,
    after: String,
}

fn resources() -> impl Iterator<Item = (String, u16)> {
    CATALOG
        .lines()
        .filter(|line| !line.starts_with('#') && !line.trim().is_empty())
        .map(|line| {
            // The build checks both resource families against this same manifest.
            let mut fields = line.split_ascii_whitespace();
            let id = fields
                .next()
                .expect("resource number")
                .parse()
                .expect("numeric resource");
            let suffix: String = fields
                .next()
                .expect("format")
                .chars()
                .filter(char::is_ascii_alphanumeric)
                .collect();
            (format!("ArcForge.{suffix}"), id)
        })
}

fn resource_id(style: Style, document: u16) -> u16 {
    match style {
        Style::Documents => document,
        Style::ZippedFolders => document + 100,
    }
}

/// Same groups as the three installed ProgIDs, in display order.
pub(crate) fn preview_ids(style: Style) -> [u16; 3] {
    ["ArcForge.zip", "ArcForge.7z", "ArcForge.tarustar"].map(|class| {
        let (_, document) = resources()
            .find(|(name, _)| name == class)
            .expect("required archive icon in the build manifest");
        resource_id(style, document)
    })
}

pub(crate) fn update(
    registry: &mut impl UserClasses,
    exe: &str,
    choice: Option<Style>,
) -> Result<Option<Style>, String> {
    let command = format!(r#""{exe}" -- "%1""#);
    let mut changes = Vec::new();
    let mut has_zip = false;
    let mut folders = false;
    let mut documents = false;
    // Read every registered class before writing any. A portable copy
    // must not take over an installed program's icons. Never invent a
    // registration for an uninstalled format or replace a custom icon.
    for (class, id) in resources() {
        let Some(before) = registry.read(&class)? else {
            continue;
        };
        if !before.command.eq_ignore_ascii_case(&command) {
            return Err(NOT_INSTALLED.into());
        }
        has_zip |= class == "ArcForge.zip";
        let document = format!(r#""{exe}",-{id}"#);
        let folder = format!(r#""{exe}",-{}"#, resource_id(Style::ZippedFolders, id));
        let current = if before.icon.eq_ignore_ascii_case(&folder) {
            folders = true;
            Style::ZippedFolders
        } else if before.icon.eq_ignore_ascii_case(&document) {
            documents = true;
            Style::Documents
        } else {
            return Err("An archive type has a custom icon. No icons were changed.".into());
        };
        if let Some(selected) = choice
            && selected != current
        {
            let after = match selected {
                Style::ZippedFolders => folder,
                Style::Documents => document,
            };
            changes.push(Change {
                class,
                before,
                after,
            });
        }
    }
    if !has_zip {
        return Err(NOT_INSTALLED.into());
    }
    if changes.is_empty() {
        return Ok(match (folders, documents) {
            (true, false) => Some(Style::ZippedFolders),
            (false, true) => Some(Style::Documents),
            _ => None,
        });
    }
    for (index, change) in changes.iter().enumerate() {
        if let Err(error) = registry.replace(&change.class, &change.before, &change.after) {
            let mut failed = false;
            for previous in changes[..index].iter().rev() {
                let expected = Registration {
                    command: previous.before.command.clone(),
                    icon: previous.after.clone(),
                };
                failed |= registry
                    .replace(&previous.class, &expected, &previous.before.icon)
                    .is_err();
            }
            if index > 0 {
                registry.notify();
            }
            if failed {
                return Err(
                    "Could not restore every icon. Reopen Settings and choose a style again."
                        .into(),
                );
            }
            return Err(error);
        }
    }
    registry.notify();
    Ok(choice)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::Cell;
    use std::collections::BTreeMap;

    const EXE: &str = r"C:\Users\Local\Приложения 文件\ArcForge\arcforge.exe";

    #[test]
    fn previews_use_the_installed_zip_7z_and_tar_groups_in_both_styles() {
        assert_eq!(preview_ids(Style::Documents), [101, 102, 103]);
        assert_eq!(preview_ids(Style::ZippedFolders), [201, 202, 203]);
    }

    #[derive(Default)]
    struct Desktop {
        entries: BTreeMap<String, Registration>,
        fail_at: Vec<usize>,
        changes: usize,
        notifications: Cell<usize>,
    }

    impl UserClasses for Desktop {
        fn read(&self, class: &str) -> Result<Option<Registration>, String> {
            Ok(self.entries.get(class).cloned())
        }
        fn replace(
            &mut self,
            class: &str,
            before: &Registration,
            icon: &str,
        ) -> Result<(), String> {
            assert!(class.starts_with("ArcForge."));
            let item = self.entries.get_mut(class).expect("must not create a key");
            assert_eq!(item, before);
            self.changes += 1;
            if self.fail_at.contains(&self.changes) {
                return Err("Busy".into());
            }
            item.icon = icon.into();
            Ok(())
        }
        fn notify(&self) {
            self.notifications.set(self.notifications.get() + 1);
        }
    }

    fn folder(resource: u16) -> Registration {
        Registration {
            command: format!(r#""{EXE}" -- "%1""#),
            icon: format!(r#""{EXE}",-{resource}"#),
        }
    }
    fn installed() -> Desktop {
        let mut store = Desktop::default();
        for (name, resource) in [("zip", 201), ("7z", 202), ("tarustar", 203), ("tnef", 256)] {
            store
                .entries
                .insert(format!("ArcForge.{name}"), folder(resource));
        }
        store.entries.insert("Other.tar".into(), folder(203));
        store
    }

    #[test]
    fn reopens_with_the_new_style_and_writes_only_the_changed_icons() {
        let mut store = installed();
        let initial = store.entries.clone();
        let folders = Some(Style::ZippedFolders);
        let documents = Some(Style::Documents);
        assert_eq!(update(&mut store, EXE, None), Ok(folders));
        assert_eq!(update(&mut store, EXE, folders), Ok(folders));
        assert_eq!(store.changes, 0);
        assert_eq!(store.notifications.get(), 0);
        assert_eq!(update(&mut store, EXE, documents), Ok(documents));
        assert_eq!(store.changes, 4);
        assert_eq!(store.notifications.get(), 1);
        assert_eq!(store.entries["ArcForge.tarustar"], folder(103));
        assert_eq!(store.entries["ArcForge.zip"], folder(101));
        assert_eq!(store.entries["ArcForge.tnef"], folder(156));
        assert_eq!(update(&mut store, EXE, None), Ok(documents));
        assert_eq!(update(&mut store, EXE, folders), Ok(folders));
        assert_eq!(store.entries, initial);
        assert_eq!(store.notifications.get(), 2);
    }

    #[test]
    fn opening_settings_from_a_portable_copy_does_not_change_the_installed_app() {
        let mut store = installed();
        for exe in [r"D:\ArcForge\arcforge.exe", r"C:\arcforge.exe"] {
            assert!(update(&mut store, exe, Some(Style::Documents)).is_err());
        }
        assert!(update(&mut Desktop::default(), EXE, Some(Style::Documents)).is_err());
        assert_eq!(store.changes, 0);
        assert_eq!(store.notifications.get(), 0);
    }

    #[test]
    fn foreign_command_or_custom_icon_aborts_before_the_first_write() {
        let mut custom = folder(256);
        custom.icon = r#""C:\My icons\zip.ico",0"#.to_owned();
        let mut changed_command = folder(256);
        changed_command.command.push_str(" --extra");
        for registration in [custom, changed_command, folder(202)] {
            let mut store = installed();
            store.entries.insert("ArcForge.tnef".into(), registration);
            assert!(update(&mut store, EXE, Some(Style::Documents)).is_err());
            assert_eq!(store.changes, 0);
            assert_eq!(store.notifications.get(), 0);
        }
    }

    #[test]
    fn mixed_icons_can_be_unified_and_a_failed_write_restores_exact_spelling() {
        let mut store = installed();
        let mut reg = folder(201);
        reg.icon = reg.icon.replace("arcforge.exe", "ArcForge.EXE");
        store.entries.insert("ArcForge.zip".into(), reg);
        store.entries.insert("ArcForge.7z".into(), folder(102));
        let before = store.entries.clone();
        assert_eq!(update(&mut store, EXE, None), Ok(None));
        store.fail_at = vec![3];
        assert_eq!(
            update(&mut store, EXE, Some(Style::Documents)),
            Err("Busy".into())
        );
        assert_eq!(store.entries, before);
        assert_eq!(store.notifications.get(), 1);
        assert_eq!(
            update(&mut store, EXE, Some(Style::Documents)),
            Ok(Some(Style::Documents))
        );
        assert_eq!(store.changes, 8);
    }

    #[test]
    fn an_incomplete_rollback_reports_mixed_icons_and_tries_every_restore() {
        let mut store = installed();
        store.fail_at = vec![3, 4];
        let error = update(&mut store, EXE, Some(Style::Documents)).unwrap_err();
        assert!(error.contains("restore"), "{error}");
        assert_eq!(store.changes, 5);
        assert_eq!(store.notifications.get(), 1);
        assert_eq!(update(&mut store, EXE, None), Ok(None));
    }
}
