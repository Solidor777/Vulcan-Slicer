// SPDX-License-Identifier: GPL-3.0-only
//! Key chords: one key with modifiers, in a text form that is the same on every platform.
//!
//! A chord is written with the modifier `Mod` for the main shortcut key, which is Ctrl on Windows
//! and Linux and Cmd on macOS, so one keymap serves all three. `Ctrl` names the physical Control
//! key, which is a separate key only on macOS.

use std::borrow::Cow;
use std::fmt;

#[cfg(test)]
mod tests;

/// A key of the keyboard, without modifiers.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Key {
    /// The letter A.
    A,
    /// The letter B.
    B,
    /// The letter C.
    C,
    /// The letter D.
    D,
    /// The letter E.
    E,
    /// The letter F.
    F,
    /// The letter G.
    G,
    /// The letter H.
    H,
    /// The letter I.
    I,
    /// The letter J.
    J,
    /// The letter K.
    K,
    /// The letter L.
    L,
    /// The letter M.
    M,
    /// The letter N.
    N,
    /// The letter O.
    O,
    /// The letter P.
    P,
    /// The letter Q.
    Q,
    /// The letter R.
    R,
    /// The letter S.
    S,
    /// The letter T.
    T,
    /// The letter U.
    U,
    /// The letter V.
    V,
    /// The letter W.
    W,
    /// The letter X.
    X,
    /// The letter Y.
    Y,
    /// The letter Z.
    Z,
    /// The digit 0 of the main block.
    Num0,
    /// The digit 1 of the main block.
    Num1,
    /// The digit 2 of the main block.
    Num2,
    /// The digit 3 of the main block.
    Num3,
    /// The digit 4 of the main block.
    Num4,
    /// The digit 5 of the main block.
    Num5,
    /// The digit 6 of the main block.
    Num6,
    /// The digit 7 of the main block.
    Num7,
    /// The digit 8 of the main block.
    Num8,
    /// The digit 9 of the main block.
    Num9,
    /// A function key, by its number from 1 to 24.
    Function(u8),
    /// The Enter key.
    Enter,
    /// The Escape key.
    Escape,
    /// The Tab key.
    Tab,
    /// The space bar.
    Space,
    /// The Backspace key.
    Backspace,
    /// The Delete key.
    Delete,
    /// The Insert key.
    Insert,
    /// The Home key.
    Home,
    /// The End key.
    End,
    /// The Page Up key.
    PageUp,
    /// The Page Down key.
    PageDown,
    /// The up arrow.
    ArrowUp,
    /// The down arrow.
    ArrowDown,
    /// The left arrow.
    ArrowLeft,
    /// The right arrow.
    ArrowRight,
    /// The minus key.
    Minus,
    /// The equals key.
    Equals,
    /// The plus key.
    Plus,
    /// The comma key.
    Comma,
    /// The period key.
    Period,
    /// The slash key.
    Slash,
    /// The backslash key.
    Backslash,
    /// The semicolon key.
    Semicolon,
    /// The quote key.
    Quote,
    /// The opening square bracket key.
    OpenBracket,
    /// The closing square bracket key.
    CloseBracket,
    /// The backtick key.
    Backtick,
}

/// The highest function key number.
const MAX_FUNCTION_KEY: u8 = 24;

