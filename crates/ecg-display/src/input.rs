//! Angeschlossene Tastatur. Maus und Touch übernimmt Slint selbst.
use slint::{platform::Key, ComponentHandle, SharedString};

use crate::{manage::Edit, Activity, Main, State};

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Press {
    Enter,
    Escape,
    Backspace,
    Left,
    Right,
    Char(char),
}

pub fn press(text: &str) -> Option<Press> {
    let is = |key: Key| text == SharedString::from(key).as_str();
    let named = [
        (Key::Return, Press::Enter),
        (Key::Escape, Press::Escape),
        (Key::Backspace, Press::Backspace),
        (Key::LeftArrow, Press::Left),
        (Key::RightArrow, Press::Right),
    ];
    if let Some(&(_, press)) = named.iter().find(|(key, _)| is(key.clone())) {
        return Some(press);
    }
    let mut chars = text.chars();
    let c = chars.next().filter(|_| chars.next().is_none())?;
    // Umschalttasten u. Ä. kommen als Steuerzeichen oder aus dem privaten Bereich
    (!c.is_control() && !('\u{F700}'..='\u{F8FF}').contains(&c)).then_some(Press::Char(c))
}

/// Während der Texteingabe. `false`: keine Eingabe offen.
pub fn typing(ui: &Main, state: &mut State, press: Press) -> bool {
    let Some(digits_only) = state.edit.as_ref().map(Edit::is_pin) else { return false };
    match press {
        Press::Enter => state.accept_edit(ui),
        Press::Escape => state.cancel_edit(ui),
        Press::Backspace => state.backspace(ui),
        Press::Char(c) if !digits_only || c.is_ascii_digit() => state.type_key(ui, c.encode_utf8(&mut [0; 4])),
        _ => {}
    }
    true
}

/// Kurzbefehle außerhalb der Texteingabe. Läuft ohne geliehenen Zustand,
/// weil die Rückrufe ihn selbst brauchen.
pub fn shortcut(ui: &Main, press: Press) {
    // Nachfrage nach der Aufnahme bewusst nur per Maus oder Finger
    if ui.get_show_result() {
        return;
    }
    if press == Press::Escape {
        if ui.get_ask_power() {
            ui.set_ask_power(false);
        } else if ui.get_ask_duration() {
            ui.set_ask_duration(false);
        } else if ui.get_ask_delete() {
            ui.set_ask_delete(false);
        } else if ui.get_show_send() {
            ui.set_show_send(false);
        } else if ui.get_show_hint() {
            ui.set_show_hint(false);
        } else if ui.get_viewing() {
            ui.invoke_view_close(true);
        } else if ui.get_setup() {
            ui.set_setup(false);
            ui.invoke_show_page(-1);
        }
        return;
    }
    if ui.get_ask_power() || ui.get_ask_duration() || ui.get_ask_delete() || ui.get_show_send() || ui.get_show_hint() {
        return;
    }
    if ui.get_viewing() {
        match press {
            Press::Left => ui.invoke_view_previous(),
            Press::Right => ui.invoke_view_next(),
            _ => {}
        }
    } else if ui.get_setup() {
        match press {
            Press::Left if ui.get_page() == 0 => ui.invoke_list_previous(),
            Press::Right if ui.get_page() == 0 => ui.invoke_list_next(),
            _ => {}
        }
    } else {
        match press {
            Press::Char(' ') => ui.invoke_toggle_live(),
            Press::Char('p') => ui.set_paused(!ui.get_paused()),
            Press::Char('d') => ui.set_ask_duration(true),
            Press::Char('s') => {
                ui.set_setup(true);
                ui.invoke_show_page(0);
            }
            _ => {}
        }
    }
    ui.global::<Activity>().invoke_touched();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn recognises_keys_and_ignores_modifiers() {
        assert_eq!(press(&SharedString::from(Key::Escape)), Some(Press::Escape));
        assert_eq!(press(&SharedString::from(Key::Return)), Some(Press::Enter));
        assert_eq!(press("ä"), Some(Press::Char('ä')));
        assert_eq!(press(&SharedString::from(Key::Shift)), None);
        assert_eq!(press("\0"), None);
    }
}
