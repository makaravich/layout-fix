//! Convert the selected text of the focused window: Ctrl+C with a clipboard
//! marker, convert, Ctrl+V, restore the clipboard. Repeated presses cycle
//! the text through the layouts.

use std::{thread::sleep, time::Duration};

use anyhow::Result;
use layout_fix_backends::{
    clipboard::{self, Snapshot},
    desktop::Layouts,
    keys::{self, Key, VirtualKeyboard},
};
use layout_fix_core::{Config, LayoutSet, Script};

use crate::{
    log::{self, log},
    state::LastConversion,
};

/// Time the target app gets to read the clipboard after Ctrl+V.
const PASTE_SETTLE: Duration = Duration::from_millis(300);
/// How long to wait for the app to put the selection into the clipboard.
const COPY_TIMEOUT: Duration = Duration::from_millis(600);
/// Time for apps to receive a layout change before shortcuts are sent.
pub const LAYOUT_SETTLE: Duration = Duration::from_millis(60);

/// Target layout for `text`: explicit `to`, else the config's preference.
pub fn pick_target(set: &LayoutSet, cfg: &Config, text: &str, to: Option<usize>) -> Option<usize> {
    to.or_else(|| {
        set.detect_source(text)
            .and_then(|from| cfg.target_for(set, from))
    })
}

/// Selected text -> converted text, typed over the selection via the
/// clipboard (Ctrl+V); the previous clipboard is restored afterwards.
/// `to` overrides the target layout. Returns whether the text was replaced.
pub fn run(
    set: &LayoutSet,
    cfg: &Config,
    to: Option<usize>,
    layouts: Option<&dyn Layouts>,
    kbd: &mut VirtualKeyboard,
) -> Result<bool> {
    let r = run_inner(set, cfg, to, layouts, kbd);
    if let Err(e) = &r {
        log(&format!("selection error: {e:#}"));
    }
    r
}

fn run_inner(
    set: &LayoutSet,
    cfg: &Config,
    to: Option<usize>,
    kde: Option<&dyn Layouts>,
    kbd: &mut VirtualKeyboard,
) -> Result<bool> {
    log("selection: start");
    let original_layout = kde.and_then(|k| k.current().ok());

    let saved = Snapshot::take().unwrap_or_default();
    log(&format!("saved clipboard: {} types", saved.items.len()));
    if !keys::wait_modifiers_released(Duration::from_secs(2)) {
        log("modifiers still held, continuing anyway");
    }

    // Shortcuts go through a Latin layout: some toolkits match Ctrl+C by
    // the produced character, which is Cyrillic in "ru".
    if let (Some(k), Some(latin)) = (
        kde,
        set.layouts.iter().position(|l| l.script == Script::Latin),
    ) && original_layout != Some(latin as u32)
    {
        let _ = k.activate_index(latin as u32);
        sleep(LAYOUT_SETTLE);
    }

    let result = copy_convert_paste(set, cfg, to, kbd);
    match &result {
        Ok(Some(target)) => {
            let target = &set.layouts[*target];
            if let Some(k) = kde
                && let Err(e) = k.activate(&target.name, &target.variant)
            {
                log(&format!("cannot switch layout: {e:#}"));
            }
        }
        // Nothing converted: give the user back the layout they had.
        _ => {
            if let (Some(k), Some(i)) = (kde, original_layout) {
                let _ = k.activate_index(i);
            }
        }
    }
    saved.restore_detached(crate::SERVE_CLIPBOARD)?;
    log("done");
    result.map(|t| t.is_some())
}

