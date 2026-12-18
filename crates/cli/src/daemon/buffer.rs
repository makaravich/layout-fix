//! Keys typed since the last reset (Enter, click, shortcut...), so the last
//! word or the whole phrase can be erased and retyped in another layout.

use evdev::KeyCode;

/// One typed key: evdev code plus shift level (0 plain, 1 Shift, 2 AltGr,
/// 3 AltGr+Shift).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Typed {
    pub code: u16,
    pub level: u32,
}

/// Longest phrase we remember; older keys are dropped.
const MAX_KEYS: usize = 1000;

#[derive(Debug, Default, Clone)]
pub struct Buffer {
    keys: Vec<Typed>,
}

impl Buffer {
    pub fn push(&mut self, t: Typed) {
        if self.keys.len() == MAX_KEYS {
            self.keys.remove(0);
        }
        self.keys.push(t);
    }

    pub fn backspace(&mut self) {
        self.keys.pop();
    }

    pub fn clear(&mut self) {
        self.keys.clear();
    }

    pub fn keys(&self) -> &[Typed] {
        &self.keys
    }

    /// Start of the last word: trailing spaces belong to it (they are
    /// erased and typed again), the space before it does not.
    pub fn last_word_start(&self) -> Option<usize> {
        let end = self.keys.iter().rposition(|t| !is_space(t))?;
        Some(
            self.keys[..end]
                .iter()
                .rposition(is_space)
                .map_or(0, |i| i + 1),
        )
    }

    /// Start of the phrase: everything typed, if there is a non-space.
    pub fn phrase_start(&self) -> Option<usize> {
        self.keys.iter().any(|t| !is_space(t)).then_some(0)
    }
}

fn is_space(t: &Typed) -> bool {
    t.code == KeyCode::KEY_SPACE.code()
}

/// Keys that produce text in every layout: the main alphanumeric block,
/// space, the extra ISO key and the keypad.
pub fn is_printable(code: u16) -> bool {
    matches!(code, 2..=13 | 16..=27 | 30..=41 | 43..=53 | 55 | 57 | 71..=83 | 86 | 98)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn typed(codes: &[KeyCode]) -> Buffer {
        let mut b = Buffer::default();
        for c in codes {
            b.push(Typed {
                code: c.code(),
                level: 0,
            });
        }
        b
    }

    #[test]
    fn last_word_with_trailing_spaces() {
        use KeyCode as K;
        let b = typed(&[K::KEY_A, K::KEY_SPACE, K::KEY_B, K::KEY_C, K::KEY_SPACE]);
        assert_eq!(b.last_word_start(), Some(2));
        let b = typed(&[K::KEY_A, K::KEY_B]);
        assert_eq!(b.last_word_start(), Some(0));
        let b = typed(&[K::KEY_SPACE, K::KEY_SPACE]);
        assert_eq!(b.last_word_start(), None);
        assert_eq!(b.phrase_start(), None);
        assert_eq!(Buffer::default().last_word_start(), None);
    }

    #[test]
    fn backspace_and_printable() {
        use KeyCode as K;
        let mut b = typed(&[K::KEY_A, K::KEY_B]);
        b.backspace();
        assert_eq!(b.keys().len(), 1);
        assert!(is_printable(K::KEY_SEMICOLON.code()));
        assert!(is_printable(K::KEY_SPACE.code()));
        assert!(!is_printable(K::KEY_ENTER.code()));
        assert!(!is_printable(K::KEY_LEFTSHIFT.code()));
    }
}
