//! Clipboard access without window focus: the Wayland data-control
//! protocol where the compositor has it (KWin, wlroots), X11 selections
//! otherwise (X11 sessions; GNOME, through Xwayland).

use std::{
    io::{Read, Write},
    process::{Command, Stdio},
};

use anyhow::{Context, Result, bail};
use wl_clipboard_rs::{copy, paste};

use crate::x11clip::{self, Selection};

/// Whether the Wayland data-control protocol is usable; checked once.
fn wayland() -> bool {
    static OK: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *OK.get_or_init(|| {
        std::env::var_os("WAYLAND_DISPLAY").is_some()
            && !matches!(
                paste::get_mime_types(paste::ClipboardType::Regular, paste::Seat::Unspecified),
                Err(paste::Error::MissingProtocol { .. }
                    | paste::Error::WaylandConnection(_)
                    | paste::Error::SocketOpenError(_))
            )
    })
}

/// "Wayland data-control" or "X11", for the log.
pub fn backend_name() -> &'static str {
    if wayland() {
        "Wayland data-control"
    } else {
        "X11 selections"
    }
}

/// Text of the PRIMARY selection, i.e. whatever is currently highlighted.
/// `Ok(None)` when nothing is selected.
pub fn primary_text() -> Result<Option<String>> {
    if !wayland() {
        return x11clip::text(Selection::Primary);
    }
    match paste::get_contents(
        paste::ClipboardType::Primary,
        paste::Seat::Unspecified,
        paste::MimeType::Text,
    ) {
        Ok((mut pipe, _)) => {
            let mut buf = Vec::new();
            pipe.read_to_end(&mut buf)?;
            Ok(Some(String::from_utf8_lossy(&buf).into_owned()))
        }
        Err(paste::Error::NoSeats | paste::Error::ClipboardEmpty | paste::Error::NoMimeType) => {
            Ok(None)
        }
        Err(e) => Err(e).context("cannot read the primary selection"),
    }
}

/// Text of the regular clipboard, `Ok(None)` when it holds no text.
pub fn regular_text() -> Result<Option<String>> {
    if !wayland() {
        return x11clip::text(Selection::Clipboard);
    }
    match paste::get_contents(
        paste::ClipboardType::Regular,
        paste::Seat::Unspecified,
        paste::MimeType::Text,
    ) {
        Ok((mut pipe, _)) => {
            let mut buf = Vec::new();
            pipe.read_to_end(&mut buf)?;
            Ok(Some(String::from_utf8_lossy(&buf).into_owned()))
        }
        Err(paste::Error::NoSeats | paste::Error::ClipboardEmpty | paste::Error::NoMimeType) => {
            Ok(None)
        }
        Err(e) => Err(e).context("cannot read the clipboard"),
    }
}

/// Full copy of the regular clipboard: every offered MIME type with its data.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct Snapshot {
    pub items: Vec<(String, Vec<u8>)>,
}

impl Snapshot {
    /// Read all MIME types of the regular clipboard. Types whose data
    /// cannot be read are skipped; an empty clipboard gives an empty snapshot.
    pub fn take() -> Result<Self> {
        if !wayland() {
            return Ok(Self {
                items: x11clip::snapshot()?,
            });
        }
        let types = match paste::get_mime_types_ordered(
            paste::ClipboardType::Regular,
            paste::Seat::Unspecified,
        ) {
            Ok(t) => t,
            Err(paste::Error::NoSeats | paste::Error::ClipboardEmpty) => return Ok(Self::default()),
            Err(e) => return Err(e).context("cannot list clipboard types"),
        };
        let mut items: Vec<(String, Vec<u8>)> = Vec::new();
        for mime in types {
            // Some apps list the same type twice.
            if items.iter().any(|(m, _)| *m == mime) {
                continue;
            }
            let Ok((mut pipe, _)) = paste::get_contents(
                paste::ClipboardType::Regular,
                paste::Seat::Unspecified,
                paste::MimeType::Specific(&mime),
            ) else {
                continue;
            };
            let mut data = Vec::new();
            if pipe.read_to_end(&mut data).is_ok() {
                items.push((mime, data));
            }
        }
        Ok(Self { items })
    }

