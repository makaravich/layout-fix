//! Synthetic key presses through a uinput virtual keyboard.
//! Needs write access to /dev/uinput (the `input` group on most distros).

use std::{thread::sleep, time::Duration};

use anyhow::{Context, Result};
use evdev::{AttributeSet, EventType, InputEvent, KeyCode, uinput::VirtualDevice};

pub use evdev::KeyCode as Key;

/// Time for the compositor to start accepting events from a new device.
/// Measured on KWin 6.6: events are dropped for ~900 ms after creation.
const DEVICE_SETTLE: Duration = Duration::from_millis(1100);
/// Gap between synthetic events, so apps see a normal key sequence.
const KEY_GAP: Duration = Duration::from_millis(8);

pub struct VirtualKeyboard {
    dev: VirtualDevice,
    created: std::time::Instant,
}

impl VirtualKeyboard {
    /// Create the device with every standard key. Create it early: the first
    /// `chord` waits until the compositor has had time to pick it up.
    pub fn new() -> Result<Self> {
        let keys: AttributeSet<KeyCode> = (1..=248).map(KeyCode::new).collect();
        let dev = VirtualDevice::builder()
            .context("cannot open /dev/uinput (is the user in the `input` group?)")?
            .name("layout-fix virtual keyboard")
            .with_keys(&keys)?
            .build()
            .context("cannot create the virtual keyboard")?;
        Ok(Self {
            dev,
            created: std::time::Instant::now(),
        })
    }

    fn send(&mut self, key: KeyCode, value: i32) -> Result<()> {
        self.dev
            .emit(&[InputEvent::new(EventType::KEY.0, key.code(), value)])?;
        sleep(KEY_GAP);
        Ok(())
    }

    fn settle(&self) {
        if let Some(left) = DEVICE_SETTLE.checked_sub(self.created.elapsed()) {
            sleep(left);
        }
    }

    /// Tap `key` `times` times.
    pub fn tap(&mut self, key: KeyCode, times: usize) -> Result<()> {
        self.settle();
        for _ in 0..times {
            self.send(key, 1)?;
            self.send(key, 0)?;
        }
        Ok(())
    }

    /// Type `key` on a shift level: 1 = Shift, 2 = AltGr, 3 = both.
    pub fn type_key(&mut self, key: KeyCode, level: u32) -> Result<()> {
        self.settle();
        let mods: Vec<KeyCode> = [(1, KeyCode::KEY_LEFTSHIFT), (2, KeyCode::KEY_RIGHTALT)]
            .into_iter()
            .filter(|&(bit, _)| level & bit != 0)
            .map(|(_, k)| k)
            .collect();
        for &m in &mods {
            self.send(m, 1)?;
        }
        self.send(key, 1)?;
        self.send(key, 0)?;
        for &m in mods.iter().rev() {
            self.send(m, 0)?;
        }
        Ok(())
    }

    /// Tap `key` `times` times while `modifier` is held (Shift+Left x N).
    pub fn repeat_with(&mut self, modifier: KeyCode, key: KeyCode, times: usize) -> Result<()> {
        self.settle();
        self.send(modifier, 1)?;
        for _ in 0..times {
            self.send(key, 1)?;
            self.send(key, 0)?;
        }
        self.send(modifier, 0)
    }

    /// Press keys in order, release in reverse: `chord(&[LEFTCTRL, V])`.
    pub fn chord(&mut self, keys: &[KeyCode]) -> Result<()> {
        self.settle();
        for &k in keys {
            self.send(k, 1)?;
        }
        for &k in keys.iter().rev() {
            self.send(k, 0)?;
        }
        Ok(())
    }
}

const MODIFIERS: [KeyCode; 8] = [
    KeyCode::KEY_LEFTCTRL,
    KeyCode::KEY_RIGHTCTRL,
    KeyCode::KEY_LEFTSHIFT,
    KeyCode::KEY_RIGHTSHIFT,
    KeyCode::KEY_LEFTALT,
    KeyCode::KEY_RIGHTALT,
    KeyCode::KEY_LEFTMETA,
    KeyCode::KEY_RIGHTMETA,
];

/// Wait until no modifier is physically held on any keyboard, so synthetic
/// Ctrl+V is not merged with the hotkey's modifiers. Returns false on timeout.
pub fn wait_modifiers_released(timeout: Duration) -> bool {
    let start = std::time::Instant::now();
    let keyboards: Vec<evdev::Device> = evdev::enumerate()
        .map(|(_, d)| d)
        .filter(|d| {
            d.supported_keys()
                .is_some_and(|k| k.contains(KeyCode::KEY_LEFTCTRL) && k.contains(KeyCode::KEY_A))
        })
        .collect();
    loop {
        let held = keyboards.iter().any(|d| {
            d.get_key_state()
                .is_ok_and(|s| MODIFIERS.iter().any(|&m| s.contains(m)))
        });
        if !held {
            return true;
        }
        if start.elapsed() > timeout {
            return false;
        }
        sleep(Duration::from_millis(10));
    }
}
