//! `layout-fix settings`: a small window that edits config.toml.
//! The daemon notices the saved file by its mtime and applies it.

use std::process::Command;

use anyhow::{Result, anyhow};
use eframe::egui;
use layout_fix_core::Config;

use crate::{hotkey::Hotkey, load_set};

/// Keys offered for hotkeys. Typing keys are left out on purpose.
const KEYS: &[&str] = &[
    "Pause",
    "ScrollLock",
    "Insert",
    "Compose",
    "F1",
    "F2",
    "F3",
    "F4",
    "F5",
    "F6",
    "F7",
    "F8",
    "F9",
    "F10",
    "F11",
    "F12",
];

const SERVICE: &str = "layout-fix.service";

/// One hotkey in editable form.
#[derive(Debug, Clone, PartialEq, Eq)]
struct HotkeyEdit {
    on: bool,
    ctrl: bool,
    shift: bool,
    alt: bool,
    meta: bool,
    key: String,
}

impl HotkeyEdit {
    fn parse(s: &str) -> Self {
        let s = s.trim();
        let mut e = Self {
            on: !s.is_empty(),
            ctrl: false,
            shift: false,
            alt: false,
            meta: false,
            key: "Pause".into(),
        };
        if s.is_empty() {
            return e;
        }
        let parts: Vec<&str> = s.split('+').map(str::trim).collect();
        let (key, mods) = parts.split_last().expect("at least one part");
        for m in mods {
            match m.to_ascii_lowercase().as_str() {
                "ctrl" | "control" => e.ctrl = true,
                "shift" => e.shift = true,
                "alt" => e.alt = true,
                "meta" | "super" | "win" => e.meta = true,
                _ => {}
            }
        }
        e.key = KEYS
            .iter()
            .find(|k| k.eq_ignore_ascii_case(key))
            .map_or_else(|| key.to_string(), |k| k.to_string());
        e
    }

    fn to_config(&self) -> String {
        if !self.on {
            return String::new();
        }
        let mut parts: Vec<&str> = Vec::new();
        for (on, name) in [
            (self.ctrl, "Ctrl"),
            (self.shift, "Shift"),
            (self.alt, "Alt"),
            (self.meta, "Meta"),
        ] {
            if on {
                parts.push(name);
            }
        }
        parts.push(&self.key);
        parts.join("+")
    }
}

struct SettingsApp {
    /// What is on disk (after load or the last save).
    saved: Config,
    /// Fields edited directly; hotkeys, lists and checkboxes live below.
    cfg: Config,
    hotkeys: [HotkeyEdit; 3],
    skip_text: String,
    labels: Vec<String>,
    prefer: Vec<bool>,
    cycle: Vec<bool>,
    status: String,
    load_error: Option<String>,
    service_running: bool,
}

impl SettingsApp {
    fn new() -> Self {
        let (saved, load_error) = match Config::load() {
            Ok(c) => (c, None),
            Err(e) => (Config::default(), Some(e.to_string())),
        };
        let labels: Vec<String> = load_set(None)
            .map(|s| s.layouts.iter().map(|l| l.label()).collect())
            .unwrap_or_default();
        let mut app = Self {
            cfg: saved.clone(),
            saved,
            hotkeys: std::array::from_fn(|_| HotkeyEdit::parse("")),
            skip_text: String::new(),
            prefer: Vec::new(),
            cycle: Vec::new(),
            labels,
            status: String::new(),
            load_error,
            service_running: service_active(),
        };
        app.load_fields();
        app
    }

    /// Copy `cfg` into the editable fields.
    fn load_fields(&mut self) {
        let h = &self.cfg.hotkeys;
        self.hotkeys = [
            HotkeyEdit::parse(&h.word),
            HotkeyEdit::parse(&h.phrase),
            HotkeyEdit::parse(&h.selection),
        ];
        self.skip_text = self.cfg.selection.skip_apps.join("\n");
        let has = |list: &[String], label: &str| list.iter().any(|x| x == label);
        self.prefer = self
            .labels
            .iter()
            .map(|l| has(&self.cfg.convert.prefer, l))
            .collect();
        self.cycle = self
            .labels
            .iter()
            .map(|l| self.cfg.cycle.layouts.is_empty() || has(&self.cfg.cycle.layouts, l))
            .collect();
    }

    /// The config as it would be saved now.
    fn build(&self) -> Config {
        let mut c = self.cfg.clone();
        c.hotkeys.word = self.hotkeys[0].to_config();
        c.hotkeys.phrase = self.hotkeys[1].to_config();
        c.hotkeys.selection = self.hotkeys[2].to_config();
        c.selection.skip_apps = self
            .skip_text
            .lines()
            .map(str::trim)
            .filter(|l| !l.is_empty())
            .map(String::from)
            .collect();
        let pick = |sel: &[bool]| -> Vec<String> {
            self.labels
                .iter()
                .zip(sel)
                .filter(|&(_, &on)| on)
                .map(|(l, _)| l.clone())
                .collect()
        };
        c.convert.prefer = pick(&self.prefer);
        let cycle = pick(&self.cycle);
        // All (or none) selected is stored as "all".
        c.cycle.layouts = if cycle.len() == self.labels.len() || cycle.is_empty() {
            Vec::new()
        } else {
            cycle
        };
        c
    }

