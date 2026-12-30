//! User settings: ~/.config/layout-fix/config.toml.
//! Every field has a default, so a missing file or key is not an error.

use std::path::PathBuf;

use serde::{Deserialize, Serialize};

use crate::{LayoutSet, Script};

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Config {
    pub ui: UiConfig,
    pub hotkeys: HotkeysConfig,
    pub selection: SelectionConfig,
    pub convert: ConvertConfig,
    pub cycle: CycleConfig,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct UiConfig {
    /// Show the tray icon (read when the daemon starts).
    pub tray: bool,
}

impl Default for UiConfig {
    fn default() -> Self {
        Self { tray: true }
    }
}

/// Hotkeys handled by `layout-fix daemon`, e.g. "Ctrl+Pause".
/// Modifiers: Ctrl, Shift, Alt, Meta. Key: evdev name without KEY_
/// (Pause, ScrollLock, F12, Insert...). Empty string disables the action.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct HotkeysConfig {
    /// Retype the last typed word in the other layout.
    pub word: String,
    /// Retype everything typed since the last Enter / click.
    pub phrase: String,
    /// Convert the selected text.
    pub selection: String,
}

impl Default for HotkeysConfig {
    fn default() -> Self {
        Self {
            word: "Pause".into(),
            phrase: "Shift+Pause".into(),
            selection: "Ctrl+Pause".into(),
        }
    }
}

/// Converting the selection presses Ctrl+C / Ctrl+V in the focused app.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct SelectionConfig {
    /// Window classes where the selection hotkey does nothing: in terminals
    /// Ctrl+C would interrupt the running program. Matched case-insensitively,
    /// also as the last dot-separated part ("org.kde.konsole" ~ "konsole").
    pub skip_apps: Vec<String>,
}

impl Default for SelectionConfig {
    fn default() -> Self {
        Self {
            skip_apps: DEFAULT_SKIP_APPS.iter().map(|s| s.to_string()).collect(),
        }
    }
}

const DEFAULT_SKIP_APPS: &[&str] = &[
    "konsole",
    "yakuake",
    "ptyxis",
    "gnome-terminal-server",
    "kgx",
    "kitty",
    "alacritty",
    "foot",
    "wezterm",
    "ghostty",
    "xterm",
    "tilix",
    "terminator",
    "xfce4-terminal",
    "qterminal",
    "lxterminal",
    "org.gnome.Console",
    "gnome-terminal",
    "mate-terminal",
    "terminology",
    "urxvt",
];

