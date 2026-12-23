//! Interaction state for the decoded image in a detached preview.

use egui::{Key, Modifiers, Rect, Response, Sense, TextureHandle, Ui, Vec2, vec2};

use crate::keys;

const MIN_ZOOM_STEP: i8 = -4;
const MAX_ZOOM_STEP: i8 = 8;

#[derive(Clone, Copy)]
pub(super) enum Direction {
    Previous,
    Next,
}

pub(super) fn take_direction(context: &egui::Context) -> Option<Direction> {
    context.input_mut(|input| {
        let mut direction = None;
        input.events.retain(|event| {
            let egui::Event::Key {
                key,
                pressed: true,
                modifiers,
                ..
            } = event
            else {
                return true;
            };
            if !modifiers.is_none() {
                return true;
            }
            direction = match key {
                Key::ArrowLeft => Some(Direction::Previous),
                Key::ArrowRight => Some(Direction::Next),
                _ => return true,
            };
            false
        });
        direction
    })
}

#[derive(Default)]
pub(super) struct ImageView {
    zoom_step: i8,
    pan: Vec2,
}

impl ImageView {
    pub(super) fn show(&mut self, ui: &mut Ui, texture: &TextureHandle) {
        let (zoom_out, zoom_in, fit) = ui.input_mut(|input| {
            (
                keys::consume(input, Modifiers::COMMAND, Key::Minus),
                keys::consume(input, Modifiers::COMMAND, Key::Plus)
                    | keys::consume(input, Modifiers::COMMAND, Key::Equals),
                keys::consume(input, Modifiers::COMMAND, Key::Num0),
            )
        });
        ui.horizontal(|ui| {
            if zoom_out
                || ui
                    .add_enabled(
                        self.zoom_step > MIN_ZOOM_STEP,
                        egui::Button::new("Zoom Out"),
                    )
                    .clicked()
            {
                self.zoom(-1);
            }
            if zoom_in
                || ui
                    .add_enabled(self.zoom_step < MAX_ZOOM_STEP, egui::Button::new("Zoom In"))
                    .clicked()
            {
                self.zoom(1);
            }
            if fit || ui.button("Fit").clicked() {
                *self = Self::default();
            }
        });

        let available = ui.available_size().max(Vec2::splat(1.0));
        let (canvas, response) = ui.allocate_exact_size(available, Sense::drag());
        response
            .widget_info(|| egui::WidgetInfo::labeled(egui::Role::Image, true, "Archive image"));
        let size = self.image_size(canvas, texture.resolution_vec2());
        self.pan_canvas(&response, canvas, size);
        ui.painter().with_clip_rect(canvas).image(
            texture.id(),
            Rect::from_center_size(canvas.center() + self.pan, size),
            Rect::from_min_max(egui::Pos2::ZERO, egui::pos2(1.0, 1.0)),
            egui::Color32::WHITE,
        );
    }

    fn zoom(&mut self, change: i8) {
        self.zoom_step = (self.zoom_step + change).clamp(MIN_ZOOM_STEP, MAX_ZOOM_STEP);
    }

    fn image_size(&self, canvas: Rect, pixels: Vec2) -> Vec2 {
        let fit = (canvas.width() / pixels.x).min(canvas.height() / pixels.y);
        pixels * (fit * 2.0_f32.powf(f32::from(self.zoom_step) / 2.0))
    }

    fn pan_canvas(&mut self, response: &Response, canvas: Rect, image_size: Vec2) {
        let limit = (image_size - canvas.size()).max(Vec2::ZERO) / 2.0;
        if limit != Vec2::ZERO {
            if response.dragged() {
                self.pan += response.drag_delta();
            }
            response.clone().on_hover_cursor(if response.dragged() {
                egui::CursorIcon::Grabbing
            } else {
                egui::CursorIcon::Grab
            });
        }
        self.pan = vec2(
            self.pan.x.clamp(-limit.x, limit.x),
            self.pan.y.clamp(-limit.y, limit.y),
        );
    }
}
