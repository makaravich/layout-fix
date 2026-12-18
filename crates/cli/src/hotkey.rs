//! Hotkey strings from the config: "Ctrl+Shift+Pause".

use anyhow::{Result, bail};
use evdev::KeyCode;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Mods {
    pub ctrl: bool,
    pub shift: bool,
    pub alt: bool,
    pub meta: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Hotkey {
    pub key: KeyCode,
    pub mods: Mods,
}

impl Hotkey {
    /// Parse "Ctrl+Pause"; an empty string means "disabled" (None).
    pub fn parse(s: &str) -> Result<Option<Self>> {
        let s = s.trim();
        if s.is_empty() {
            return Ok(None);
        }
        let mut mods = Mods::default();
        let parts: Vec<&str> = s.split('+').map(str::trim).collect();
        let (key, mod_names) = parts.split_last().expect("split gives at least one part");
        for m in mod_names {
            match m.to_ascii_lowercase().as_str() {
                "ctrl" | "control" => mods.ctrl = true,
                "shift" => mods.shift = true,
                "alt" => mods.alt = true,
                "meta" | "super" | "win" => mods.meta = true,
                other => bail!("unknown modifier {other:?} in hotkey {s:?}"),
            }
        }
        let name = format!("KEY_{}", key.to_ascii_uppercase());
        let Ok(key) = name.parse::<KeyCode>() else {
            bail!("unknown key {key:?} in hotkey {s:?}");
        };
        Ok(Some(Self { key, mods }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_hotkeys() {
        let h = Hotkey::parse("Ctrl+Pause").unwrap().unwrap();
        assert_eq!(h.key, KeyCode::KEY_PAUSE);
        assert!(h.mods.ctrl && !h.mods.shift);
        let h = Hotkey::parse(" shift + scrolllock ").unwrap().unwrap();
        assert_eq!(h.key, KeyCode::KEY_SCROLLLOCK);
        assert!(h.mods.shift);
        assert_eq!(Hotkey::parse("").unwrap(), None);
        assert!(Hotkey::parse("Hyper+Pause").is_err());
        assert!(Hotkey::parse("Ctrl+Paws").is_err());
    }
}
