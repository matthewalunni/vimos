# vimos Settings: remappable keys, built-in hotkeys, menu bar

Date: 2026-11-30. Status: draft for approval (builder check done).

## Why

vimos is meant to work for people other than its author. Today a new user has to install
a second tool (AeroSpace, skhd, Hammerspoon) and copy bindings from the README before
vimos does anything, and every key inside a mode is hardcoded. People coming from Homerow
expect a Settings window: click a shortcut, press new keys, done.

Success: install, grant permission, press `Option-;` and hints appear, with no other tool
and no TOML. Anyone who wants different keys changes them in Settings and the change
applies straight away.

## Goals

- vimos registers its own global hotkeys for the four modes, on by default:
  hint `Option-;`, scroll `Option-.`, grid `Option-/`, visual `Option-v`.
- Every key inside every mode can be remapped.
- A native Settings window, reached from a menu bar icon and from `vimos settings`.
- Settings and `config.toml` stay in sync: the file is the single source of truth.

## Non-goals

- Linux and Windows settings screens. Each future backend builds its own.
- Remapping anything outside vimos's own keys (no general key remapper).
- Non-US keyboard layouts (still a known limitation).
- Per-app keymaps.

## Anti-goals (a failure even if it technically works)

- A remap that leaves a user unable to get out of a mode. `Esc` and a mouse click always
  leave every mode, whatever the keymap says.
- Settings silently overwriting a hand-edited `config.toml` (lost comments, lost keys).
- Two bindings in one mode on the same key with no warning.
- Breaking people who bind `vimos hint` etc. in AeroSpace or skhd. That keeps working.

## Constraints

- Rust only, one process: the window lives in the existing daemon
  (`crates/vimos/src/daemon.rs`, an accessory `NSApplication` on the main thread) and is
  built with `objc2-app-kit`, like the overlay.
- Core stays OS-independent: keymaps are plain data in `crates/core`; the modes look keys
  up in them instead of matching literals.
- The LaunchAgent restarts the daemon only on a failed exit (`SuccessfulExit = false`), so a
  clean exit from Quit stays quit until next login.

## Approaches considered

- **A. Native AppKit window in Rust, inside the daemon (chosen).** No new language, build
  step or process; saving applies directly. Costs: verbose layout code, and the shortcut
  recorder is written by hand.
- B. SwiftUI app bundled in Vimos.app. Fastest UI work and a ready-made recorder, but a
  second language, a Swift build in the install script and a second process.
- C. HTML page in a web view (`wry`). Could be reused on Linux/Windows, but doesn't feel
  native and adds a large dependency for one screen.

