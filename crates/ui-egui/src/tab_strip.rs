//! Drawn tabs that screen readers present as tabs (#677).
//!
//! egui's selectable labels are toggle buttons to AccessKit, so Narrator read
//! a Settings page as "General, button, on". These are a tab list instead:
//! each tab has the Tab role and a selected state, and no toggled state.

use egui::accesskit::Role;

/// Draw `tabs` in the current layout, mark the enclosing `ui` as a tab list
/// named `name`, and return whether a click chose another tab.
pub(super) fn tab_strip<T: Copy + PartialEq>(
    ui: &mut egui::Ui,
    name: &str,
    current: &mut T,
    tabs: &[(T, &str)],
) -> bool {
    ui.ctx().accesskit_node_builder(ui.unique_id(), |node| {
        node.set_role(Role::TabList);
        node.set_label(name);
    });
    let mut changed = false;
    for &(value, label) in tabs {
        let response = ui.selectable_label(*current == value, label);
        if response.clicked() && *current != value {
            *current = value;
            changed = true;
        }
        let selected = *current == value;
        ui.ctx().accesskit_node_builder(response.id, |node| {
            node.set_role(Role::Tab);
            node.clear_toggled();
            node.set_selected(selected);
        });
    }
    changed
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tabs_are_selected_tabs_in_a_named_list() {
        let context = egui::Context::default();
        context.enable_accesskit();
        let mut page = 1;
        let mut output = context.run_ui(egui::RawInput::default(), |ui| {
            ui.horizontal(|ui| {
                tab_strip(ui, "Settings", &mut page, &[(0, "General"), (1, "Toolbar")]);
            });
        });
        output.textures_delta.clear();
        let update = output.platform_output.accesskit_update.unwrap();
        let node = |label: &str| {
            update
                .nodes
                .iter()
                .find(|(_, node)| node.label() == Some(label))
                .map(|(id, node)| (*id, node.clone()))
                .unwrap_or_else(|| panic!("no {label} node"))
        };
        let (_, list_node) = node("Settings");
        assert_eq!(list_node.role(), Role::TabList);
        for (label, selected) in [("General", false), ("Toolbar", true)] {
            let (id, tab) = node(label);
            assert_eq!(tab.role(), Role::Tab, "{label}");
            assert_eq!(tab.is_selected(), Some(selected), "{label}");
            assert_eq!(tab.toggled(), None, "{label}");
            assert!(list_node.children().contains(&id), "{label} is in the list");
        }
    }
}
