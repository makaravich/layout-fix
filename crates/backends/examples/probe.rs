//! Manual checks of the desktop backends:
//! `cargo run -p layout-fix-backends --example probe -- <command>`.
//! Run with `env -u WAYLAND_DISPLAY` to force the X11 clipboard.

use anyhow::Result;
use layout_fix_backends::{
    clipboard::{self, Snapshot},
    desktop::{self, Kind},
};

fn main() -> Result<()> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let kind = match std::env::var("PROBE_DESKTOP").as_deref() {
        Ok("x11") => Kind::X11,
        Ok("gnome") => Kind::Gnome,
        Ok("kde") => Kind::Kde,
        Ok("sway") => Kind::Sway,
        Ok("hyprland") => Kind::Hyprland,
        _ => Kind::detect(),
    };
    println!(
        "desktop: {}, clipboard: {}",
        kind.name(),
        clipboard::backend_name()
    );
    match args.first().map(String::as_str) {
        Some("layouts") => {
            let l = desktop::layouts(kind)?;
            println!("list: {:?}\ncurrent: {}", l.list()?, l.current()?);
        }
        Some("activate") => {
            let l = desktop::layouts(kind)?;
            l.activate_index(args[1].parse()?)?;
            println!("current: {}", l.current()?);
        }
        Some("focus") => println!("focus: {:?}", desktop::focus(kind)?.class()),
        Some("text") => println!(
            "clipboard: {:?}\nprimary: {:?}",
            clipboard::regular_text()?,
            clipboard::primary_text()?
        ),
        Some("snapshot") => {
            for (mime, data) in Snapshot::take()?.items {
                println!("{mime}: {} bytes", data.len());
            }
        }
        Some("set") => {
            clipboard::set_text_temporary(&args[1])?;
            std::thread::sleep(std::time::Duration::from_secs(
                args.get(2).map_or(Ok(3), |s| s.parse())?,
            ));
        }
        Some("roundtrip") => {
            let s = Snapshot::take()?;
            println!("took {} types; serving them again", s.items.len());
            s.serve_foreground()?;
            println!("replaced by another owner");
        }
        _ => println!(
            "commands: layouts, activate N, focus, text, snapshot, set TEXT [secs], roundtrip"
        ),
    }
    Ok(())
}
