# vimos — design

Date: 2026-11-27
Status: draft, awaiting Matt's approval of the full doc

## Intent

Matt is tired of reaching for the mouse in desktop apps, Slack above all. vimos is a
keyboard-driven way to click, scroll and focus anything on screen, in the spirit of
Vimium but for every app. It is a personal tool, not a product: there is no App Store
build, no onboarding and no settings UI. It replaces Homerow, which Matt doesn't want to
pay for and can't customize.

vimos is one tool in Matt's wider "vim everywhere" setup. A separate, pinned GitHub repo
called `vim-everywhere` will hold only a README that links vimos, termbrowse, and Matt's
AeroSpace, Vimium and Hyprland configs. vimos shares no code with termbrowse.

## Goals

- Press one key in any app and see a short label on every clickable thing in the focused
  window. Type the label to click it.
- Works in Slack and other Electron apps, which hide their accessibility tree by default.
- Scroll the content pane under focus with `j`/`k`/`d`/`u`/`gg`/`G`, without the mouse.
- Feels instant: labels on screen in under 150 ms on a large Slack window.
- Runs on macOS now. The code is laid out so that Hyprland (Matt's Arch box) and Windows
  can be added later as backends, without changing the core.
- Driven by Matt's existing key setup: AeroSpace on macOS, `bind` lines on Hyprland, and
  Corne layers on top of both.

## Non-goals

- Vim motions inside text fields. kindaVim or similar covers that.
- Window management. AeroSpace and Hyprland already do it.
- Browser navigation. Vimium already does it; vimos may still work in browsers but is
  not tuned for them.
- A settings window, menu-bar preferences or onboarding. Configuration is a TOML file.
- Distribution to other people (notarization, auto-update, installers).
- Hyprland and Windows backends in v1. Only the interface they will plug into.

## Anti-goals (a failure even if it works)

- **Stealing focus.** Starting hint mode must not activate another app or change which
  window AeroSpace thinks is focused.
- **Breaking AeroSpace.** vimos must not set `AXEnhancedUserInterface` on any app: it is
  known to break window managers' ability to move and resize windows. Use only
  `AXManualAccessibility` for Electron.
- **Keys leaking.** While a vimos mode is active, typed keys must never reach the app
  underneath.
- **Re-granting permission after every rebuild.** macOS ties the Accessibility
  permission to the code signature, so the dev build must be signed with a stable
  identity (Matt's Apple Development certificate), not ad-hoc.
- **Lag.** If labels take visibly long to appear, Matt will go back to the mouse.

## Constraints

- macOS (current), Apple Silicon. Matt has Apple Development and Developer ID signing
  identities installed.
- Rust is not installed yet; setup includes `rustup`.
- AeroSpace is the key-binding layer. Free `alt-` keys today include `;`, `.`, `/`, `d`,
  `n`, `o`, `p`, `u`, `y`. `alt-f`, `alt-g` and `alt-s` are taken.
- Config lives in `~/.config/vimos/config.toml`, so chezmoi can manage it. The chezmoi
  repo stays local and is never pushed unless Matt asks.
- Hyprland, when it comes, supports layer-shell (for overlays) and virtual-pointer (for
  clicks), so the design must not assume macOS-only concepts in the core.

## Approaches considered

1. **Rust, shared core plus one backend per OS (chosen).** The core (labels, modes,
   filtering, config, grid math) is plain Rust and fully unit-tested. Each OS implements
   a small platform interface. There are maintained crates for every OS: `objc2` and
   Core Foundation bindings on macOS, Microsoft's `windows` crate for UI Automation, and
   `atspi` plus `smithay-client-toolkit` on Hyprland. The cost is that macOS
   accessibility calls are clunkier from Rust than from Swift. Matt chose this because he
   may want it on Arch and Windows later.
2. **Native Swift app.** Best on macOS and the same language as Matt's iOS apps, but it
   has no realistic path to Hyprland or Windows. Rejected for that reason.
3. **Hammerspoon (Lua) script.** Fastest prototype, but too slow on big Electron trees,
   permanently tied to Hammerspoon, and macOS only.
4. **Fork Vimac.** Works today, but it's archived, Swift, macOS only, and carries someone
   else's design.
5. C/Zig, Go, Python and Tauri/Electron were also considered and dropped. C and Zig mean
   hand-written bindings, Go handles Objective-C and Wayland poorly, Python is slow and
   hard to package, and a web runtime is too heavy for an overlay.

## Design

### How it's triggered

vimos runs as a long-lived daemon that holds the Accessibility permission. A small CLI,
the same binary, sends commands to the daemon over a Unix socket:

```
vimos daemon        # run in the background (login item on macOS, exec-once on Hyprland)
vimos hint          # show labels on the focused window
vimos scroll        # enter scroll mode
vimos grid          # enter grid mode (v1.1)
vimos reload        # re-read config
```

v1 has no global-hotkey code of its own. Keys come from the window manager:

```toml
# ~/.aerospace.toml (proposed)
alt-semicolon = 'exec-and-forget vimos hint'
alt-period    = 'exec-and-forget vimos scroll'
alt-slash     = 'exec-and-forget vimos grid'
```

On Hyprland the same commands go in `bind = SUPER, semicolon, exec, vimos hint`. That
keeps key handling identical across machines and lets Corne layers map to them.

The CLI must return fast (a few ms) because AeroSpace spawns a process for every press.

### Hint mode

1. Find the frontmost app and its focused window.
2. If the app is Electron or Chromium-based and hasn't been primed, set
   `AXManualAccessibility = true` on the app element. The first scan after priming can
   come back nearly empty, so retry once after a short delay (around 100 ms; tune it).
3. Walk the window's accessibility tree and collect elements that can be acted on: they
   expose an `AXPress` action, or have a role like button, link, checkbox, radio button,
   tab, menu item, row, cell, text field or text area. Skip elements that are hidden,
   have zero size, or lie outside the visible part of the window. Merge elements whose
   frames almost coincide, such as a row and the single button that fills it.
4. Generate prefix-free labels from the configured alphabet (default: the home row,
   `asdfghjkl`). The fewest characters win, and closer or larger elements get shorter
   labels.
5. Draw the labels on a transparent overlay above the window.
6. Capture keys until the mode ends:
   - Typing narrows the visible labels. When exactly one matches, act on it and exit.
   - `Esc` cancels. `Backspace` removes the last character.
   - Holding `Shift` while typing the last character right-clicks instead.
   - An option for a "move mouse only" action is left to the builder (see below).
7. **Acting on an element:** text fields get focus. Everything else gets `AXPress` if it
   supports it. Otherwise vimos synthesizes a left click at the element's center, which
   is often more reliable in Electron. Which to prefer per role is decided by testing in
   Slack.

**Speed.** Fetch attributes in batches (`AXUIElementCopyMultipleAttributeValues`), set a
short messaging timeout so one stuck app can't hang the daemon, and walk sibling
subtrees in parallel if a single-threaded walk misses the 150 ms target.

*(Builder's call:)* 150 ms is a target, not a hard requirement. v1 scans only when asked
and keeps no state between scans. A background cache kept fresh by accessibility
notifications is not in v1. If a tuned on-demand scan still feels slow in Slack, bring
it back to Matt as a separate decision.

### Scroll mode

1. Pick the scroll area: the scrollable element under the focused element, else the
   largest scroll area in the window. If there are several large ones, as in Slack's
   sidebar and message list, show labels on them first and let Matt pick.
2. Draw a thin outline around the active area so it's clear what will scroll.
3. Keys: `j`/`k` scroll a line, `d`/`u` half a page, `gg`/`G` top and bottom, `h`/`l`
   horizontal, `Tab` cycles scroll areas. `Esc` or `i` exits. Scrolling uses synthesized
   scroll-wheel events at the area's center, because accessibility scroll actions are
   unreliable in Electron.

### Grid mode (v1.1, after hint and scroll work)

A warpd-style fallback for things with no accessibility elements, like canvases, some
Simulator content and games. The screen splits into a 3×3 grid, each key narrows to one
cell, and `Space` clicks the center. All the math lives in the core, and the backend
only draws rectangles and clicks.

### Key capture and overlay on macOS

- **Overlay:** one borderless, transparent, non-activating panel per screen, at a window
  level above normal windows. It ignores mouse events and never becomes key, so focus
  and AeroSpace's state are untouched. Labels are drawn with Core Animation layers or
  Core Graphics.
- **Key capture:** a `CGEventTap` that is enabled only while a mode is active. It
  swallows every key event and passes it to the core. It is disabled the moment the
  mode exits.
- **Failsafe:** if the tap is disabled by macOS (for example because a callback timed
  out), vimos exits the mode and hides the overlay. Hint and grid modes also exit after
  about 10 s with no input, so the keyboard can never get stuck. *(Builder's call:)*
  scroll mode has no idle timeout, because Matt reads in it and a silent exit would send
  his next `j` into Slack's message box. Instead it shows its outline for as long as it
  is active, and it exits on `Esc`/`i`, a mouse click, or a change of focused window.

### Code layout

A Cargo workspace:

```
vimos/
  crates/
    core/      # modes as state machines, labels, filtering, config, grid math. No OS calls.
    platform/  # the traits each OS implements
    macos/     # macOS backend
    vimos/     # binary: daemon, CLI, socket protocol
  docs/
```

The platform interface (names are indicative):

```rust
trait Platform {
    fn focused_window(&self) -> Result<WindowInfo>;
    fn actionable_elements(&self, w: &WindowInfo) -> Result<Vec<Element>>;
    fn scroll_areas(&self, w: &WindowInfo) -> Result<Vec<ScrollArea>>;
    fn perform(&self, e: &Element, action: Action) -> Result<()>; // press, click, right-click, focus
    fn scroll(&self, area: &ScrollArea, dx: f64, dy: f64) -> Result<()>;
    fn overlay(&self) -> &dyn Overlay;        // show labels, rectangles, outlines; hide
    fn key_capture(&self) -> &dyn KeyCapture; // start/stop swallowing keys, deliver to core
}
```

The core never sees platform handles. Elements carry an opaque ID that the backend
resolves.

Later backends: Hyprland uses AT-SPI for elements, a layer-shell surface with exclusive
keyboard input for both overlay and key capture, and virtual-pointer for clicks. Electron
apps need `--force-renderer-accessibility` in their launcher. Windows uses UI Automation,
a layered topmost window, a low-level keyboard hook and `SendInput`.

### Config

```toml
# ~/.config/vimos/config.toml
[hint]
alphabet = "asdfghjkl"
font_size = 13
# per-app overrides, keyed by bundle id (macOS) or app id (Linux)
[apps."com.tinyspeck.slackmacgap"]
prefer = "click"        # use synthesized clicks over AXPress

[scroll]
line = 40               # points per j/k
```

Missing or bad config falls back to defaults and logs a warning. It never fails to start.

### Running on macOS

- Built as a minimal `.app` bundle (`Vimos.app`) so it has a stable bundle ID for the
  Accessibility permission. It's signed with the Apple Development identity on every
  build by a `just` or `make` target.
- The bundle goes in `~/Applications`. The `vimos` CLI is symlinked onto `PATH`.
- Starts at login with a LaunchAgent plist.
- Logs go to `~/Library/Logs/vimos.log`. `vimos doctor` reports whether the permission is
  granted, whether the daemon is running, and the config path.

### Testing

- **Core:** unit tests for label generation (prefix-free, shortest first), filtering,
  each mode's state transitions, grid math, and config parsing with fallbacks.
- **macOS backend:** a small test app with known buttons, rows and a scroll view, used
  for automated checks that enumeration finds them and clicking works. Also a manual
  checklist covering Slack, Finder, System Settings, Xcode and Simulator.
- **Speed:** `vimos hint --timing` logs the time spent walking the tree and drawing, so
  the 150 ms target can be checked on a real Slack window.

### Plan of work

1. **Spike (throwaway):** a Rust binary that primes Slack, lists actionable elements
   with their frames, and prints the timing. It answers whether the Electron trick works
   here and whether Rust's macOS bindings are bearable. Its findings go back into this
   doc.
2. Core crate with tests.
3. macOS backend: enumeration, overlay, key capture, actions.
4. Daemon, CLI, socket, bundle, signing, LaunchAgent, AeroSpace bindings.
5. Scroll mode.
6. Grid mode (v1.1).
7. `vim-everywhere` umbrella repo README (separate repo, pinned on GitHub).

### If the spike goes badly (decided by Matt)

- **Rust's macOS bindings are too painful:** keep the Rust core, platform traits and
  binary. Write only the macOS backend in Swift, exposed to Rust through a C interface
  (`@_cdecl` functions linked as a static library). The trait boundary stays the same, so
  Hyprland and Windows backends are still plain Rust.
- **`AXManualAccessibility` doesn't expose Slack's tree:** launch Slack with
  `--force-renderer-accessibility` through a small launcher (a script or `.app` wrapper
  that `vimos doctor` can install), the same flag Linux needs. `AXEnhancedUserInterface`
  stays ruled out. Grid mode stays in v1.1.

## Left to the builder

- Which accessibility roles count as actionable beyond the list above, and the overlap
  threshold for merging elements.
- The exact Electron retry delay and the parallel-walk strategy, tuned against the 150
  ms target.
- Label styling (colors, padding). Keep it legible in light and dark themes.
- The socket protocol format (line-delimited JSON is fine).
- Whether to add a "move mouse only" action, and which key triggers it.

## Spike findings (2026-11-28)

Measured with `spike/` (a release build of a Rust walk of the focused window's tree:
batched `AXRole`/`AXPosition`/`AXSize`/`AXChildren` fetches, plus an
`AXUIElementCopyActionNames` call on every node whose role isn't already actionable).
The priming-timing and re-activation observations below came from shell loops and
`osascript` around the spike binary, not from code in `spike/`.

**Slack isn't installed on Matt's Mac, so Discord (also an Electron chat app) stood in.
The Slack numbers still need to be checked on a machine with Slack.**

| App | Nodes | Actionable | Warm walk |
|---|---|---|---|
| Discord, main window (after priming took effect) | 370 | 98 (81 with a frame) | 43–109 ms |
| Chrome, browser chrome only | 90 | 48 | 49–157 ms |
| Finder | 11 | 0 | 4 ms |

- **`AXManualAccessibility` works on Electron.** Setting it returns success. The full
  tree then appears, so the `--force-renderer-accessibility` launcher isn't needed.
- **Priming only takes effect when the app is next activated.** On an app that was
  already running and loaded, setting the flag changed nothing for 20 s while the app
  stayed frontmost. Once the app was re-activated, the full tree was there within 0.4 s.
  Design change:
  - The daemon primes every running app when it starts, and primes each app as it
    launches (`NSWorkspace` launch notifications). That way every later activation
    already has the tree.
  - **Proposed, needs Matt's OK:** if a hint scan finds fewer than 5 actionable
    elements in an app vimos just primed, vimos sends `activate` to that app once,
    waits about 300 ms, and scans again. In the test the app was already frontmost, so
    `activate` didn't change which app had focus. If that turns out not to hold under
    AeroSpace, it breaks the "stealing focus" anti-goal. In that case drop the retry and
    show "re-focus this app once" instead. The threshold of 5 and the 300 ms delay are
    guesses that haven't been measured.
- **Setting the flag fails with `kAXErrorCannotComplete` (-25204) while an app is busy
  launching**, at a 0.1 s messaging timeout. Retry priming after launch notifications,
  and use a longer timeout (around 1 s) for the priming call only.
- **Speed is within the 150 ms target** for a window of this size. Treat it as a lower
  bound. A real Slack channel is bigger, and the backend will also fetch hidden,
  enabled and subrole attributes. Cold first walks right after priming took 10–33 ms,
  but they only found the window frame. Measure on Slack before adding parallel walks.
- **Priming every running app turns Chromium accessibility on for good** in Chrome,
  VS Code and other Chromium apps. That is known to cost some CPU and memory, which
  the spike didn't measure. The backend plan should consider priming only Electron
  apps or an allowlist.
- **Chrome** exposed only its toolbar and tabs in this test, not page content. That's
  fine, because Vimium covers browsers (a non-goal).
- **Rust bindings are bearable.** `accessibility-sys` and `core-foundation` covered every
  call. The spike is about 120 lines, with `unsafe` limited to the FFI calls and a few
  CF wrapping helpers. **Decision: the macOS backend stays in Rust.** The Swift fallback
  isn't needed.
- The terminal already had Accessibility permission. `AXIsProcessTrusted()` returned true.

## Addendum (2026-11-28): row movement, search, grid — approved by Matt

### `j`/`k` move a row
- In scroll mode, `j`/`k`/`h`/`l` send Down/Up/Left/Right arrow keys to the app instead of pixel scrolls. In lists the selection moves one row and the view follows; in text and web views they scroll one line.
- When scroll mode activates a pane (start, picking, `Tab`), vimos gives it keyboard focus (`AXFocused` on its table/outline/list/text/web child, else on the pane), so arrows reach it.
- `d`/`u`, `gg`/`G` keep scrolling the view. Synthetic arrows carry a marker so vimos's own key capture lets them through.

### `/` search (nvim-like), inside scroll mode
- `/` opens a one-line prompt at the bottom of the active pane. Every item in that pane whose text contains the query is outlined as you type, including rows scrolled out of view; the current match is outlined more strongly. Smartcase: case-insensitive unless the query has a capital.
- `Enter` confirms: scrolls the current match into view and selects it (like a single click). `n`/`N` go to the next/previous match, wrapping. `Esc` clears the search (a second `Esc` leaves scroll mode). Other keys keep working as scroll-mode keys while a confirmed search stays available for `n`/`N`.
- An item's text is its title, value or description; a table row's text is all of its descendants' text joined. Searching scans the whole pane (slower than a hint scan), only when `/` is pressed.

### Grid mode (`alt-/`)
- The focused window splits into a 3×3 grid lettered `q w e` / `a s d` / `z x c`. Each key zooms into that cell with a fresh 3×3; `Backspace` zooms back out. `Space` clicks the current cell's centre, `Shift+Space` right-clicks, `Esc` cancels. Same 10 s idle timeout as hint mode.

**Search ruling (2026-11-28, after live testing):** reading every row of a large Finder folder
(853 rows, collapsed subfolders included) took 26 s on the main thread, long enough for macOS to
disable key capture so keys leaked to Finder. Search therefore reads only what's in view: a
table's visible rows, each by its first text (its name column), with a 400 ms budget. `n`/`N`
wrap within those matches. Searching rows out of view needs a background scan and is a
follow-up.

## Addendum (2026-11-29): visual mode — approved by Matt

Goal: select and copy text with the keyboard in any terminal (Ghostty, Terminal.app,
Herdr, iTerm2, …), and in any other app where a mouse drag selects text. It must not
depend on one terminal's API.

### What rules out the obvious routes
- **Accessibility has no text in GPU terminals.** Herdr's window exposes three title-bar
  buttons and an empty group: no text and no settable selection. Ghostty-based and other
  GPU-drawn terminals behave the same way, so neither `AXSelectedTextRange` nor reading
  `AXValue` works there.
- **Per-terminal APIs** (`herdr-core read`, tmux copy-mode, iTerm2's Python API) give
  exact text but tie vimos to one terminal. Ruled out by Matt.
- **OCR text can't be what you paste.** Vision's fast mode read `Storage.getCookies` as
  `Storage. getCookies`, and Terminal.app's default font gave `conThit` for `commit`. It
  is good at *where* text is and unreliable at *what* it says.

### Design: OCR places the mouse, the app selects and copies
1. **Enter:** `v` in scroll mode selects characters and `V` selects whole lines. vimos
   captures the active pane (or the window, when the pane is the whole window, as in
   Herdr) and runs Vision OCR with `.fast` and no language correction.
2. **Character grid:** OCR lines give rows and OCR words give word boundaries. Within a
   word, characters split its width evenly. That's exact in a terminal's monospace font
   and close enough in other apps.
3. **Start point:** if a `/` search is confirmed, its current match; otherwise hint
   labels on each OCR word, and typing a label puts the start there.
4. **Selecting:** vimos sends a real mouse-down at the start character and holds it.
   Each motion (`h`/`l` character, `w`/`b`/`e` word, `0`/`$` line ends, `j`/`k` the
   row above or below at the nearest column) sends a mouse-dragged event to the new
   character. The app draws its own selection highlight, so vimos draws no overlay for
   it. `V` drags from column 0 of the start row to the end of the current row.
5. **`y`:** mouse-up, Cmd-C, wait for the clipboard's change count to move (time out
   after 500 ms with an error), flash the selection, exit. The app copies from its own
   buffer, so the text is exact whatever OCR read.
6. **`Esc`:** mouse-up where the drag started, so nothing is selected, then exit. Leaving
   visual mode any other way (timeout, app switch) also releases the mouse first. vimos
   must never leave the button held down.

### Apps that capture the mouse (vim, tmux mouse mode, htop, …)
They take a plain drag for themselves. Terminals skip that while a modifier is held, and
which modifier differs. vimos holds it for the whole drag (the flags on every mouse event
plus a real key-down/key-up of the modifier), set per app:

```toml
[apps."com.mitchellh.ghostty"]
select_modifier = "shift"   # none | shift | option | fn
```

Defaults: Ghostty, Herdr, kitty, WezTerm, Alacritty → `shift`; Terminal.app → `fn`;
iTerm2 → `option` (not yet verified). Apps not listed → `none`.

### Known issues to design for
- **A modifier-drag can extend an old selection.** In Herdr, a Shift drag right after
  another selection copied nothing; repeated on fresh text it worked. The cause isn't
  confirmed. Working assumption: Shift+mouse-down extends an existing selection. The
  builder checks this first; if it's right, vimos clears the old selection before
  starting (for example, a zero-length click with the modifier held).
- **The screen moves under the snapshot.** Between two runs, the same sentence in Herdr
  moved up 18 pt because an agent was still printing. While in visual mode, vimos
  re-captures every 300 ms. If the rows have shifted, it finds the start row's text in
  the new OCR (fuzzy match) and moves the held drag to match. If it can't find it, it
  cancels with a message instead of selecting the wrong text.
- **OCR misreads affect search, not copying.** `/` matching on OCR text should be fuzzy
  (ignore spacing, allow one or two wrong characters per word), because `/commit` has to
  find `conThit`.
- **Visible area only in v1.** Selecting past the edge of the screen relies on each
  terminal's drag auto-scroll, which differs. Left for later.
- **The clipboard** is written only by `y`, which is the point. Nothing else in visual
  mode touches it.

### Cost
- **Screen Recording permission,** in addition to Accessibility. `vimos doctor` reports
  it, and visual mode explains what's missing instead of failing silently.
- **Entry latency:** capture plus OCR is 300–550 ms on a 2540×1389 window (about
  200–330 ms capture via `screencapture`, 80–225 ms OCR). ScreenCaptureKit, capturing
  just the pane, should be faster. The builder measures before optimising.
- **Rust:** Vision and ScreenCaptureKit through `objc2` bindings, or a small Swift helper
  if those are painful (same rule as the AX spike).

### Beyond terminals
The same mechanism works in any app where a drag selects text: browsers, PDFs, Electron
apps. Where Accessibility does give text and `AXBoundsForRange`, the grid can come from
that instead of OCR for exact positions. Selection and copying stay the same. That's a
follow-up, not v1.

### Spike evidence (2026-11-29)
Prototype in `spike/visual-select/`: OCR a window, find two phrases, held drag, Cmd-C.

| Terminal | Plain text | vim `mouse=a` | Bypass |
|---|---|---|---|
| Ghostty 1.3.1 | exact | exact | Shift |
| Terminal.app | exact | exact | Fn (Shift and Option fail) |
| Herdr, Claude Code pane | exact | not tested | none needed (Claude Code doesn't capture the mouse) |

Every successful copy matched the source byte for byte, including `0O lI1|`, paths and a
three-line selection. Still open: iTerm2's bypass key, vim inside Herdr.

**Holding the modifier (plan Task 1):** the terminal needs the modifier flag on every
mouse event, including drags, and that flag alone turns on the system Shift state. Fix:
after each mouse event, post a key-up for the modifier (`per-event`). Both Ghostty and
Terminal.app bypass vim this way, and the system modifier state reads clear between events.
