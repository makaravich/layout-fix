//! X11 selections (CLIPBOARD, PRIMARY): reading every target and serving a
//! set of targets. Used in X11 sessions, and under Wayland compositors
//! without the data-control protocol (GNOME), where the compositor mirrors
//! X11 selections of Xwayland clients to the Wayland clipboard.

use std::time::{Duration, Instant};

use anyhow::{Context, Result, bail};
use x11rb::{
    CURRENT_TIME, NONE,
    connection::{Connection as _, RequestConnection as _},
    protocol::{
        Event,
        xproto::{
            Atom, AtomEnum, ConnectionExt as _, CreateWindowAux, EventMask, PropMode, Property,
            SELECTION_NOTIFY_EVENT, SelectionNotifyEvent, Window, WindowClass,
        },
    },
    rust_connection::RustConnection,
    wrapper::ConnectionExt as _,
};

const TIMEOUT: Duration = Duration::from_millis(800);

/// Targets that describe the selection rather than carry data.
const META_TARGETS: &[&str] = &[
    "TARGETS",
    "MULTIPLE",
    "TIMESTAMP",
    "SAVE_TARGETS",
    "DELETE",
    "INSERT_SELECTION",
    "INSERT_PROPERTY",
];

/// Text targets, best first.
const TEXT_TARGETS: &[&str] = &["UTF8_STRING", "text/plain;charset=utf-8", "STRING", "TEXT"];

#[derive(Debug, Clone, Copy)]
pub enum Selection {
    Clipboard,
    Primary,
}

impl Selection {
    fn name(self) -> &'static str {
        match self {
            Selection::Clipboard => "CLIPBOARD",
            Selection::Primary => "PRIMARY",
        }
    }
}

struct Conn {
    conn: RustConnection,
    window: Window,
}

impl Conn {
    fn new() -> Result<Self> {
        let (conn, screen) = x11rb::connect(None).context("cannot connect to the X server")?;
        let root = conn.setup().roots[screen].root;
        let window = conn.generate_id()?;
        conn.create_window(
            0,
            window,
            root,
            0,
            0,
            1,
            1,
            0,
            WindowClass::INPUT_ONLY,
            0,
            &CreateWindowAux::new().event_mask(EventMask::PROPERTY_CHANGE),
        )?;
        conn.flush()?;
        Ok(Self { conn, window })
    }

    fn atom(&self, name: &str) -> Result<Atom> {
        Ok(self.conn.intern_atom(false, name.as_bytes())?.reply()?.atom)
    }

    fn atom_name(&self, atom: Atom) -> Result<String> {
        let reply = self.conn.get_atom_name(atom)?.reply()?;
        Ok(String::from_utf8_lossy(&reply.name).into_owned())
    }

    /// Wait for an event that `pick` accepts, up to `deadline`.
    fn wait<T>(&self, deadline: Instant, mut pick: impl FnMut(&Event) -> Option<T>) -> Result<T> {
        loop {
            while let Some(ev) = self.conn.poll_for_event()? {
                if let Some(v) = pick(&ev) {
                    return Ok(v);
                }
            }
            if Instant::now() > deadline {
                bail!("the selection owner did not answer");
            }
            std::thread::sleep(Duration::from_millis(3));
        }
    }

    /// Ask the owner of `selection` for `target`. None if refused or empty.
    fn read(&self, selection: Atom, target: Atom) -> Result<Option<Vec<u8>>> {
        let prop = self.atom("LAYOUT_FIX_SELECTION")?;
        let incr = self.atom("INCR")?;
        self.conn
            .convert_selection(self.window, selection, target, prop, CURRENT_TIME)?;
        self.conn.flush()?;
        let deadline = Instant::now() + TIMEOUT;
        let property = self.wait(deadline, |ev| match ev {
            Event::SelectionNotify(n) if n.requestor == self.window => Some(n.property),
            _ => None,
        })?;
        if property == NONE {
            return Ok(None);
        }
        let reply = self
            .conn
            .get_property(true, self.window, prop, AtomEnum::ANY, 0, u32::MAX / 4)?
            .reply()?;
        if reply.type_ != incr {
            return Ok(Some(reply.value));
        }
        // INCR: the owner sends chunks, each after we delete the previous one.
        self.conn.flush()?;
        let mut data = Vec::new();
        let deadline = Instant::now() + TIMEOUT * 4;
        loop {
            self.wait(deadline, |ev| match ev {
                Event::PropertyNotify(p)
                    if p.window == self.window
                        && p.atom == prop
                        && p.state == Property::NEW_VALUE =>
                {
                    Some(())
                }
                _ => None,
            })?;
            let chunk = self
                .conn
                .get_property(true, self.window, prop, AtomEnum::ANY, 0, u32::MAX / 4)?
                .reply()?;
            self.conn.flush()?;
            if chunk.value.is_empty() {
                return Ok(Some(data));
            }
            data.extend(chunk.value);
        }
    }

    fn has_owner(&self, selection: Atom) -> Result<bool> {
        Ok(self.conn.get_selection_owner(selection)?.reply()?.owner != NONE)
    }
}

/// Text of a selection, None when there is no owner or no text.
pub fn text(selection: Selection) -> Result<Option<String>> {
    let c = Conn::new()?;
    let sel = c.atom(selection.name())?;
    if !c.has_owner(sel)? {
        return Ok(None);
    }
    for name in TEXT_TARGETS {
        if let Some(data) = c.read(sel, c.atom(name)?)? {
            return Ok(Some(String::from_utf8_lossy(&data).into_owned()));
        }
    }
    Ok(None)
}

