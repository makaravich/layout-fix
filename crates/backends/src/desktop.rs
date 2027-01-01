//! What the running desktop offers: switching the keyboard layout and
//! telling which app is focused. One implementation per desktop.

use std::env;

use anyhow::{Result, bail};

use crate::{
    gnome::GnomeShell,
    kde::KdeLayouts,
    kwin::ActiveWindow,
    wlroots::{Hyprland, Sway},
    x11::X11,
};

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
    /// Sway, through its IPC socket.
    Sway,
    /// Hyprland, through its IPC socket.
    Hyprland,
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
        } else if has("HYPRLAND") || env::var_os("HYPRLAND_INSTANCE_SIGNATURE").is_some() {
            Kind::Hyprland
        } else if has("SWAY") || env::var_os("SWAYSOCK").is_some() {
            Kind::Sway
        } else if is_x11() {
            Kind::X11
        } else if Hyprland::connect().is_ok() {
            // A systemd service may lack the desktop's variables: look for
            // the compositors' sockets.
            Kind::Hyprland
        } else if Sway::connect().is_ok() {
            Kind::Sway
        } else {
            Kind::Unsupported
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Kind::Kde => "KDE Plasma",
            Kind::Gnome => "GNOME",
            Kind::Sway => "Sway",
            Kind::Hyprland => "Hyprland",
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
        Kind::Sway => Box::new(Sway::connect()?),
        Kind::Hyprland => Box::new(Hyprland::connect()?),
        Kind::X11 => Box::new(X11::connect()?),
        Kind::Unsupported => bail!(
            "layout switching is not supported here yet \
             (KDE Plasma, GNOME, Sway, Hyprland and X11 are)"
        ),
    })
}

/// The focused-app tracker of this desktop.
pub fn focus(kind: Kind) -> Result<Box<dyn Focus>> {
    Ok(match kind {
        Kind::Kde => Box::new(ActiveWindow::start()?),
        Kind::Gnome => Box::new(GnomeShell::connect()?),
        Kind::Sway => Box::new(Sway::connect()?),
        Kind::Hyprland => Box::new(Hyprland::connect()?),
        Kind::X11 => Box::new(X11::connect()?),
        Kind::Unsupported => bail!("no focused-app tracking on this desktop"),
    })
}

/// Fill in WAYLAND_DISPLAY when a systemd service started without it
/// (Sway and Hyprland do not always export their environment to systemd):
/// the newest `wayland-N` socket in the runtime dir. Returns what was set.
/// Call before starting threads.
pub fn guess_wayland_display() -> Option<String> {
    if env::var_os("WAYLAND_DISPLAY").is_some() || env::var_os("DISPLAY").is_some() {
        return None;
    }
    let dir = std::path::PathBuf::from(env::var_os("XDG_RUNTIME_DIR")?);
    let name = std::fs::read_dir(&dir)
        .ok()?
        .flatten()
        .filter_map(|e| {
            let name = e.file_name().into_string().ok()?;
            let num = name.strip_prefix("wayland-")?;
            num.parse::<u32>().ok()?;
            let modified = e.metadata().and_then(|m| m.modified()).ok();
            Some((modified, name))
        })
        .max()?
        .1;
    // SAFETY: called at startup, before any other thread exists.
    unsafe { env::set_var("WAYLAND_DISPLAY", &name) };
    Some(name)
}
