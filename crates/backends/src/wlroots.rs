//! Sway and Hyprland, through their IPC sockets.
//!
//! Sway: i3 IPC (`get_inputs`, `xkb_switch_layout`, `get_tree`). It names
//! layouts by description ("English (US)"), mapped back to codes through
//! the XKB registry.
//! Hyprland: `hyprctl`'s socket (`j/devices`, `switchxkblayout`,
//! `j/activewindow`).

use std::{
    env,
    io::{Read, Write},
    os::unix::net::UnixStream,
    path::{Path, PathBuf},
    time::Duration,
};

use anyhow::{Context, Result, bail};
use layout_fix_core::{registry, system};
use serde_json::Value;

use crate::desktop::{Focus, Layouts};

const IO_TIMEOUT: Duration = Duration::from_secs(2);

fn runtime_dir() -> Option<PathBuf> {
    env::var_os("XDG_RUNTIME_DIR").map(PathBuf::from)
}

/// The most recently modified entry of `dir` that `pick` accepts.
fn newest(dir: &Path, pick: impl Fn(&Path) -> Option<PathBuf>) -> Option<PathBuf> {
    std::fs::read_dir(dir)
        .ok()?
        .flatten()
        .filter_map(|e| pick(&e.path()))
        .max_by_key(|p| p.metadata().and_then(|m| m.modified()).ok())
}

fn connect(path: &Path) -> Result<UnixStream> {
    let s = UnixStream::connect(path)
        .with_context(|| format!("cannot connect to {}", path.display()))?;
    s.set_read_timeout(Some(IO_TIMEOUT))?;
    s.set_write_timeout(Some(IO_TIMEOUT))?;
    Ok(s)
}

// ---------------------------------------------------------------- Sway

const RUN_COMMAND: u32 = 0;
const GET_TREE: u32 = 4;
const GET_INPUTS: u32 = 100;

pub struct Sway {
    socket: PathBuf,
}

impl Sway {
    /// $SWAYSOCK, or the newest sway-ipc socket in the runtime dir (a
    /// systemd service may not have the variable).
    pub fn socket() -> Option<PathBuf> {
        if let Some(s) = env::var_os("SWAYSOCK") {
            return Some(PathBuf::from(s));
        }
        newest(&runtime_dir()?, |p| {
            let name = p.file_name()?.to_str()?;
            (name.starts_with("sway-ipc.") && name.ends_with(".sock")).then(|| p.to_path_buf())
        })
    }

    pub fn connect() -> Result<Self> {
        let socket = Self::socket().context("no Sway IPC socket (is Sway running?)")?;
        let sway = Self { socket };
        sway.request(GET_INPUTS, "")?;
        Ok(sway)
    }

    fn request(&self, kind: u32, payload: &str) -> Result<Value> {
        let mut s = connect(&self.socket)?;
        let mut msg = b"i3-ipc".to_vec();
        msg.extend((payload.len() as u32).to_ne_bytes());
        msg.extend(kind.to_ne_bytes());
        msg.extend(payload.as_bytes());
        s.write_all(&msg)?;
        let mut head = [0u8; 14];
        s.read_exact(&mut head)?;
        if &head[..6] != b"i3-ipc" {
            bail!("not a Sway IPC reply");
        }
        let len = u32::from_ne_bytes(head[6..10].try_into()?) as usize;
        let mut body = vec![0u8; len];
        s.read_exact(&mut body)?;
        Ok(serde_json::from_slice(&body)?)
    }

    /// The keyboard whose layouts we follow: the one with the most layouts,
    /// preferring physical ones.
    fn keyboard(&self) -> Result<Value> {
        let inputs = self.request(GET_INPUTS, "")?;
        sway_keyboard(&inputs).context("Sway reports no keyboard with layouts")
    }
}

fn sway_keyboard(inputs: &Value) -> Option<Value> {
    inputs
        .as_array()?
        .iter()
        .filter(|i| i["type"] == "keyboard")
        .filter(|i| {
            i["xkb_layout_names"]
                .as_array()
                .is_some_and(|a| !a.is_empty())
        })
        .max_by_key(|i| {
            let n = i["xkb_layout_names"].as_array().map_or(0, Vec::len);
            let virt = i["name"].as_str().is_some_and(is_virtual_name);
            (n, !virt)
        })
        .cloned()
}