    pub fn is_empty(&self) -> bool {
        self.items.is_empty()
    }

    /// Length-prefixed binary form used to hand the snapshot to a child.
    pub fn encode(&self) -> Vec<u8> {
        let mut out = Vec::new();
        for (mime, data) in &self.items {
            out.extend((mime.len() as u32).to_le_bytes());
            out.extend(mime.as_bytes());
            out.extend((data.len() as u64).to_le_bytes());
            out.extend(data);
        }
        out
    }

    pub fn decode(mut buf: &[u8]) -> Result<Self> {
        fn take<'a>(buf: &mut &'a [u8], n: usize) -> Result<&'a [u8]> {
            if buf.len() < n {
                bail!("truncated clipboard snapshot");
            }
            let (head, rest) = buf.split_at(n);
            *buf = rest;
            Ok(head)
        }
        let mut items = Vec::new();
        while !buf.is_empty() {
            let n = u32::from_le_bytes(take(&mut buf, 4)?.try_into()?) as usize;
            let mime = String::from_utf8(take(&mut buf, n)?.to_vec())?;
            let n = u64::from_le_bytes(take(&mut buf, 8)?.try_into()?) as usize;
            items.push((mime, take(&mut buf, n)?.to_vec()));
        }
        Ok(Self { items })
    }

    /// Put the snapshot back and serve it until something else is copied.
    /// Blocks, so it is meant to run in a detached child (see `restore_detached`).
    pub fn serve_foreground(self) -> Result<()> {
        if !wayland() {
            return x11clip::own(self.items)?.run();
        }
        if self.is_empty() {
            copy::clear(copy::ClipboardType::Regular, copy::Seat::All)?;
            return Ok(());
        }
        let sources = self
            .items
            .into_iter()
            .map(|(mime, data)| copy::MimeSource {
                source: copy::Source::Bytes(data.into()),
                mime_type: copy::MimeType::Specific(mime),
            })
            .collect();
        let mut opts = copy::Options::new();
        opts.foreground(true).omit_additional_text_mime_types(true);
        opts.copy_multi(sources)?;
        Ok(())
    }

    /// Restore the snapshot from a detached child process: the
    /// clipboard lives only as long as the process that offers it.
    pub fn restore_detached(&self, serve_arg: &str) -> Result<()> {
        use std::os::unix::process::CommandExt;
        let exe = std::env::current_exe()?;
        let mut child = Command::new(exe)
            .arg(serve_arg)
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .process_group(0)
            .spawn()
            .context("cannot start clipboard keeper")?;
        child
            .stdin
            .take()
            .context("no stdin for clipboard keeper")?
            .write_all(&self.encode())?;
        Ok(())
    }
}

/// Offer `text` in the regular clipboard from a background thread of this
/// process. Marked sensitive so Klipper and similar managers skip it.
pub fn set_text_temporary(text: &str) -> Result<()> {
    if !wayland() {
        return x11clip::set_text_background(text);
    }
    let mut opts = copy::Options::new();
    opts.sensitive(true);
    opts.copy(
        copy::Source::Bytes(text.as_bytes().into()),
        copy::MimeType::Text,
    )
    .context("cannot set the clipboard")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn snapshot_roundtrip() {
        let s = Snapshot {
            items: vec![
                ("text/plain".into(), b"hello".to_vec()),
                ("image/png".into(), vec![0, 1, 2, 255]),
                ("empty".into(), vec![]),
            ],
        };
        assert_eq!(Snapshot::decode(&s.encode()).unwrap(), s);
        assert!(Snapshot::decode(&s.encode()[..7]).is_err());
    }
}
