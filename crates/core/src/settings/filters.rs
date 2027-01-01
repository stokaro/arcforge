//! The saved filters (#47).

use serde_json::Value;

use super::saved::SavedValue;
use crate::archive::{FilterKind, FilterRule, FilterRules, TextRule, TextTest};

fn name(test: TextTest, value: &str) -> FilterRule {
    FilterRule::Name(TextRule {
        test,
        value: value.into(),
        match_case: true,
    })
}

impl SavedValue for FilterRules {
    const KEY: &'static str = "filters";

    fn read(value: &Value) -> Result<Self, String> {
        Self::from_value(value).map_err(|error| error.to_string())
    }

    fn write(&self) -> Value {
        serde_json::to_value(self).expect("a filter has only strings and numbers")
    }

    /// Filters that are right for every archive. What counts as a build
    /// product or a temporary file depends on the project, so there is none
    /// for those.
    fn shipped() -> Vec<(&'static str, &'static str, Self)> {
        let version_control = [".git", ".hg", ".svn", ".bzr", ".jj", "_darcs"]
            .into_iter()
            .map(|folder| name(TextTest::Is, folder))
            .collect();
        vec![
            (
                "version-control-folders",
                "Version Control Folders",
                Self::new(
                    FilterRule::All(vec![
                        FilterRule::Kind(FilterKind::Folder),
                        FilterRule::Any(version_control),
                    ]),
                    None,
                ),
            ),
            (
                "macos-metadata",
                "macOS Metadata",
                Self::new(
                    FilterRule::Any(vec![
                        FilterRule::All(vec![
                            FilterRule::Kind(FilterKind::Folder),
                            name(TextTest::Is, "__MACOSX"),
                        ]),
                        FilterRule::All(vec![
                            FilterRule::Kind(FilterKind::File),
                            FilterRule::Any(vec![
                                name(TextTest::Is, ".DS_Store"),
                                name(TextTest::Glob, "._?*"),
                            ]),
                        ]),
                    ]),
                    None,
                ),
            ),
            (
                "empty-folders",
                "Empty Folders",
                Self::new(FilterRule::Kind(FilterKind::EmptyFolder), None),
            ),
        ]
    }
}

#[cfg(test)]
mod tests {
    use super::super::saved::{MAX_SAVED_ITEMS, SavedError, SavedList};
    use super::super::{CURRENT_SETTINGS_VERSION, Settings};
    use super::*;

    fn settings(json: &str) -> Settings {
        Settings {
            values: serde_json::from_str(json).unwrap(),
        }
    }

    fn filters(settings: &Settings) -> SavedList<FilterRules> {
        settings.saved()
    }

    fn names(list: &SavedList<FilterRules>) -> Vec<&str> {
        list.items().iter().map(|item| item.name.as_str()).collect()
    }

    fn links() -> FilterRules {
        FilterRules::new(FilterRule::Kind(FilterKind::Link), None)
    }