/// Every data target of the CLIPBOARD with its contents.
pub fn snapshot() -> Result<Vec<(String, Vec<u8>)>> {
    let c = Conn::new()?;
    let sel = c.atom("CLIPBOARD")?;
    if !c.has_owner(sel)? {
        return Ok(Vec::new());
    }
    let Some(raw) = c.read(sel, c.atom("TARGETS")?)? else {
        return Ok(Vec::new());
    };
    let mut items: Vec<(String, Vec<u8>)> = Vec::new();
    for atom in raw
        .as_chunks::<4>()
        .0
        .iter()
        .map(|b| u32::from_ne_bytes(*b))
    {
        let name = c.atom_name(atom)?;
        if META_TARGETS.contains(&name.as_str()) || items.iter().any(|(n, _)| *n == name) {
            continue;
        }
        if let Ok(Some(data)) = c.read(sel, atom) {
            items.push((name, data));
        }
    }
    Ok(items)
}

/// Owner of the CLIPBOARD, ready to answer requests.
pub struct Owner {
    c: Conn,
    sel: Atom,
    targets_atom: Atom,
    timestamp_atom: Atom,
    served: Vec<(Atom, Vec<u8>)>,
}

/// Take the CLIPBOARD with these targets. Text targets are added for text
/// items. With no items the selection ends up empty once the owner drops.
pub fn own(items: Vec<(String, Vec<u8>)>) -> Result<Owner> {
    let c = Conn::new()?;
    let sel = c.atom("CLIPBOARD")?;
    let targets_atom = c.atom("TARGETS")?;
    let timestamp_atom = c.atom("TIMESTAMP")?;
    let mut served: Vec<(Atom, Vec<u8>)> = Vec::new();
    for (name, data) in items {
        served.push((c.atom(&name)?, data));
    }
    // Offer the usual text names too when only some are present.
    let mut text = None;
    for t in TEXT_TARGETS.iter().chain(&["text/plain"]) {
        let a = c.atom(t)?;
        if let Some((_, d)) = served.iter().find(|(x, _)| *x == a) {
            text = Some(d.clone());
            break;
        }
    }
    if let Some(text) = text {
        for t in TEXT_TARGETS {
            let a = c.atom(t)?;
            if !served.iter().any(|(x, _)| *x == a) {
                served.push((a, text.clone()));
            }
        }
    }

    c.conn.set_selection_owner(c.window, sel, CURRENT_TIME)?;
    if c.conn.get_selection_owner(sel)?.reply()?.owner != c.window {
        bail!("cannot take the clipboard");
    }
    Ok(Owner {
        c,
        sel,
        targets_atom,
        timestamp_atom,
        served,
    })
}

impl Owner {
    /// Answer requests until another client takes the selection. Blocks.
    pub fn run(self) -> Result<()> {
        let Owner {
            c,
            sel,
            targets_atom,
            timestamp_atom,
            served,
        } = self;
        if served.is_empty() {
            return Ok(());
        }
        let max = c.conn.maximum_request_bytes().saturating_sub(64);
        loop {
            match c.conn.wait_for_event()? {
                Event::SelectionClear(e) if e.selection == sel => return Ok(()),
                Event::SelectionRequest(req) => {
                    let property = if req.property == NONE {
                        req.target
                    } else {
                        req.property
                    };
                    let answered = if req.target == targets_atom {
                        let mut list: Vec<u32> = vec![targets_atom, timestamp_atom];
                        list.extend(served.iter().map(|(a, _)| *a));
                        c.conn
                            .change_property32(
                                PropMode::REPLACE,
                                req.requestor,
                                property,
                                AtomEnum::ATOM,
                                &list,
                            )?
                            .check()
                            .is_ok()
                    } else if req.target == timestamp_atom {
                        c.conn
                            .change_property32(
                                PropMode::REPLACE,
                                req.requestor,
                                property,
                                AtomEnum::INTEGER,
                                &[0],
                            )?
                            .check()
                            .is_ok()
                    } else if let Some((_, data)) = served
                        .iter()
                        .find(|(a, d)| *a == req.target && d.len() <= max)
                    {
                        c.conn
                            .change_property8(
                                PropMode::REPLACE,
                                req.requestor,
                                property,
                                req.target,
                                data,
                            )?
                            .check()
                            .is_ok()
                    } else {
                        false
                    };
                    let notify = SelectionNotifyEvent {
                        response_type: SELECTION_NOTIFY_EVENT,
                        sequence: 0,
                        time: req.time,
                        requestor: req.requestor,
                        selection: req.selection,
                        target: req.target,
                        property: if answered { property } else { NONE },
                    };
                    c.conn
                        .send_event(false, req.requestor, EventMask::NO_EVENT, notify)?;
                    c.conn.flush()?;
                }
                _ => {}
            }
        }
    }
}

/// Serve `text` from a background thread until replaced. Marked secret
/// for KDE's Klipper.
pub fn set_text_background(text: &str) -> Result<()> {
    let owner = own(vec![
        ("UTF8_STRING".to_string(), text.as_bytes().to_vec()),
        ("x-kde-passwordManagerHint".to_string(), b"secret".to_vec()),
    ])?;
    std::thread::spawn(move || owner.run());
    Ok(())
}
