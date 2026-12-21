# Changelog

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