    /// Problems that block saving.
    fn problems(&self) -> Vec<String> {
        let mut out = Vec::new();
        let names = ["Last word", "Phrase", "Selection"];
        let strings: Vec<String> = self.hotkeys.iter().map(HotkeyEdit::to_config).collect();
        for (name, s) in names.iter().zip(&strings) {
            if let Err(e) = Hotkey::parse(s) {
                out.push(format!("{name}: {e}"));
            }
        }
        for i in 0..strings.len() {
            for j in i + 1..strings.len() {
                if !strings[i].is_empty() && strings[i] == strings[j] {
                    out.push(format!("{} and {} use the same key", names[i], names[j]));
                }
            }
        }
        out
    }

    fn save(&mut self) {
        let cfg = self.build();
        match write_config(&cfg) {
            Ok(()) => {
                let tray_changed = cfg.ui.tray != self.saved.ui.tray;
                self.saved = cfg.clone();
                self.cfg = cfg;
                self.load_error = None;
                self.status = if tray_changed && self.service_running {
                    systemctl("restart");
                    "Saved; the service was restarted to apply the tray setting.".into()
                } else {
                    "Saved. The service applies it within 2 seconds.".into()
                };
            }
            Err(e) => self.status = format!("Cannot save: {e:#}"),
        }
    }

    fn hotkeys_ui(&mut self, ui: &mut egui::Ui) {
        ui.heading("Hotkeys");
        egui::Grid::new("hotkeys")
            .num_columns(7)
            .spacing([10.0, 6.0])
            .show(ui, |ui| {
                let names = ["Retype last word", "Retype phrase", "Convert selection"];
                for (i, name) in names.iter().enumerate() {
                    let h = &mut self.hotkeys[i];
                    ui.checkbox(&mut h.on, *name);
                    ui.add_enabled_ui(h.on, |ui| ui.checkbox(&mut h.ctrl, "Ctrl"));
                    ui.add_enabled_ui(h.on, |ui| ui.checkbox(&mut h.shift, "Shift"));
                    ui.add_enabled_ui(h.on, |ui| ui.checkbox(&mut h.alt, "Alt"));
                    ui.add_enabled_ui(h.on, |ui| ui.checkbox(&mut h.meta, "Meta"));
                    ui.add_enabled_ui(h.on, |ui| {
                        egui::ComboBox::from_id_salt(("key", i))
                            .selected_text(h.key.clone())
                            .show_ui(ui, |ui| {
                                for k in KEYS {
                                    ui.selectable_value(&mut h.key, k.to_string(), *k);
                                }
                            });
                    });
                    ui.end_row();
                }
            });
        ui.label(
            egui::RichText::new(
                "Turn off other layout switchers and desktop shortcuts on the same keys.",
            )
            .weak(),
        );
    }

    fn layouts_ui(&mut self, ui: &mut egui::Ui) {
        if self.labels.is_empty() {
            ui.colored_label(
                ui.visuals().warn_fg_color,
                "No keyboard layouts found in the desktop settings.",
            );
            return;
        }
        ui.heading("Conversion");
        ui.label("Preferred target layouts (used when several fit):");
        ui.horizontal(|ui| {
            for (l, on) in self.labels.iter().zip(&mut self.prefer) {
                ui.checkbox(on, l);
            }
        });
        ui.label(
            egui::RichText::new(
                "Example: with us, ru, by — tick “by” to turn Latin text into Belarusian.",
            )
            .weak(),
        );

        ui.add_space(8.0);
        ui.heading("Repeated press");
        ui.checkbox(
            &mut self.cfg.cycle.enabled,
            "Pressing the hotkey again moves the text to the next layout",
        );
        ui.add_enabled_ui(self.cfg.cycle.enabled, |ui| {
            ui.horizontal(|ui| {
                ui.label("Within");
                ui.add(egui::Slider::new(&mut self.cfg.cycle.window_seconds, 3..=60).suffix(" s"));
            });
            ui.horizontal(|ui| {
                ui.label("Layouts in the cycle:");
                for (l, on) in self.labels.iter().zip(&mut self.cycle) {
                    ui.checkbox(on, l);
                }
            });
            ui.checkbox(
                &mut self.cfg.cycle.skip_identical,
                "Skip layouts that give the same text (e.g. pl after us)",
            );
        });
    }

