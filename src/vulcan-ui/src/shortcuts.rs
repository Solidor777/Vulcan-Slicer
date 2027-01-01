// SPDX-License-Identifier: GPL-3.0-only
//! Keyboard shortcuts: the key events of the toolkit read as key chords of the keymap.

use vulcan_cmd::{Key, KeyChord, Modifiers, Platform};

#[cfg(test)]
mod tests;

/// The temporary-memory slot in which a widget that is being typed in or dragged says that Escape
/// belongs to it.
const ESCAPE_CLAIM: &str = "vulcan_escape_claim";

/// Says, for this frame, that Escape belongs to a widget: a number that is typed in or dragged, or
/// a text field with the keyboard focus. The shell and the views then leave the next Escape press
/// to it instead of ending a tool with it. A widget calls this in every such frame.
pub(crate) fn claim_escape(ctx: &egui::Context) {
    let pass = ctx.cumulative_pass_nr();
    ctx.data_mut(|data| data.insert_temp(egui::Id::unique(ESCAPE_CLAIM), pass));
}

/// Whether a widget claimed Escape in this frame or the one before. The toolkit takes the focus
/// and the drag away when a frame with the press starts, so only the claim of the frame before
/// still says who the press is for.
pub(crate) fn escape_claimed(ctx: &egui::Context) -> bool {
    let pass = ctx.cumulative_pass_nr();
    let claimed = ctx.data(|data| data.get_temp::<u64>(egui::Id::unique(ESCAPE_CLAIM)));
    claimed.is_some_and(|claimed| claimed + 1 >= pass)
}

/// The chord that `key` held with `modifiers` makes on `platform`, or `None` for a key the
/// keymap has no name for.
///
/// On macOS `command` is the Cmd key and `control` the Control key, so `Ctrl+S` and `Mod+S` are
/// different chords. On Windows and Linux `command` is the Control key, `control` is false and
/// the Cmd or Windows key is ignored; the chord is then already as `KeyChord::normalized` leaves
/// it. A function key is recognised by the toolkit's name for it, `F` and a number, so one
/// parse covers keys 1 to 24 and a number above 24 gives `None`.
pub(crate) fn chord_from_key(
    key: egui::Key,
    modifiers: egui::Modifiers,
    platform: Platform,
) -> Option<KeyChord> {
    let key = key_of(key)?;
    KeyChord::new(key, modifiers_of(modifiers, platform)).ok()
}

/// The chord modifiers that the toolkit's `modifiers` stand for on `platform`, by the rule
/// `chord_from_key` states.
pub(crate) fn modifiers_of(modifiers: egui::Modifiers, platform: Platform) -> Modifiers {
    let (command, control) = match platform {
        Platform::MacOs => (modifiers.mac_cmd, modifiers.ctrl),
        Platform::Windows | Platform::Linux => (modifiers.ctrl, false),
    };
    Modifiers {
        command,
        control,
        alt: modifiers.alt,
        shift: modifiers.shift,
    }
}

/// The chord that `event` is a press of, or `None` for any other event and for a repeat of a
/// held key.
///
/// The toolkit reports Cmd or Ctrl with C, X and V as copy, cut and paste events instead of key
/// events, so those three stand for `Mod+C`, `Mod+X` and `Mod+V`.
pub(crate) fn press_of(event: &egui::Event, platform: Platform) -> Option<KeyChord> {
    let command = |key| {
        let modifiers = Modifiers {
            command: true,
            ..Modifiers::default()
        };
        KeyChord::new(key, modifiers).ok()
    };
    match event {
        egui::Event::Key {
            key,
            pressed: true,
            repeat: false,
            modifiers,
            ..
        } => chord_from_key(*key, *modifiers, platform),
        egui::Event::Copy => command(Key::C),
        egui::Event::Cut => command(Key::X),
        egui::Event::Paste(_) => command(Key::V),
        _ => None,
    }
}

/// The chord of `key` with no modifier held.
pub(crate) fn plain(key: Key) -> KeyChord {
    KeyChord {
        key,
        modifiers: Modifiers::default(),
    }
}

/// The keymap's name for the toolkit key `key`, or `None` when the keymap has none.
pub(crate) fn key_of(key: egui::Key) -> Option<Key> {
    use egui::Key as K;
    Some(match key {
        K::A => Key::A,
        K::B => Key::B,
        K::C => Key::C,
        K::D => Key::D,
        K::E => Key::E,
        K::F => Key::F,
        K::G => Key::G,
        K::H => Key::H,
        K::I => Key::I,
        K::J => Key::J,
        K::K => Key::K,
        K::L => Key::L,
        K::M => Key::M,
        K::N => Key::N,
        K::O => Key::O,
        K::P => Key::P,
        K::Q => Key::Q,
        K::R => Key::R,
        K::S => Key::S,
        K::T => Key::T,
        K::U => Key::U,
        K::V => Key::V,
        K::W => Key::W,
        K::X => Key::X,
        K::Y => Key::Y,
        K::Z => Key::Z,
        K::Num0 => Key::Num0,
        K::Num1 => Key::Num1,
        K::Num2 => Key::Num2,
        K::Num3 => Key::Num3,
        K::Num4 => Key::Num4,
        K::Num5 => Key::Num5,
        K::Num6 => Key::Num6,
        K::Num7 => Key::Num7,
        K::Num8 => Key::Num8,
        K::Num9 => Key::Num9,
        K::Enter => Key::Enter,
        K::Escape => Key::Escape,
        K::Tab => Key::Tab,
        K::Space => Key::Space,
        K::Backspace => Key::Backspace,
        K::Delete => Key::Delete,
        K::Insert => Key::Insert,
        K::Home => Key::Home,
        K::End => Key::End,
        K::PageUp => Key::PageUp,
        K::PageDown => Key::PageDown,
        K::ArrowUp => Key::ArrowUp,
        K::ArrowDown => Key::ArrowDown,
        K::ArrowLeft => Key::ArrowLeft,
        K::ArrowRight => Key::ArrowRight,
        K::Minus => Key::Minus,
        K::Equals => Key::Equals,
        K::Plus => Key::Plus,
        K::Comma => Key::Comma,
        K::Period => Key::Period,
        K::Slash => Key::Slash,
        K::Backslash => Key::Backslash,
        K::Semicolon => Key::Semicolon,
        K::Quote => Key::Quote,
        K::OpenBracket => Key::OpenBracket,
        K::CloseBracket => Key::CloseBracket,
        K::Backtick => Key::Backtick,
        other => return function_key(other),
    })
}

/// The function key that the toolkit key `key` is, by its name: `F` and a number from 1 to 24.
fn function_key(key: egui::Key) -> Option<Key> {
    let digits = key.name().strip_prefix('F')?;
    let number: u8 = digits.parse().ok()?;
    (1..=24).contains(&number).then_some(Key::Function(number))
}