fn is_virtual_name(name: &str) -> bool {
    let n = name.to_ascii_lowercase();
    n.contains("virtual") || n.contains("layout-fix") || n.contains("ydotool")
}

impl Layouts for Sway {
    fn list(&self) -> Result<Vec<(String, String)>> {
        let kb = self.keyboard()?;
        kb["xkb_layout_names"]
            .as_array()
            .into_iter()
            .flatten()
            .map(|d| {
                let d = d.as_str().unwrap_or_default();
                registry::by_description(d)
                    .with_context(|| format!("unknown layout description {d:?}"))
            })
            .collect()
    }

    fn current(&self) -> Result<u32> {
        let kb = self.keyboard()?;
        kb["xkb_active_layout_index"]
            .as_u64()
            .map(|i| i as u32)
            .context("Sway did not report the active layout")
    }

    fn activate_index(&self, index: u32) -> Result<()> {
        let reply = self.request(
            RUN_COMMAND,
            &format!("input type:keyboard xkb_switch_layout {index}"),
        )?;
        let ok = reply
            .as_array()
            .is_some_and(|a| !a.is_empty() && a.iter().all(|r| r["success"] == true));
        if !ok {
            bail!("Sway refused to switch the layout: {reply}");
        }
        Ok(())
    }
}

impl Focus for Sway {
    fn class(&self) -> String {
        self.request(GET_TREE, "")
            .ok()
            .and_then(|tree| sway_focused(&tree))
            .unwrap_or_default()
    }
}

/// app_id of the focused window (Wayland apps), or its X11 class.
fn sway_focused(node: &Value) -> Option<String> {
    if node["focused"] == true
        && (node["app_id"].is_string() || node["window_properties"].is_object())
    {
        return node["app_id"]
            .as_str()
            .or_else(|| node["window_properties"]["class"].as_str())
            .map(String::from);
    }
    ["nodes", "floating_nodes"]
        .iter()
        .flat_map(|k| node[k].as_array().into_iter().flatten())
        .find_map(sway_focused)
}

// ------------------------------------------------------------ Hyprland

pub struct Hyprland {
    socket: PathBuf,
}

impl Hyprland {
    /// $XDG_RUNTIME_DIR/hypr/$HYPRLAND_INSTANCE_SIGNATURE/.socket.sock, or
    /// the newest instance when the variable is missing.
    pub fn socket() -> Option<PathBuf> {
        let base = runtime_dir()?.join("hypr");
        if let Some(sig) = env::var_os("HYPRLAND_INSTANCE_SIGNATURE") {
            return Some(base.join(sig).join(".socket.sock"));
        }
        newest(&base, |p| {
            let s = p.join(".socket.sock");
            s.exists().then_some(s)
        })
    }

    pub fn connect() -> Result<Self> {
        let socket = Self::socket().context("no Hyprland socket (is Hyprland running?)")?;
        let h = Self { socket };
        h.request("j/version")?;
        Ok(h)
    }

    fn request(&self, cmd: &str) -> Result<String> {
        let mut s = connect(&self.socket)?;
        s.write_all(cmd.as_bytes())?;
        let mut out = String::new();
        s.read_to_string(&mut out)?;
        Ok(out)
    }

    fn json(&self, cmd: &str) -> Result<Value> {
        let text = self.request(cmd)?;
        serde_json::from_str(&text).with_context(|| format!("unexpected reply to {cmd}"))
    }

    fn keyboard(&self) -> Result<Value> {
        let devices = self.json("j/devices")?;
        hypr_keyboard(&devices).context("Hyprland reports no keyboard")
    }
}

/// The main keyboard, else the first physical one.
fn hypr_keyboard(devices: &Value) -> Option<Value> {
    let kbs = devices["keyboards"].as_array()?;
    kbs.iter()
        .find(|k| k["main"] == true)
        .or_else(|| {
            kbs.iter()
                .find(|k| !k["name"].as_str().is_some_and(is_virtual_name))
        })
        .or(kbs.first())
        .cloned()
}

