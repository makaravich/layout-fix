//! `layout-fix daemon`: watches the keyboards, remembers what was typed and
//! on a hotkey retypes the last word / phrase in another layout, or
//! converts the selected text. One persistent virtual keyboard, so actions
//! do not wait for the compositor to accept a new device.

mod buffer;
mod input;
mod tray;

use std::{
    collections::HashSet,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
        mpsc,
    },
    thread::sleep,
    time::{Duration, Instant, SystemTime},
};

use anyhow::Result;
use evdev::KeyCode;
use layout_fix_backends::{
    clipboard,
    desktop::{self, Focus, Kind, Layouts},
    gnome,
    keys::{self, VirtualKeyboard},
};
use layout_fix_core::{Config, KeyPos, LayoutSet};

use buffer::{Buffer, Typed, is_printable};
use input::Input;
use tray::LayoutTray;

use crate::hotkey::{Hotkey, Mods};

use crate::{
    log::{self, log},
    selection,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Action {
    Word,
    Phrase,
    Selection,
}

/// The last retype, to continue the layout cycle on a repeated press.
struct LastRetype {
    action: Action,
    at: Instant,
}

/// How often the config file's mtime is checked.
const CONFIG_CHECK: Duration = Duration::from_secs(2);

struct Daemon {
    set: LayoutSet,
    cfg: Config,
    cfg_mtime: Option<SystemTime>,
    cfg_checked: Instant,
    hotkeys: Vec<(Hotkey, Action)>,
    kbd: VirtualKeyboard,
    kind: Kind,
    layouts: Option<Box<dyn Layouts>>,
    focus: Option<Box<dyn Focus>>,
    /// Off switch from the tray: ignore hotkeys and typing.
    enabled: Arc<AtomicBool>,
    tray: Option<ksni::blocking::Handle<LayoutTray>>,
    held: HashSet<u16>,
    buffer: Buffer,
    last: Option<LastRetype>,
}

pub fn run(set: LayoutSet, cfg: Config) -> Result<()> {
    let kind = Kind::detect();
    log(&format!(
        "daemon: desktop {}, clipboard via {}",
        kind.name(),
        clipboard::backend_name()
    ));
    if kind == Kind::Gnome {
        match gnome::install_extension() {
            Ok(gnome::Install::Running) => {}
            Ok(gnome::Install::NeedsRelogin) => {
                log("GNOME: Layout Fix extension installed, active after the next login");
                notify(
                    "Log out and back in once: GNOME loads the Layout Fix \
                     extension at login. Until then layouts cannot be switched.",
                );
            }
            Err(e) => log(&format!("GNOME: cannot install the extension: {e:#}")),
        }
    }

    let layouts = connect_layouts(kind);
    if let Some(l) = &layouts
        && let Ok(list) = l.list()
    {
        let ours: Vec<(String, String)> = set
            .layouts
            .iter()
            .map(|l| (l.name.clone(), l.variant.clone()))
            .collect();
        if list != ours {
            log(&format!(
                "warning: desktop layouts {list:?} differ from {ours:?}"
            ));
        }
    }
    let focus = connect_focus(kind);

    let enabled = Arc::new(AtomicBool::new(true));
    let tray = cfg
        .ui
        .tray
        .then(|| {
            tray::start(LayoutTray {
                enabled: enabled.clone(),
                hotkeys: tray::describe(&cfg),
            })
        })
        .flatten();

    let mut d = Daemon {
        kind,
        layouts,
        focus,
        enabled,
        tray,
        hotkeys: parse_hotkeys(&cfg),
        cfg_mtime: config_mtime(),
        cfg_checked: Instant::now(),
        set,
        cfg,
        kbd: VirtualKeyboard::new()?,
        held: HashSet::new(),
        buffer: Buffer::default(),
        last: None,
    };
    log(&format!(
        "daemon: started, layouts {:?}",
        d.set.layouts.iter().map(|l| l.label()).collect::<Vec<_>>()
    ));

    let (tx, rx) = mpsc::channel();
    input::spawn(tx);
    for ev in rx {
        d.handle(ev);
    }
    Ok(())
}

fn parse_hotkeys(cfg: &Config) -> Vec<(Hotkey, Action)> {
    let h = &cfg.hotkeys;
    [
        (&h.word, Action::Word),
        (&h.phrase, Action::Phrase),
        (&h.selection, Action::Selection),
    ]
    .into_iter()
    .filter_map(|(s, a)| match Hotkey::parse(s) {
        Ok(Some(k)) => Some((k, a)),
        Ok(None) => None,
        Err(e) => {
            log(&format!("config: {e:#}"));
            None
        }
    })
    .collect()
}

fn config_mtime() -> Option<SystemTime> {
    std::fs::metadata(Config::path()?).ok()?.modified().ok()
}

impl Daemon {
    fn mods(&self) -> Mods {
        let any = |codes: &[KeyCode]| codes.iter().any(|c| self.held.contains(&c.code()));
        Mods {
            ctrl: any(&[KeyCode::KEY_LEFTCTRL, KeyCode::KEY_RIGHTCTRL]),
            shift: any(&[KeyCode::KEY_LEFTSHIFT, KeyCode::KEY_RIGHTSHIFT]),
            // Right Alt is AltGr (third level), not a shortcut modifier.
            alt: any(&[KeyCode::KEY_LEFTALT]),
            meta: any(&[KeyCode::KEY_LEFTMETA, KeyCode::KEY_RIGHTMETA]),
        }
    }

    fn altgr(&self) -> bool {
        self.held.contains(&KeyCode::KEY_RIGHTALT.code())
    }

    /// Typing invalidates the cycle state.
    fn touched(&mut self) {
        self.last = None;
    }

    fn reload_config_if_changed(&mut self) {
        if self.cfg_checked.elapsed() < CONFIG_CHECK {
            return;
        }
        self.cfg_checked = Instant::now();
        let mtime = config_mtime();
        if mtime == self.cfg_mtime {
            return;
        }
        self.cfg_mtime = mtime;
        match Config::load() {
            Ok(cfg) => {
                self.hotkeys = parse_hotkeys(&cfg);
                if let Some(t) = &self.tray {
                    let text = tray::describe(&cfg);
                    t.update(|t| t.hotkeys = text);
                }
                self.cfg = cfg;
                log("config: reloaded");
            }
            Err(e) => log(&format!("config: {e}; keeping the previous settings")),
        }
    }

    fn handle(&mut self, ev: Input) {
        let (code, value) = match ev {
            Input::Click => {
                self.buffer.clear();
                self.touched();
                return;
            }
            Input::Key { code, value } => (code, value),
        };
        if is_modifier(code) {
            if value == 0 {
                self.held.remove(&code);
            } else {
                self.held.insert(code);
            }
            return;
        }
        if value == 0 {
            return;
        }
        if !self.enabled.load(Ordering::Relaxed) {
            self.buffer.clear();
            self.touched();
            return;
        }
        self.reload_config_if_changed();

        let mods = self.mods();
        let hit = self
            .hotkeys
            .iter()
            .find(|(h, _)| h.key.code() == code && h.mods == mods)
            .map(|&(_, a)| a);
        if let Some(action) = hit {
            if value == 1 {
                self.act(action);
            }
            return;
        }

        if mods.ctrl || mods.alt || mods.meta {
            // A shortcut: the text or the cursor may change in unknown ways.
            self.buffer.clear();
        } else if code == KeyCode::KEY_BACKSPACE.code() {
            self.buffer.backspace();
        } else if is_printable(code) {
            let level = u32::from(mods.shift) | (u32::from(self.altgr()) << 1);
            self.buffer.push(Typed { code, level });
        } else if !is_neutral(code) {
            // Enter, Tab, arrows, Home, Delete...: the cursor moved.
            self.buffer.clear();
        }
        self.touched();
    }

    fn act(&mut self, action: Action) {
        if !keys::wait_modifiers_released(Duration::from_secs(2)) {
            log("modifiers still held, continuing anyway");
        }
        let result = match action {
            Action::Selection => {
                // The desktop may not have been ready when the daemon started.
                if self.focus.is_none() {
                    self.focus = connect_focus(self.kind);
                }
                let class = self.focus.as_ref().map(|f| f.class());
                if let Some(class) = &class
                    && self.cfg.selection.skips(class)
                {
                    log(&format!(
                        "Selection: skipped in {class} (selection.skip_apps)"
                    ));
                    return;
                }
                let r = selection::run(
                    &self.set,
                    &self.cfg,
                    None,
                    self.layouts.as_deref(),
                    &mut self.kbd,
                );
                // Nothing selected leaves the text alone: keep what was typed,
                // so Pause / Shift+Pause still work right after.
                if !matches!(r, Ok(false)) {
                    self.buffer.clear();
                    self.last = None;
                }
                r.map(|_| ())
            }
            Action::Word | Action::Phrase => self.retype(action),
        };
        if let Err(e) = result {
            log(&format!("{action:?}: {e:#}"));
        }
    }

    /// Erase the last word / phrase and type the same keys in another layout.
    fn retype(&mut self, action: Action) -> Result<()> {
        let start = match action {
            Action::Word => self.buffer.last_word_start(),
            _ => self.buffer.phrase_start(),
        };
        let Some(start) = start else {
            log(&format!("{action:?}: nothing typed"));
            return Ok(());
        };
        let seg: Vec<Typed> = self.buffer.keys()[start..].to_vec();
        let keypos: Vec<KeyPos> = seg
            .iter()
            .map(|t| (u32::from(t.code) + 8, t.level))
            .collect();

        if self.layouts.is_none() {
            self.layouts = connect_layouts(self.kind);
        }
        let Some(layouts) = &self.layouts else {
            anyhow::bail!("cannot switch layouts on {}", self.kind.name());
        };
        let current = layouts.current()? as usize;
        if current >= self.set.layouts.len() {
            anyhow::bail!("desktop layout #{current} is not in the layout list");
        }

        let window = Duration::from_secs(self.cfg.cycle.window_seconds);
        let cycling = self.cfg.cycle.enabled
            && self
                .last
                .as_ref()
                .is_some_and(|l| l.action == action && l.at.elapsed() <= window);
        let set = &self.set;
        let target = if cycling {
            self.cfg
                .next_in_ring(set, current, |i| set.text_for_keys(i, &keypos))
        } else {
            self.cfg.target_for(set, current)
        };
        let Some(target) = target else {
            log(&format!("{action:?}: no layout to switch to"));
            return Ok(());
        };
        log(&format!(
            "{action:?}: {} ({}) -> {} ({})",
            log::text(&set.text_for_keys(current, &keypos)),
            set.layouts[current].label(),
            log::text(&set.text_for_keys(target, &keypos)),
            set.layouts[target].label(),
        ));

        self.kbd.tap(KeyCode::KEY_BACKSPACE, seg.len())?;
        layouts.activate_index(target as u32)?;
        sleep(selection::LAYOUT_SETTLE);
        for t in &seg {
            self.kbd.type_key(KeyCode::new(t.code), t.level)?;
        }
        // The buffer still holds the same keys, now shown in `target`.
        self.last = Some(LastRetype {
            action,
            at: Instant::now(),
        });
        Ok(())
    }
}

fn is_modifier(code: u16) -> bool {
    [
        KeyCode::KEY_LEFTCTRL,
        KeyCode::KEY_RIGHTCTRL,
        KeyCode::KEY_LEFTSHIFT,
        KeyCode::KEY_RIGHTSHIFT,
        KeyCode::KEY_LEFTALT,
        KeyCode::KEY_RIGHTALT,
        KeyCode::KEY_LEFTMETA,
        KeyCode::KEY_RIGHTMETA,
    ]
    .iter()
    .any(|k| k.code() == code)
}

/// Keys that neither type nor move the cursor.
fn is_neutral(code: u16) -> bool {
    [
        KeyCode::KEY_CAPSLOCK,
        KeyCode::KEY_NUMLOCK,
        KeyCode::KEY_SCROLLLOCK,
        KeyCode::KEY_PAUSE,
        KeyCode::KEY_COMPOSE,
    ]
    .iter()
    .any(|k| k.code() == code)
}

fn connect_layouts(kind: Kind) -> Option<Box<dyn Layouts>> {
    desktop::layouts(kind)
        .inspect_err(|e| log(&format!("warning: layouts will not switch: {e:#}")))
        .ok()
}

fn connect_focus(kind: Kind) -> Option<Box<dyn Focus>> {
    desktop::focus(kind)
        .inspect_err(|e| log(&format!("warning: cannot track the focused app: {e:#}")))
        .ok()
}

/// A desktop notification; best effort.
fn notify(text: &str) {
    let _ = std::process::Command::new("notify-send")
        .args([
            "-a",
            "Layout Fix",
            "-i",
            "input-keyboard",
            "Layout Fix",
            text,
        ])
        .spawn();
}
