//! GNOME Shell: layouts and the focused app through the Layout Fix shell
//! extension (dist/gnome-extension), which exports a D-Bus object on the
//! shell's own connection. GNOME offers no such API without an extension.

use std::{env, fs, path::PathBuf, process::Command};

use anyhow::{Context, Result, bail};
use zbus::blocking::Connection;

use crate::desktop::{Focus, Layouts};

pub const UUID: &str = "layout-fix@makaravich.github.io";
const DEST: &str = "org.gnome.Shell";
const PATH: &str = "/io/github/makaravich/LayoutFix";
const IFACE: &str = "io.github.makaravich.LayoutFix.Shell";

const FILES: &[(&str, &str)] = &[
    (
        "metadata.json",
        include_str!("../../../dist/gnome-extension/metadata.json"),
    ),
    (
        "extension.js",
        include_str!("../../../dist/gnome-extension/extension.js"),
    ),
];

pub struct GnomeShell {
    conn: Connection,
}

impl GnomeShell {
    /// Connect and check that the extension answers.
    pub fn connect() -> Result<Self> {
        let conn = Connection::session().context("no D-Bus session bus")?;
        let shell = Self { conn };
        shell
            .call::<_, Vec<(String, String)>>("List", &())
            .context("the Layout Fix GNOME Shell extension is not running")?;
        Ok(shell)
    }

    fn call<B, R>(&self, method: &str, body: &B) -> Result<R>
    where
        B: serde::Serialize + zbus::zvariant::DynamicType,
        R: for<'d> serde::Deserialize<'d> + zbus::zvariant::Type,
    {
        let reply = self
            .conn
            .call_method(Some(DEST), PATH, Some(IFACE), method, body)?;
        Ok(reply.body().deserialize()?)
    }
}

impl Layouts for GnomeShell {
    fn list(&self) -> Result<Vec<(String, String)>> {
        self.call("List", &())
    }

    fn current(&self) -> Result<u32> {
        let i: i32 = self.call("Current", &())?;
        u32::try_from(i).context("the active input source is not a keyboard layout")
    }

    fn activate_index(&self, index: u32) -> Result<()> {
        let ok: bool = self.call("Activate", &index)?;
        if !ok {
            bail!("GNOME has no layout #{index}");
        }
        Ok(())
    }
}

impl Focus for GnomeShell {
    fn class(&self) -> String {
        self.call("ActiveWindow", &()).unwrap_or_default()
    }
}

/// What `install_extension` did.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Install {
    /// Already running.
    Running,
    /// Files written and/or enabled: GNOME loads it after the next login.
    NeedsRelogin,
}

fn user_dir() -> Option<PathBuf> {
    let data = env::var_os("XDG_DATA_HOME")
        .map(PathBuf::from)
        .or_else(|| env::var_os("HOME").map(|h| PathBuf::from(h).join(".local/share")))?;
    Some(data.join("gnome-shell/extensions").join(UUID))
}

/// Make sure the extension is installed (user copy unless a system copy
/// exists) and enabled. A running shell only picks a new extension up
/// after logging out and back in (Wayland).
pub fn install_extension() -> Result<Install> {
    let running = GnomeShell::connect().is_ok();
    let system = PathBuf::from("/usr/share/gnome-shell/extensions").join(UUID);
    if !system.join("extension.js").exists() {
        let dir = user_dir().context("cannot find the data directory")?;
        fs::create_dir_all(&dir)?;
        for (name, text) in FILES {
            let path = dir.join(name);
            if fs::read_to_string(&path).ok().as_deref() != Some(*text) {
                fs::write(&path, text)
                    .with_context(|| format!("cannot write {}", path.display()))?;
            }
        }
    }
    enable_in_settings()?;
    // Works only if the shell already knows the extension; harmless otherwise.
    let _ = Command::new("gnome-extensions")
        .args(["enable", UUID])
        .output();
    Ok(if running || GnomeShell::connect().is_ok() {
        Install::Running
    } else {
        Install::NeedsRelogin
    })
}

/// Remove the user copy and disable the extension.
pub fn uninstall_extension() -> Result<()> {
    let _ = Command::new("gnome-extensions")
        .args(["disable", UUID])
        .output();
    edit_list("enabled-extensions", |l| l.retain(|u| u != UUID))?;
    if let Some(dir) = user_dir()
        && dir.exists()
    {
        fs::remove_dir_all(&dir)?;
    }
    Ok(())
}

fn enable_in_settings() -> Result<()> {
    edit_list("disabled-extensions", |l| l.retain(|u| u != UUID))?;
    edit_list("enabled-extensions", |l| {
        if !l.iter().any(|u| u == UUID) {
            l.push(UUID.into());
        }
    })
}

/// Change a string-list key of org.gnome.shell through `gsettings`.
fn edit_list(key: &str, change: impl FnOnce(&mut Vec<String>)) -> Result<()> {
    let out = Command::new("gsettings")
        .args(["get", "org.gnome.shell", key])
        .output()
        .context("gsettings is not available")?;
    if !out.status.success() {
        bail!("gsettings get org.gnome.shell {key} failed");
    }
    let before = parse_string_list(&String::from_utf8_lossy(&out.stdout));
    let mut list = before.clone();
    change(&mut list);
    if list != before {
        let value = format!(
            "[{}]",
            list.iter()
                .map(|u| format!("'{u}'"))
                .collect::<Vec<_>>()
                .join(", ")
        );
        let ok = Command::new("gsettings")
            .args(["set", "org.gnome.shell", key, &value])
            .status()?
            .success();
        if !ok {
            bail!("gsettings set org.gnome.shell {key} failed");
        }
    }
    Ok(())
}

/// Parse a GVariant string list as printed by gsettings: "['a', 'b']",
/// "@as []".
pub fn parse_string_list(text: &str) -> Vec<String> {
    text.split(['\'', '"'])
        .skip(1)
        .step_by(2)
        .map(String::from)
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn string_lists() {
        assert_eq!(
            parse_string_list("['ubuntu-dock@ubuntu.com', 'x@y']\n"),
            vec!["ubuntu-dock@ubuntu.com", "x@y"]
        );
        assert!(parse_string_list("@as []\n").is_empty());
    }
}
