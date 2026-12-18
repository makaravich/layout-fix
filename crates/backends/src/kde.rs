//! KDE Plasma keyboard layout control over D-Bus (org.kde.keyboard).

use anyhow::{Context, Result, bail};
use zbus::blocking::Connection;

const DEST: &str = "org.kde.keyboard";
const PATH: &str = "/Layouts";
const IFACE: &str = "org.kde.KeyboardLayouts";

pub struct KdeLayouts {
    conn: Connection,
}

impl KdeLayouts {
    /// Connect to the session bus; fails outside a Plasma session.
    pub fn connect() -> Result<Self> {
        let conn = Connection::session().context("no D-Bus session bus")?;
        Ok(Self { conn })
    }

    /// (layout, variant) pairs in Plasma's order.
    pub fn list(&self) -> Result<Vec<(String, String)>> {
        let reply = self
            .conn
            .call_method(Some(DEST), PATH, Some(IFACE), "getLayoutsList", &())
            .context("Plasma keyboard service is not available")?;
        let list: Vec<(String, String, String)> = reply.body().deserialize()?;
        Ok(list
            .into_iter()
            .map(|(name, variant, _)| (name, variant))
            .collect())
    }

    pub fn current(&self) -> Result<u32> {
        let reply = self
            .conn
            .call_method(Some(DEST), PATH, Some(IFACE), "getLayout", &())?;
        Ok(reply.body().deserialize()?)
    }

    pub fn activate_index(&self, index: u32) -> Result<()> {
        let reply = self
            .conn
            .call_method(Some(DEST), PATH, Some(IFACE), "setLayout", &index)?;
        let ok: bool = reply.body().deserialize()?;
        if !ok {
            bail!("Plasma refused to switch to layout #{index}");
        }
        Ok(())
    }

    /// Activate the layout with this name and variant.
    pub fn activate(&self, name: &str, variant: &str) -> Result<()> {
        let Some(index) = self
            .list()?
            .iter()
            .position(|(n, v)| n == name && v == variant)
        else {
            bail!("layout {name} is not configured in Plasma");
        };
        self.activate_index(index as u32)
    }
}