impl SelectionConfig {
    /// Whether the window class `class` is in `skip_apps`.
    pub fn skips(&self, class: &str) -> bool {
        let class = class.to_ascii_lowercase();
        let short = class.rsplit('.').next().unwrap_or(&class);
        self.skip_apps.iter().any(|a| {
            let a = a.to_ascii_lowercase();
            a == class || a == short
        })
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct ConvertConfig {
    /// Preferred target layouts, e.g. ["by"]: Latin text then becomes
    /// Belarusian instead of the first Cyrillic layout in the system list.
    pub prefer: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct CycleConfig {
    /// Repeated hotkey press moves the text on to the next layout.
    pub enabled: bool,
    /// How long after a conversion a press still continues the cycle.
    pub window_seconds: u64,
    /// Layouts in the cycle, in system order. Empty means all.
    pub layouts: Vec<String>,
    /// Skip layouts that would give the same text (us -> pl for plain letters).
    pub skip_identical: bool,
}

impl Default for CycleConfig {
    fn default() -> Self {
        Self {
            enabled: true,
            window_seconds: 15,
            layouts: Vec::new(),
            skip_identical: true,
        }
    }
}

/// Commented template written by `layout-fix config init`.
pub const TEMPLATE: &str = r#"# layout-fix settings. Remove a line to get its default back.
# `layout-fix settings` opens a window for the same options.

[ui]
# Tray icon with an on/off switch and a menu (applies on daemon restart).
tray = true

[hotkeys]
# Used by `layout-fix daemon`. Modifiers: Ctrl, Shift, Alt, Meta.
# Key names as in evdev without KEY_: Pause, ScrollLock, F12, Insert...
# An empty string turns the action off.
# Retype the last word in the other layout.
word = "Pause"
# Retype everything typed since the last Enter, click or shortcut.
phrase = "Shift+Pause"
# Convert the selected text.
selection = "Ctrl+Pause"

[selection]
# Apps (window classes) where the selection hotkey does nothing: it works
# through Ctrl+C, which would interrupt the program running in a terminal.
skip_apps = [
    "konsole", "yakuake", "ptyxis", "gnome-terminal-server", "kgx", "kitty",
    "alacritty", "foot", "wezterm", "ghostty", "xterm", "tilix", "terminator",
    "xfce4-terminal", "qterminal", "lxterminal", "org.gnome.Console",
    "gnome-terminal", "mate-terminal", "terminology", "urxvt",
]

[convert]
# Preferred target layouts. With us,ru,pl,by configured, Latin text is
# converted to "ru" (first Cyrillic layout); prefer = ["by"] picks Belarusian.
prefer = []

[cycle]
# Pressing the hotkey again right after a conversion moves the same text on
# to the next layout: us -> ru -> pl -> by -> us ...
enabled = true
# Seconds after a conversion during which a press continues the cycle.
window_seconds = 15
# Layouts that take part in the cycle, e.g. ["us", "ru"]. Empty = all.
layouts = []
# Skip layouts that give the same text (us -> pl for plain Latin letters).
skip_identical = true
"#;

#[derive(Debug)]
pub enum ConfigError {
    Io(std::io::Error),
    Parse(toml::de::Error),
}

impl std::fmt::Display for ConfigError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Io(e) => write!(f, "cannot read config: {e}"),
            Self::Parse(e) => write!(f, "invalid config: {e}"),
        }
    }
}

impl std::error::Error for ConfigError {}

