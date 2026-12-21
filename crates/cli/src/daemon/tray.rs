//! Tray icon (StatusNotifierItem): on/off switch, settings, log, quit.

use std::{
    process::{Command, Stdio},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
};

use ksni::{
    MenuItem, Status, ToolTip, Tray,
    blocking::{Handle, TrayMethods},
    menu::StandardItem,
};

use crate::log::{self, log};

pub struct LayoutTray {
    /// Shared with the daemon loop: false = hotkeys and typing are ignored.
    pub enabled: Arc<AtomicBool>,
    /// "Pause: word · Shift+Pause: phrase · ..." for the tooltip.
    pub hotkeys: String,
}

impl LayoutTray {
    fn is_enabled(&self) -> bool {
        self.enabled.load(Ordering::Relaxed)
    }
}

/// Start a detached process, ignoring its output.
fn spawn(program: &std::path::Path, args: &[&str]) {
    use std::os::unix::process::CommandExt;
    let r = Command::new(program)
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .process_group(0)
        .spawn();
    if let Err(e) = r {
        log(&format!("tray: cannot start {}: {e}", program.display()));
    }
}

fn open_settings() {
    match std::env::current_exe() {
        Ok(exe) => spawn(&exe, &["settings"]),
        Err(e) => log(&format!("tray: {e}")),
    }
}

impl Tray for LayoutTray {
    fn id(&self) -> String {
        "layout-fix".into()
    }

    fn title(&self) -> String {
        "Layout Fix".into()
    }

    fn icon_name(&self) -> String {
        "input-keyboard".into()
    }

    fn overlay_icon_name(&self) -> String {
        if self.is_enabled() {
            String::new()
        } else {
            "emblem-pause".into()
        }
    }

    fn status(&self) -> Status {
        Status::Active
    }

    fn tool_tip(&self) -> ToolTip {
        ToolTip {
            title: "Layout Fix".into(),
            description: if self.is_enabled() {
                self.hotkeys.clone()
            } else {
                "Disabled".into()
            },
            ..Default::default()
        }
    }

    /// Left click toggles on/off.
    fn activate(&mut self, _x: i32, _y: i32) {
        self.enabled.fetch_xor(true, Ordering::Relaxed);
        log(&format!("tray: enabled = {}", self.is_enabled()));
    }

    fn menu(&self) -> Vec<MenuItem<Self>> {
        vec![
            // A plain item named after the action: Plasma's tray menu does not
            // show the check mark of a checkable item reliably.
            StandardItem {
                label: if self.is_enabled() {
                    "Pause Layout Fix".into()
                } else {
                    "Resume Layout Fix".into()
                },
                icon_name: if self.is_enabled() {
                    "media-playback-pause".into()
                } else {
                    "media-playback-start".into()
                },
                activate: Box::new(|t: &mut Self| {
                    t.enabled.fetch_xor(true, Ordering::Relaxed);
                    log(&format!("tray: enabled = {}", t.is_enabled()));
                }),
                ..Default::default()
            }
            .into(),
            StandardItem {
                label: "Settings…".into(),
                icon_name: "configure".into(),
                activate: Box::new(|_: &mut Self| open_settings()),
                ..Default::default()
            }
            .into(),
            StandardItem {
                label: "Open log".into(),
                icon_name: "text-x-log".into(),
                activate: Box::new(|_: &mut Self| {
                    if let Some(p) = log::path() {
                        spawn(std::path::Path::new("xdg-open"), &[&p.to_string_lossy()]);
                    }
                }),
                ..Default::default()
            }
            .into(),
            MenuItem::Separator,
            StandardItem {
                label: "Quit".into(),
                icon_name: "application-exit".into(),
                activate: Box::new(|_: &mut Self| {
                    log("tray: quit");
                    std::process::exit(0);
                }),
                ..Default::default()
            }
            .into(),
        ]
    }
}

pub fn start(tray: LayoutTray) -> Option<Handle<LayoutTray>> {
    match tray.spawn() {
        Ok(h) => Some(h),
        Err(e) => {
            log(&format!("warning: no tray icon: {e}"));
            None
        }
    }
}

/// Tooltip text for the configured hotkeys.
pub fn describe(cfg: &layout_fix_core::Config) -> String {
    let h = &cfg.hotkeys;
    [
        (&h.word, "last word"),
        (&h.phrase, "phrase"),
        (&h.selection, "selection"),
    ]
    .into_iter()
    .filter(|(k, _)| !k.trim().is_empty())
    .map(|(k, what)| format!("{k}: {what}"))
    .collect::<Vec<_>>()
    .join("\n")
}
