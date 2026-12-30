//! Reading the user's configured layout list from the desktop environment.

use std::{env, fs, path::PathBuf, process::Command};

/// (layout, variant) pairs, e.g. [("us", ""), ("ru", "")].
pub type LayoutNames = Vec<(String, String)>;

/// Configured layouts from the files of the running desktop (GNOME
/// input sources or KDE kxkbrc), then `setxkbmap -query`, then
/// XKB_DEFAULT_LAYOUT. Returns None if nothing usable was found.
pub fn configured_layouts() -> Option<LayoutNames> {
    let desktop = env::var("XDG_CURRENT_DESKTOP")
        .unwrap_or_default()
        .to_ascii_uppercase();
    let is = |name: &str| desktop.split(':').any(|d| d == name);
    let first = if is("GNOME") {
        gnome_layouts()
    } else if is("KDE") {
        kde_layouts()
    } else {
        None
    };
    first.or_else(setxkbmap_layouts).or_else(env_layouts)
}

fn gnome_layouts() -> Option<LayoutNames> {
    let out = Command::new("gsettings")
        .args(["get", "org.gnome.desktop.input-sources", "sources"])
        .output()
        .ok()?;
    non_empty(parse_gnome_sources(&String::from_utf8_lossy(&out.stdout)))
}

/// "[('xkb', 'us'), ('xkb', 'ru+phonetic'), ('ibus', 'mozc')]" -> xkb pairs.
pub fn parse_gnome_sources(text: &str) -> LayoutNames {
    let quoted: Vec<&str> = text.split('\'').skip(1).step_by(2).collect();
    quoted
        .as_chunks::<2>()
        .0
        .iter()
        .filter(|p| p[0] == "xkb")
        .map(|p| {
            let (name, variant) = p[1].split_once('+').unwrap_or((p[1], ""));
            (name.to_string(), variant.to_string())
        })
        .collect()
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

/// Layouts and variants from KDE's kxkbrc.
pub fn kde_layouts() -> Option<LayoutNames> {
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