    fn selection_ui(&mut self, ui: &mut egui::Ui) {
        ui.heading("Selection");
        ui.label("Do not convert the selection in these apps (window classes, one per line).");
        ui.label(
            egui::RichText::new("It works through Ctrl+C, which stops programs in a terminal.")
                .weak(),
        );
        egui::ScrollArea::vertical()
            .id_salt("skip")
            .max_height(110.0)
            .show(ui, |ui| {
                ui.add(
                    egui::TextEdit::multiline(&mut self.skip_text)
                        .desired_rows(5)
                        .desired_width(f32::INFINITY),
                );
            });
    }

    fn service_ui(&mut self, ui: &mut egui::Ui) {
        ui.heading("Service");
        ui.horizontal(|ui| {
            let (text, color) = if self.service_running {
                ("running", egui::Color32::from_rgb(60, 160, 80))
            } else {
                ("stopped", ui.visuals().warn_fg_color)
            };
            ui.label("Layout Fix service is");
            ui.colored_label(color, text);
            if self.service_running {
                if ui.button("Restart").clicked() {
                    systemctl("restart");
                }
                if ui.button("Stop").clicked() {
                    systemctl("stop");
                }
            } else if ui.button("Start").clicked() {
                systemctl("start");
            }
            self.service_running = service_active();
        });
        ui.checkbox(&mut self.cfg.ui.tray, "Show the tray icon");
    }
}

impl eframe::App for SettingsApp {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        egui::CentralPanel::default().show(ui, |ui| {
            if let Some(e) = &self.load_error {
                ui.colored_label(
                    ui.visuals().error_fg_color,
                    format!("The settings file has an error, showing defaults: {e}"),
                );
                ui.separator();
            }
            egui::ScrollArea::vertical()
                .id_salt("page")
                .auto_shrink([false, true])
                .max_height(ui.available_height() - 48.0)
                .show(ui, |ui| {
                    self.hotkeys_ui(ui);
                    ui.separator();
                    self.layouts_ui(ui);
                    ui.separator();
                    self.selection_ui(ui);
                    ui.separator();
                    self.service_ui(ui);
                });

            ui.separator();
            let problems = self.problems();
            let dirty = self.build() != self.saved;
            ui.horizontal(|ui| {
                if ui
                    .add_enabled(dirty && problems.is_empty(), egui::Button::new("Save"))
                    .clicked()
                {
                    self.save();
                }
                if ui.add_enabled(dirty, egui::Button::new("Revert")).clicked() {
                    self.cfg = self.saved.clone();
                    self.load_fields();
                    self.status.clear();
                }
                if ui.button("Defaults").clicked() {
                    self.cfg = Config::default();
                    self.load_fields();
                    self.status = "Defaults loaded; press Save to keep them.".into();
                }
                if let Some(p) = problems.first() {
                    ui.colored_label(ui.visuals().error_fg_color, p);
                } else if dirty {
                    ui.label("Unsaved changes");
                } else {
                    ui.label(&self.status);
                }
            });
        });
    }
}

fn write_config(cfg: &Config) -> Result<()> {
    let path = Config::path().ok_or_else(|| anyhow!("no config directory"))?;
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let text = format!(
        "# layout-fix settings, written by `layout-fix settings`.\n\
         # See `layout-fix config init` for a commented example.\n\n{}",
        cfg.to_toml()
    );
    std::fs::write(&path, text)?;
    Ok(())
}

fn service_active() -> bool {
    Command::new("systemctl")
        .args(["--user", "is-active", "--quiet", SERVICE])
        .status()
        .is_ok_and(|s| s.success())
}

fn systemctl(action: &str) {
    let _ = Command::new("systemctl")
        .args(["--user", action, SERVICE])
        .status();
}

pub fn run() -> Result<()> {
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title("Layout Fix Settings")
            .with_app_id("layout-fix-settings")
            .with_inner_size([640.0, 720.0])
            .with_min_inner_size([480.0, 400.0]),
        ..Default::default()
    };
    eframe::run_native(
        "Layout Fix Settings",
        options,
        Box::new(|_cc| Ok(Box::new(SettingsApp::new()))),
    )
    .map_err(|e| anyhow!("cannot open the settings window: {e}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hotkey_edit_roundtrip() {
        for s in ["Pause", "Shift+Pause", "Ctrl+Pause", "Ctrl+Alt+F12", ""] {
            assert_eq!(HotkeyEdit::parse(s).to_config(), s);
        }
        // Case and spacing are normalized; unknown keys are kept as typed.
        assert_eq!(
            HotkeyEdit::parse("ctrl + scrolllock").to_config(),
            "Ctrl+ScrollLock"
        );
        assert_eq!(HotkeyEdit::parse("Meta+Home").to_config(), "Meta+Home");
    }
}
