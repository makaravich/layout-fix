mod daemon;
mod hotkey;
mod log;
mod selection;
mod settings;
mod state;

use std::io::Read;

use log::log;

use anyhow::{Context, Result, bail};
use clap::{Parser, Subcommand};
use layout_fix_backends::{
    clipboard::Snapshot,
    desktop::{self, Kind},
    gnome,
    keys::VirtualKeyboard,
};
use layout_fix_core::{Config, LayoutSet, config, load_layouts, system};

/// Hidden subcommand that keeps the restored clipboard alive.
pub const SERVE_CLIPBOARD: &str = "__serve-clipboard";

/// Fix text typed in the wrong keyboard layout.
#[derive(Parser)]
#[command(version, about)]
struct Cli {
    /// Layouts to use, e.g. "us,ru,by" (default: read from the desktop).
    #[arg(long, global = true)]
    layouts: Option<String>,

    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    /// Convert text (argument or stdin) to the other layout.
    Convert {
        /// Source layout (default: detected from the text).
        #[arg(long)]
        from: Option<String>,
        /// Target layout (default: first layout with another script).
        #[arg(long)]
        to: Option<String>,
        /// Text to convert; read from stdin if omitted.
        text: Option<String>,
    },
    /// Replace the selected text with its conversion (bind to a hotkey).
    ConvertSelection {
        /// Target layout (default: first layout with another script).
        #[arg(long)]
        to: Option<String>,
    },
    /// Show the configured layouts.
    Layouts,
    /// Run in the background: hotkeys for word, phrase and selection.
    Daemon,
    /// Open the settings window.
    Settings,
    /// Install (or remove) the GNOME Shell helper extension. The daemon
    /// installs it by itself on GNOME; this is for doing it by hand.
    GnomeExtension {
        /// Disable and remove the user copy instead.
        #[arg(long)]
        remove: bool,
    },
    /// Settings file: show, create or check it.
    Config {
        #[command(subcommand)]
        action: ConfigAction,
    },
}

#[derive(Subcommand)]
enum ConfigAction {
    /// Print the path of the settings file.
    Path,
    /// Write a commented settings file with the defaults.
    Init {
        /// Overwrite an existing file.
        #[arg(long)]
        force: bool,
    },
    /// Print the effective settings (file + defaults).
    Show,
    /// Validate the settings file against the configured layouts.
    Check,
}

fn main() -> Result<()> {
    // Internal mode, not part of the public CLI.
    if std::env::args().nth(1).as_deref() == Some(SERVE_CLIPBOARD) {
        let mut buf = Vec::new();
        std::io::stdin().read_to_end(&mut buf)?;
        return Snapshot::decode(&buf)?.serve_foreground();
    }

    let cli = Cli::parse();
    // Held for the daemon's lifetime: one daemon per user session.
    let _lock = match cli.command {
        Command::Daemon => match daemon_lock()? {
            Some(lock) => Some(lock),
            None => {
                // Exit cleanly, so that systemd does not keep restarting us.
                log("another layout-fix daemon is already running; exiting");
                eprintln!("another layout-fix daemon is already running");
                return Ok(());
            }
        },
        _ => None,
    };
    if matches!(cli.command, Command::Daemon)
        && let Some(name) = desktop::guess_wayland_display()
    {
        log(&format!("WAYLAND_DISPLAY was not set, using {name}"));
    }
    match &cli.command {
        Command::Config { action } => return config_command(action, cli.layouts.as_deref()),
        Command::Settings => return settings::run(),
        Command::GnomeExtension { remove } => return gnome_extension(*remove),
        _ => {}
    }
    // A broken settings file must not break the hotkey: fall back to defaults.
    let cfg = Config::load().unwrap_or_else(|e| {
        log(&format!("{e}; using defaults"));
        eprintln!("layout-fix: {e}; using defaults");
        Config::default()
    });

    let set = load_set(cli.layouts.as_deref())?;

    match cli.command {
        Command::Layouts => {
            for (i, l) in set.layouts.iter().enumerate() {
                println!("{i}: {} ({:?})", l.label(), l.script);
            }
        }
        Command::Convert { from, to, text } => {
            let text = match text {
                Some(t) => t,
                None => {
                    let mut buf = String::new();
                    std::io::stdin().read_to_string(&mut buf)?;
                    buf
                }
            };
            print!(
                "{}",
                convert(&set, &cfg, &text, from.as_deref(), to.as_deref())?
            );
        }
        Command::ConvertSelection { to } => {
            let to = to
                .map(|l| set.find(&l).with_context(|| format!("unknown layout {l}")))
                .transpose()?;
            // Created early: the compositor ignores a new device for ~1 s.
            let mut kbd = VirtualKeyboard::new()?;
            let layouts = desktop::layouts(Kind::detect()).ok();
            selection::run(&set, &cfg, to, layouts.as_deref(), &mut kbd)?;
        }
        Command::Daemon => daemon::run(set, cfg)?,
        Command::Config { .. } | Command::Settings | Command::GnomeExtension { .. } => {
            unreachable!("handled above")
        }
    }
    Ok(())
}

