//! Core of layout-fix: keyboard layout tables and text conversion.

pub mod config;
pub mod convert;
pub mod keymap;
pub mod registry;
pub mod system;

pub use config::Config;
pub use convert::{Conversion, LayoutSet};
pub use keymap::{KeyPos, Layout};
pub use unicode_script::Script;

use xkbcommon::xkb;

/// Error for layouts that xkeyboard-config cannot compile.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UnknownLayout(pub String);

impl std::fmt::Display for UnknownLayout {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "unknown keyboard layout: {}", self.0)
    }
}

impl std::error::Error for UnknownLayout {}

/// Compile the given (layout, variant) pairs into a LayoutSet.
pub fn load_layouts(names: &[(String, String)]) -> Result<LayoutSet, UnknownLayout> {
    let ctx = xkb::Context::new(xkb::CONTEXT_NO_FLAGS);
    let layouts = names
        .iter()
        .map(|(name, variant)| {
            Layout::load(&ctx, name, variant).ok_or_else(|| {
                UnknownLayout(if variant.is_empty() {
                    name.clone()
                } else {
                    format!("{name}({variant})")
                })
            })
        })
        .collect::<Result<_, _>>()?;
    Ok(LayoutSet::new(layouts))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn set() -> LayoutSet {
        let names = system::parse_lists("us,ru,pl,by", "");
        load_layouts(&names).expect("xkeyboard-config must be installed")
    }

    fn auto(s: &LayoutSet, text: &str) -> String {
        s.auto_convert(text, None).expect("conversion").text
    }

    #[test]
    fn latin_to_russian() {
        let s = set();
        assert_eq!(auto(&s, "ghbdtn"), "привет");
        assert_eq!(auto(&s, "Ghbdtn? rfr ltkf&"), "Привет, как дела?");
        assert_eq!(auto(&s, "`krf"), "ёлка");
    }

    #[test]
    fn russian_to_latin() {
        let s = set();
        assert_eq!(auto(&s, "руддщ цщкдв"), "hello world");
        assert_eq!(auto(&s, "Ш дщму Кгые!"), "I love Rust!");
    }

    #[test]
    fn belarusian() {
        let s = set();
        let by = s.find("by").unwrap();
        // Typed in "us" but meant Belarusian.
        assert_eq!(
            s.auto_convert("ghsdbnfyyt", Some(by)).unwrap().text,
            "прывітанне"
        );
        // Belarusian-only letters make "by" the detected source.
        let c = s.auto_convert("прывітанне", None).unwrap();
        assert_eq!(s.layouts[c.from].name, "by");
        assert_eq!(c.text, "ghsdbnfyyt");
        assert_eq!(auto(&s, "ўсё"), "oc`");
    }

    #[test]
    fn keeps_unknown_chars_and_skips_no_letters() {
        let s = set();
        assert_eq!(auto(&s, "ghbdtn 👋 2026"), "привет 👋 2026");
        assert_eq!(s.auto_convert("123 !!", None), None);
    }

    #[test]
    fn parse_gnome_input_sources() {
        assert_eq!(
            system::parse_gnome_sources(
                "[('xkb', 'us'), ('ibus', 'mozc'), ('xkb', 'ru+phonetic')]\n"
            ),
            vec![
                ("us".to_string(), String::new()),
                ("ru".to_string(), "phonetic".to_string())
            ]
        );
        assert!(system::parse_gnome_sources("@a(ss) []").is_empty());
    }

    #[test]
    fn parse_layout_lists() {
        assert_eq!(
            system::parse_lists("us, ru,by", ",,latin"),
            vec![
                ("us".into(), "".into()),
                ("ru".into(), "".into()),
                ("by".into(), "latin".into())
            ]
        );
    }
}