fn hypr_layouts(kb: &Value) -> Vec<(String, String)> {
    system::parse_lists(
        kb["layout"].as_str().unwrap_or_default(),
        kb["variant"].as_str().unwrap_or_default(),
    )
}

impl Layouts for Hyprland {
    fn list(&self) -> Result<Vec<(String, String)>> {
        let list = hypr_layouts(&self.keyboard()?);
        if list.is_empty() {
            bail!("Hyprland reports no layouts");
        }
        Ok(list)
    }

    fn current(&self) -> Result<u32> {
        let kb = self.keyboard()?;
        hypr_active_index(&kb).context("cannot tell Hyprland's active layout")
    }

    fn activate_index(&self, index: u32) -> Result<()> {
        let reply = self.request(&format!("switchxkblayout all {index}"))?;
        if reply.trim() == "ok" {
            return Ok(());
        }
        // Older Hyprland: no "all", switch each keyboard by name.
        let devices = self.json("j/devices")?;
        let mut done = false;
        for kb in devices["keyboards"].as_array().into_iter().flatten() {
            if let Some(name) = kb["name"].as_str()
                && self
                    .request(&format!("switchxkblayout {name} {index}"))?
                    .trim()
                    == "ok"
            {
                done = true;
            }
        }
        if !done {
            bail!("Hyprland refused to switch the layout: {}", reply.trim());
        }
        Ok(())
    }
}

/// Index of the active layout: `active_layout_index` where reported,
/// otherwise found by matching `active_keymap` (a description).
fn hypr_active_index(kb: &Value) -> Option<u32> {
    if let Some(i) = kb["active_layout_index"].as_u64() {
        return Some(i as u32);
    }
    let active = kb["active_keymap"].as_str()?;
    hypr_layouts(kb)
        .iter()
        .position(|(l, v)| registry::description(l, v).as_deref() == Some(active))
        .map(|i| i as u32)
}

impl Focus for Hyprland {
    fn class(&self) -> String {
        self.json("j/activewindow")
            .ok()
            .and_then(|w| w["class"].as_str().map(String::from))
            .unwrap_or_default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn sway_picks_keyboard_and_focus() {
        let inputs = json!([
            {"name": "Power Button", "type": "keyboard", "xkb_layout_names": ["English (US)"]},
            {"name": "layout-fix virtual keyboard", "type": "keyboard",
             "xkb_layout_names": ["English (US)", "Russian"], "xkb_active_layout_index": 0},
            {"name": "USB Keyboard", "type": "keyboard",
             "xkb_layout_names": ["English (US)", "Russian"], "xkb_active_layout_index": 1},
            {"name": "Mouse", "type": "pointer"}
        ]);
        assert_eq!(sway_keyboard(&inputs).unwrap()["name"], "USB Keyboard");

        let tree = json!({"nodes": [{"nodes": [
            {"focused": false, "app_id": "kitty"},
            {"focused": true, "app_id": null, "window_properties": {"class": "Gimp"}}
        ]}], "floating_nodes": []});
        assert_eq!(sway_focused(&tree).as_deref(), Some("Gimp"));
    }

    #[test]
    fn hyprland_keyboard_and_index() {
        let devices = json!({"keyboards": [
            {"name": "virtual-1", "layout": "us", "variant": ""},
            {"name": "at-kbd", "layout": "us,ru", "variant": ",", "main": true,
             "active_keymap": "Russian"}
        ]});
        let kb = hypr_keyboard(&devices).unwrap();
        assert_eq!(kb["name"], "at-kbd");
        assert_eq!(
            hypr_layouts(&kb),
            vec![("us".into(), "".into()), ("ru".into(), "".into())]
        );
        assert_eq!(
            hypr_active_index(&json!({"layout": "us,ru", "active_layout_index": 1})),
            Some(1)
        );
        if registry::description("ru", "").is_some() {
            assert_eq!(hypr_active_index(&kb), Some(1));
        }
    }
}
