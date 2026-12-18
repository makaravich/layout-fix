//! Plain-text log in $XDG_STATE_HOME/layout-fix.log: hotkey runs and the
//! daemon have no terminal to print to.

/// Append a line to $XDG_STATE_HOME/layout-fix.log (hotkey runs have no terminal).
pub fn log(msg: &str) {
    use std::io::Write;
    let Some(path) = path() else { return };
    if let Some(dir) = path.parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    if let Ok(mut f) = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(path)
    {
        let t = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_millis());
        let _ = writeln!(f, "{t} {msg}");
    }
}

/// $XDG_STATE_HOME/layout-fix.log
pub fn path() -> Option<std::path::PathBuf> {
    std::env::var_os("XDG_STATE_HOME")
        .map(std::path::PathBuf::from)
        .or_else(|| {
            std::env::var_os("HOME").map(|h| std::path::PathBuf::from(h).join(".local/state"))
        })
        .map(|d| d.join("layout-fix.log"))
}

/// Typed text goes to the log only with LAYOUT_FIX_DEBUG=1; otherwise just
/// its length, so the log never keeps what the user wrote.
pub fn text(s: &str) -> String {
    static DEBUG: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    if *DEBUG.get_or_init(|| std::env::var_os("LAYOUT_FIX_DEBUG").is_some_and(|v| v == "1")) {
        format!("{s:?}")
    } else {
        format!("<{} chars>", s.chars().count())
    }
}
