<img src="docs/images/icon.png" alt="vimos icon: a goldenrod V over an olive diamond" width="128">

# vimos

Keyboard hints for every macOS app. Press a key (the hotkeys are built in) and every clickable thing in the focused
window gets a short label: type the label to click it. A scroll mode moves through lists
with `j`/`k`, `/` searches what's in a pane like nvim, a 3×3 grid can click anywhere,
even where apps expose nothing to click, points mode labels an even grid over the
whole screen, and visual mode selects and copies text with vim
keys in terminals, browsers and any app where dragging selects text.

It works the way Vimium works in a browser, but for Finder, Messages, Slack, Discord,
System Settings and most other apps. It reads the macOS Accessibility tree and draws
labels over the window; nothing is injected into the apps.

<img src="docs/images/hint-mode.gif" alt="Hint mode with no mouse: Finder gets a yellow label on everything clickable, typing ss opens Applications, sd and Cmd-O open Calculator, then labels on every Calculator button type 12 × 3 = 36" width="900">

*Hint mode: Finder to Calculator to 12 × 3 = 36, all from the keyboard.*

https://github.com/user-attachments/assets/625d565d-d90d-44cb-8348-5efdc71c3d16

*The 58-second tour, with sound: hint mode, scroll and search, the grid, points mode, and visual mode in a terminal and in Chrome.*

