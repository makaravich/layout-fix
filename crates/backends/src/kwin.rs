//! Which app is focused, on KDE Plasma (Wayland and X11).
//!
//! KWin has no D-Bus call for the active window, but it runs JavaScript
//! scripts that can call D-Bus. We own a small D-Bus service and load a
//! script that reports the window class on every focus change.

use std::sync::{Arc, Mutex};

use anyhow::{Context, Result};
use zbus::blocking::{Connection, connection};

const SERVICE: &str = "io.github.makaravich.LayoutFix";
const PATH: &str = "/io/github/makaravich/LayoutFix";
const SCRIPT_NAME: &str = "layout-fix-active-window";

const SCRIPT: &str = r#"
function report(w) {
    callDBus("io.github.makaravich.LayoutFix", "/io/github/makaravich/LayoutFix",
             "io.github.makaravich.LayoutFix", "ActiveWindow",
             w ? String(w.resourceClass) : "");
}
workspace.windowActivated.connect(report);
report(workspace.activeWindow);
"#;

struct Tracker {
    class: Arc<Mutex<String>>,
}

#[zbus::interface(name = "io.github.makaravich.LayoutFix")]
impl Tracker {
    /// Called by the KWin script on every focus change.
    #[zbus(name = "ActiveWindow")]
    fn active_window(&self, class: String) {
        *self.class.lock().unwrap() = class;
    }

    /// The last reported class, for debugging: `busctl --user call
    /// io.github.makaravich.LayoutFix /io/github/makaravich/LayoutFix
    /// io.github.makaravich.LayoutFix Current`.
    #[zbus(name = "Current")]
    fn current(&self) -> String {
        self.class.lock().unwrap().clone()
    }
}

/// Keeps the D-Bus service alive; drop it to stop tracking.
pub struct ActiveWindow {
    class: Arc<Mutex<String>>,
    _conn: Connection,
}

impl ActiveWindow {
    /// Register the service and (re)load the KWin script.
    pub fn start() -> Result<Self> {
        let class = Arc::new(Mutex::new(String::new()));
        let conn = connection::Builder::session()?
            .name(SERVICE)?
            .serve_at(
                PATH,
                Tracker {
                    class: class.clone(),
                },
            )?
            .build()
            .context("cannot register the D-Bus service (is another daemon running?)")?;

        let dir = std::env::var_os("XDG_RUNTIME_DIR").context("XDG_RUNTIME_DIR is not set")?;
        let path = std::path::Path::new(&dir).join("layout-fix-kwin.js");
        std::fs::write(&path, SCRIPT)?;
        let path = path.to_str().context("non-UTF-8 runtime dir")?.to_string();

        // A script left over from a previous run would keep the old name.
        let _ = scripting(&conn, "unloadScript", &(SCRIPT_NAME,));
        scripting(&conn, "loadScript", &(path.as_str(), SCRIPT_NAME))
            .context("KWin scripting is not available")?;
        scripting(&conn, "start", &()).context("cannot start KWin scripts")?;

        Ok(Self { class, _conn: conn })
    }
}

impl crate::desktop::Focus for ActiveWindow {
    /// Window class (app id) of the focused window, e.g. "org.kde.konsole".
    fn class(&self) -> String {
        self.class.lock().unwrap().clone()
    }
}

/// Call a method of KWin's scripting service.
fn scripting<B>(conn: &Connection, method: &str, body: &B) -> zbus::Result<()>
where
    B: serde::Serialize + zbus::zvariant::DynamicType,
{
    conn.call_method(
        Some("org.kde.KWin"),
        "/Scripting",
        Some("org.kde.kwin.Scripting"),
        method,
        body,
    )
    .map(|_| ())
}
