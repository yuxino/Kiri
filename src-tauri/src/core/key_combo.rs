//! Pure keystroke → keycap formatting for the recording keystroke overlay.
//!
//! Platform monitors report physical key presses; this module turns one press
//! into the keycap label Kiri shows, in the same style as its shortcut
//! settings, and recognizes Kiri's own recording shortcuts so they can be
//! left out of the overlay. A label exists only for the on-screen overlay:
//! nothing here logs, stores, or transmits a keystroke.

use tauri_plugin_global_shortcut::{Code, Modifiers, Shortcut};

/// Modifier keys held when a key was pressed.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct KeyModifiers {
    pub control: bool,
    pub alt: bool,
    pub shift: bool,
    pub meta: bool,
}

impl KeyModifiers {
    /// True when exactly the given shortcut modifiers were held. The native
    /// hotkey libraries map `META` and `SUPER` to the same Command/Win key.
    fn matches(self, modifiers: Modifiers) -> bool {
        self.control == modifiers.contains(Modifiers::CONTROL)
            && self.alt == modifiers.contains(Modifiers::ALT)
            && self.shift == modifiers.contains(Modifiers::SHIFT)
            && self.meta == modifiers.intersects(Modifiers::SUPER | Modifiers::META)
    }
}

/// Keycap label style. macOS uses glyphs without a separator, matching the
/// shortcut labels Kiri already shows; other platforms use names joined by `+`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum KeyPlatform {
    Mac,
    Windows,
    Linux,
}

impl KeyPlatform {
    pub fn current() -> Self {
        if cfg!(target_os = "macos") {
            Self::Mac
        } else if cfg!(windows) {
            Self::Windows
        } else {
            Self::Linux
        }
    }
}

/// A key that has a keycap label. Modifier keys are deliberately absent: they
/// are shown as part of the next key press, never on their own.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Key {
    Character(char),
    Enter,
    Tab,
    Space,
    Backspace,
    Delete,
    Escape,
    // Only the Windows table reports Caps Lock as a key press.
    #[cfg_attr(not(windows), allow(dead_code))]
    CapsLock,
    Home,
    End,
    PageUp,
    PageDown,
    ArrowUp,
    ArrowDown,
    ArrowLeft,
    ArrowRight,
    Function(u8),
    NumpadDigit(u8),
    NumpadEnter,
    NumpadAdd,
    NumpadSubtract,
    NumpadMultiply,
    NumpadDivide,
    NumpadDecimal,
    NumpadEqual,
}

/// One non-modifier key press, independent of the platform that reported it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct KeyStroke {
    pub modifiers: KeyModifiers,
    key: Key,
    /// The physical key in the shortcut vocabulary, when the platform has one.
    code: Option<Code>,
}

impl KeyStroke {
    /// One macOS `keyDown` event. `characters` is the layout-mapped text of
    /// the key (`charactersIgnoringModifiers`), so a non-US layout shows the
    /// letter the user actually typed.
    ///
    /// Returns `None` for modifier keys and for keys without a keycap label.
    #[cfg_attr(not(target_os = "macos"), allow(dead_code))]
    pub fn from_macos(
        key_code: u16,
        characters: Option<&str>,
        modifiers: KeyModifiers,
    ) -> Option<Self> {
        let ansi = macos_ansi_character(key_code);
        let key = macos_named_key(key_code)
            .or_else(|| macos_character(characters, ansi, modifiers.shift).map(Key::Character))?;
        let code = ansi.and_then(character_code).or_else(|| named_code(key));
        Some(Self {
            modifiers,
            key,
            code,
        })
    }

    /// One Windows `WM_KEYDOWN` / `WM_SYSKEYDOWN` event, by virtual-key code.
    /// Virtual keys are layout-independent for letters and digits.
    ///
    /// Returns `None` for modifier keys and for keys without a keycap label.
    #[cfg_attr(not(windows), allow(dead_code))]
    pub fn from_windows(virtual_key: u32, modifiers: KeyModifiers) -> Option<Self> {
        let (key, code) = windows_key(virtual_key)?;
        Some(Self {
            modifiers,
            key,
            code: Some(code),
        })
    }

