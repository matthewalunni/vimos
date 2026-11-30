# vimos

Keyboard hints for every macOS app. Press a key and every clickable thing in the focused
window gets a short label: type the label to click it. A scroll mode moves through lists
with `j`/`k`, `/` searches what's in a pane like nvim, a 3×3 grid can click anywhere,
even where apps expose nothing to click, and visual mode selects and copies text with vim
keys in any terminal.

It works the way Vimium works in a browser, but for Finder, Messages, Slack, Discord,
System Settings and most other apps. It reads the macOS Accessibility tree and draws
labels over the window; nothing is injected into the apps.

Part of [vim-everywhere](https://github.com/matthewalunni/vim-everywhere).

> Status: personal project, used daily. Tested on macOS 26 on Apple Silicon. Linux
> (Hyprland) and Windows are designed for but not built yet.

## What you get

| Command | Does |
|---|---|
| `vimos hint` | Labels everything clickable in the focused window. Type a label to click it (the letters you've typed dim). `Shift` on the last letter right-clicks. `Esc`, or running `vimos hint` again, cancels. |
| `vimos scroll` | Scroll mode on the focused pane, shown with a yellow outline. `j`/`k` move one row (they send arrow keys), `h`/`l` left/right, `d`/`u` half a page, `gg`/`G` top/bottom, `Tab` next pane, `Esc` or `i` to leave. |
| `/` (in scroll mode) | nvim-like search of what's in view in the pane. Type to outline matches (smartcase: case-insensitive unless you type a capital), `Enter` selects the current match, `n`/`N` go to the next/previous one, `Esc` clears. |
| `vimos visual` | Selects text with the keyboard, in any terminal or app where dragging selects text. Every word gets a label: type one to start there, or `/` and a few letters, then `Enter`. Extend with `h`/`l`, `w`/`b`/`e`, `0`/`$`, `j`/`k`; `v`/`V` switch between characters and whole lines; `y` copies and exits; `Esc` cancels. Also `v`/`V` in scroll mode, on that pane. |
| `vimos grid` | Splits the window 3×3, lettered `q w e` / `a s d` / `z x c`. Each letter zooms into that cell, `Backspace` zooms out, `Space` clicks the centre (`Shift+Space` right-clicks), `Esc` cancels. For canvases, games and anything without labels. |

Hint, grid and visual modes close after 10 seconds without a key. A mouse click or switching apps
ends any mode. While a mode is open, vimos takes every plain key, but key combos with
`Cmd`, `Ctrl` or `Option` still reach the app, so your window manager keys keep working.

vimos has **no hotkeys of its own**: you bind those three commands to keys with whatever
you already use (see [Hotkeys](#hotkeys)).

### How visual mode works

GPU-drawn terminals (Ghostty, kitty, WezTerm, Herdr) don't expose their text to
Accessibility, so visual mode reads the screen instead: it captures the window, finds the
words with macOS's on-device text recognition, and puts the labels on them. Then it
selects by holding down a real mouse drag that your keys move. The terminal draws its
own highlight, and `y` presses `Cmd-C`, so the copied text comes from the terminal and is
exact even where the text recognition misreads a character. If new output scrolls the
text while you select, the selection follows it, or is cancelled if the text is gone.

## Requirements

- macOS 14 or later.
- [Rust](https://rustup.rs) (stable). With Homebrew: `brew install rustup && rustup default stable`.
  Homebrew's rustup isn't on your `PATH` by default; add `$(brew --prefix rustup)/bin`.
- Xcode Command Line Tools, for `codesign`: `xcode-select --install`.
- A hotkey tool: [AeroSpace](https://github.com/nikitabobko/AeroSpace), [skhd](https://github.com/koekeishiya/skhd), [Hammerspoon](https://www.hammerspoon.org), Karabiner-Elements or similar.

## Install

```sh
git clone https://github.com/matthewalunni/vimos.git
cd vimos
./scripts/install-macos.sh
```

The script:

1. builds a release binary,
2. wraps it in `~/Applications/Vimos.app` (no Dock icon) and code-signs it,
3. links the command to `~/.local/bin/vimos`,
4. starts it now and at every login, with a LaunchAgent named `local.vimos`.

Then **grant Accessibility permission**: macOS shows a prompt, or go to System Settings →
Privacy & Security → Accessibility and turn on **Vimos**. vimos waits for this and starts
working within a couple of seconds, with no restart needed. Visual mode also needs
**Screen Recording** permission, asked for the first time you use it (System Settings →
Privacy & Security → Screen & System Audio Recording → **Vimos**). Check with:

```sh
vimos doctor
```

Make sure `~/.local/bin` is on your `PATH`.

### Signing: with or without an Apple developer certificate

macOS ties the Accessibility permission to the app's code signature.

- **With an Apple Development certificate** (free with an Apple ID in Xcode → Settings →
  Accounts), the script signs with it by default. Rebuilds keep the permission.
- **Without one**, sign ad hoc:

  ```sh
  VIMOS_SIGN_IDENTITY=- ./scripts/install-macos.sh
  ```

  This works, but every rebuild gets a new signature, so macOS forgets the permission.
  After each reinstall, remove Vimos from the Accessibility list with `−`, then add it
  again (or toggle it off and on).

To use a different certificate, set `VIMOS_SIGN_IDENTITY` to its name as shown by
`security find-identity -v -p codesigning`.

### Updating

```sh
git pull && ./scripts/install-macos.sh
```

## Hotkeys

Bind `vimos hint`, `vimos scroll`, `vimos grid` and `vimos visual` to keys. The examples use
`Option-;`, `Option-.`, `Option-/` and `Option-v`.

**AeroSpace** (`~/.aerospace.toml`, under `[mode.main.binding]`):

```toml
alt-semicolon = 'exec-and-forget ~/.local/bin/vimos hint'
alt-period = 'exec-and-forget ~/.local/bin/vimos scroll'
alt-slash = 'exec-and-forget ~/.local/bin/vimos grid'
alt-v = 'exec-and-forget ~/.local/bin/vimos visual'
```

**skhd** (`~/.skhdrc`):

```
alt - 0x29 : ~/.local/bin/vimos hint
alt - 0x2F : ~/.local/bin/vimos scroll
alt - 0x2C : ~/.local/bin/vimos grid
alt - v : ~/.local/bin/vimos visual
```

**Hammerspoon** (`~/.hammerspoon/init.lua`):

```lua
local vimos = os.getenv("HOME") .. "/.local/bin/vimos"
for key, cmd in pairs({ [";"] = "hint", ["."] = "scroll", ["/"] = "grid", v = "visual" }) do
  hs.hotkey.bind({ "alt" }, key, function() hs.task.new(vimos, nil, { cmd }):start() end)
end
```

Each command returns in a few milliseconds: it only tells the running daemon what to do.

## Config

Optional. Create `~/.config/vimos/config.toml`, then run `vimos reload`:

```toml
[hint]
alphabet = "asdfghjkl"   # letters used for labels, home row by default
font_size = 13

# Per app, keyed by bundle id: "click" sends a real mouse click instead of an
# accessibility press. Try it for apps where a label does nothing.
[apps."com.tinyspeck.slackmacgap"]
prefer = "click"

# Visual mode holds this key during its drag, so the drag selects text even when vim,
# tmux or htop inside the terminal has taken the mouse: none | shift | option | fn.
# Defaults: shift for Ghostty, Herdr, kitty, WezTerm and Alacritty; fn for Terminal;
# option for iTerm2; none elsewhere.
[apps."com.mitchellh.ghostty"]
select_modifier = "shift"
```

A missing or broken config falls back to defaults; `vimos doctor` shows any warnings.

## Troubleshooting

- **Nothing happens when I press the key.** Run `vimos doctor`. If the daemon isn't
  running, check `~/Library/Logs/vimos.log`: it says when it's waiting for Accessibility
  permission. Then check that your hotkey tool runs `~/.local/bin/vimos hint`; try the
  command in a terminal.
- **An app shows no labels, or a label does nothing.** See what vimos can find there:
  `vimos dump --pid $(pgrep -x AppName)`. If elements are listed but clicking does
  nothing, add `prefer = "click"` for that app (see [Config](#config)). Some apps expose
  nothing at all; use `vimos grid` there.
- **Electron apps (Slack, Discord, VS Code) start with few labels.** vimos switches on
  their accessibility support, and it takes effect the next time the app is brought to
  the front. Switch away and back once.
- **The keyboard feels stuck.** Press `Esc` or click the mouse. As a last resort:
  `launchctl kickstart -k gui/$(id -u)/local.vimos`.

Debug tools:

- `vimos dump 3`: waits 3 s (switch to an app), then prints what vimos can label there.
- `vimos dump --pid PID`: the same for any running app, without switching to it.
- `VIMOS_PROFILE=1 vimos dump …`: adds scan time, node count and roles seen.
- `VIMOS_TREE=1 vimos dump …`: the whole accessibility tree (role, subrole, frame, actions).
- `VIMOS_SEARCH=1 vimos dump …`: what `/` search finds in each pane, and how long it takes.

## Uninstall

```sh
launchctl bootout gui/$(id -u)/local.vimos
rm -rf ~/Applications/Vimos.app ~/Library/LaunchAgents/local.vimos.plist ~/.local/bin/vimos
rm -rf ~/.config/vimos ~/Library/Caches/vimos ~/Library/Logs/vimos.log
```

Then remove Vimos from System Settings → Privacy & Security → Accessibility.

## Limitations

- macOS only for now.
- Keys assume a US keyboard layout.
- `/` search covers what's in view in a pane, not rows scrolled out of view.
- Visual mode selects only what's on screen, and its labels and `/` follow what the text
  recognition read, which is less reliable for small or unusual fonts (Terminal.app's
  default font reads worst). The copied text is always exact.
- Some apps report no scrollable panes (Messages), so scroll mode has nothing to work on
  there; hints and the grid still work.
- A few apps answer accessibility queries slowly (Messages takes about 0.2 s), so labels
  appear with a short delay.

## How it works

A small daemon (`vimos daemon`, started by the LaunchAgent) owns the Accessibility
permission. The `vimos hint|scroll|grid|visual` commands send one line to it over a Unix socket.
To label a window it walks that window's accessibility tree, keeps what can be pressed and
is visible, and draws labels on a transparent, click-through panel that never takes
focus. While a mode is open, an event tap takes plain key presses and hands them to the
mode; clicks are real mouse events or accessibility presses.

The logic (labels, modes, search, grid) lives in an OS-independent core with its own
tests; the macOS backend implements a small platform interface that a Linux or Windows
backend can implement later.

```
crates/core      labels, hint/scroll/search/grid/visual state machines, text grid, config
crates/platform  the interface each OS backend implements
crates/macos     macOS backend: accessibility scan, overlay, event tap, input, screen OCR
crates/vimos     the daemon, the CLI and the controller that ties them together
```

Design notes: [docs/superpowers/specs/2026-11-27-vimos-design.md](docs/superpowers/specs/2026-11-27-vimos-design.md).

## Development

```sh
cargo test --workspace
cargo clippy --workspace --all-targets -- -D warnings
./scripts/install-macos.sh   # rebuild, re-sign and restart the daemon
```
