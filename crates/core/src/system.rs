//! Reading the user's configured layout list from the desktop environment.

use std::{env, fs, path::PathBuf, process::Command};

/// (layout, variant) pairs, e.g. [("us", ""), ("ru", "")].
pub type LayoutNames = Vec<(String, String)>;

/// Configured layouts: KDE kxkbrc, then `setxkbmap -query`, then
/// XKB_DEFAULT_LAYOUT. Returns None if nothing usable was found.
pub fn configured_layouts() -> Option<LayoutNames> {
    kde_layouts()
        .or_else(setxkbmap_layouts)
        .or_else(env_layouts)
}

/// Parse "us,ru" + ",phonetic" into pairs. Missing variants become "".
pub fn parse_lists(layouts: &str, variants: &str) -> LayoutNames {
    let mut vars = variants.split(',').map(str::trim);
    layouts
        .split(',')
        .map(str::trim)
        .filter(|l| !l.is_empty())
        .map(|l| (l.to_string(), vars.next().unwrap_or("").to_string()))
        .collect()
}

fn kde_layouts() -> Option<LayoutNames> {
    let dir = env::var_os("XDG_CONFIG_HOME")
        .map(PathBuf::from)
        .or_else(|| env::var_os("HOME").map(|h| PathBuf::from(h).join(".config")))?;
    let text = fs::read_to_string(dir.join("kxkbrc")).ok()?;

    let (mut in_layout, mut layouts, mut variants) = (false, None, String::new());
    for line in text.lines().map(str::trim) {
        if line.starts_with('[') {
            in_layout = line == "[Layout]";
        } else if in_layout {
            if let Some(v) = line.strip_prefix("LayoutList=") {
                layouts = Some(v.to_string());
            } else if let Some(v) = line.strip_prefix("VariantList=") {
                variants = v.to_string();
            }
        }
    }
    non_empty(parse_lists(&layouts?, &variants))
}

fn setxkbmap_layouts() -> Option<LayoutNames> {
    let out = Command::new("setxkbmap").arg("-query").output().ok()?;
    let text = String::from_utf8(out.stdout).ok()?;
    let field = |key: &str| {
        text.lines()
            .find_map(|l| l.strip_prefix(key))
            .map(|v| v.trim().to_string())
    };
    non_empty(parse_lists(
        &field("layout:")?,
        &field("variant:").unwrap_or_default(),
    ))
}

fn env_layouts() -> Option<LayoutNames> {
    let layouts = env::var("XKB_DEFAULT_LAYOUT").ok()?;
    let variants = env::var("XKB_DEFAULT_VARIANT").unwrap_or_default();
    non_empty(parse_lists(&layouts, &variants))
}

fn non_empty(v: LayoutNames) -> Option<LayoutNames> {
    (!v.is_empty()).then_some(v)
}
