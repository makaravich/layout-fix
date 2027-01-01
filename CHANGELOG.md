# Changelog

## 0.3.0 — 2027-01-01

- **Sway** and **Hyprland**: layouts and the focused window through their
  IPC sockets; clipboard through Wayland data-control. Checked with Sway 1.11
  and Hyprland 0.53 running nested. Start the service from the compositor's
  config (see README).
- The service finds the compositor and the Wayland display by itself when
  started without the session's variables.
- A second copy of the service exits at once instead of handling every key
  press twice.

## 0.2.0 — 2026-12-30

Works beyond KDE Plasma Wayland now. Tested on Ubuntu 26.04 in Plasma 6.6
(Wayland and X11) and GNOME 50.

- **GNOME 45+**: a tiny bundled GNOME Shell extension ("Layout Fix") lets the
  service switch layouts and see the focused app. The service installs and
  enables it by itself; log out and back in once to load it. Also
  `layout-fix gnome-extension [--remove]`.
- **X11 sessions** (Plasma X11, Xfce, MATE, Cinnamon, LXQt, window
  managers): layouts through XKB groups, focused app through
  `_NET_ACTIVE_WINDOW`.
- Clipboard through X11 selections where Wayland data-control is missing
  (X11 sessions; GNOME via Xwayland).
- The layout list comes from the desktop itself (Plasma, GNOME input
  sources, XKB), with the config files as a fallback.
- More terminals skipped by Ctrl+Pause: GNOME Console, GNOME Terminal,
  MATE Terminal, Terminology, urxvt.
- Packages ship the GNOME extension.

## 0.1.1 — 2026-12-21

- Ctrl+Pause with nothing selected no longer forgets what was typed, so
  Pause / Shift+Pause right after it still work.
- Tray menu: "Pause Layout Fix" / "Resume Layout Fix" instead of a checkable
  "Enabled" item, whose check mark Plasma did not draw.
- The app is shown as "Layout Fix" in the tray, the settings window and the
  application menu.
- If KWin is not ready when the service starts, focused-app tracking (which
  skips terminals for Ctrl+Pause) is retried on the first Ctrl+Pause.

## 0.1.0 — 2026-12-18

First release. Tested on KDE Plasma 6.6 (Wayland), Ubuntu 26.04.

- **Pause** retypes the last word in the other layout, **Shift+Pause** the
  whole phrase since the last Enter / click, **Ctrl+Pause** converts the
  selected text in place. The keyboard layout switches too.
- Pressing the hotkey again cycles the text through your layouts; layouts
  that would give the same text are skipped.
- Character tables come from your XKB layouts (any number, any languages);
  Belarusian vs Russian is told apart by `і` / `ў`.
- The clipboard is restored after converting a selection; the temporary
  content is hidden from clipboard managers.
- The selection hotkey is skipped in terminals (it works through Ctrl+C).
- Tray icon (click to pause), settings window (`layout-fix settings`),
  `~/.config/layout-fix/config.toml`.
- Packages: `.deb` (Ubuntu 22.04+, Debian 12+) and a binary tarball.

Known limits: layout switching needs KDE Plasma for now; see the README.