impl Config {
    /// $XDG_CONFIG_HOME/layout-fix/config.toml
    pub fn path() -> Option<PathBuf> {
        std::env::var_os("XDG_CONFIG_HOME")
            .map(PathBuf::from)
            .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".config")))
            .map(|d| d.join("layout-fix").join("config.toml"))
    }

    /// Load the config; a missing file gives the defaults.
    pub fn load() -> Result<Self, ConfigError> {
        let Some(path) = Self::path() else {
            return Ok(Self::default());
        };
        match std::fs::read_to_string(&path) {
            Ok(text) => Self::parse(&text),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Self::default()),
            Err(e) => Err(ConfigError::Io(e)),
        }
    }

    pub fn parse(text: &str) -> Result<Self, ConfigError> {
        toml::from_str(text).map_err(ConfigError::Parse)
    }

    pub fn to_toml(&self) -> String {
        toml::to_string(self).unwrap_or_default()
    }

    /// Layout names from the config that are not in the system list.
    pub fn unknown_layouts(&self, set: &LayoutSet) -> Vec<String> {
        self.convert
            .prefer
            .iter()
            .chain(&self.cycle.layouts)
            .filter(|l| set.find(l).is_none())
            .cloned()
            .collect()
    }

    /// Target for text typed in `from`: the first preferred layout with
    /// another script, else the set's default.
    pub fn target_for(&self, set: &LayoutSet, from: usize) -> Option<usize> {
        let script: Script = set.layouts[from].script;
        self.convert
            .prefer
            .iter()
            .filter_map(|l| set.find(l))
            .find(|&i| set.layouts[i].script != script)
            .or_else(|| set.default_target(from))
    }

    /// Indices of the layouts in the cycle, in system order.
    pub fn cycle_layouts(&self, set: &LayoutSet) -> Vec<usize> {
        if self.cycle.layouts.is_empty() {
            return (0..set.layouts.len()).collect();
        }
        let mut v: Vec<usize> = self
            .cycle
            .layouts
            .iter()
            .filter_map(|l| set.find(l))
            .collect();
        v.sort_unstable();
        v.dedup();
        v
    }

    /// Next layout in the cycle after `current` for `original` typed in
    /// `source`. See [`Config::next_in_ring`].
    pub fn next_in_cycle(
        &self,
        set: &LayoutSet,
        original: &str,
        source: usize,
        current: usize,
    ) -> Option<usize> {
        self.next_in_ring(set, current, |i| set.convert(original, source, i))
    }

    /// Next layout of the cycle ring after `current`. `text_of(i)` is the
    /// text in layout `i`; with `skip_identical`, a layout that gives the same
    /// text as an earlier layout of the ring is left out (pl after us for
    /// plain Latin letters). None if the ring has nothing besides `current`.
    pub fn next_in_ring(
        &self,
        set: &LayoutSet,
        current: usize,
        text_of: impl Fn(usize) -> String,
    ) -> Option<usize> {
        let mut ring = self.cycle_layouts(set);
        if self.cycle.skip_identical {
            let mut seen: Vec<String> = Vec::new();
            ring.retain(|&i| {
                let text = text_of(i);
                let new = !seen.contains(&text);
                seen.push(text);
                new
            });
        }
        // Start after `current`, even if `current` itself is not in the ring.
        let start = ring.iter().position(|&i| i > current).unwrap_or(0);
        (0..ring.len())
            .map(|k| ring[(start + k) % ring.len()])
            .find(|&i| i != current)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{load_layouts, system};

    fn set() -> LayoutSet {
        load_layouts(&system::parse_lists("us,ru,pl,by", "")).unwrap()
    }

    #[test]
    fn template_equals_defaults() {
        assert_eq!(Config::parse(TEMPLATE).unwrap(), Config::default());
        assert_eq!(Config::parse("").unwrap(), Config::default());
        assert!(Config::parse("[cycle]\nbogus = 1").is_err());
    }

    #[test]
    fn skip_apps_matching() {
        let c = SelectionConfig::default();
        assert!(c.skips("org.kde.konsole"));
        assert!(c.skips("Alacritty"));
        assert!(c.skips("org.gnome.Ptyxis"));
        assert!(!c.skips("libreoffice-writer"));
        assert!(!c.skips(""));
    }

    #[test]
    fn preferred_target() {
        let s = set();
        let mut c = Config::default();
        assert_eq!(c.target_for(&s, 0), s.find("ru"));
        c.convert.prefer = vec!["by".into()];
        assert_eq!(c.target_for(&s, 0), s.find("by"));
        // Preference with the same script as the source is ignored.
        assert_eq!(c.target_for(&s, 3), s.find("us"));
    }

    #[test]
    fn cycle_skips_identical_text() {
        let s = set();
        let mut c = Config::default();
        let (us, ru, pl, by) = (0, 1, 2, 3);
        let next = |c: &Config, cur| c.next_in_cycle(&s, "ghbdtn", us, cur);
        // pl gives the same "ghbdtn" as us, so it is left out.
        assert_eq!(next(&c, us), Some(ru));
        assert_eq!(next(&c, ru), Some(by));
        assert_eq!(next(&c, by), Some(us));
        assert_eq!(s.convert("ghbdtn", us, by), "прівет");
        c.cycle.skip_identical = false;
        assert_eq!(next(&c, ru), Some(pl));
        assert_eq!(next(&c, pl), Some(by));
    }

    #[test]
    fn cycle_subset() {
        let s = set();
        let mut c = Config::default();
        c.cycle.layouts = vec!["ru".into(), "us".into()];
        assert_eq!(c.cycle_layouts(&s), vec![0, 1]);
        assert_eq!(c.next_in_cycle(&s, "ghbdtn", 0, 1), Some(0));
        c.cycle.layouts = vec!["xx".into()];
        assert_eq!(c.unknown_layouts(&s), vec!["xx".to_string()]);
    }
}