    /// True when this press is exactly the given Kiri shortcut. Shortcuts are
    /// matched by physical key, the way the operating system matches them.
    pub fn matches_shortcut(&self, shortcut: Shortcut) -> bool {
        self.code == Some(shortcut.key) && self.modifiers.matches(shortcut.mods)
    }
}

/// Formats one key press as the keycap label shown in the overlay. Modifiers
/// come first in Shift, Ctrl, Alt, Win/⌘ order, matching Kiri's shortcut
/// labels (`⇧⌘A` on macOS, `Shift+Ctrl+A` elsewhere).
pub fn format_key_combo(stroke: &KeyStroke, platform: KeyPlatform) -> String {
    let mac = platform == KeyPlatform::Mac;
    let mut label = String::new();
    for (held, glyph, name) in [
        (stroke.modifiers.shift, "⇧", "Shift"),
        (stroke.modifiers.control, "⌃", "Ctrl"),
        (stroke.modifiers.alt, "⌥", "Alt"),
        (stroke.modifiers.meta, "⌘", "Win"),
    ] {
        if !held {
            continue;
        }
        if !mac && !label.is_empty() {
            label.push('+');
        }
        label.push_str(if mac { glyph } else { name });
    }
    if !mac && !label.is_empty() {
        label.push('+');
    }
    label.push_str(&key_label(stroke.key, mac));
    label
}

fn key_label(key: Key, mac: bool) -> String {
    use Key::*;
    let fixed = match key {
        Character(character) => return character.to_uppercase().collect(),
        Enter => return if mac { "↩" } else { "Enter" }.into(),
        Tab => return if mac { "⇥" } else { "Tab" }.into(),
        Space => "Space",
        Backspace => return if mac { "⌫" } else { "Backspace" }.into(),
        Delete => return if mac { "⌦" } else { "Delete" }.into(),
        Escape => "Esc",
        CapsLock => "Caps Lock",
        Home => "Home",
        End => "End",
        PageUp => "Page Up",
        PageDown => "Page Down",
        ArrowUp => "↑",
        ArrowDown => "↓",
        ArrowLeft => "←",
        ArrowRight => "→",
        Function(number) => return format!("F{number}"),
        NumpadDigit(digit) => return format!("Num {digit}"),
        NumpadEnter => "Num Enter",
        NumpadAdd => "Num +",
        NumpadSubtract => "Num -",
        NumpadMultiply => "Num *",
        NumpadDivide => "Num /",
        NumpadDecimal => "Num .",
        NumpadEqual => "Num =",
    };
    fixed.into()
}

/// The unmodified character of one macOS key press.
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
fn macos_character(characters: Option<&str>, ansi: Option<char>, shift: bool) -> Option<char> {
    let layout = characters.and_then(single_character);
    match (layout, ansi) {
        // Shift turns a digit or punctuation key into a symbol. Shortcuts are
        // named after the key itself, so keep the unshifted US keycap (⇧⌘4,
        // not ⇧⌘$). A letter keeps its own layout character.
        (Some(character), Some(ansi))
            if shift && !character.is_alphabetic() && !ansi.is_alphabetic() =>
        {
            Some(ansi)
        }
        (Some(character), _) => Some(character),
        (None, ansi) => ansi,
    }
}

fn single_character(text: &str) -> Option<char> {
    let mut characters = text.chars();
    let character = characters.next()?;
    (characters.next().is_none() && !character.is_control()).then_some(character)
}

/// macOS hardware key codes (`kVK_*`) whose key has a fixed keycap label.
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
fn macos_named_key(key_code: u16) -> Option<Key> {
    use Key::*;
    Some(match key_code {
        0x24 => Enter,
        0x30 => Tab,
        0x31 => Space,
        0x33 => Backspace,
        0x35 => Escape,
        0x75 => Delete,
        0x73 => Home,
        0x77 => End,
        0x74 => PageUp,
        0x79 => PageDown,
        0x7B => ArrowLeft,
        0x7C => ArrowRight,
        0x7D => ArrowDown,
        0x7E => ArrowUp,
        0x7A => Function(1),
        0x78 => Function(2),
        0x63 => Function(3),
        0x76 => Function(4),
        0x60 => Function(5),
        0x61 => Function(6),
        0x62 => Function(7),
        0x64 => Function(8),
        0x65 => Function(9),
        0x6D => Function(10),
        0x67 => Function(11),
        0x6F => Function(12),
        0x69 => Function(13),
        0x6B => Function(14),
        0x71 => Function(15),
        0x6A => Function(16),
        0x40 => Function(17),
        0x4F => Function(18),
        0x50 => Function(19),
        0x5A => Function(20),
        0x41 => NumpadDecimal,
        0x43 => NumpadMultiply,
        0x45 => NumpadAdd,
        0x4B => NumpadDivide,
        0x4C => NumpadEnter,
        0x4E => NumpadSubtract,
        0x51 => NumpadEqual,
        0x52..=0x59 => NumpadDigit((key_code - 0x52) as u8),
        0x5B => NumpadDigit(8),
        0x5C => NumpadDigit(9),
        _ => return None,
    })
}

