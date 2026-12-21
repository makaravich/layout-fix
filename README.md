# layout-fix

Fix text typed in the wrong keyboard layout on Linux — including **Wayland**.

You typed `Ghbdtn? rfr ltkf&` while you meant Russian. Press **Pause** and it
becomes `Привет, как дела?`; the keyboard layout switches too. Select any text
in any app and press **Ctrl+Pause** to convert it in place. Press again to
cycle the text through all your layouts.

Similar tools (Punto Switcher, xneur, Caramba) either don't run on Linux or
need X11. layout-fix works under Wayland because it does not ask the
compositor for anything it won't give: it reads the keyboard device, types
through a virtual keyboard and talks to the desktop over D-Bus.

> **Status:** early. Tested on **KDE Plasma 6.6 (Wayland)**, Ubuntu 26.04,
> layouts `us, ru, pl, by`. Other desktops: see [Support](#support).

## What it does

| Hotkey (default) | Action |
|---|---|
| **Pause** | Erase the last typed word and retype it in the other layout |
| **Shift+Pause** | The same for everything typed since the last Enter / click |
| **Ctrl+Pause** | Convert the **selected** text in the focused app |
| same key again (within 15 s) | Move the same text on to the next layout: `us → ru → by → us …` |

- Works with **any XKB layouts** you have configured: the character tables are
  built from your system's keyboard data (libxkbcommon), nothing is hardcoded.
  Punctuation follows the keys too: `?` typed in `us` becomes `,` in `ru`.
- Detects which layout the selected text was typed in, including
  Belarusian-only letters (`і`, `ў`) vs Russian.
- Restores your clipboard after converting a selection, and marks its own
  temporary clipboard content so clipboard managers (Klipper) don't record it.
- Skips terminals for the selection hotkey (it works through Ctrl+C, which
  would interrupt the program running there).
- Tray icon: click to turn it off and on; menu with settings and the log.
- Settings window (`layout-fix settings`) for hotkeys, layouts and exceptions.

## How it works

```
 physical keyboards ──evdev (read-only, no grab)──► daemon ──uinput──► virtual keyboard
                                                      │
               remembers typed keys since Enter/click │ D-Bus: switch layout (Plasma)
               Pause: Backspace × N, switch layout,   │ D-Bus: focused app (KWin script)
               type the same keys again               │ Wayland data-control: clipboard
```

- **Word / phrase.** The daemon keeps the keys you typed (key codes, not
  characters) since the last Enter, Tab, arrow key, mouse click or shortcut;
  Backspace removes the last one. On Pause it presses Backspace for the last
  word, switches the layout and types the same keys again — the same thing
  you would do by hand.
- **Selection.** It puts a unique marker into the clipboard, presses Ctrl+C,
  and if the clipboard changed, that is the selected text. It converts it,
  pastes it with Ctrl+V and restores the previous clipboard. If nothing was
  selected the marker stays and nothing happens. This works in apps that
  don't publish the PRIMARY selection (egui apps, Lazarus apps...).
- **Cycle.** The last conversion is remembered for a few seconds. A repeated
  press re-selects the pasted text (Shift+Left × length), checks that it is
  really what was pasted, and converts the original keystrokes to the next
  layout. Layouts that would give the same text are skipped (`pl` after `us`
  for plain Latin letters).

## Support

| | KDE Plasma 6 Wayland | KDE Plasma X11 | GNOME | Sway / Hyprland |
|---|---|---|---|---|
| Word / phrase retype | ✅ tested | should work | ❌ no layout switching yet | ❌ no layout switching yet |
| Selection | ✅ tested | should work | ❌ no data-control in Mutter | layout switching missing |
| Skip terminals | ✅ | ✅ | — | — |

Layout switching currently uses Plasma's `org.kde.keyboard` D-Bus service.
Adapters for other desktops are planned.

## Install

### Ubuntu 22.04+ / Debian 12+ (.deb)

Download the `.deb` from the [latest release](https://github.com/makaravich/layout-fix/releases/latest), then:

```bash
sudo apt install ./layout-fix_*_amd64.deb
sudo usermod -aG input "$USER"            # read keyboards, create a virtual keyboard
# log out and back in (group change), then:
systemctl --user enable --now layout-fix
```

The package installs the binary, a systemd user unit, the
"Layout Fix Settings" menu entry and a udev rule for `/dev/uinput`.

### Other distributions (binary tarball)

The release also has `layout-fix-<version>-x86_64-linux.tar.gz` with the
binary and the same service, desktop and udev files: put `layout-fix` into
your `PATH`, adjust `ExecStart` in `layout-fix.service` and follow steps 2–4
below. An Arch `PKGBUILD` is in [`dist/aur`](dist/aur).

### From source

Requirements: Rust (stable), `libxkbcommon-dev`, `pkg-config`, and your user
in the `input` group (to read keyboards and create a virtual keyboard).

```bash
# 1. Build and install the binary
sudo apt install libxkbcommon-dev pkg-config    # Debian/Ubuntu
cargo install --path crates/cli                 # -> ~/.cargo/bin/layout-fix
# or: cargo build --release && install -m755 target/release/layout-fix ~/.local/bin/

# 2. Permissions: read /dev/input/*, write /dev/uinput
sudo usermod -aG input "$USER"                  # log out and back in afterwards
ls -l /dev/uinput                               # must be group "input", mode rw for the group
# if it is not:
sudo cp dist/70-layout-fix-uinput.rules /etc/udev/rules.d/
sudo udevadm control --reload && sudo udevadm trigger /dev/uinput

# 3. Run it in the background with your session
cp dist/layout-fix.service ~/.config/systemd/user/
# adjust ExecStart if the binary is not in ~/.local/bin
systemctl --user daemon-reload
systemctl --user enable --now layout-fix

# 4. Optional: "Layout Fix Settings" in the application menu
cp dist/layout-fix-settings.desktop ~/.local/share/applications/
```

Turn off other layout switchers that use the same keys (easy-switcher, xneur,
a desktop shortcut on Pause), otherwise both will react.

## Tray and settings

The daemon shows a keyboard icon in the system tray:

- **left click** turns layout-fix off and on (a pause emblem marks "off";
  while off, hotkeys are ignored and nothing is remembered);
- **menu**: Pause / Resume, Settings…, Open log, Quit;
- the tooltip lists the current hotkeys.

**Settings…** (or `layout-fix settings`, or "Layout Fix Settings" in the
application menu) opens a window for everything in the config file: hotkeys
(modifiers + key from a list), preferred layouts, the repeated-press cycle,
apps where the selection hotkey is skipped, the tray icon, and start / stop /
restart of the service. Saved changes reach the daemon within ~2 seconds.

## Configuration

`~/.config/layout-fix/config.toml`. Every key is optional; the daemon picks
up changes within a couple of seconds. The settings window writes the same
file (without comments).

```bash
layout-fix config init      # write the commented defaults
layout-fix config check     # validate against your layouts
layout-fix config show      # print the effective settings
```

```toml
[ui]
tray = true                 # tray icon (applies when the daemon starts)

[hotkeys]
word = "Pause"              # modifiers: Ctrl, Shift, Alt, Meta; "" disables
phrase = "Shift+Pause"
selection = "Ctrl+Pause"

[selection]
skip_apps = ["konsole", "ptyxis", "kitty", "alacritty", "..."]  # window classes

[convert]
prefer = []                 # e.g. ["by"]: Latin text becomes Belarusian, not Russian

[cycle]
enabled = true              # repeated press moves the text to the next layout
window_seconds = 15
layouts = []                # layouts in the cycle, e.g. ["us", "ru"]; empty = all
skip_identical = true       # skip layouts that give the same text
```

## Command line

```bash
layout-fix layouts                          # layouts found in your desktop config
layout-fix convert 'Ghbdtn? rfr ltkf&'      # -> Привет, как дела?
echo 'руддщ' | layout-fix convert           # -> hello
layout-fix convert --to by 'Lpzre.'         # -> Дзякую
layout-fix convert-selection                # one-shot selection fix, for a DE shortcut
layout-fix daemon                           # what the systemd unit runs
layout-fix settings                         # settings window
```

`convert-selection` is for setups without the daemon: bind it to a key in
your desktop's shortcut settings. It creates a virtual keyboard on every run,
and KWin ignores a new device for about a second, so it is slower.

## Privacy

The daemon reads every key press on your keyboards — that is how it knows
what to retype. Nothing leaves your machine: there is no network code. The
typed keys live in memory only (at most the last 1000, cleared on Enter /
click / shortcut). The log at `~/.local/state/layout-fix.log` records
actions and lengths, not text; set `LAYOUT_FIX_DEBUG=1` to log the text
while debugging.

## Troubleshooting

- **Nothing happens.** `systemctl --user status layout-fix` and
  `tail ~/.local/state/layout-fix.log`. The log lists the input devices the
  daemon found at start.
- **Pause does nothing, but the log shows the action.** Another tool may be
  handling the same key, or the app ignores synthetic keys.
- **Selection: "nothing selected".** The app did not copy on Ctrl+C (some
  apps use another shortcut), or the focus is on a menu.
- **Which app is focused, as the daemon sees it:**
  `busctl --user call io.github.makaravich.LayoutFix /io/github/makaravich/LayoutFix io.github.makaravich.LayoutFix Current`

## Known limitations

- Word / phrase retype assumes the text was typed in the layout that is active
  when you press the hotkey, and that the cursor did not move by other means
  (touchpad taps are not seen as clicks).
- Autocorrect that changes the pasted text breaks the cycle; the next press
  starts a new conversion instead.
- Keypad keys are retyped as they are, but are not shown in logs.
- KDE cannot bind `Ctrl+Pause` as a desktop shortcut (Ctrl turns Pause into
  Break); the daemon reads it directly, so this only matters for
  `convert-selection` without the daemon.

## Roadmap

- Layout switching for GNOME, Sway / Hyprland and plain X11
- AUR package

## Development

```bash
cargo test
cargo clippy --all-targets -- -D warnings
```

Crates: `crates/core` (XKB tables, conversion, config), `crates/backends`
(clipboard, uinput, Plasma D-Bus, KWin script), `crates/cli` (the
`layout-fix` binary: CLI, daemon with tray, egui settings window).

## License

MIT
