// SPDX-License-Identifier: GPL-3.0-only
//! Tests of the reading of key events as chords and of shortcut dispatch.

use vulcan_cmd::{KeyChord, Modifiers, Platform};

use super::{chord_from_key, press_of};

#[test]
fn every_key_round_trips_through_the_toolkit_key() {
    for key in all_keys() {
        let chord = chord_from_key(egui_key(key), egui::Modifiers::NONE, Platform::Linux);
        assert_eq!(
            chord,
            Some(KeyChord::new(key, Modifiers::default()).unwrap()),
            "{key:?}"
        );
    }
}

#[test]
fn the_command_modifier_follows_the_platform() {
    let ctrl = egui::Modifiers {
        ctrl: true,
        ..egui::Modifiers::NONE
    };
    let cmd = egui::Modifiers {
        mac_cmd: true,
        ..egui::Modifiers::NONE
    };
    let mod_s = KeyChord::parse("Mod+S").unwrap();
    assert_eq!(
        chord_from_key(egui::Key::S, ctrl, Platform::Windows),
        Some(mod_s)
    );
    assert_eq!(
        chord_from_key(egui::Key::S, ctrl, Platform::Linux),
        Some(mod_s)
    );
    assert_eq!(
        chord_from_key(egui::Key::S, cmd, Platform::MacOs),
        Some(mod_s)
    );
    let ctrl_s = KeyChord::parse("Ctrl+S").unwrap();
    assert_eq!(
        chord_from_key(egui::Key::S, ctrl, Platform::MacOs),
        Some(ctrl_s)
    );
    assert_ne!(ctrl_s, mod_s);
    let both = egui::Modifiers {
        ctrl: true,
        mac_cmd: true,
        ..egui::Modifiers::NONE
    };
    assert_eq!(
        chord_from_key(egui::Key::S, both, Platform::MacOs),
        KeyChord::parse("Mod+Ctrl+S").ok()
    );
    assert_eq!(
        chord_from_key(egui::Key::S, both, Platform::Windows),
        Some(mod_s)
    );
}

#[test]
fn a_key_the_keymap_has_no_name_for_gives_no_chord() {
    for key in [egui::Key::F25, egui::Key::Pipe, egui::Key::BrowserBack] {
        assert_eq!(
            chord_from_key(key, egui::Modifiers::NONE, Platform::Linux),
            None,
            "{key:?}"
        );
    }
}

/// The toolkit reports copy, cut and paste as their own events; they read as their chords.
#[test]
fn copy_cut_and_paste_events_are_chords() {
    for (event, chord) in [
        (egui::Event::Copy, "Mod+C"),
        (egui::Event::Cut, "Mod+X"),
        (egui::Event::Paste(String::new()), "Mod+V"),
    ] {
        assert_eq!(
            press_of(&event, Platform::Linux),
            KeyChord::parse(chord).ok()
        );
    }
}

/// Every key of the keymap, with the function keys 1 to 24.
fn all_keys() -> Vec<vulcan_cmd::Key> {
    use vulcan_cmd::Key as K;
    let mut keys = vec![
        K::A,
        K::B,
        K::C,
        K::D,
        K::E,
        K::F,
        K::G,
        K::H,
        K::I,
        K::J,
        K::K,
        K::L,
        K::M,
        K::N,
        K::O,
        K::P,
        K::Q,
        K::R,
        K::S,
        K::T,
        K::U,
        K::V,
        K::W,
        K::X,
        K::Y,
        K::Z,
        K::Num0,
        K::Num1,
        K::Num2,
        K::Num3,
        K::Num4,
        K::Num5,
        K::Num6,
        K::Num7,
        K::Num8,
        K::Num9,
        K::Enter,
        K::Escape,
        K::Tab,
        K::Space,
        K::Backspace,
        K::Delete,
        K::Insert,
        K::Home,
        K::End,
        K::PageUp,
        K::PageDown,
        K::ArrowUp,
        K::ArrowDown,
        K::ArrowLeft,
        K::ArrowRight,
        K::Minus,
        K::Equals,
        K::Plus,
        K::Comma,
        K::Period,
        K::Slash,
        K::Backslash,
        K::Semicolon,
        K::Quote,
        K::OpenBracket,
        K::CloseBracket,
        K::Backtick,
    ];
    keys.extend((1..=24).map(K::Function));
    keys
}

/// The toolkit key that stands for `key`; the reverse of the shell's reading of key events.
fn egui_key(key: vulcan_cmd::Key) -> egui::Key {
    use vulcan_cmd::Key as K;
    match key {
        K::A => egui::Key::A,
        K::B => egui::Key::B,
        K::C => egui::Key::C,
        K::D => egui::Key::D,
        K::E => egui::Key::E,
        K::F => egui::Key::F,
        K::G => egui::Key::G,
        K::H => egui::Key::H,
        K::I => egui::Key::I,
        K::J => egui::Key::J,
        K::K => egui::Key::K,
        K::L => egui::Key::L,
        K::M => egui::Key::M,
        K::N => egui::Key::N,
        K::O => egui::Key::O,
        K::P => egui::Key::P,
        K::Q => egui::Key::Q,
        K::R => egui::Key::R,
        K::S => egui::Key::S,
        K::T => egui::Key::T,
        K::U => egui::Key::U,
        K::V => egui::Key::V,
        K::W => egui::Key::W,
        K::X => egui::Key::X,
        K::Y => egui::Key::Y,
        K::Z => egui::Key::Z,
        K::Num0 => egui::Key::Num0,
        K::Num1 => egui::Key::Num1,
        K::Num2 => egui::Key::Num2,
        K::Num3 => egui::Key::Num3,
        K::Num4 => egui::Key::Num4,
        K::Num5 => egui::Key::Num5,
        K::Num6 => egui::Key::Num6,
        K::Num7 => egui::Key::Num7,
        K::Num8 => egui::Key::Num8,
        K::Num9 => egui::Key::Num9,
        K::Function(number) => egui::Key::from_name(&format!("F{number}"))
            .expect("the toolkit names the function keys 1 to 24"),
        K::Enter => egui::Key::Enter,
        K::Escape => egui::Key::Escape,
        K::Tab => egui::Key::Tab,
        K::Space => egui::Key::Space,
        K::Backspace => egui::Key::Backspace,
        K::Delete => egui::Key::Delete,
        K::Insert => egui::Key::Insert,
        K::Home => egui::Key::Home,
        K::End => egui::Key::End,
        K::PageUp => egui::Key::PageUp,
        K::PageDown => egui::Key::PageDown,
        K::ArrowUp => egui::Key::ArrowUp,
        K::ArrowDown => egui::Key::ArrowDown,
        K::ArrowLeft => egui::Key::ArrowLeft,
        K::ArrowRight => egui::Key::ArrowRight,
        K::Minus => egui::Key::Minus,
        K::Equals => egui::Key::Equals,
        K::Plus => egui::Key::Plus,
        K::Comma => egui::Key::Comma,
        K::Period => egui::Key::Period,
        K::Slash => egui::Key::Slash,
        K::Backslash => egui::Key::Backslash,
        K::Semicolon => egui::Key::Semicolon,
        K::Quote => egui::Key::Quote,
        K::OpenBracket => egui::Key::OpenBracket,
        K::CloseBracket => egui::Key::CloseBracket,
        K::Backtick => egui::Key::Backtick,
    }
}