pub(crate) fn load_set(layouts: Option<&str>) -> Result<LayoutSet> {
    if let Some(list) = layouts {
        return Ok(load_layouts(&system::parse_lists(list, ""))?);
    }
    // The desktop's own list keeps indexes in step with its switcher; the
    // config files are the fallback.
    let from_desktop = desktop::layouts(Kind::detect())
        .and_then(|l| l.list())
        .ok()
        .filter(|l| !l.is_empty());
    if let Some(names) = &from_desktop {
        match load_layouts(names) {
            Ok(set) => return Ok(set),
            Err(e) => log(&format!(
                "desktop layouts {names:?}: {e}; using the config files"
            )),
        }
    }
    let names =
        system::configured_layouts().context("no keyboard layouts found; pass --layouts us,ru")?;
    Ok(load_layouts(&names)?)
}

fn config_command(action: &ConfigAction, layouts: Option<&str>) -> Result<()> {
    let path = Config::path().context("cannot find the config directory")?;
    match action {
        ConfigAction::Path => println!("{}", path.display()),
        ConfigAction::Init { force } => {
            if path.exists() && !force {
                bail!("{} already exists (use --force)", path.display());
            }
            std::fs::create_dir_all(path.parent().context("bad config path")?)?;
            std::fs::write(&path, config::TEMPLATE)?;
            println!("written {}", path.display());
        }
        ConfigAction::Show => print!("{}", Config::load()?.to_toml()),
        ConfigAction::Check => {
            let cfg = Config::load()?;
            let set = load_set(layouts)?;
            let unknown = cfg.unknown_layouts(&set);
            if !unknown.is_empty() {
                let have: Vec<String> = set.layouts.iter().map(|l| l.label()).collect();
                bail!(
                    "unknown layouts in config: {} (configured: {})",
                    unknown.join(", "),
                    have.join(", ")
                );
            }
            println!("ok: {}", path.display());
        }
    }
    Ok(())
}

fn convert(
    set: &LayoutSet,
    cfg: &Config,
    text: &str,
    from: Option<&str>,
    to: Option<&str>,
) -> Result<String> {
    let find = |label: &str| {
        set.find(label)
            .with_context(|| format!("layout {label} is not in the layout list"))
    };
    let to = to.map(find).transpose()?;
    match from {
        Some(label) => {
            let from = find(label)?;
            let Some(to) = to.or_else(|| cfg.target_for(set, from)) else {
                bail!("no target layout for {label}");
            };
            Ok(set.convert(text, from, to))
        }
        // Nothing to convert (no letters): return the text unchanged.
        None => Ok(set
            .auto_convert(text, selection::pick_target(set, cfg, text, to))
            .map_or_else(|| text.to_string(), |c| c.text)),
    }
}

fn gnome_extension(remove: bool) -> Result<()> {
    if remove {
        gnome::uninstall_extension()?;
        println!("removed {}", gnome::UUID);
        return Ok(());
    }
    match gnome::install_extension()? {
        gnome::Install::Running => println!("{} is installed and running", gnome::UUID),
        gnome::Install::NeedsRelogin => println!(
            "{} is installed and enabled; log out and back in to load it",
            gnome::UUID
        ),
    }
    Ok(())
}

/// An exclusive lock in the runtime dir, so that a daemon started by the
/// compositor's config and one started by systemd do not both act.
fn daemon_lock() -> Result<Option<std::fs::File>> {
    let dir = std::env::var_os("XDG_RUNTIME_DIR").context("XDG_RUNTIME_DIR is not set")?;
    let path = std::path::Path::new(&dir).join("layout-fix.lock");
    let file = std::fs::File::create(&path)?;
    Ok(file.try_lock().is_ok().then_some(file))
}
