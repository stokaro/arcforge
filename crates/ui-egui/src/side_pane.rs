use egui::{AsIdSalt, Frame, Panel, PanelState, Ui, UiBuilder};

const MIN_ARCHIVE_WIDTH: f32 = 280.0;

#[derive(Clone, Copy)]
pub(super) enum SidePane {
    Favorites,
    Inspector,
}

impl SidePane {
    fn name(self) -> &'static str {
        match self {
            Self::Favorites => "favorites",
            Self::Inspector => "inspector",
        }
    }

    fn panel(self, id: impl AsIdSalt) -> Panel {
        match self {
            Self::Favorites => Panel::left(id),
            Self::Inspector => Panel::right(id),
        }
    }

    pub(super) fn fraction(self, ui: &Ui, expanded: bool) -> f32 {
        let context = ui.ctx();
        let progress = context.animate_bool_with_time(
            ui.scope_id().with((self.name(), "slide")),
            expanded,
            context.global_style().animation_time,
        );
        // Ease the position in both directions. Using the same curve when
        // reversing keeps the visible fraction continuous.
        progress * progress * (3.0 - 2.0 * progress)
    }

    pub(super) fn width(self, workspace_width: f32, remembered: f32) -> f32 {
        let (initial, minimum, maximum) = self.widths(workspace_width);
        let width = if remembered > 0.0 {
            remembered
        } else {
            initial
        };
        width.clamp(minimum, maximum)
    }

    fn widths(self, workspace_width: f32) -> (f32, f32, f32) {
        let (initial, minimum, share) = match self {
            Self::Favorites => (0.18, 160.0_f32, 0.30),
            Self::Inspector => (0.33, 280.0_f32, 0.50),
        };
        // Both resize handles share the workspace width. Keep their shares
        // independent of the slide fractions so a reversal keeps its width.
        let archive_width = MIN_ARCHIVE_WIDTH.min(workspace_width * (2.0 / 3.0));
        let pane_budget = (workspace_width - archive_width).min(workspace_width * 0.80);
        let maximum = pane_budget * (share / 0.80);
        (initial * workspace_width, minimum.min(maximum), maximum)
    }

    pub(super) fn show(
        self,
        ui: &mut Ui,
        workspace_width: f32,
        remembered: f32,
        fraction: f32,
        frame: Frame,
        draw: impl FnOnce(&mut Ui),
    ) -> f32 {
        if fraction == 0.0 {
            ui.skip_ahead_auto_ids(1);
            return remembered;
        }

        let name = self.name();
        let scope = ui.scope_id().with((name, "contents"));
        let (initial, minimum, maximum) = self.widths(workspace_width);
        let panel_id = ui.scope_id().with(name);
        let preferred = if fraction == 1.0 {
            PanelState::load(ui.ctx(), panel_id).filter(|state| state.size().x > maximum)
        } else {
            None
        };
        let full_width = self
            .width(workspace_width, remembered)
            .min(ui.available_width());
        let visible_width = fraction * full_width;
        let hidden_width = full_width - visible_width;
        // Panel inserts a separator on its inner edge in addition to the
        // frame margins. Even a slot narrower than those margins keeps the
        // full layout width before clipping.
        let separator = ui.visuals().widgets.noninteractive.bg_stroke.width.round();
        let full_inner_width = (full_width - frame.total_margin().sum().x - separator).max(0.0);
        let panel = if fraction == 1.0 {
            self.panel(name)
                .default_size(initial)
                .size_range(minimum..=maximum)
                .resizable(minimum < maximum)
        } else {
            // Reserve only the visible portion. The transient panel has its
            // own ID so it cannot overwrite the user's full-width resize state.
            self.panel((name, "sliding"))
                .exact_size(visible_width)
                .resizable(false)
        };
        let response = panel.frame(frame).show(ui, |ui| {
            let mut bounds = ui.available_rect_before_wrap();
            ui.set_min_width(bounds.width());
            if fraction < 1.0 {
                if matches!(self, Self::Favorites) {
                    bounds.min.x -= hidden_width;
                }
                bounds.max.x = bounds.min.x + full_inner_width;
            }
            // Keep the content's IDs and wrapping width through the slide.
            // The child inherits the slot's clip and only its visible part
            // paints or receives pointer input.
            let mut content = ui.new_child(UiBuilder::new().scope_id(scope).max_rect(bounds));
            draw(&mut content);
        });
        if fraction < 1.0 {
            return remembered;
        }
        let width = response.response.rect.width();
        if let Some(preferred) = preferred
            && width >= maximum - 1.0 / ui.ctx().pixels_per_point()
        {
            // egui remembers the rendered size. Retain the previous size
            // at a temporary cap, while accepting a resize inside the cap.
            ui.ctx()
                .data_mut(|data| data.insert_persisted(panel_id, preferred));
            return preferred.size().x;
        }
        width
    }
}
