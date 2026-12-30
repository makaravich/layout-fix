//! Plain X11 (Xfce, MATE, Cinnamon, LXQt, window managers): the layout is
//! the XKB group, the focused app comes from `_NET_ACTIVE_WINDOW`.

use anyhow::{Context, Result, bail};
use x11rb::{
    connection::Connection as _,
    protocol::{
        xkb::{self, ConnectionExt as _},
        xproto::{AtomEnum, ConnectionExt as _, ModMask, Window},
    },
    rust_connection::RustConnection,
};

use crate::desktop::{Focus, Layouts};

pub struct X11 {
    conn: RustConnection,
    root: Window,
}

impl X11 {
    /// Connect to $DISPLAY and enable the XKB extension.
    pub fn connect() -> Result<Self> {
        let (conn, screen) = x11rb::connect(None).context("cannot connect to the X server")?;
        let root = conn.setup().roots[screen].root;
        let reply = conn
            .xkb_use_extension(1, 0)?
            .reply()
            .context("the X server has no XKB")?;
        if !reply.supported {
            bail!("the X server's XKB is too old");
        }
        Ok(Self { conn, root })
    }

    fn atom(&self, name: &str) -> Result<u32> {
        Ok(self.conn.intern_atom(false, name.as_bytes())?.reply()?.atom)
    }

    fn property(&self, window: Window, name: &str, kind: AtomEnum) -> Result<Vec<u8>> {
        let atom = self.atom(name)?;
        let reply = self
            .conn
            .get_property(false, window, atom, kind, 0, 1 << 16)?
            .reply()?;
        Ok(reply.value)
    }
}

impl Layouts for X11 {
    fn list(&self) -> Result<Vec<(String, String)>> {
        let raw = self.property(self.root, "_XKB_RULES_NAMES", AtomEnum::STRING)?;
        rules_names_layouts(&raw).context("_XKB_RULES_NAMES has no layouts")
    }

    fn current(&self) -> Result<u32> {
        let state = self
            .conn
            .xkb_get_state(xkb::ID::USE_CORE_KBD.into())?
            .reply()?;
        Ok(u8::from(state.group).into())
    }

    fn activate_index(&self, index: u32) -> Result<()> {
        let group = u8::try_from(index)
            .ok()
            .filter(|g| *g < 4)
            .context("XKB has at most 4 layouts")?;
        self.conn
            .xkb_latch_lock_state(
                xkb::ID::USE_CORE_KBD.into(),
                ModMask::from(0u16),
                ModMask::from(0u16),
                true,
                xkb::Group::from(group),
                ModMask::from(0u16),
                false,
                0,
            )?
            .check()
            .context("cannot switch the XKB group")?;
        Ok(())
    }
}

impl Focus for X11 {
    fn class(&self) -> String {
        let window = self
            .property(self.root, "_NET_ACTIVE_WINDOW", AtomEnum::WINDOW)
            .ok()
            .and_then(|v| {
                v.get(..4)
                    .map(|b| u32::from_ne_bytes(b.try_into().unwrap()))
            });
        match window {
            Some(w) if w != 0 => self
                .property(w, "WM_CLASS", AtomEnum::STRING)
                .map(|v| wm_class(&v))
                .unwrap_or_default(),
            _ => String::new(),
        }
    }
}

/// Layouts from `_XKB_RULES_NAMES`: "rules\0model\0layout\0variant\0options\0".
fn rules_names_layouts(raw: &[u8]) -> Option<Vec<(String, String)>> {
    let fields: Vec<String> = raw
        .split(|&b| b == 0)
        .map(|f| String::from_utf8_lossy(f).into_owned())
        .collect();
    let layouts = fields.get(2)?;
    let variants = fields.get(3).map(String::as_str).unwrap_or("");
    let list = layout_fix_core::system::parse_lists(layouts, variants);
    (!list.is_empty()).then_some(list)
}

/// The class part of WM_CLASS ("instance\0Class\0").
fn wm_class(raw: &[u8]) -> String {
    let mut parts = raw.split(|&b| b == 0).filter(|p| !p.is_empty());
    let instance = parts.next().unwrap_or_default();
    let class = parts.next().unwrap_or(instance);
    String::from_utf8_lossy(class).into_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_rules_names() {
        let raw = b"evdev\0pc105\0us,ru,by\0,,\0grp:alt_shift_toggle\0";
        assert_eq!(
            rules_names_layouts(raw).unwrap(),
            vec![
                ("us".into(), "".into()),
                ("ru".into(), "".into()),
                ("by".into(), "".into())
            ]
        );
        assert!(rules_names_layouts(b"evdev\0pc105\0\0\0\0").is_none());
    }

    #[test]
    fn parses_wm_class() {
        assert_eq!(
            wm_class(b"xfce4-terminal\0Xfce4-terminal\0"),
            "Xfce4-terminal"
        );
        assert_eq!(wm_class(b"xterm\0"), "xterm");
        assert_eq!(wm_class(b""), "");
    }
}
