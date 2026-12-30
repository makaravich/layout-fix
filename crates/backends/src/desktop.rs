//! What the running desktop offers: switching the keyboard layout and
//! telling which app is focused. One implementation per desktop.

use std::env;

use anyhow::{Result, bail};

use crate::{gnome::GnomeShell, kde::KdeLayouts, kwin::ActiveWindow, x11::X11};

/// The keyboard layout list of the desktop and its active entry.
/// Indexes are positions in `list()`.
pub trait Layouts: Send {
    /// (layout, variant) pairs in the desktop's order.
    fn list(&self) -> Result<Vec<(String, String)>>;
    fn current(&self) -> Result<u32>;
    fn activate_index(&self, index: u32) -> Result<()>;

    /// Activate the layout with this name and variant.
    fn activate(&self, name: &str, variant: &str) -> Result<()> {
        let Some(index) = self
            .list()?
            .iter()
            .position(|(n, v)| n == name && v == variant)
        else {
            bail!("layout {name} is not configured in the desktop");
        };
        self.activate_index(index as u32)
    }
}

/// The window class (app id) of the focused window.
pub trait Focus: Send {
    fn class(&self) -> String;
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    /// KDE Plasma, Wayland or X11.
    Kde,
    /// GNOME Shell, through the layout-fix shell extension.
    Gnome,
    /// Any other X11 session: XKB groups.
    X11,
    Unsupported,
}

impl Kind {
    pub fn detect() -> Self {
        let desktop = env::var("XDG_CURRENT_DESKTOP")
            .unwrap_or_default()
            .to_ascii_uppercase();
        let has = |name: &str| desktop.split(':').any(|d| d == name);
        if has("KDE") {
            Kind::Kde
        } else if has("GNOME") {
            Kind::Gnome
        } else if is_x11() {
            Kind::X11
        } else {
            Kind::Unsupported
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Kind::Kde => "KDE Plasma",
            Kind::Gnome => "GNOME",
            Kind::X11 => "X11",
            Kind::Unsupported => "unsupported desktop",
        }
    }
}

/// An X11 session (not Wayland with Xwayland).
pub fn is_x11() -> bool {
    match env::var("XDG_SESSION_TYPE").as_deref() {
        Ok("x11") => true,
        Ok("wayland") => false,
        _ => env::var_os("WAYLAND_DISPLAY").is_none() && env::var_os("DISPLAY").is_some(),
    }
}

/// The layout switcher of this desktop.
pub fn layouts(kind: Kind) -> Result<Box<dyn Layouts>> {
    Ok(match kind {
        Kind::Kde => Box::new(KdeLayouts::connect()?),
        Kind::Gnome => Box::new(GnomeShell::connect()?),
        Kind::X11 => Box::new(X11::connect()?),
        Kind::Unsupported => {
            bail!("layout switching is not supported here yet (KDE Plasma, GNOME and X11 are)")
        }
    })
}

/// The focused-app tracker of this desktop.
pub fn focus(kind: Kind) -> Result<Box<dyn Focus>> {
    Ok(match kind {
        Kind::Kde => Box::new(ActiveWindow::start()?),
        Kind::Gnome => Box::new(GnomeShell::connect()?),
        Kind::X11 => Box::new(X11::connect()?),
        Kind::Unsupported => bail!("no focused-app tracking on this desktop"),
    })
}
