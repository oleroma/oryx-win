//! Global hotkeys as written in the config, such as "Alt+Space", and their Windows key codes.

use std::fmt;

/// A key combination with at least one modifier.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Hotkey {
    pub ctrl: bool,
    pub alt: bool,
    pub shift: bool,
    pub win: bool,
    /// Windows virtual-key code.
    pub vk: u16,
}

/// Which Oryx a hotkey shows: each has its own, so both can run side by side.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HotkeyFor {
    Gpui,
    Rune,
}

impl HotkeyFor {
    /// Its key in the settings file.
    pub fn key(self) -> &'static str {
        match self {
            HotkeyFor::Gpui => "hotkey",
            HotkeyFor::Rune => "runeHotkey",
        }
    }

    /// Its hotkey when none is set.
    pub fn default_text(self) -> &'static str {
        match self {
            HotkeyFor::Gpui => Hotkey::DEFAULT,
            HotkeyFor::Rune => "Ctrl+Alt+Space",
        }
    }
}

impl Hotkey {
    pub const DEFAULT: &str = "Alt+Space";

    /// Parses "Ctrl+Shift+K", case-insensitively. Needs one key and at least one modifier.
    pub fn parse(text: &str) -> Option<Hotkey> {
        Hotkey::parse_key(text).filter(Hotkey::has_modifier)
    }

    pub fn has_modifier(&self) -> bool {
        self.ctrl || self.alt || self.shift || self.win
    }

    /// Like `parse`, but a plain key such as "Down" reads too.
    pub fn parse_key(text: &str) -> Option<Hotkey> {
        let mut hotkey = Hotkey { ctrl: false, alt: false, shift: false, win: false, vk: 0 };
        for part in text.split('+').map(str::trim) {
            match part.to_ascii_lowercase().as_str() {
                "ctrl" | "control" => hotkey.ctrl = true,
                "alt" => hotkey.alt = true,
                "shift" => hotkey.shift = true,
                "win" | "windows" | "super" => hotkey.win = true,
                _ if hotkey.vk == 0 => hotkey.vk = key_code(part)?,
                _ => return None,
            }
        }
        (hotkey.vk != 0).then_some(hotkey)
    }
}

impl fmt::Display for Hotkey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        for (on, name) in [(self.ctrl, "Ctrl"), (self.alt, "Alt"), (self.shift, "Shift"), (self.win, "Win")] {
            if on {
                write!(f, "{name}+")?;
            }
        }
        f.write_str(&key_name(self.vk))
    }
}

const NAMED_KEYS: &[(&str, u16)] = &[
    ("Space", 0x20),
    ("Enter", 0x0D),
    ("Tab", 0x09),
    ("Backspace", 0x08),
    ("Escape", 0x1B),
    ("Insert", 0x2D),
    ("Delete", 0x2E),
    ("Home", 0x24),
    ("End", 0x23),
    ("PageUp", 0x21),
    ("PageDown", 0x22),
    ("Left", 0x25),
    ("Up", 0x26),
    ("Right", 0x27),
    ("Down", 0x28),
    ("`", 0xC0),
    ("-", 0xBD),
    ("=", 0xBB),
    ("[", 0xDB),
    ("]", 0xDD),
    ("\\", 0xDC),
    (";", 0xBA),
    ("'", 0xDE),
    (",", 0xBC),
    (".", 0xBE),
    ("/", 0xBF),
    ("CapsLock", 0x14),
    ("PrintScreen", 0x2C),
    ("Pause", 0x13),
    ("ScrollLock", 0x91),
    ("NumLock", 0x90),
    ("Menu", 0x5D),
    ("Num0", 0x60),
    ("Num1", 0x61),
    ("Num2", 0x62),
    ("Num3", 0x63),
    ("Num4", 0x64),
    ("Num5", 0x65),
    ("Num6", 0x66),
    ("Num7", 0x67),
    ("Num8", 0x68),
    ("Num9", 0x69),
    ("NumMultiply", 0x6A),
    ("NumAdd", 0x6B),
    ("NumSubtract", 0x6D),
    ("NumDecimal", 0x6E),
    ("NumDivide", 0x6F),
    ("BrowserBack", 0xA6),
    ("BrowserForward", 0xA7),
    ("VolumeMute", 0xAD),
    ("VolumeDown", 0xAE),
    ("VolumeUp", 0xAF),
    ("MediaNext", 0xB0),
    ("MediaPrevious", 0xB1),
    ("MediaStop", 0xB2),
    ("PlayPause", 0xB3),
    ("Esc", 0x1B),
    ("Del", 0x2E),
    ("Ins", 0x2D),
    ("Return", 0x0D),
];

fn key_code(name: &str) -> Option<u16> {
    if let Some(&(_, vk)) = NAMED_KEYS.iter().find(|(n, _)| n.eq_ignore_ascii_case(name)) {
        return Some(vk);
    }
    let upper = name.to_ascii_uppercase();
    let mut chars = upper.chars();
    match (chars.next(), chars.next()) {
        (Some(c @ ('A'..='Z' | '0'..='9')), None) => Some(c as u16),
        (Some('F'), Some(_)) => match upper[1..].parse::<u16>() {
            Ok(n @ 1..=24) => Some(0x70 + n - 1),
            _ => None,
        },
        _ => None,
    }
}

fn key_name(vk: u16) -> String {
    if let Some(&(name, _)) = NAMED_KEYS.iter().find(|(_, code)| *code == vk) {
        return name.to_string();
    }
    match vk {
        0x30..=0x39 | 0x41..=0x5A => char::from(vk as u8).to_string(),
        0x70..=0x87 => format!("F{}", vk - 0x70 + 1),
        _ => format!("0x{vk:02X}"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_the_default() {
        let hotkey = Hotkey::parse(Hotkey::DEFAULT).unwrap();
        assert!(hotkey.alt && !hotkey.ctrl && !hotkey.shift && !hotkey.win);
        assert_eq!(hotkey.vk, 0x20);
        assert_eq!(hotkey.to_string(), "Alt+Space");
    }

    #[test]
    fn parses_loosely_and_prints_canonically() {
        let hotkey = Hotkey::parse(" shift + ctrl+k ").unwrap();
        assert_eq!(hotkey.to_string(), "Ctrl+Shift+K");
        assert_eq!(Hotkey::parse("Win+F12").unwrap().to_string(), "Win+F12");
        assert_eq!(Hotkey::parse("Ctrl+.").unwrap().vk, 0xBE);
    }

    #[test]
    fn rejects_bad_combinations() {
        for text in ["Space", "Alt", "Alt+", "Alt+Space+K", "Ctrl+F25", "Ctrl+Hyper", ""] {
            assert_eq!(Hotkey::parse(text), None, "{text}");
        }
    }

    #[test]
    fn plain_keys_read_as_keys_only() {
        let down = Hotkey::parse_key("down").unwrap();
        assert!(!down.has_modifier());
        assert_eq!(down.to_string(), "Down");
        assert_eq!(Hotkey::parse_key("Esc").unwrap().to_string(), "Escape");
        assert_eq!(Hotkey::parse_key("Ctrl+NumAdd").unwrap().to_string(), "Ctrl+NumAdd");
        assert_eq!(Hotkey::parse_key(""), None);
    }
}
