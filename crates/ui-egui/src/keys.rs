//! Keys that act only with the modifiers they are meant for (#729).
//!
//! egui's `consume_key` ignores an extra Alt, so Alt+Delete deleted and
//! Ctrl+Alt+S saved. Alt with a key belongs to the desktop, to the menu bar's
//! access keys or to another command. Read keys through this module; clippy
//! rejects `consume_key`.

use egui::{Context, Event, InputState, Key, Modifiers};

/// Whether `pressed` are the modifiers of a shortcut with `wanted`. An extra
/// Shift is allowed, as in egui: some keyboard layouts need it for a digit or
/// a comma. A shortcut with Shift must be asked for before the one without.
pub(super) fn matches(pressed: Modifiers, wanted: Modifiers) -> bool {
    pressed.alt == wanted.alt
        && pressed.matches_logically(wanted)
        // On a Mac, Control with Command is another shortcut than Command.
        && (wanted.ctrl || !(pressed.mac_cmd && pressed.ctrl))
}

/// Takes the presses of `key` with these modifiers, repeats included.
pub(super) fn consume(input: &mut InputState, modifiers: Modifiers, key: Key) -> bool {
    let mut pressed = false;
    input.events.retain(|event| {
        let matched = matches!(
            event,
            Event::Key { key: found, modifiers: held, pressed: true, .. }
                if *found == key && matches(*held, modifiers)
        );
        pressed |= matched;
        !matched
    });
    pressed
}

/// A system panel can take the Command release in another window.
/// Use the first unmodified arrow or range press and its own Shift
/// state. The frame can already have flags from a later event.
#[cfg(target_os = "macos")]
pub(super) fn mac_archive_arrow(input: &mut InputState) -> Option<(Key, Modifiers)> {
    let mut arrow = None;
    input.events.retain(|event| {
        if let Event::Key {
            key: key @ (Key::ArrowUp | Key::ArrowDown | Key::ArrowLeft | Key::ArrowRight),
            modifiers,
            pressed: true,
            ..
        } = event
            && matches(*modifiers, Modifiers::NONE)
        {
            let stroke = (*key, *modifiers);
            return *arrow.get_or_insert(stroke) != stroke;
        }
        true
    });
    arrow
}

/// Drops Return and Space pressed with Alt, Control or Command, which egui
/// would take as a click on the focused control. `keep_command_return` leaves
/// Command-Return to a form that uses it.
pub(super) fn drop_modified_activation(context: &Context, keep_command_return: bool) {
    context.input_mut(|input| {
        input.events.retain(|event| match event {
            Event::Key {
                key: key @ (Key::Enter | Key::Space),
                pressed: true,
                modifiers,
                ..
            } => {
                matches(*modifiers, Modifiers::NONE)
                    || (keep_command_return
                        && *key == Key::Enter
                        && matches(*modifiers, Modifiers::COMMAND))
            }
            _ => true,
        });
    });
}

/// `shortcut` as a menu shows it. egui writes the comma as a word.
pub fn shortcut_text(context: &egui::Context, shortcut: &egui::KeyboardShortcut) -> String {
    let text = context.format_shortcut(shortcut);
    match text.strip_suffix(egui::Key::Comma.name()) {
        Some(modifiers) if shortcut.logical_key == egui::Key::Comma => format!("{modifiers},"),
        _ => text,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const MAC_COMMAND: Modifiers = Modifiers {
        mac_cmd: true,
        command: true,
        ..Modifiers::NONE
    };
    /// Control on Windows and Linux.
    const CONTROL: Modifiers = Modifiers {
        ctrl: true,
        command: true,
        ..Modifiers::NONE
    };

    #[test]
    fn a_menu_shows_the_comma_as_a_sign() {
        let context = egui::Context::default();
        context.set_os(egui::os::OperatingSystem::Windows);
        let command = egui::Modifiers::COMMAND;
        for (key, text) in [(egui::Key::Comma, "Ctrl+,"), (egui::Key::O, "Ctrl+O")] {
            let shortcut = egui::KeyboardShortcut::new(command, key);
            assert_eq!(shortcut_text(&context, &shortcut), text);
        }
    }

    #[test]
    fn an_extra_alt_or_control_is_another_shortcut() {
        for (pressed, wanted, expected) in [
            (Modifiers::NONE, Modifiers::NONE, true),
            (Modifiers::ALT, Modifiers::NONE, false),
            (CONTROL, Modifiers::NONE, false),
            (MAC_COMMAND, Modifiers::NONE, false),
            (Modifiers::SHIFT, Modifiers::NONE, true),
            (CONTROL, Modifiers::COMMAND, true),
            (CONTROL | Modifiers::ALT, Modifiers::COMMAND, false),
            (CONTROL | Modifiers::SHIFT, Modifiers::COMMAND, true),
            (MAC_COMMAND, Modifiers::COMMAND, true),
            (MAC_COMMAND | Modifiers::ALT, Modifiers::COMMAND, false),
            (MAC_COMMAND | Modifiers::CTRL, Modifiers::COMMAND, false),
            (Modifiers::ALT, Modifiers::ALT, true),
            (CONTROL | Modifiers::ALT, Modifiers::ALT, false),
            (
                MAC_COMMAND | Modifiers::ALT,
                Modifiers::COMMAND | Modifiers::ALT,
                true,
            ),
        ] {
            assert_eq!(matches(pressed, wanted), expected, "{pressed:?} {wanted:?}");
        }
    }
}
