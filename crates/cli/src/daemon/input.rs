//! Reading all keyboards and mice without grabbing them. Devices are
//! rescanned periodically, so replugging and resume are picked up.

use std::{
    collections::HashSet,
    path::PathBuf,
    sync::{Arc, Mutex, mpsc::Sender},
    thread,
    time::Duration,
};

use evdev::{Device, EventType, KeyCode};

use crate::log::log;

#[derive(Debug, Clone, Copy)]
pub enum Input {
    /// Keyboard key: evdev code, value 0 up / 1 down / 2 repeat.
    Key { code: u16, value: i32 },
    /// A mouse button was pressed: the cursor may have moved.
    Click,
}

/// Synthetic devices whose keys must not count as typing.
const IGNORED: [&str; 3] = [
    "layout-fix virtual keyboard",
    "ydotoold virtual device",
    "Easy Switcher virtual input device",
];
const RESCAN: Duration = Duration::from_secs(2);

fn is_relevant(d: &Device) -> bool {
    if d.name().is_some_and(|n| IGNORED.contains(&n)) {
        return false;
    }
    d.supported_keys().is_some_and(|k| {
        (k.contains(KeyCode::KEY_A) && k.contains(KeyCode::KEY_SPACE))
            || k.contains(KeyCode::BTN_LEFT)
    })
}

/// Start the scanner; every relevant device gets a reader thread.
pub fn spawn(tx: Sender<Input>) {
    let open: Arc<Mutex<HashSet<PathBuf>>> = Arc::default();
    thread::spawn(move || {
        loop {
            for (path, dev) in evdev::enumerate() {
                if !is_relevant(&dev) || !open.lock().unwrap().insert(path.clone()) {
                    continue;
                }
                log(&format!(
                    "input: + {} ({})",
                    dev.name().unwrap_or("?"),
                    path.display()
                ));
                let (tx, open) = (tx.clone(), open.clone());
                thread::spawn(move || {
                    read_device(dev, &tx);
                    open.lock().unwrap().remove(&path);
                    log(&format!("input: - {}", path.display()));
                });
            }
            thread::sleep(RESCAN);
        }
    });
}

fn read_device(mut dev: Device, tx: &Sender<Input>) {
    while let Ok(events) = dev.fetch_events() {
        for e in events {
            if e.event_type() != EventType::KEY {
                continue;
            }
            let code = e.code();
            // 0x100..0x160: BTN_MISC .. KEY_OK, i.e. mouse/joystick buttons.
            let msg = if (0x100..0x160).contains(&code) {
                if e.value() != 1 {
                    continue;
                }
                Input::Click
            } else {
                Input::Key {
                    code,
                    value: e.value(),
                }
            };
            if tx.send(msg).is_err() {
                return;
            }
        }
    }
}
