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
    kde::KdeLayouts,
    keys::{self, VirtualKeyboard},
    kwin::ActiveWindow,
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
    kde: Option<KdeLayouts>,
    active_window: Option<ActiveWindow>,
    /// Off switch from the tray: ignore hotkeys and typing.
    enabled: Arc<AtomicBool>,
    tray: Option<ksni::blocking::Handle<LayoutTray>>,
    held: HashSet<u16>,
    buffer: Buffer,
    last: Option<LastRetype>,
}

pub fn run(set: LayoutSet, cfg: Config) -> Result<()> {
    let kde = KdeLayouts::connect().ok();
    match kde.as_ref().map(|k| k.list()) {
        Some(Ok(list)) => {
            let ours: Vec<(String, String)> = set
                .layouts
                .iter()
                .map(|l| (l.name.clone(), l.variant.clone()))
                .collect();
            if list != ours {
                log(&format!(
                    "warning: Plasma layouts {list:?} differ from {ours:?}"
                ));
            }
        }
        _ => log("warning: Plasma keyboard service not found, layouts will not switch"),
    }

    let active_window = match ActiveWindow::start() {
        Ok(a) => Some(a),
        Err(e) => {
            log(&format!("warning: cannot track the focused app: {e:#}"));
            None
        }
    };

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
        active_window,
        enabled,
        tray,
        hotkeys: parse_hotkeys(&cfg),
        cfg_mtime: config_mtime(),
        cfg_checked: Instant::now(),
        set,
        cfg,
        kbd: VirtualKeyboard::new()?,
        kde,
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
                // KWin may not have been ready when the daemon started.
                if self.active_window.is_none() {
                    self.active_window = ActiveWindow::start()
                        .inspect_err(|e| log(&format!("focused app tracking: {e:#}")))
                        .ok();
                }
                let class = self.active_window.as_ref().map(ActiveWindow::class);
                if let Some(class) = &class
                    && self.cfg.selection.skips(class)
                {
                    log(&format!(
                        "Selection: skipped in {class} (selection.skip_apps)"
                    ));
                    return;
                }
                let r = selection::run(&self.set, &self.cfg, None, &mut self.kbd);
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

        let Some(kde) = &self.kde else {
            anyhow::bail!("layout switching needs Plasma");
        };
        let current = kde.current()? as usize;
        if current >= self.set.layouts.len() {
            anyhow::bail!("Plasma layout #{current} is not in the layout list");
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
        kde.activate_index(target as u32)?;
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
