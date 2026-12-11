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
    if changed {
        // The tabs before the clicked one were painted with the old
        // selection. Paint this pass again, or the next frame if egui
        // declines another pass.
        let context = ui.ctx();
        context.request_discard("a tab was chosen");
        if !context.will_discard() {
            context.request_repaint();
        }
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

    #[test]
    fn a_clicked_tab_is_painted_selected_in_the_frame_that_shows_it() {
        fn text_rect(output: &egui::FullOutput, label: &str) -> egui::Rect {
            fn find(shape: &egui::Shape, label: &str) -> Option<egui::Rect> {
                match shape {
                    egui::Shape::Text(text) if text.galley.job.text == label => {
                        Some(text.galley.rect.translate(text.pos.to_vec2()))
                    }
                    egui::Shape::Vec(shapes) => shapes.iter().find_map(|shape| find(shape, label)),
                    _ => None,
                }
            }
            output
                .shapes
                .iter()
                .find_map(|shape| find(&shape.shape, label))
                .unwrap_or_else(|| panic!("{label} is not painted"))
        }
        fn selected_fills(output: &egui::FullOutput, fill: egui::Color32) -> Vec<egui::Rect> {
            fn collect(shape: &egui::Shape, fill: egui::Color32, rects: &mut Vec<egui::Rect>) {
                match shape {
                    egui::Shape::Rect(rect) if rect.fill == fill => rects.push(rect.rect),
                    egui::Shape::Vec(shapes) => {
                        shapes.iter().for_each(|shape| collect(shape, fill, rects));
                    }
                    _ => {}
                }
            }
            let mut rects = Vec::new();
            for shape in &output.shapes {
                collect(&shape.shape, fill, &mut rects);
            }
            rects
        }

        let context = egui::Context::default();
        let fill = context.global_style().visuals.selection.bg_fill;
        let mut page = 0;
        let frame = |events: Vec<egui::Event>, page: &mut i32| {
            let input = egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(400.0, 120.0),
                )),
                events,
                ..egui::RawInput::default()
            };
            let mut output = context.run_ui(input, |ui| {
                ui.horizontal(|ui| {
                    tab_strip(ui, "Inspector", page, &[(0, "File"), (1, "Info")]);
                });
            });
            output.textures_delta.clear();
            output
        };
        let first = frame(Vec::new(), &mut page);
        let info = text_rect(&first, "Info").center();
        let button = |pressed| egui::Event::PointerButton {
            pos: info,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        };
        frame(
            vec![egui::Event::PointerMoved(info), button(true)],
            &mut page,
        );
        let clicked = frame(vec![button(false)], &mut page);

        assert_eq!(page, 1);
        let fills = selected_fills(&clicked, fill);
        let file = text_rect(&clicked, "File").center();
        let info = text_rect(&clicked, "Info").center();
        assert!(
            fills.iter().any(|rect| rect.contains(info)),
            "Info is painted selected: {fills:?}"
        );
        assert!(
            !fills.iter().any(|rect| rect.contains(file)),
            "File is no longer painted selected: {fills:?}"
        );
    }
}