/// The US-layout character at a macOS hardware key position. Used when the
/// event carries no usable text, and as the key name of a shifted symbol.
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
fn macos_ansi_character(key_code: u16) -> Option<char> {
    Some(match key_code {
        0x00 => 'A',
        0x01 => 'S',
        0x02 => 'D',
        0x03 => 'F',
        0x04 => 'H',
        0x05 => 'G',
        0x06 => 'Z',
        0x07 => 'X',
        0x08 => 'C',
        0x09 => 'V',
        0x0B => 'B',
        0x0C => 'Q',
        0x0D => 'W',
        0x0E => 'E',
        0x0F => 'R',
        0x10 => 'Y',
        0x11 => 'T',
        0x1F => 'O',
        0x20 => 'U',
        0x22 => 'I',
        0x23 => 'P',
        0x25 => 'L',
        0x26 => 'J',
        0x28 => 'K',
        0x2D => 'N',
        0x2E => 'M',
        0x1D => '0',
        0x12 => '1',
        0x13 => '2',
        0x14 => '3',
        0x15 => '4',
        0x17 => '5',
        0x16 => '6',
        0x1A => '7',
        0x1C => '8',
        0x19 => '9',
        0x18 => '=',
        0x1B => '-',
        0x1E => ']',
        0x21 => '[',
        0x27 => '\'',
        0x29 => ';',
        0x2A => '\\',
        0x2B => ',',
        0x2C => '/',
        0x2F => '.',
        0x32 => '`',
        _ => return None,
    })
}

/// The physical key of a US-layout character key, in the shortcut vocabulary.
fn character_code(character: char) -> Option<Code> {
    use Code::*;
    Some(match character {
        'A' => KeyA,
        'B' => KeyB,
        'C' => KeyC,
        'D' => KeyD,
        'E' => KeyE,
        'F' => KeyF,
        'G' => KeyG,
        'H' => KeyH,
        'I' => KeyI,
        'J' => KeyJ,
        'K' => KeyK,
        'L' => KeyL,
        'M' => KeyM,
        'N' => KeyN,
        'O' => KeyO,
        'P' => KeyP,
        'Q' => KeyQ,
        'R' => KeyR,
        'S' => KeyS,
        'T' => KeyT,
        'U' => KeyU,
        'V' => KeyV,
        'W' => KeyW,
        'X' => KeyX,
        'Y' => KeyY,
        'Z' => KeyZ,
        '0' => Digit0,
        '1' => Digit1,
        '2' => Digit2,
        '3' => Digit3,
        '4' => Digit4,
        '5' => Digit5,
        '6' => Digit6,
        '7' => Digit7,
        '8' => Digit8,
        '9' => Digit9,
        '`' => Backquote,
        '\\' => Backslash,
        '[' => BracketLeft,
        ']' => BracketRight,
        ',' => Comma,
        '=' => Equal,
        '-' => Minus,
        '.' => Period,
        '\'' => Quote,
        ';' => Semicolon,
        '/' => Slash,
        _ => return None,
    })
}

