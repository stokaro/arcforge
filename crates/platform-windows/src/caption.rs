//! Input that belongs to the title strip rather than the native popup.

#[derive(Debug, PartialEq, Eq)]
pub(super) enum Action {
    Native,
    Close,
    Switch(usize),
}

pub(super) struct Strip {
    pub bounds: Vec<[i32; 4]>,
    pub current: usize,
    pub pointer: Option<(i32, i32)>,
}

impl Strip {
    /// Only a hover follows the cursor as the old menu closes. A click
    /// and an arrow always go where the user asked, even over another item.
    pub fn switch_to(&mut self, heading: usize, hover: Option<(i32, i32)>) {
        self.current = heading;
        if let Some(point) = hover
            && let Action::Switch(latest) = self.pointer(point, false)
        {
            self.current = latest;
        }
    }

    pub fn pointer(&mut self, point: (i32, i32), click: bool) -> Action {
        // Opening a popup can generate a move at the stationary cursor.
        // It must not undo the switch just made with an arrow key.
        if self.pointer.replace(point) == Some(point) && !click {
            return Action::Native;
        }
        let (x, y) = point;
        match self.bounds.iter().position(|&[left, top, right, bottom]| {
            (left..right).contains(&x) && (top..bottom).contains(&y)
        }) {
            Some(index) if index != self.current => Action::Switch(index),
            Some(_) if click => Action::Close,
            _ => Action::Native,
        }
    }

    pub fn arrow(&self, right: bool, nested: bool, opens_submenu: bool) -> Action {
        if nested || (right && opens_submenu) || self.bounds.len() < 2 {
            return Action::Native;
        }
        let count = self.bounds.len();
        let step = if right { 1 } else { count - 1 };
        Action::Switch((self.current + step) % count)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn strip() -> Strip {
        Strip {
            bounds: vec![[6, 4, 44, 32], [46, 4, 84, 32], [86, 4, 128, 32]],
            current: 0,
            pointer: None,
        }
    }

    #[test]
    fn only_a_second_press_inside_the_single_trigger_closes_a_button_popup() {
        let mut button = Strip {
            bounds: vec![[-80, 10, -20, 42]],
            current: 0,
            pointer: Some((-50, 20)),
        };
        assert_eq!(button.pointer((-50, 20), false), Action::Native);
        assert_eq!(button.pointer((-50, 20), true), Action::Close);
        assert_eq!(button.pointer((-80, 10), true), Action::Close);
        assert_eq!(button.pointer((-20, 20), true), Action::Native);
        assert_eq!(button.pointer((-51, 42), true), Action::Native);
        assert_eq!(button.arrow(true, false, false), Action::Native);
        assert_eq!(button.arrow(false, false, false), Action::Native);
    }

    #[test]
    fn hover_click_and_arrow_share_the_open_heading() {
        let mut bar = strip();
        assert_eq!(bar.pointer((10, 12), false), Action::Native);
        assert_eq!(bar.pointer((60, 12), false), Action::Switch(1));
        bar.current = 1;
        assert_eq!(bar.pointer((10, 12), false), Action::Switch(0));
        bar.current = 0;
        assert_eq!(bar.arrow(true, false, false), Action::Switch(1));
        bar.current = 1;
        assert_eq!(bar.pointer((10, 12), false), Action::Native);
        assert_eq!(bar.pointer((10, 12), true), Action::Switch(0));
        bar.current = 0;
        assert_eq!(bar.pointer((10, 12), true), Action::Close);
    }

    #[test]
    fn only_root_arrows_wrap_and_a_submenu_keeps_its_keys() {
        let mut bar = strip();
        assert_eq!(bar.arrow(false, false, true), Action::Switch(2));
        bar.current = 2;
        assert_eq!(bar.arrow(true, false, false), Action::Switch(0));
        assert_eq!(bar.arrow(true, false, true), Action::Native);
        assert_eq!(bar.arrow(false, true, false), Action::Native);
        assert_eq!(bar.arrow(true, true, true), Action::Native);
    }

    #[test]
    fn a_fast_sweep_skips_headings_the_pointer_has_already_left() {
        let mut bar = strip();
        let Action::Switch(edit) = bar.pointer((48, 10), false) else {
            panic!("expected to leave File");
        };
        // The native menu has exited. The cursor already crossed Edit,
        // but the corresponding mouse move has not been dispatched.
        bar.switch_to(edit, Some((106, 10)));
        assert_eq!(bar.current, 2);
        assert_eq!(bar.pointer((106, 10), false), Action::Native);
        assert_eq!(bar.arrow(false, false, false), Action::Switch(1));
        bar.switch_to(1, None);
        assert_eq!(bar.current, 1);
        assert_eq!(bar.pointer((106, 10), false), Action::Native);
        bar.switch_to(0, Some((50, 70)));
        assert_eq!(bar.current, 0, "keep the target when entering the popup");
    }

    #[test]
    fn gaps_the_popup_and_the_caption_buttons_are_not_headings() {
        let mut bar = strip();
        for point in [(45, 4), (60, 32), (150, 8), (60, 3), (-50, 20)] {
            assert_eq!(bar.pointer(point, true), Action::Native);
        }
        bar.bounds = vec![[9, 6, 66, 48], [69, 6, 126, 48]];
        assert_eq!(bar.pointer((124, 45), false), Action::Switch(1));
    }
}
