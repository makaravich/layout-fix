//! Text conversion between layouts and wrong-layout detection.

use crate::keymap::{KeyPos, Layout};

/// Result of an automatic conversion.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Conversion {
    /// Index of the layout the text was typed in.
    pub from: usize,
    /// Index of the layout the text was converted to.
    pub to: usize,
    pub text: String,
}

/// The user's layouts, in the order configured in the system.
#[derive(Debug, Clone)]
pub struct LayoutSet {
    pub layouts: Vec<Layout>,
}

impl LayoutSet {
    pub fn new(layouts: Vec<Layout>) -> Self {
        Self { layouts }
    }

    /// Find a layout by label ("ru", "by(latin)") or bare name ("by").
    pub fn find(&self, label: &str) -> Option<usize> {
        self.layouts
            .iter()
            .position(|l| l.label() == label)
            .or_else(|| self.layouts.iter().position(|l| l.name == label))
    }

    /// Retype `text` as if the same keys were pressed in layout `to`.
    /// Characters missing from either layout are kept unchanged.
    pub fn convert(&self, text: &str, from: usize, to: usize) -> String {
        let (src, dst) = (&self.layouts[from], &self.layouts[to]);
        text.chars()
            .map(|ch| {
                src.key_of(ch)
                    .and_then(|pos| dst.char_at(pos))
                    .unwrap_or(ch)
            })
            .collect()
    }

    /// Text that `keys` produce in `layout`. Keys without a character there
    /// (e.g. AltGr level in a layout that has none) fall back to level 0/1.
    pub fn text_for_keys(&self, layout: usize, keys: &[KeyPos]) -> String {
        let l = &self.layouts[layout];
        keys.iter()
            .filter_map(|&(code, level)| {
                l.char_at((code, level))
                    .or_else(|| l.char_at((code, level % 2)))
            })
            .collect()
    }

    /// Guess which layout `text` was typed in: the one covering most of its
    /// letters. Ties go to the layout listed first (us before pl, ru before
    /// by) unless the text has letters only one of them has (і, ў, ą...).
    pub fn detect_source(&self, text: &str) -> Option<usize> {
        let letters: Vec<char> = text.chars().filter(|c| c.is_alphabetic()).collect();
        if letters.is_empty() {
            return None;
        }
        let (best, score) = self
            .layouts
            .iter()
            .enumerate()
            .map(|(i, l)| (i, letters.iter().filter(|&&c| l.has(c)).count()))
            // max_by_key returns the last max; reverse so the first one wins.
            .rev()
            .max_by_key(|&(_, n)| n)?;
        (score > 0).then_some(best)
    }

    /// Default target for `from`: the first layout with a different script.
    pub fn default_target(&self, from: usize) -> Option<usize> {
        let script = self.layouts[from].script;
        self.layouts.iter().position(|l| l.script != script)
    }

    /// Detect the source layout and convert. `to` overrides the target.
    pub fn auto_convert(&self, text: &str, to: Option<usize>) -> Option<Conversion> {
        let from = self.detect_source(text)?;
        let to = match to {
            Some(t) if t != from => t,
            Some(_) => return None,
            None => self.default_target(from)?,
        };
        Some(Conversion {
            from,
            to,
            text: self.convert(text, from, to),
        })
    }
}