/// Put a unique marker into the clipboard, press Ctrl+C and return what the
/// app copied, or None if the clipboard still holds the marker (no selection).
fn copy_selection(kbd: &mut VirtualKeyboard) -> Result<Option<String>> {
    let marker = format!("layout-fix-marker-{}", LastConversion::now_ms());
    clipboard::set_text_temporary(&marker)?;
    kbd.chord(&[Key::KEY_LEFTCTRL, Key::KEY_C])?;
    let start = std::time::Instant::now();
    loop {
        match clipboard::regular_text() {
            Ok(Some(t)) if t != marker && !t.is_empty() => return Ok(Some(t)),
            _ if start.elapsed() > COPY_TIMEOUT => return Ok(None),
            _ => sleep(Duration::from_millis(20)),
        }
    }
}

/// Ctrl+C the selection, convert it, Ctrl+V the result. A repeated press
/// right after a conversion re-selects the pasted text and moves it on to
/// the next layout in the cycle.
/// Returns the target layout index, or None if there was nothing to convert.
fn copy_convert_paste(
    set: &LayoutSet,
    cfg: &Config,
    to: Option<usize>,
    kbd: &mut VirtualKeyboard,
) -> Result<Option<usize>> {
    let labels: Vec<String> = set.layouts.iter().map(|l| l.label()).collect();
    let last = cfg
        .cycle
        .enabled
        .then(|| {
            LastConversion::load_recent(&labels, Duration::from_secs(cfg.cycle.window_seconds))
        })
        .flatten();

    let selected = copy_selection(kbd)?;
    let cycle = match (&selected, last) {
        // The user re-selected our pasted text by hand.
        (Some(text), Some(last)) if *text == last.inserted => Some(last),
        // No selection right after a conversion: select what we pasted.
        (None, Some(last)) => {
            let n = last.inserted.chars().count();
            kbd.repeat_with(Key::KEY_LEFTSHIFT, Key::KEY_LEFT, n)?;
            if copy_selection(kbd)?.as_deref() == Some(last.inserted.as_str()) {
                Some(last)
            } else {
                // Not our text (cursor moved, autocorrect...): undo the selection.
                kbd.chord(&[Key::KEY_RIGHT])?;
                log("repeat press, but the pasted text is not before the cursor");
                return Ok(None);
            }
        }
        _ => None,
    };

    let (state, text_now) = match cycle {
        Some(last) => {
            let Some(next) = cfg.next_in_cycle(set, &last.original, last.source, last.current)
            else {
                kbd.chord(&[Key::KEY_RIGHT])?;
                log("cycle: no other layout to go to");
                return Ok(None);
            };
            log(&format!(
                "cycle: {} -> {}",
                labels[last.current], labels[next]
            ));
            let text = set.convert(&last.original, last.source, next);
            let state = LastConversion {
                current: next,
                inserted: text.clone(),
                at_ms: LastConversion::now_ms(),
                ..last.clone()
            };
            (state, Some((text, last.inserted)))
        }
        None => {
            let Some(text) = selected else {
                log("nothing selected (clipboard unchanged after Ctrl+C)");
                return Ok(None);
            };
            log(&format!("selection: {}", log::text(&text)));
            let Some(conv) = set.auto_convert(&text, pick_target(set, cfg, &text, to)) else {
                log("nothing to convert");
                return Ok(None);
            };
            let state = LastConversion {
                original: text.clone(),
                source: conv.from,
                current: conv.to,
                inserted: conv.text.clone(),
                layouts: labels,
                at_ms: LastConversion::now_ms(),
            };
            (state, Some((conv.text, text)))
        }
    };

    if let Some((new_text, old_text)) = text_now {
        if new_text == old_text {
            // e.g. us -> pl for plain letters: same text, only the layout changes.
            // Drop the selection so typing does not overwrite it.
            kbd.chord(&[Key::KEY_RIGHT])?;
            log("same text in this layout, switching layout only");
        } else {
            log(&format!("converted: {}", log::text(&new_text)));
            clipboard::set_text_temporary(&new_text)?;
            kbd.chord(&[Key::KEY_LEFTCTRL, Key::KEY_V])?;
            log("ctrl+v sent");
            sleep(PASTE_SETTLE);
        }
    }
    state.save();
    Ok(Some(state.current))
}