Part of [vim-everywhere](https://github.com/matthewalunni/vim-everywhere).

> Status: personal project, used daily. Tested on macOS 26 on Apple Silicon. Linux
> (Hyprland) and Windows are designed for but not built yet.

## What you get

The hotkeys are built in: `Option-;` hint, `Option-'` points, `Option-.` scroll,
`Option-/` grid and `Option-v` visual. Each one is also a command (`vimos hint` and so on). A menu bar icon
opens Settings, where you can change any key.

| Command | Does |
|---|---|
| `vimos hint` | Labels everything clickable in the focused window. Type a label to click it (the letters you've typed dim). `Shift` on the last letter right-clicks. `Esc`, or running `vimos hint` again, cancels. |
| `vimos scroll` | Scroll mode on the focused pane, shown with a yellow outline. `j`/`k` move one row, `h`/`l` left/right, `d`/`u` half a page, `gg`/`G` to the first/last row, `Tab` next pane, `Esc` or `i` to leave. In lists (Finder, sidebars, tables) every key moves the selection, so they work together; elsewhere `d`/`u`/`gg`/`G` scroll the view. |
| `/` (in scroll mode) | nvim-like search of what's in view in the pane. Type to outline matches (smartcase: case-insensitive unless you type a capital), `Enter` selects the current match, `n`/`N` go to the next/previous one, `Esc` clears. |
| `vimos visual` | Selects text with the keyboard, in any terminal or app where dragging selects text. Every word gets a label: type one to start there, or `/` and a few letters, then `Enter`. Extend with `h`/`l`, `w`/`b`/`e`, `0`/`$`, `j`/`k`; `v`/`V` switch between characters and whole lines; `y` copies and exits; `Esc` cancels. Also `v`/`V` in scroll mode, on that pane. |
| `vimos points` | Labels an even grid of points over the whole display holding the focused window, whatever is under them. Type a label to click there; `Shift` on the last letter right-clicks; `Esc` cancels. `vimos points --move` only moves the pointer. For canvases, images, games and empty spots where hint mode finds nothing. The spacing and letters are set on the Points page in Settings. |
| `vimos grid` | Splits the window 3×3, lettered `q w e` / `a s d` / `z x c`. Each letter zooms into that cell, `Backspace` zooms out, `Space` clicks the centre (`Shift+Space` right-clicks), `Esc` cancels. For canvases, games and anything without labels. |

Hint, points, grid and visual modes close after 10 seconds without a key. A mouse click or switching apps
ends any mode. While a mode is open, vimos takes every plain key, but key combos with
`Cmd`, `Ctrl` or `Option` still reach the app, so your window manager keys keep working.

Every key in the tables below can be changed, except `Esc` (see [Hotkeys and keys](#hotkeys-and-keys)).

### The grid, step by step

Use the grid where hint mode finds nothing to label: canvases, games, the iOS Simulator,
or any spot that isn't a button. It narrows down to a point in a few keys, then clicks
there.

The nine letters match the left side of your keyboard, so each key sits where its cell
is:

```
q w e        top-left     top      top-right
a s d   →    left        middle    right
z x c        bottom-left  bottom   bottom-right
```

**1. Open the grid.** Press your grid key (`Option-/` by default, or run
`vimos grid`). The focused window splits into 9 cells.

<img src="docs/images/grid-1.png" alt="A TextEdit window split into a 3 by 3 grid with yellow lines, each cell labelled Q W E, A S D, Z X C" width="600">

**2. Press the letter of the cell your target is in.** The grid shrinks into that cell
and splits it into 9 again. Here `q` zoomed into the top-left cell:

<img src="docs/images/grid-2.png" alt="The same window after pressing q: a smaller 3 by 3 grid covers only the top-left ninth of the window" width="600">

**3. Keep going until a cell sits on your target.** Each letter makes the cells 3 times
smaller. One or two letters is usually enough, three for something tiny. Here `q` then
`a`:

<img src="docs/images/grid-3.png" alt="After pressing q then a: a very small 3 by 3 grid over a few lines of text" width="600">

**4. Press `Space` to click the centre of the current area.** The grid closes and the
click lands there. `Shift+Space` right-clicks instead.

While the grid is open:

| Key | Does |
|---|---|
| `q w e a s d z x c` | Zoom into that cell |
| `Space` | Click the centre of the current area |
| `Shift+Space` | Right-click it |
| `Backspace` | Zoom back out one level |
| `Esc` | Close the grid without clicking |

Every key here except `Esc` can be changed in Settings.

The cell labels are drawn as capitals, but you type them lowercase. When cells get too
small to split (under 6 points), more letters are ignored; press `Space`. The grid also
closes by itself after 10 seconds without a key.

Example: `Option-/`, `s`, `Space` clicks the middle of the window.

### Points, step by step

Points mode is the one-step version of the grid: every spot gets its label at once, so
two or three letters click it. Use it on canvases, images, maps, games, or anywhere hint
mode has nothing to label. It works like the hint mode in
[warpd](https://github.com/rvaiya/warpd).

**1. Open it.** Press your points key (`Option-'` by default, or run `vimos points`).
The whole display holding the focused window gets an even grid of
yellow labels, over windows, the desktop and the Dock alike.

**2. Type the label nearest your target.** The labels use your hint letters
(`asdfghjkl` unless you changed them) and get only as long as the grid needs: three
letters at the default spacing. On a display too big for three-letter labels (a 4K
screen at full resolution), vimos widens the spacing until they fit, rather than
covering the screen in four-letter labels. After each letter only the labels
starting with what you've typed stay.

**3. The click lands under the label.** Points mode closes and clicks the spot the label
covered. `Shift` on the last letter right-clicks instead. With `vimos points --move`, the
pointer only moves there, so you can scroll or drag from that spot.

`Backspace` takes back a letter, `Esc` closes without clicking, and points mode closes by
itself after 10 seconds without a key.

**Making the grid finer or coarser.** On the Points page in Settings:

- **Spacing** is about how far apart the points are, in screen points (50 by default,
  at least 40). At 50 a 1440×900 screen gets 29 × 18 = 522 points. Smaller spacing
  means more points, up to what three-letter labels can cover (729 with the nine
  home-row letters); past that the spacing is widened to fit.
- **Label letters** are points mode's own letters. Leave it empty to use the hint
  letters. More letters keep labels short: with 26, the 522 points above need only two
  letters each, but some of them are off the home row. Hint mode keeps its own letters
  either way.

For a spot between two labels, use the grid, which zooms in as far as you need.

### Visual mode, step by step

Use visual mode to copy text from a terminal (Ghostty, Herdr, Terminal, iTerm2, kitty,
WezTerm) or anywhere a mouse drag selects text, without touching the mouse.

**1. Open it.** Press your visual key (`Option-v` by default, or run
`vimos visual`). After about half a second, every word in the focused window gets a
yellow label. From scroll mode, `v` does the same on the outlined pane.

**2. Pick where the selection starts.** Type the label on the first word you want.
Or press `/`, type a few letters of that word, and press `Enter`: it starts at the first
match. The search forgives small misreads and ignores case unless you type a capital.

**3. Extend the selection.** Move with the keys below. The app highlights the selection
as you go, the same as a mouse drag.

**4. Press `y` to copy.** The selection is copied to the clipboard and visual mode closes.
Paste it anywhere with `Cmd-V`.

While visual mode is open:

| Key | Does |
|---|---|
| label letters | Start the selection at that word |
| `/` then text, `Enter` | Start at the first word that matches |
| `h` / `l` | One character left / right |
| `w` / `b` / `e` | Next word / back a word / end of the word |
| `0` / `$` | Start / end of the line |
| `j` / `k` | Line down / up |
| `v` / `V` | Select characters / whole lines |
| `y` | Copy and close |
| `Esc` | Close without copying |

Every key here except `Esc` can be changed in Settings.

To select whole lines, press `V` after picking the start. In scroll mode, `V` opens visual
mode straight in whole-line selection.

Example: to copy a file path at the end of an error line, press `Option-v`, type `/` and the
start of the path, `Enter`, `$`, `y`.

**How it works.** GPU-drawn terminals don't expose their text to Accessibility, so
visual mode reads the window instead. It captures the window and finds the words with
macOS's on-device text recognition. Then it selects by holding a real mouse drag that
your keys move. `y` presses `Cmd-C`, so the text comes from the app itself and is exact,
even where the text recognition misread a character. If new output scrolls the text
while you select, the selection follows it, or closes with "text moved, selection
cancelled" if the text is gone.

## Requirements

- macOS 14 or later.
- [Rust](https://rustup.rs) (stable). With Homebrew: `brew install rustup && rustup default stable`.
  Homebrew's rustup isn't on your `PATH` by default; add `$(brew --prefix rustup)/bin`.
- Xcode Command Line Tools, for `codesign`: `xcode-select --install`.

## Install

There's no download yet: you build vimos from source with one script. Setup takes three
steps, and you only do it once per Mac.

**1. Build and install.**

```sh
git clone https://github.com/matthewalunni/vimos.git
cd vimos
./scripts/install-macos.sh
```

The script:

1. builds a release binary,
2. wraps it in `~/Applications/Vimos.app` (no Dock icon) and code-signs it,
3. links the command to `~/.local/bin/vimos`,
4. starts vimos now and at every login, with a LaunchAgent named `local.vimos`.

You never start vimos yourself. It runs in the background, starts at login and restarts
if it stops. That one background process covers every app.

**2. Grant Accessibility permission.** macOS shows a prompt. If it doesn't, go to System
Settings → Privacy & Security → Accessibility and turn on **Vimos**. vimos waits for
the permission and starts working within a couple of seconds, with no restart needed.
Visual mode also needs **Screen Recording** permission, asked for the first time you use
it (System Settings → Privacy & Security → Screen & System Audio Recording → **Vimos**).
Check with:

```sh
vimos doctor
```

Make sure `~/.local/bin` is on your `PATH`.

**3. Press `Option-;`.** Labels appear on the focused window. Change any key in Settings
(menu bar icon → Settings…, or `vimos settings`). Settings opens by itself the first
time vimos starts, with the permission steps. See [Hotkeys and keys](#hotkeys-and-keys).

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

## Hotkeys and keys

**Settings.** Click the vimos icon in the menu bar and choose Settings…, or run
`vimos settings`. Opening Vimos.app (in `~/Applications`, or from Spotlight) opens
Settings too, and starts vimos again if it was quit. The sidebar has General, Hint, Points, Scroll, Visual and Grid. General has the
permission steps. Each mode page has its hotkey and every key of that mode. Click a
field, then press the new key. A clash shows in red, and Restore defaults puts the
original keys back. Every key except `Esc` can be changed.

The defaults:

| Mode | Hotkey |
|---|---|
| Hint | `Option-;` |
| Points | `Option-'` |
| Scroll | `Option-.` |
| Grid | `Option-/` |
| Visual | `Option-v` |

**The config file.** Settings writes `~/.config/vimos/config.toml`; you can edit it by hand
too, then run `vimos reload`. Hotkeys go in `[hotkeys]`. Write modifiers (`ctrl`, `option`,
`shift`, `cmd`) joined with `+`, then the key. An empty string turns that hotkey off.

```toml
[general]
menu_bar_icon = true        # false hides the menu bar icon; `vimos settings` still works

[hotkeys]
hint = "option+;"
scroll = "option+."
grid = "option+/"
visual = "option+v"
points = "option+'"
# visual = ""               # no hotkey for visual mode
# hint = "ctrl+option+h"
```

Keys inside a mode go in `[keys.scroll]`, `[keys.visual]` and `[keys.grid]`, as
`action = "key"`. A key is one character (`j`, `G`, `$`), a name (`tab`, `space`,
`backspace`, `enter`), or two keys with a space between for a sequence (`"g g"`). Any
action you leave out keeps its default.

```toml
[keys.scroll]
down = "j"
up = "k"
left = "h"
right = "l"
half_down = "d"
half_up = "u"
top = "g g"
bottom = "G"
next_pane = "tab"
search = "/"
visual = "v"
visual_line = "V"
exit = "i"
search_next = "n"
search_prev = "N"

[keys.visual]
left = "h"
right = "l"
word_next = "w"
word_prev = "b"
word_end = "e"
line_start = "0"
line_end = "$"
down = "j"
up = "k"
charwise = "v"
linewise = "V"
copy = "y"
search = "/"

[keys.grid]
click = "space"
zoom_out = "backspace"
cells = "qweasdzxc"   # nine different letters, top-left to bottom-right
```

A clash, or a value vimos can't read, shows in `vimos doctor` and falls back to the
defaults.

### Using AeroSpace or skhd instead

If you'd rather keep your hotkeys in a tool you already use, turn off the built-in one
and bind the command there. For each mode you bind this way, clear its hotkey in
Settings or set it to `""`:

```toml
[hotkeys]
hint = ""
scroll = ""
grid = ""
visual = ""
points = ""
```

Otherwise one key can run a mode twice. The examples use the default keys: `Option-;`,
`Option-.`, `Option-/`, `Option-v` and `Option-'`.

**AeroSpace** (`~/.aerospace.toml`, under `[mode.main.binding]`):

```toml
alt-semicolon = 'exec-and-forget ~/.local/bin/vimos hint'
alt-period = 'exec-and-forget ~/.local/bin/vimos scroll'
alt-slash = 'exec-and-forget ~/.local/bin/vimos grid'
alt-v = 'exec-and-forget ~/.local/bin/vimos visual'
alt-quote = 'exec-and-forget ~/.local/bin/vimos points'
```

**skhd** (`~/.skhdrc`):

```
alt - 0x29 : ~/.local/bin/vimos hint
alt - 0x2F : ~/.local/bin/vimos scroll
alt - 0x2C : ~/.local/bin/vimos grid
alt - v : ~/.local/bin/vimos visual
alt - 0x27 : ~/.local/bin/vimos points
```

**Hammerspoon** (`~/.hammerspoon/init.lua`):

```lua
local vimos = os.getenv("HOME") .. "/.local/bin/vimos"
for key, cmd in pairs({ [";"] = "hint", ["."] = "scroll", ["/"] = "grid", v = "visual", ["'"] = "points" }) do
  hs.hotkey.bind({ "alt" }, key, function() hs.task.new(vimos, nil, { cmd }):start() end)
end
```

Each command returns in a few milliseconds: it only tells the running daemon what to do.

## Config

Optional. Settings and hand edits both use `~/.config/vimos/config.toml`; run `vimos reload`
after editing it. Keys and hotkeys are covered in [Hotkeys and keys](#hotkeys-and-keys). The rest:

```toml
[hint]
alphabet = "asdfghjkl"   # letters used for labels, home row by default
font_size = 13

[points]
spacing = 50             # about how far apart the points are (at least 40)
# alphabet = "asdfghjklqwertyuiop"   # its own letters; unset uses [hint] alphabet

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
  permission. Then try `vimos hint` in a terminal. If that works, the hotkey is the
  problem: check it in Settings.
- **vimos was quit, or the menu bar icon is hidden.** Open Vimos.app: it starts vimos
  again and opens Settings.
- **"In use by another app" in Settings, or in `vimos doctor`.** Another app already holds
  that hotkey, and macOS won't give it to vimos. Pick another key in Settings, or free it
  in the other app.
- **A key opens a mode and it closes at once.** The same key is probably also bound in
  a hotkey tool (AeroSpace, skhd, Hammerspoon), so both run and the second press cancels
  the first. Remove the binding there, or clear the vimos hotkey (see
  [Using AeroSpace or skhd instead](#using-aerospace-or-skhd-instead)).
- **An app shows no labels, or a label does nothing.** See what vimos can find there:
  `vimos dump --pid $(pgrep -x AppName)`. If elements are listed but clicking does
  nothing, add `prefer = "click"` for that app (see [Config](#config)). Some apps expose
  nothing at all; use `vimos grid` there.
- **Electron apps (Slack, Discord, VS Code) start with few labels.** vimos switches on
  their accessibility support, and it takes effect the next time the app is brought to
  the front. Switch away and back once.
- **Visual mode shows no labels**, or "vimos needs Screen Recording permission". Turn
  on **Vimos** in System Settings → Privacy & Security → Screen & System Audio
  Recording, then run `launchctl kickstart -k gui/$(id -u)/local.vimos`.
- **In visual mode, nothing gets selected inside vim, tmux or htop.** Those programs
  take the mouse for themselves, and vimos holds a key during its drag to get past them.
  The right key depends on the terminal; set `select_modifier` for yours (see
  [Config](#config)).
- **Visual mode says "text moved, selection cancelled".** The text you picked scrolled
  away or changed while you selected. Start again once the output settles.
- **`y` copied nothing.** Check `~/Library/Logs/vimos.log` for "copy didn't reach the
  clipboard".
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
- Catalyst apps (Messages) have no ordinary scroll panes. vimos finds their panes another
  way, the conversation list and the chat in Messages, and scrolls them with the mouse
  wheel: `j`/`k` by `scroll.line` (40 pt), `d`/`u` half a page, `gg`/`G` to the ends, `Tab`
  to the other pane. It starts on the pane holding the focused field, so the chat while
  you're typing. `/` search doesn't work there. An app with no panes at all gets the whole
  window scrolled at its centre the same way.
- A few apps answer accessibility queries slowly (Messages takes about 0.2 s), so labels
  appear with a short delay.

## How it works

A small background process (`vimos daemon`, started by the LaunchAgent) owns the Accessibility
permission. The `vimos hint|points|scroll|grid|visual` commands, and the built-in hotkeys, send one line to it over a Unix socket.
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