/// Every key except the function keys, with its name in chord text.
const NAMED_KEYS: &[(Key, &str)] = &[
    (Key::A, "A"),
    (Key::B, "B"),
    (Key::C, "C"),
    (Key::D, "D"),
    (Key::E, "E"),
    (Key::F, "F"),
    (Key::G, "G"),
    (Key::H, "H"),
    (Key::I, "I"),
    (Key::J, "J"),
    (Key::K, "K"),
    (Key::L, "L"),
    (Key::M, "M"),
    (Key::N, "N"),
    (Key::O, "O"),
    (Key::P, "P"),
    (Key::Q, "Q"),
    (Key::R, "R"),
    (Key::S, "S"),
    (Key::T, "T"),
    (Key::U, "U"),
    (Key::V, "V"),
    (Key::W, "W"),
    (Key::X, "X"),
    (Key::Y, "Y"),
    (Key::Z, "Z"),
    (Key::Num0, "0"),
    (Key::Num1, "1"),
    (Key::Num2, "2"),
    (Key::Num3, "3"),
    (Key::Num4, "4"),
    (Key::Num5, "5"),
    (Key::Num6, "6"),
    (Key::Num7, "7"),
    (Key::Num8, "8"),
    (Key::Num9, "9"),
    (Key::Enter, "Enter"),
    (Key::Escape, "Escape"),
    (Key::Tab, "Tab"),
    (Key::Space, "Space"),
    (Key::Backspace, "Backspace"),
    (Key::Delete, "Delete"),
    (Key::Insert, "Insert"),
    (Key::Home, "Home"),
    (Key::End, "End"),
    (Key::PageUp, "PageUp"),
    (Key::PageDown, "PageDown"),
    (Key::ArrowUp, "Up"),
    (Key::ArrowDown, "Down"),
    (Key::ArrowLeft, "Left"),
    (Key::ArrowRight, "Right"),
    (Key::Minus, "Minus"),
    (Key::Equals, "Equals"),
    (Key::Plus, "Plus"),
    (Key::Comma, "Comma"),
    (Key::Period, "Period"),
    (Key::Slash, "Slash"),
    (Key::Backslash, "Backslash"),
    (Key::Semicolon, "Semicolon"),
    (Key::Quote, "Quote"),
    (Key::OpenBracket, "OpenBracket"),
    (Key::CloseBracket, "CloseBracket"),
    (Key::Backtick, "Backtick"),
];

impl Key {
    /// The key's name in chord text: a table name, or `F` and the number.
    fn name(self) -> Cow<'static, str> {
        if let Key::Function(number) = self {
            return Cow::Owned(format!("F{number}"));
        }
        let mut named = NAMED_KEYS.iter();
        let name = named.find(|(key, _)| *key == self);
        Cow::Borrowed(name.map_or("", |(_, name)| name))
    }

    /// The key named `token`, ignoring ASCII case. A function key is `F` and a number from 1 to
    /// 24 with no leading zero.
    fn from_name(token: &str) -> Option<Key> {
        let mut named = NAMED_KEYS.iter();
        if let Some((key, _)) = named.find(|(_, name)| name.eq_ignore_ascii_case(token)) {
            return Some(*key);
        }
        let digits = token.strip_prefix(['F', 'f'])?;
        if digits.starts_with('0') || !digits.bytes().all(|byte| byte.is_ascii_digit()) {
            return None;
        }
        let number: u8 = digits.parse().ok()?;
        (1..=MAX_FUNCTION_KEY)
            .contains(&number)
            .then_some(Key::Function(number))
    }
}

/// The modifier keys held with a key.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Modifiers {
    /// The main shortcut key: Ctrl on Windows and Linux, Cmd on macOS. Written `Mod`.
    pub command: bool,
    /// The physical Control key. On macOS it is a separate key from `command`. On Windows and
    /// Linux it is the same key, and `KeyChord::normalized` folds it into `command`. Written
    /// `Ctrl`.
    pub control: bool,
    /// The Alt key, which is the Option key on macOS. Written `Alt`.
    pub alt: bool,
    /// The Shift key. Written `Shift`.
    pub shift: bool,
}

/// Reaches the field of one modifier.
type ModifierField = fn(&mut Modifiers) -> &mut bool;

/// The modifier names of chord text, in canonical order, each with the field it sets.
const MODIFIER_NAMES: [(&str, ModifierField); 4] = [
    ("Mod", |modifiers| &mut modifiers.command),
    ("Ctrl", |modifiers| &mut modifiers.control),
    ("Alt", |modifiers| &mut modifiers.alt),
    ("Shift", |modifiers| &mut modifiers.shift),
];

/// The modifier named `token`, ignoring ASCII case: its canonical name and the field it sets.
fn modifier_named(token: &str) -> Option<(&'static str, ModifierField)> {
    let mut names = MODIFIER_NAMES.into_iter();
    names.find(|(name, _)| name.eq_ignore_ascii_case(token))
}

/// Why text is not a key chord.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum KeyParseError {
    /// The text is empty.
    #[error("the key chord is empty")]
    Empty,
    /// The text ends in a modifier or in a `+`, with no key.
    #[error("the key chord names no key")]
    MissingKey,
    /// A token before the key is not one of `Mod`, `Ctrl`, `Alt` and `Shift`.
    #[error("`{0}` is not a modifier")]
    UnknownModifier(String),
    /// A modifier is given twice. Holds its canonical name.
    #[error("the modifier `{0}` is given twice")]
    DuplicateModifier(String),
    /// The last token is not the name of a key.
    #[error("`{0}` is not a key")]
    UnknownKey(String),
}