/// The physical key of a named key, in the shortcut vocabulary.
fn named_code(key: Key) -> Option<Code> {
    use Code as C;
    use Key as K;
    Some(match key {
        K::Character(_) => return None,
        K::Enter => C::Enter,
        K::Tab => C::Tab,
        K::Space => C::Space,
        K::Backspace => C::Backspace,
        K::Delete => C::Delete,
        K::Escape => C::Escape,
        K::CapsLock => C::CapsLock,
        K::Home => C::Home,
        K::End => C::End,
        K::PageUp => C::PageUp,
        K::PageDown => C::PageDown,
        K::ArrowUp => C::ArrowUp,
        K::ArrowDown => C::ArrowDown,
        K::ArrowLeft => C::ArrowLeft,
        K::ArrowRight => C::ArrowRight,
        K::Function(1) => C::F1,
        K::Function(2) => C::F2,
        K::Function(3) => C::F3,
        K::Function(4) => C::F4,
        K::Function(5) => C::F5,
        K::Function(6) => C::F6,
        K::Function(7) => C::F7,
        K::Function(8) => C::F8,
        K::Function(9) => C::F9,
        K::Function(10) => C::F10,
        K::Function(11) => C::F11,
        K::Function(12) => C::F12,
        K::Function(13) => C::F13,
        K::Function(14) => C::F14,
        K::Function(15) => C::F15,
        K::Function(16) => C::F16,
        K::Function(17) => C::F17,
        K::Function(18) => C::F18,
        K::Function(19) => C::F19,
        K::Function(20) => C::F20,
        K::Function(21) => C::F21,
        K::Function(22) => C::F22,
        K::Function(23) => C::F23,
        K::Function(24) => C::F24,
        K::Function(_) => return None,
        K::NumpadDigit(0) => C::Numpad0,
        K::NumpadDigit(1) => C::Numpad1,
        K::NumpadDigit(2) => C::Numpad2,
        K::NumpadDigit(3) => C::Numpad3,
        K::NumpadDigit(4) => C::Numpad4,
        K::NumpadDigit(5) => C::Numpad5,
        K::NumpadDigit(6) => C::Numpad6,
        K::NumpadDigit(7) => C::Numpad7,
        K::NumpadDigit(8) => C::Numpad8,
        K::NumpadDigit(9) => C::Numpad9,
        K::NumpadDigit(_) => return None,
        K::NumpadEnter => C::NumpadEnter,
        K::NumpadAdd => C::NumpadAdd,
        K::NumpadSubtract => C::NumpadSubtract,
        K::NumpadMultiply => C::NumpadMultiply,
        K::NumpadDivide => C::NumpadDivide,
        K::NumpadDecimal => C::NumpadDecimal,
        K::NumpadEqual => C::NumpadEqual,
    })
}

/// Windows virtual-key codes (`VK_*`) with a keycap label and their physical
/// key in the shortcut vocabulary. OEM punctuation uses US-layout keycaps,
/// the way Windows names shortcut keys.
#[cfg_attr(not(windows), allow(dead_code))]
fn windows_key(virtual_key: u32) -> Option<(Key, Code)> {
    use Code as C;
    use Key as K;
    let character = |character: char| Some((K::Character(character), character_code(character)?));
    Some(match virtual_key {
        0x08 => (K::Backspace, C::Backspace),
        0x09 => (K::Tab, C::Tab),
        0x0D => (K::Enter, C::Enter),
        0x14 => (K::CapsLock, C::CapsLock),
        0x1B => (K::Escape, C::Escape),
        0x20 => (K::Space, C::Space),
        0x21 => (K::PageUp, C::PageUp),
        0x22 => (K::PageDown, C::PageDown),
        0x23 => (K::End, C::End),
        0x24 => (K::Home, C::Home),
        0x25 => (K::ArrowLeft, C::ArrowLeft),
        0x26 => (K::ArrowUp, C::ArrowUp),
        0x27 => (K::ArrowRight, C::ArrowRight),
        0x28 => (K::ArrowDown, C::ArrowDown),
        0x2E => (K::Delete, C::Delete),
        0x30..=0x39 | 0x41..=0x5A => character(char::from(virtual_key as u8))?,
        0x60..=0x69 => {
            let key = K::NumpadDigit((virtual_key - 0x60) as u8);
            (key, named_code(key)?)
        }
        0x6A => (K::NumpadMultiply, C::NumpadMultiply),
        0x6B => (K::NumpadAdd, C::NumpadAdd),
        0x6D => (K::NumpadSubtract, C::NumpadSubtract),
        0x6E => (K::NumpadDecimal, C::NumpadDecimal),
        0x6F => (K::NumpadDivide, C::NumpadDivide),
        0x70..=0x87 => {
            let key = K::Function((virtual_key - 0x6F) as u8);
            (key, named_code(key)?)
        }
        0xBA => character(';')?,
        0xBB => character('=')?,
        0xBC => character(',')?,
        0xBD => character('-')?,
        0xBE => character('.')?,
        0xBF => character('/')?,
        0xC0 => character('`')?,
        0xDB => character('[')?,
        0xDC => character('\\')?,
        0xDD => character(']')?,
        0xDE => character('\'')?,
        // Modifier keys and keys without a keycap label (media, lock, Print
        // Screen, Insert, and the remaining system keys).
        _ => return None,
    })
}

