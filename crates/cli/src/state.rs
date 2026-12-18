//! Memory of the last conversion, so a repeated hotkey press cycles the
//! same text through the next layouts (us -> ru -> pl -> by -> us ...).

use std::{
    path::PathBuf,
    time::{Duration, SystemTime, UNIX_EPOCH},
};

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct LastConversion {
    /// Text as originally selected (the keystrokes we keep re-reading).
    pub original: String,
    /// Layout the original text was typed in.
    pub source: usize,
    /// Layout of the text currently in the document.
    pub current: usize,
    /// Text we pasted, as it should now be in the document.
    pub inserted: String,
    /// Layout labels at the time, to ignore state after a config change.
    pub layouts: Vec<String>,
    /// Unix time of the paste, milliseconds.
    pub at_ms: u64,
}

impl LastConversion {
    fn path() -> Option<PathBuf> {
        std::env::var_os("XDG_RUNTIME_DIR").map(|d| PathBuf::from(d).join("layout-fix-last.json"))
    }

    pub fn now_ms() -> u64 {
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |d| d.as_millis() as u64)
    }

    /// The last conversion if it is recent and made with the same layouts.
    pub fn load_recent(layouts: &[String], window: Duration) -> Option<Self> {
        let data = std::fs::read(Self::path()?).ok()?;
        let s: Self = serde_json::from_slice(&data).ok()?;
        let age = Self::now_ms().saturating_sub(s.at_ms);
        (s.layouts == layouts && age <= window.as_millis() as u64).then_some(s)
    }

    pub fn save(&self) {
        if let Some(p) = Self::path()
            && let Ok(data) = serde_json::to_vec(self)
        {
            let _ = std::fs::write(p, data);
        }
    }
}