/// The platform a chord is normalized and labelled for.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Platform {
    /// Windows.
    Windows,
    /// macOS.
    MacOs,
    /// Linux, and every other target.
    Linux,
}

impl Platform {
    /// The platform this build runs on.
    pub fn current() -> Platform {
        if cfg!(target_os = "windows") {
            Platform::Windows
        } else if cfg!(target_os = "macos") {
            Platform::MacOs
        } else {
            Platform::Linux
        }
    }
}

/// One key with the modifiers held with it.
///
/// `Display` writes the canonical text: the modifiers in the order `Mod`, `Ctrl`, `Alt`, `Shift`,
/// each followed by `+`, then the key. It keeps the modifiers as written, so a keymap file reads
/// back the same on every platform.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct KeyChord {
    /// The key.
    pub key: Key,
    /// The modifiers held with the key.
    pub modifiers: Modifiers,
}

impl KeyChord {
    /// A chord of `key` with `modifiers`. A function key outside 1 to 24 is `UnknownKey`.
    pub fn new(key: Key, modifiers: Modifiers) -> Result<KeyChord, KeyParseError> {
        match key {
            Key::Function(number) if !(1..=MAX_FUNCTION_KEY).contains(&number) => {
                Err(KeyParseError::UnknownKey(format!("F{number}")))
            }
            _ => Ok(KeyChord { key, modifiers }),
        }
    }

    /// Parses chord text: modifiers and a key joined by `+`, with the key last.
    ///
    /// Parsing ignores ASCII case and the order of the modifiers. The modifiers are `Mod`,
    /// `Ctrl`, `Alt` and `Shift`, and no other spelling is accepted.
    pub fn parse(text: &str) -> Result<KeyChord, KeyParseError> {
        if text.is_empty() {
            return Err(KeyParseError::Empty);
        }
        let (held, key_token) = match text.rsplit_once('+') {
            Some((held, key_token)) => (Some(held), key_token),
            None => (None, text),
        };
        if key_token.is_empty() || modifier_named(key_token).is_some() {
            return Err(KeyParseError::MissingKey);
        }
        let mut modifiers = Modifiers::default();
        for token in held.into_iter().flat_map(|held| held.split('+')) {
            let (name, field) = modifier_named(token)
                .ok_or_else(|| KeyParseError::UnknownModifier(token.to_owned()))?;
            if std::mem::replace(field(&mut modifiers), true) {
                return Err(KeyParseError::DuplicateModifier(name.to_owned()));
            }
        }
        let key = Key::from_name(key_token)
            .ok_or_else(|| KeyParseError::UnknownKey(key_token.to_owned()))?;
        Ok(KeyChord { key, modifiers })
    }

    /// The chord as the keys of `platform` produce it.
    ///
    /// On Windows and Linux the Control key is the main shortcut key, so `control` is folded into
    /// `command`. On macOS the two are separate keys and the chord is returned unchanged.
    pub fn normalized(self, platform: Platform) -> KeyChord {
        match platform {
            Platform::MacOs => self,
            Platform::Windows | Platform::Linux => KeyChord {
                key: self.key,
                modifiers: Modifiers {
                    command: self.modifiers.command || self.modifiers.control,
                    control: false,
                    ..self.modifiers
                },
            },
        }
    }

    /// The chord as `platform` shows it to the user.
    ///
    /// On Windows and Linux it is the normalized chord written `Ctrl+`, `Alt+`, `Shift+` and the
    /// key. On macOS it is the symbols for Control, Option, Shift and Command, in that order,
    /// and the key, with no separators.
    pub fn label(&self, platform: Platform) -> String {
        let held = self.normalized(platform).modifiers;
        let parts = match platform {
            Platform::MacOs => [
                (held.control, "⌃"),
                (held.alt, "⌥"),
                (held.shift, "⇧"),
                (held.command, "⌘"),
            ],
            Platform::Windows | Platform::Linux => [
                (held.command, "Ctrl+"),
                (held.alt, "Alt+"),
                (held.shift, "Shift+"),
                (false, ""),
            ],
        };
        let mut label: String = parts
            .into_iter()
            .filter_map(|(is_held, text)| is_held.then_some(text))
            .collect();
        label.push_str(&self.key.name());
        label
    }
}

impl fmt::Display for KeyChord {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let mut held = self.modifiers;
        for (name, field) in MODIFIER_NAMES {
            if *field(&mut held) {
                write!(f, "{name}+")?;
            }
        }
        f.write_str(&self.key.name())
    }
}