/// Windows sends another key-down for each auto-repeat. Each recording's
/// hook thread owns this state, which is discarded when the thread exits.
#[cfg(any(windows, test))]
pub struct HeldKeys([bool; 256]);

#[cfg(any(windows, test))]
impl HeldKeys {
    pub const fn new() -> Self {
        Self([false; 256])
    }

    pub fn first_press(&mut self, vk: u32, down: bool) -> bool {
        let Some(held) = self.0.get_mut(vk as usize) else {
            return false;
        };
        let was_down = std::mem::replace(held, down);
        down && !was_down
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn windows_auto_repeat_waits_for_the_matching_release() {
        let mut keys = HeldKeys::new();
        assert!(keys.first_press(0x41, true));
        assert!(!keys.first_press(0x41, true));
        assert!(keys.first_press(0x42, true));
        assert!(!keys.first_press(0x42, false));
        assert!(!keys.first_press(0x41, true));
        assert!(!keys.first_press(0x41, false));
        assert!(keys.first_press(0x41, true));
        assert!(!keys.first_press(u32::MAX, true));
    }

    const NONE: KeyModifiers = KeyModifiers {
        control: false,
        alt: false,
        shift: false,
        meta: false,
    };
    const CTRL: KeyModifiers = KeyModifiers {
        control: true,
        ..NONE
    };
    const SHIFT: KeyModifiers = KeyModifiers {
        shift: true,
        ..NONE
    };
    const ALT: KeyModifiers = KeyModifiers { alt: true, ..NONE };
    const META: KeyModifiers = KeyModifiers { meta: true, ..NONE };

    fn mac(key_code: u16, characters: Option<&str>, modifiers: KeyModifiers) -> String {
        let stroke = KeyStroke::from_macos(key_code, characters, modifiers)
            .expect("the key should have a keycap label");
        format_key_combo(&stroke, KeyPlatform::Mac)
    }

    fn windows(virtual_key: u32, modifiers: KeyModifiers) -> String {
        let stroke = KeyStroke::from_windows(virtual_key, modifiers)
            .expect("the key should have a keycap label");
        format_key_combo(&stroke, KeyPlatform::Windows)
    }

    #[test]
    fn combos_use_the_shortcut_label_style_of_each_platform() {
        assert_eq!(mac(0x00, Some("a"), NONE), "A");
        assert_eq!(mac(0x00, Some("a"), SHIFT), "⇧A");
        assert_eq!(mac(0x00, Some("A"), META), "⌘A");
        assert_eq!(mac(0x00, Some("a"), CTRL), "⌃A");
        assert_eq!(mac(0x00, Some("a"), ALT), "⌥A");
        assert_eq!(windows(0x41, NONE), "A");
        assert_eq!(windows(0x41, SHIFT), "Shift+A");
        assert_eq!(windows(0x41, CTRL), "Ctrl+A");
        assert_eq!(windows(0x41, ALT), "Alt+A");
        assert_eq!(windows(0x41, META), "Win+A");
        let linux = KeyStroke::from_windows(0x41, CTRL).unwrap();
        assert_eq!(format_key_combo(&linux, KeyPlatform::Linux), "Ctrl+A");
    }

    #[test]
    fn modifiers_are_ordered_shift_control_alt_meta() {
        let all = KeyModifiers {
            control: true,
            alt: true,
            shift: true,
            meta: true,
        };
        assert_eq!(mac(0x00, Some("a"), all), "⇧⌃⌥⌘A");
        assert_eq!(windows(0x41, all), "Shift+Ctrl+Alt+Win+A");
    }

    #[test]
    fn named_keys_keep_readable_keycaps_on_both_platform_styles() {
        // macOS hardware key codes and Windows virtual keys number these
        // keys differently, so each platform is checked against its own code.
        for (key_code, mac_label, virtual_key, windows_label) in [
            (0x24, "↩", 0x0D, "Enter"),
            (0x30, "⇥", 0x09, "Tab"),
            (0x31, "Space", 0x20, "Space"),
            (0x33, "⌫", 0x08, "Backspace"),
            (0x75, "⌦", 0x2E, "Delete"),
            (0x35, "Esc", 0x1B, "Esc"),
            (0x73, "Home", 0x24, "Home"),
            (0x77, "End", 0x23, "End"),
            (0x74, "Page Up", 0x21, "Page Up"),
            (0x79, "Page Down", 0x22, "Page Down"),
            (0x7B, "←", 0x25, "←"),
            (0x7C, "→", 0x27, "→"),
            (0x7D, "↓", 0x28, "↓"),
            (0x7E, "↑", 0x26, "↑"),
        ] {
            assert_eq!(mac(key_code, None, NONE), mac_label, "{key_code:#04x}");
            assert_eq!(
                windows(virtual_key, NONE),
                windows_label,
                "{virtual_key:#04x}"
            );
        }
        assert_eq!(mac(0x7A, None, NONE), "F1");
        assert_eq!(mac(0x6F, None, NONE), "F12");
        assert_eq!(mac(0x5A, None, NONE), "F20");
        assert_eq!(windows(0x70, NONE), "F1");
        assert_eq!(windows(0x7B, NONE), "F12");
        assert_eq!(windows(0x87, NONE), "F24");
        assert_eq!(windows(0x14, NONE), "Caps Lock");
    }

    #[test]
    fn keypad_keys_are_kept_distinct_from_the_number_row() {
        assert_eq!(mac(0x53, Some("1"), NONE), "Num 1");
        assert_eq!(mac(0x5C, Some("9"), NONE), "Num 9");
        assert_eq!(mac(0x4C, Some("\r"), NONE), "Num Enter");
        assert_eq!(mac(0x45, Some("+"), NONE), "Num +");
        assert_eq!(windows(0x61, NONE), "Num 1");
        assert_eq!(windows(0x69, NONE), "Num 9");
        assert_eq!(windows(0x6B, NONE), "Num +");
        assert_eq!(windows(0x6E, NONE), "Num .");
    }

    #[test]
    fn macos_uses_the_layout_character_and_falls_back_to_the_key_position() {
        // AZERTY: the key at the US Q position types A.
        assert_eq!(mac(0x0C, Some("a"), NONE), "A");
        assert_eq!(mac(0x0C, Some("a"), META), "⌘A");
        // A non-Latin layout keeps its own character.
        assert_eq!(mac(0x00, Some("ф"), NONE), "Ф");
        // No usable text (dead keys, input methods): the US keycap is shown.
        assert_eq!(mac(0x00, None, NONE), "A");
        assert_eq!(mac(0x00, Some(""), NONE), "A");
        assert_eq!(mac(0x00, Some("\u{1b}"), NONE), "A");
        // Keys outside the US layout keep their layout character.
        assert_eq!(mac(0x0A, Some("§"), NONE), "§");
    }

    #[test]
    fn macos_names_shifted_symbol_keys_after_the_key_itself() {
        let shift_meta = KeyModifiers {
            shift: true,
            meta: true,
            ..NONE
        };
        assert_eq!(mac(0x15, Some("$"), shift_meta), "⇧⌘4");
        assert_eq!(mac(0x1B, Some("_"), SHIFT), "⇧-");
        assert_eq!(mac(0x1D, Some(")"), SHIFT), "⇧0");
        // A shifted letter keeps its layout character.
        assert_eq!(mac(0x0C, Some("A"), SHIFT), "⇧A");
        // Without Shift the layout character is shown as typed.
        assert_eq!(mac(0x1B, Some("/"), NONE), "/");
    }

    #[test]
    fn modifier_keys_and_unlabelled_keys_are_not_shown() {
        // Command, Shift, Caps Lock, Option, Control and their right-hand
        // twins, plus Fn.
        for key_code in [0x36, 0x37, 0x38, 0x39, 0x3A, 0x3B, 0x3C, 0x3D, 0x3E, 0x3F] {
            assert_eq!(
                KeyStroke::from_macos(key_code, None, NONE),
                None,
                "{key_code:#04x}"
            );
        }
        for virtual_key in [
            0x10, 0x11, 0x12, 0x5B, 0x5C, 0xA0, 0xA1, 0xA2, 0xA3, 0xA4, 0xA5,
        ] {
            assert_eq!(
                KeyStroke::from_windows(virtual_key, NONE),
                None,
                "{virtual_key:#04x}"
            );
        }
        // Media, lock, Print Screen and Insert keys have no keycap label.
        for virtual_key in [0x2C, 0x2D, 0x13, 0x90, 0x91, 0x5D] {
            assert_eq!(
                KeyStroke::from_windows(virtual_key, NONE),
                None,
                "{virtual_key:#04x}"
            );
        }
        for key_code in [0x48, 0x49, 0x4A, 0x47, 0x6E, 0x72] {
            assert_eq!(
                KeyStroke::from_macos(key_code, None, NONE),
                None,
                "{key_code:#04x}"
            );
        }
    }

    #[test]
    fn windows_letters_digits_and_punctuation_use_us_keycaps() {
        for (virtual_key, label) in [
            (0x30, "0"),
            (0x39, "9"),
            (0x41, "A"),
            (0x5A, "Z"),
            (0xBA, ";"),
            (0xBB, "="),
            (0xBC, ","),
            (0xBD, "-"),
            (0xBE, "."),
            (0xBF, "/"),
            (0xC0, "`"),
            (0xDB, "["),
            (0xDC, "\\"),
            (0xDD, "]"),
            (0xDE, "'"),
        ] {
            assert_eq!(windows(virtual_key, NONE), label, "{virtual_key:#04x}");
        }
    }

    #[test]
    fn kiri_recording_shortcuts_are_matched_by_physical_key_and_exact_modifiers() {
        let shortcut = Shortcut::new(Some(Modifiers::SHIFT | Modifiers::SUPER), Code::KeyA);
        let shift_meta = KeyModifiers {
            shift: true,
            meta: true,
            ..NONE
        };
        // US layout: the key at the A position.
        assert!(KeyStroke::from_macos(0x00, Some("a"), shift_meta)
            .unwrap()
            .matches_shortcut(shortcut));
        // AZERTY: the physical key at the US A position types Q there, and it
        // is still the key the operating system matches for the shortcut.
        let azerty = KeyStroke::from_macos(0x00, Some("q"), shift_meta).unwrap();
        assert!(azerty.matches_shortcut(shortcut));
        assert_eq!(format_key_combo(&azerty, KeyPlatform::Mac), "⇧⌘Q");
        // The key that types A on AZERTY is a different physical key.
        assert!(!KeyStroke::from_macos(0x0C, Some("a"), shift_meta)
            .unwrap()
            .matches_shortcut(shortcut));
        assert!(KeyStroke::from_windows(0x41, shift_meta)
            .unwrap()
            .matches_shortcut(shortcut));
        // An extra or missing modifier is a different press.
        let all = KeyModifiers {
            control: true,
            alt: true,
            shift: true,
            meta: true,
            ..NONE
        };
        assert!(!KeyStroke::from_macos(0x00, Some("a"), all)
            .unwrap()
            .matches_shortcut(shortcut));
        assert!(!KeyStroke::from_windows(0x41, META)
            .unwrap()
            .matches_shortcut(shortcut));
        // A different key is a different press.
        assert!(!KeyStroke::from_macos(0x01, Some("s"), shift_meta)
            .unwrap()
            .matches_shortcut(shortcut));
        // A key without a shortcut equivalent never matches.
        assert!(!KeyStroke::from_macos(0x0A, Some("§"), shift_meta)
            .unwrap()
            .matches_shortcut(shortcut));
        // Named keys use the same vocabulary as the shortcut settings.
        let enter = Shortcut::new(Some(Modifiers::CONTROL), Code::Enter);
        assert!(KeyStroke::from_windows(0x0D, CTRL)
            .unwrap()
            .matches_shortcut(enter));
        assert!(KeyStroke::from_macos(0x24, None, CTRL)
            .unwrap()
            .matches_shortcut(enter));
    }
}