    #[test]
    fn the_shipped_filters_compile_and_stay_until_the_list_changes() {
        let mut settings = Settings::default();
        let mut list = filters(&settings);
        assert_eq!(
            names(&list),
            ["Version Control Folders", "macOS Metadata", "Empty Folders"]
        );
        for item in list.items() {
            let rules = item.value.as_ref().unwrap();
            assert_eq!(FilterRules::from_value(&rules.write()).as_ref(), Ok(rules));
        }
        for id in ["version-control-folders", "macos-metadata", "empty-folders"] {
            assert!(list.remove(id), "{id}");
        }
        settings.set_saved(&list);
        assert!(filters(&settings).items().is_empty(), "removed for good");
        settings.reset_owned();
        assert_eq!(filters(&settings).items().len(), 3);
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn macos_settings_reset_keeps_unrecognized_filters_and_preset_records() {
        let mut settings = Settings::default();
        let mut list = filters(&settings);
        list.add("My links", links()).unwrap();
        settings.set_saved(&list);
        let unknown = serde_json::json!({"id":"next","name":"Next","value":{"version":99}});
        let extended =
            serde_json::json!({"id":"extended","name":"Extra","value":links().write(),"future":7});
        let records = settings.values["filters"].as_array_mut().unwrap();
        records.extend([unknown.clone(), extended.clone()]);
        let presets = serde_json::json!([{"id":"mine","name":"Mine","value":{"version":98}}]);
        settings.values.insert("presets".into(), presets.clone());
        settings.reset_preferences_in(crate::BuildVariant::Full.into());
        assert_eq!(
            settings.values["filters"],
            serde_json::json!([unknown, extended])
        );
        assert_eq!(settings.values["presets"], presets);
    }

    #[test]
    fn a_saved_filter_can_be_renamed_copied_changed_and_removed() {
        let mut settings = Settings::default();
        let mut list = filters(&settings);
        let id = list.add("  My \n links ", links()).unwrap();
        assert_eq!(list.get(&id).unwrap().name, "My links");
        assert_eq!(list.add("my LINKS", links()), Err(SavedError::NameTaken));
        assert_eq!(list.add(" ", links()), Err(SavedError::NameEmpty));
        assert_eq!(
            list.add(&"n".repeat(201), links()),
            Err(SavedError::NameTooLong)
        );
        assert_eq!(list.rename(&id, "Links"), Ok(()));
        assert_eq!(list.rename(&id, "LINKS"), Ok(()), "its own name");
        let copy = list.duplicate(&id).unwrap();
        assert_ne!(copy, id);
        let second = list.duplicate(&id).unwrap();
        assert_eq!(
            names(&list)[3..],
            ["LINKS", "LINKS copy 2", "LINKS copy"],
            "a copy follows its original"
        );
        let files = FilterRules::new(FilterRule::Kind(FilterKind::File), None);
        assert_eq!(list.replace(&copy, files.clone()), Ok(()));
        assert!(list.remove(&second));
        assert_eq!(list.rename(&second, "Gone"), Err(SavedError::NotFound));
        settings.set_saved(&list);
        let list = filters(&settings);
        assert_eq!(list.get(&id).unwrap().value, Ok(links()));
        assert_eq!(list.get(&copy).unwrap().value, Ok(files));
        assert_eq!(list.named("links").unwrap().id, id);
    }

    #[test]
    fn an_item_from_another_copy_of_the_list_keeps_its_id() {
        let mut window = filters(&Settings::default());
        let mut file = window.clone();
        let id = window.add("Links", links()).unwrap();
        let other = file.add("links", links()).unwrap();
        let first = file.items()[0].id.clone();
        file.put(window.get(&id).unwrap().clone(), Some(&first))
            .unwrap();
        assert_eq!(file.items()[1].id, id);
        assert_eq!(file.get(&id).unwrap().name, "Links 2", "the name is taken");
        assert_eq!(file.get(&other).unwrap().name, "links");
        window.rename(&id, "Symbolic Links").unwrap();
        file.put(window.get(&id).unwrap().clone(), None).unwrap();
        assert_eq!(file.items()[1].id, id, "it keeps its place");
        assert_eq!(file.get(&id).unwrap().name, "Symbolic Links");
        assert_eq!(file.items().len(), window.items().len() + 1);
    }

    #[test]
    fn a_filter_from_a_newer_version_stays_as_it_is() {
        let newer = r#"{"version": 9, "include": {"owner": "root"}, "sort": true}"#;
        let mut settings = settings(&format!(
            r#"{{"filters": [{{"id": "a", "name": "New", "value": {newer}, "color": 3}}, 7]}}"#
        ));
        let mut list = filters(&settings);
        let reason = list.get("a").unwrap().value.as_ref().unwrap_err();
        assert!(reason.contains("from a newer ArcForge"), "{reason}");
        assert!(list.items()[1].value.is_err(), "a damaged item is listed");
        list.add("Links", links()).unwrap();
        list.rename("a", "Newer").unwrap();
        settings.set_saved(&list);
        let item = &settings.values["filters"][0];
        assert_eq!(
            item["value"],
            serde_json::from_str::<Value>(newer).unwrap(),
            "not rewritten"
        );
        assert_eq!(item["color"], 3, "what this version does not know");
        assert_eq!(item["name"], "Newer");
        assert_eq!(settings.values["filters"][1]["value"], 7, "kept too");
        assert_eq!(CURRENT_SETTINGS_VERSION, 1);
    }

    #[test]
    fn the_list_is_bounded_and_fits_the_settings_file() {
        let mut list = filters(&Settings::default());
        let pattern = "p".repeat(100);
        for number in list.items().len()..MAX_SAVED_ITEMS {
            let rules = FilterRules::new(
                FilterRule::Any((0..20).map(|_| name(TextTest::Is, &pattern)).collect()),
                None,
            );
            list.add(&format!("Filter {number}"), rules).unwrap();
        }
        assert_eq!(list.add("One more", links()), Err(SavedError::TooMany));
        assert_eq!(list.duplicate("macos-metadata"), Err(SavedError::TooMany));
        let mut settings = Settings::default();
        settings.set_saved(&list);
        let bytes = serde_json::to_vec_pretty(&settings.values).unwrap();
        assert!(bytes.len() as u64 <= super::super::MAX_SETTINGS_BYTES);
    }
}