Matt picked A. Global hotkeys use Carbon `RegisterEventHotKey` (no extra permission, and
vimos doesn't watch every keystroke the way an always-on event tap would). This choice was
stated by Claude, not discussed.

## What was decided

### Menu bar and entry points (agreed with Matt)

- A menu bar icon (`NSStatusItem`) with **Settings…** and **Quit vimos**.
- General page has **Show menu bar icon**. When hidden, `vimos settings` still opens the
  window.
- `vimos settings`: new CLI command and IPC line, opens and focuses the window.
- Settings opens on first launch.

### Before Accessibility is granted (Matt picked this)

Settings and the menu bar icon appear straight away, before permission is granted. The
top of General shows a permission step: "vimos needs Accessibility" with an **Open System
Settings** button, which turns into a check mark once granted (and the same for Screen
Recording, marked as needed only for visual mode). On first launch Settings opens on this
page. This means reworking startup: today `daemon::run` blocks the main thread in
`wait_for_accessibility()` before `app.run()` and re-execs itself. Instead the run loop
starts at once, permission is polled on a timer, and the hint, scroll, grid and visual
commands and hotkeys say "needs Accessibility permission" until it's granted. Whether the
re-exec is still needed once permission arrives is for the builder to find out; if it is,
the window must come back on the same page.

### Settings window layout (Matt picked B from mockups)

A resizable window with a sidebar like System Settings: **General, Hint, Scroll, Visual,
Grid**. Each mode page starts with that mode's hotkey, then its keys in small groups. Each
key is a field: click it, press the new key; `Esc` while recording cancels the recording,
`Delete` clears a mode hotkey. A **Restore defaults** button per page.

- General: permission status (above), show menu bar icon, config file path with
  "Reveal in Finder". No "open at login" switch (Claude's call: not asked for, and the
  window lives in the process that switch would stop).
- Hint: hotkey, label alphabet (text field), label font size. Right-click stays "Shift on
  the last letter".
- Scroll: hotkey; down, up, left, right, half page down/up, top, bottom, next pane,
  search, visual, visual line, exit (`i`); search next/previous match (`n`/`N`).
- Visual: hotkey; left, right, next word, back word, end of word, line start, line end,
  down, up, characterwise, linewise, copy (`y`), search (`/`).
- Grid: hotkey; the nine cell letters, click, zoom out. Right-click stays Shift+click key.

### Config schema

The window reads and writes `~/.config/vimos/config.toml`. New tables, all optional:

```toml
[general]
menu_bar_icon = true

[hotkeys]            # "" disables one, for people who bind it elsewhere
hint = "option+;"
scroll = "option+."
grid = "option+/"
visual = "option+v"

[keys.scroll]
down = "j"
top = "g g"          # two keys in a row: only scroll's "top" allows this
bottom = "G"         # capital means Shift

[keys.visual]
copy = "y"

[keys.grid]
cells = "qweasdzxc"  # row by row, top-left first
```

Unknown action names and unparsable keys fall back to their default with a warning, like
the existing config (`Config::parse` never fails).

### Conflicts

Within a mode, two actions on the same key (or one action's key being the first key of
another's two-key binding) is a clash. The window shows the clash in red under both rows
and doesn't save until it's fixed. Also checked: hint alphabet letters against hint keys,
grid cells against grid keys, and the visual `/` key against the alphabet (visual start
labels use the hint alphabet). A mode hotkey that macOS refuses to register (taken by
another app) shows "In use by another app" next to it, and `vimos doctor` reports it.

### Which keys a binding can be (Claude's call)

Keys inside a mode are any plain key, with or without Shift: letters, digits, punctuation,
`Tab`, `Space`, `Backspace`, `Enter`. No `Cmd`, `Ctrl` or `Option`, so the README's promise
that those combos reach the app still holds, and `crates/macos/src/keys.rs` capture
doesn't change. Two-key bindings exist only for scroll's "top" (today's `gg`); everywhere
else a binding is one key. Mode hotkeys are a key plus at least one of Cmd, Ctrl, Option
(Shift allowed alongside).

### Migration (Claude's call)

Hotkeys are on by default for everyone, upgrades included. If another app already holds
the combo (for example an existing AeroSpace binding), registration fails and Settings
shows "In use by another app" next to it; `vimos doctor` reports it too. Because
registration may still succeed alongside some tools, `scripts/install-macos.sh` warns when
it finds `vimos` bindings in `~/.aerospace.toml` or `~/.skhdrc` and says to remove them or
clear the vimos hotkeys, since a key firing `vimos hint` twice cancels itself.

## Calls made by Claude (open to change)

- Saving uses `toml_edit` so comments and unknown keys in a hand-edited file survive.
- Saving writes the file and reloads the daemon in-process; no "Apply" button.
- "First launch" means a marker file (`~/Library/Application Support/vimos/onboarded`) is
  missing, not "no config file", so the LaunchAgent restarting doesn't reopen the window.
- `Esc` isn't remappable: it always leaves every mode.
- Scroll's "top" recorder takes two presses within 0.6 s; every other recorder takes one.
- Defaults reproduce today's keys exactly, so nothing changes for anyone who never opens
  Settings except the new hotkeys and menu bar icon.

## Left to the builder

- How keymap lookup is threaded through `HintMode`, `ScrollMode`, `SearchMode`,
  `VisualMode` and `GridMode`, and their tests.
- The recorder view's AppKit implementation and the hotkey string format parser.
- Status item icon (a template image derived from `packaging/icon.svg`).
- README rewrite: Hotkeys section becomes "change them in Settings", tool bindings become
  optional.
