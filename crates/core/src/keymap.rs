//! Per-layout character tables built from the system XKB data.

use std::collections::HashMap;

use unicode_script::{Script, UnicodeScript};
use xkbcommon::xkb;

/// A physical key position: XKB keycode plus shift level.
pub type KeyPos = (u32, u32);

/// One keyboard layout ("us", "ru", "by(latin)", ...) as two lookup tables.
#[derive(Debug, Clone)]
pub struct Layout {
    /// Layout name as given in the XKB config, e.g. "ru".
    pub name: String,
    /// XKB variant, empty for the default one.
    pub variant: String,
    /// Dominant script of the layout's letters (Latin, Cyrillic, ...).
    pub script: Script,
    char_to_key: HashMap<char, KeyPos>,
    key_to_char: HashMap<KeyPos, char>,
}

/// Highest shift level we read: 0 = plain, 1 = Shift, 2 = AltGr, 3 = AltGr+Shift.
const MAX_LEVEL: u32 = 4;

/// Keypad keycodes (KP_7 .. KP_Decimal in evdev + 8): skipped so that
/// digits and '.' resolve to the main block, where layouts differ.
const KEYPAD: std::ops::RangeInclusive<u32> = 79..=91;

impl Layout {
    /// Compile a layout from the installed xkeyboard-config data.
    pub fn load(ctx: &xkb::Context, name: &str, variant: &str) -> Option<Self> {
        let keymap = xkb::Keymap::new_from_names(
            ctx,
            "evdev",
            "pc105",
            name,
            variant,
            // lv3:ralt_switch exposes AltGr levels (Polish ą, ę, ...).
            Some("lv3:ralt_switch".to_string()),
            xkb::KEYMAP_COMPILE_NO_FLAGS,
        )?;

        let mut char_to_key = HashMap::new();
        let mut key_to_char = HashMap::new();
        let min = keymap.min_keycode().raw();
        let max = keymap.max_keycode().raw();

        // Level-major order: a char reachable on several levels keeps the
        // lowest one, i.e. the one that is actually typed most often.
        for level in 0..MAX_LEVEL {
            for code in min..=max {
                if KEYPAD.contains(&code) {
                    continue;
                }
                let key = xkb::Keycode::new(code);
                if level >= keymap.num_levels_for_key(key, 0) {
                    continue;
                }
                let syms = keymap.key_get_syms_by_level(key, 0, level);
                let [sym] = syms else { continue };
                let Some(ch) = char::from_u32(xkb::keysym_to_utf32(*sym)) else {
                    continue;
                };
                if ch == '\0' || ch.is_control() {
                    continue;
                }
                key_to_char.insert((code, level), ch);
                char_to_key.entry(ch).or_insert((code, level));
            }
        }

        let script = dominant_script(key_to_char.values().copied());
        Some(Self {
            name: name.to_string(),
            variant: variant.to_string(),
            script,
            char_to_key,
            key_to_char,
        })
    }

    /// Display name: "ru" or "by(latin)".
    pub fn label(&self) -> String {
        if self.variant.is_empty() {
            self.name.clone()
        } else {
            format!("{}({})", self.name, self.variant)
        }
    }

    pub fn key_of(&self, ch: char) -> Option<KeyPos> {
        self.char_to_key.get(&ch).copied()
    }

    pub fn char_at(&self, pos: KeyPos) -> Option<char> {
        self.key_to_char.get(&pos).copied()
    }

    pub fn has(&self, ch: char) -> bool {
        self.char_to_key.contains_key(&ch)
    }
}

/// Most frequent script among alphabetic characters on plain/Shift levels.
fn dominant_script(chars: impl Iterator<Item = char>) -> Script {
    let mut counts: HashMap<Script, usize> = HashMap::new();
    for ch in chars.filter(|c| c.is_alphabetic()) {
        *counts.entry(ch.script()).or_default() += 1;
    }
    counts
        .into_iter()
        .max_by_key(|&(_, n)| n)
        .map_or(Script::Unknown, |(s, _)| s)
}
