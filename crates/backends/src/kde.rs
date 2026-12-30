//! KDE Plasma keyboard layout control over D-Bus (org.kde.keyboard).

use anyhow::{Context, Result, bail};
use zbus::blocking::Connection;

use crate::desktop::Layouts;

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
}

impl Layouts for KdeLayouts {
    /// (layout, variant) pairs in Plasma's order.
    fn list(&self) -> Result<Vec<(String, String)>> {
        let reply = self
            .conn
            .call_method(Some(DEST), PATH, Some(IFACE), "getLayoutsList", &())
            .context("Plasma keyboard service is not available")?;
        // (shortName, displayName, longName): no variant. The display name
        // is empty on Wayland but equals the short name on X11.
        let list: Vec<(String, String, String)> = reply.body().deserialize()?;
        let names: Vec<String> = list.into_iter().map(|(name, _, _)| name).collect();
        Ok(with_variants(names, layout_fix_core::system::kde_layouts()))
    }

    fn current(&self) -> Result<u32> {
        let reply = self
            .conn
            .call_method(Some(DEST), PATH, Some(IFACE), "getLayout", &())?;
        Ok(reply.body().deserialize()?)
    }

    fn activate_index(&self, index: u32) -> Result<()> {
        let reply = self
            .conn
            .call_method(Some(DEST), PATH, Some(IFACE), "setLayout", &index)?;
        let ok: bool = reply.body().deserialize()?;
        if !ok {
            bail!("Plasma refused to switch to layout #{index}");
        }
        Ok(())
    }
}

/// Pair Plasma's layout names with the variants from kxkbrc when both
/// lists describe the same layouts; otherwise no variants.
fn with_variants(
    names: Vec<String>,
    config: Option<Vec<(String, String)>>,
) -> Vec<(String, String)> {
    match config {
        Some(cfg)
            if cfg.len() == names.len() && cfg.iter().zip(&names).all(|((n, _), m)| n == m) =>
        {
            cfg
        }
        _ => names.into_iter().map(|n| (n, String::new())).collect(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn variants_from_config() {
        let names = vec!["us".to_string(), "ru".to_string()];
        let cfg = vec![("us".into(), "".into()), ("ru".into(), "phonetic".into())];
        assert_eq!(with_variants(names.clone(), Some(cfg.clone())), cfg);
        let other = vec![("us".into(), "".into())];
        assert_eq!(
            with_variants(names, Some(other)),
            vec![("us".into(), "".into()), ("ru".into(), "".into())]
        );
    }
}
