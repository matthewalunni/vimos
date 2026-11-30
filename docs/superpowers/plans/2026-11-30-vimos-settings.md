# vimos Settings Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** vimos gets its own global hotkeys, every in-mode key becomes remappable, and a native Settings window (menu bar icon, `vimos settings`, first-launch permission step) edits it all through `config.toml`.

**Architecture:**
- **`vimos-core`:** key bindings, keymaps, hotkeys and their clash rules are plain data, parsed from `config.toml`. The modes look keys up in a keymap instead of matching literals. A `toml_edit`-based editor changes single values without disturbing the rest of the file.
- **`vimos-macos`:** Carbon `RegisterEventHotKey` hotkeys, a shortcut recorder view, and the Settings window and status item, all `objc2-app-kit`.
- **`vimos` daemon:** starts its run loop at once (no blocking permission wait), owns the hotkeys, status item and window, and rebuilds the controller's config on every save.

**Tech Stack:** Rust 2024, objc2 0.6 / objc2-app-kit 0.3 (already used), Carbon framework (linked directly, `extern "C"`), new dependency `toml_edit = "0.22"` in `vimos-core`.

**Spec:** `docs/superpowers/specs/2026-11-30-vimos-settings-design.md`

## Global Constraints

- Default hotkeys: hint `option+;`, scroll `option+.`, grid `option+/`, visual `option+v`. `""` disables one.
- Defaults reproduce today's in-mode keys exactly. Scroll: down `j`, up `k`, left `h`, right `l`, half_down `d`, half_up `u`, top `g g`, bottom `G`, next_pane `tab`, search `/`, visual `v`, visual_line `V`, exit `i`, search_next `n`, search_prev `N`. Visual: left `h`, right `l`, word_next `w`, word_prev `b`, word_end `e`, line_start `0`, line_end `$`, down `j`, up `k`, charwise `v`, linewise `V`, copy `y`, search `/`. Grid: cells `qweasdzxc`, click `space`, zoom_out `backspace`.
- `Esc` and a mouse click always leave every mode; `Esc` is never a bindable key.
- In-mode bindings: one plain key with or without Shift (letters, digits, punctuation, `tab`, `space`, `backspace`, `enter`). Never Cmd/Ctrl/Option. Two-key bindings only for scroll `top`.
- Hotkeys: a key plus at least one of Cmd/Ctrl/Option, Shift allowed alongside.
- `Config::parse` never fails. An unknown action or unparsable key falls back to that action's default with a warning. A mode whose keys clash falls back to that mode's defaults entirely, with a warning naming both actions.
- Settings never loses hand-edited comments or unknown keys in `config.toml`.
- Onboarding marker: `~/Library/Application Support/vimos/onboarded`.
- Copy: "In use by another app" (hotkey refused), "vimos needs Accessibility" / "Open System Settings" (permission step), "Restore defaults", "Show menu bar icon", "Settings…", "Quit vimos".
- Every task ends green on `cargo test --workspace` and `cargo clippy --workspace --all-targets -- -D warnings`.

## Review Focus

1. **Recording a shortcut that is already a live hotkey.** Pressing `Option-;` in the recorder must record it, not open hint mode. All hotkeys are unregistered while any recorder is recording (Task 9, `recording_suspends_hotkeys`).
2. **A hand-edited config with comments, odd spacing and unknown tables.** A Settings save changes one value and leaves the rest byte-identical (Task 4, `set_preserves_comments_and_unknown_keys`).
3. **A config with garbage or clashing keys.** vimos still starts, the mode uses its defaults, `vimos doctor` lists the warning, and Settings shows the effective keys (Task 2, `clashing_mode_falls_back_to_defaults`, `garbage_key_falls_back_with_warning`).
4. **Permission granted while Settings is open.** The daemon re-execs; the window comes back on General showing the check mark (Task 6, live check).
5. **One hotkey taken by another app.** The others still register, the taken one shows "In use by another app", `vimos doctor` lists it, and clearing it doesn't warn (Task 5, `failed_registration_is_reported_per_hotkey`).

---

### Task 1: Key bindings: parse, format, match

**Files:**
- Create: `crates/core/src/binding.rs`
- Modify: `crates/core/src/lib.rs` (add `mod binding; pub use binding::*;`)

**Interfaces:**
- Produces:
  - `pub struct Binding { pub first: Key, pub second: Option<Key> }` (Clone, Copy, Debug, PartialEq)
  - `pub fn parse_binding(s: &str) -> Result<Binding, String>`: space-separated strokes (`"g g"`), each a single printable char (`"G"` = `Char{g,shift:true}`, `"$"` = `Char{'4',shift:true}`, so shifted punctuation is stored as its unshifted key + shift) or one of `tab space backspace enter`. Rejects `esc`, empty, more than 2 strokes, and modifier words (`ctrl+…`).
  - `pub fn format_binding(b: &Binding) -> String`: inverse of `parse_binding` (`Char{'4',true}` → `"$"`).
  - `pub fn key_matches(bound: Key, pressed: Key) -> bool`: Char vs Char compares `typed_char(c, shift)` on both sides; otherwise plain equality.
  - `pub struct Hotkey { pub key: char, pub cmd: bool, pub ctrl: bool, pub option: bool, pub shift: bool }` and `pub fn parse_hotkey(s: &str) -> Result<Option<Hotkey>, String>` (`""` → `Ok(None)`; `"option+;"`, `"cmd+shift+k"`; modifier names `cmd ctrl option shift`, order-free; `key` is the unshifted base char), `pub fn format_hotkey(h: &Hotkey) -> String` (fixed order `ctrl+option+shift+cmd+key`) and `pub fn hotkey_symbols(h: &Hotkey) -> String` (`⌃⌥⇧⌘` + uppercase key, for the UI).

- [ ] **Step 1: Write the failing tests** in `binding.rs`:

```rust
#[test]
fn parses_plain_shifted_named_and_double() {
    assert_eq!(parse_binding("j").unwrap().first, Key::Char { c: 'j', shift: false });
    assert_eq!(parse_binding("G").unwrap().first, Key::Char { c: 'g', shift: true });
    assert_eq!(parse_binding("$").unwrap().first, Key::Char { c: '4', shift: true });
    assert_eq!(parse_binding("tab").unwrap().first, Key::Tab);
    assert_eq!(parse_binding("space").unwrap().first, Key::Char { c: ' ', shift: false });
    let gg = parse_binding("g g").unwrap();
    assert_eq!(gg.second, Some(Key::Char { c: 'g', shift: false }));
}
#[test]
fn rejects_esc_modifiers_and_long_sequences() {
    for bad in ["", "esc", "ctrl+d", "a b c", "option+j"] {
        assert!(parse_binding(bad).is_err(), "{bad}");
    }
}
#[test]
fn format_round_trips() {
    for s in ["j", "G", "$", "tab", "space", "backspace", "enter", "g g", "/", "0"] {
        assert_eq!(format_binding(&parse_binding(s).unwrap()), s);
    }
}
#[test]
fn shifted_letter_matches_capital_from_either_form() {
    let bound = parse_binding("G").unwrap().first;
    assert!(key_matches(bound, Key::Char { c: 'g', shift: true }));
    assert!(key_matches(bound, Key::Char { c: 'G', shift: false }));
    assert!(!key_matches(bound, Key::Char { c: 'g', shift: false }));
}
#[test]
fn hotkeys_parse_and_need_a_modifier() {
    let h = parse_hotkey("option+;").unwrap().unwrap();
    assert_eq!((h.key, h.option, h.cmd), (';', true, false));
    assert_eq!(parse_hotkey("").unwrap(), None);
    assert!(parse_hotkey(";").is_err());
    assert!(parse_hotkey("shift+k").is_err());
    assert_eq!(format_hotkey(&parse_hotkey("cmd+shift+k").unwrap().unwrap()), "shift+cmd+k");
    assert_eq!(hotkey_symbols(&h), "⌥;");
}
```

- [ ] **Step 2: Run** `cargo test -p vimos-core binding`. Expected: FAIL, unresolved names.
- [ ] **Step 3: Implement** the types and functions above. Shifted-punctuation parsing uses the inverse of `typed_char` (add `pub fn base_char(typed: char) -> Option<(char, bool)>` to `key.rs`, tested by one case per row of the `typed_char` table).
- [ ] **Step 4: Run** `cargo test -p vimos-core`. Expected: PASS.
- [ ] **Step 5: Commit** `git commit -m "core: parse, format and match key bindings and hotkeys"`.

### Task 2: Keymaps, hotkeys and general settings in `Config`, with clash rules

**Files:**
- Create: `crates/core/src/keymap.rs`
- Modify: `crates/core/src/config.rs`, `crates/core/src/lib.rs`

**Interfaces:**
- Consumes: Task 1.
- Produces:
  - `pub enum ScrollAction { Down, Up, Left, Right, HalfDown, HalfUp, Top, Bottom, NextPane, Search, Visual, VisualLine, Exit, SearchNext, SearchPrev }`, `pub enum VisualAction { Left, Right, WordNext, WordPrev, WordEnd, LineStart, LineEnd, Down, Up, Charwise, Linewise, Copy, Search }`, `pub enum GridAction { Click, ZoomOut }`. Each has `pub const ALL: &[Self]`, `pub fn name(self) -> &'static str` (the TOML key: `half_down`, `search_next`, …) and `pub fn label(self) -> &'static str` (UI text: "Half page down", "Next match", …).
  - `pub struct Keymap<A> { bindings: Vec<(A, Binding)> }` with `pub fn get(&self, a: A) -> Binding`, `pub fn set(&mut self, a: A, b: Binding)`, `pub fn action_for(&self, pressed: Key) -> Option<A>` (single-key bindings only), `pub fn starts_with(&self, pressed: Key) -> Option<A>` (the action whose two-key binding starts with `pressed`). `pub type ScrollKeys = Keymap<ScrollAction>; pub type VisualKeys = Keymap<VisualAction>;` with `Default` impls from the Global Constraints values.
  - `pub struct GridKeys { pub cells: [char; 9], pub actions: Keymap<GridAction> }` (Default = `GRID_KEYS`, click `space`, zoom_out `backspace`).
  - `pub struct Hotkeys { pub hint: Option<Hotkey>, pub scroll: Option<Hotkey>, pub grid: Option<Hotkey>, pub visual: Option<Hotkey> }` (Default = Global Constraints).
  - `pub struct Clash { pub mode: &'static str, pub a: String, pub b: String, pub key: String }` and `impl Display` → `"scroll: “Down” and “Search” are both on j"`.
  - `pub fn scroll_clashes(k: &ScrollKeys) -> Vec<Clash>`, `visual_clashes(k: &VisualKeys, alphabet: &[char])` (adds visual `search` vs any alphabet letter: the pick phase reads both), `grid_clashes(k: &GridKeys)` (cells vs each other and vs click/zoom_out), `hotkey_clashes(h: &Hotkeys)`. A clash is two actions on the same key, or a single-key action equal to the first key of `top`.
  - `Config` gains `pub general: GeneralConfig { pub menu_bar_icon: bool /* default true */ }`, `pub hotkeys: Hotkeys`, `pub keys: KeysConfig { pub scroll: ScrollKeys, pub visual: VisualKeys, pub grid: GridKeys }`. TOML input for keys is `[keys.scroll]` etc. as string tables, and `[keys.grid] cells = "…"`, deserialized as raw strings and converted in `Config::parse`.

- [ ] **Step 1: Write the failing tests** in `config.rs`:

```rust
#[test]
fn defaults_are_todays_keys_and_hotkeys() {
    let (c, w) = Config::parse("");
    assert!(w.is_empty());
    assert_eq!(format_binding(&c.keys.scroll.get(ScrollAction::Top)), "g g");
    assert_eq!(format_binding(&c.keys.visual.get(VisualAction::LineEnd)), "$");
    assert_eq!(c.keys.grid.cells, GRID_KEYS);
    assert_eq!(format_hotkey(c.hotkeys.hint.as_ref().unwrap()), "option+;");
    assert!(c.general.menu_bar_icon);
}
#[test]
fn remapped_key_is_used() {
    let (c, w) = Config::parse("[keys.scroll]\ndown = \"n\"\nsearch_next = \"m\"\n");
    assert!(w.is_empty(), "{w:?}");
    assert_eq!(c.keys.scroll.action_for(Key::Char { c: 'n', shift: false }), Some(ScrollAction::Down));
}
#[test]
fn garbage_key_falls_back_with_warning() {
    let (c, w) = Config::parse("[keys.visual]\ncopy = \"ctrl+c\"\nfrobnicate = \"x\"\n");
    assert_eq!(format_binding(&c.keys.visual.get(VisualAction::Copy)), "y");
    assert_eq!(w.len(), 2);
}
#[test]
fn clashing_mode_falls_back_to_defaults() {
    let (c, w) = Config::parse("[keys.scroll]\ndown = \"k\"\n");
    assert_eq!(format_binding(&c.keys.scroll.get(ScrollAction::Down)), "j");
    assert!(w.iter().any(|w| w.contains("Down") && w.contains("Up")), "{w:?}");
}
#[test]
fn single_key_on_first_key_of_top_clashes() {
    let mut k = ScrollKeys::default();
    k.set(ScrollAction::Down, parse_binding("g").unwrap());
    assert_eq!(scroll_clashes(&k).len(), 1);
}
#[test]
fn visual_search_key_clashes_with_alphabet() {
    let mut k = VisualKeys::default();
    k.set(VisualAction::Search, parse_binding("a").unwrap());
    assert_eq!(visual_clashes(&k, &['a', 's']).len(), 1);
}
#[test]
fn empty_hotkey_disables_and_duplicate_hotkeys_clash() {
    let (c, _) = Config::parse("[hotkeys]\nhint = \"\"\n");
    assert!(c.hotkeys.hint.is_none());
    let (_, w) = Config::parse("[hotkeys]\ngrid = \"option+.\"\n");
    assert!(w.iter().any(|w| w.contains("hotkeys")), "{w:?}");
}
#[test]
fn grid_cells_need_nine_distinct_plain_letters() {
    let (c, w) = Config::parse("[keys.grid]\ncells = \"qwe\"\n");
    assert_eq!(c.keys.grid.cells, GRID_KEYS);
    assert_eq!(w.len(), 1);
}
```

- [ ] **Step 2: Run** `cargo test -p vimos-core config`. Expected: FAIL.
- [ ] **Step 3: Implement** `keymap.rs` and extend `Config`/`Config::parse`. Duplicate hotkeys fall back to default hotkeys with a warning, like a clashing mode. Visual clashes are checked after the alphabet is normalized.
- [ ] **Step 4: Run** `cargo test -p vimos-core`. Expected: PASS (all existing config tests too).
- [ ] **Step 5: Commit** `git commit -m "core: keymaps, hotkeys and clash rules in config"`.

### Task 3: Modes read their keymaps

**Files:**
- Modify: `crates/core/src/scroll.rs`, `crates/core/src/visual.rs`, `crates/core/src/grid.rs`, `crates/vimos/src/controller.rs`, `crates/vimos/tests/controller.rs`

**Interfaces:**
- Consumes: Task 2 keymaps.
- Produces (signature changes later tasks rely on):
  - `ScrollMode::new(areas, focused, alphabet: &[char], keys: &ScrollKeys)`, `ScrollMode::window(window: Rect, keys: &ScrollKeys)`. `pending_g: bool` becomes `pending: Option<ScrollAction>` (the action whose two-key binding is half-typed).
  - `VisualMode::new(grid, alphabet: &[char], linewise: bool, keys: &VisualKeys)`. `VisualMode::copy_key(&self) -> Key` for the controller's yank check.
  - `GridMode::new(area: Rect, keys: &GridKeys)`. `cells()` uses `keys.cells`; Shift on the click key right-clicks.
  - Controller: search `n`/`N` and the visual `y` check use `config.keys`. `Esc` handling is untouched everywhere.

- [ ] **Step 1: Write the failing tests**, one per mode, next to the existing ones:

```rust
// scroll.rs
#[test]
fn remapped_down_and_two_key_top() {
    let mut keys = ScrollKeys::default();
    keys.set(ScrollAction::Down, parse_binding("n").unwrap());
    keys.set(ScrollAction::Top, parse_binding("t t").unwrap());
    let (mut m, _) = ScrollMode::new(vec![area(1, 800., 600.)], None, &ABC, &keys);
    assert_eq!(m.on_key(ch('n')), ScrollOutcome::Arrow { area: ScrollAreaId(1), arrow: Arrow::Down });
    assert_eq!(m.on_key(ch('j')), ScrollOutcome::Active { area: ScrollAreaId(1) });
    m.on_key(ch('t'));
    assert_eq!(m.on_key(ch('t')), ScrollOutcome::ScrollTo { area: ScrollAreaId(1), edge: Edge::Top });
}
#[test]
fn esc_exits_whatever_the_keymap() {
    let mut keys = ScrollKeys::default();
    keys.set(ScrollAction::Exit, parse_binding("q").unwrap());
    let (mut m, _) = ScrollMode::new(vec![area(1, 800., 600.)], None, &ABC, &keys);
    assert_eq!(m.on_key(Key::Esc), ScrollOutcome::Exit);
}
// visual.rs: remapped copy key yanks, old `y` is ignored
#[test]
fn remapped_copy_key_yanks() { /* keys.set(VisualAction::Copy, "c"); after begin, ch('y') → Ignored, ch('c') → Yank{..} */ }
// grid.rs
#[test]
fn custom_cells_and_click_key() {
    let mut keys = GridKeys::default();
    keys.cells = ['u', 'i', 'o', 'j', 'k', 'l', 'm', ',', '.'];
    keys.actions.set(GridAction::Click, parse_binding("enter").unwrap());
    let (mut g, o) = GridMode::new(AREA, &keys);
    assert_eq!(cells(&o)[0].1, 'u');
    assert!(matches!(g.on_key(Key::Enter), GridOutcome::Click { right: false, .. }));
}
```

Controller test in `crates/vimos/tests/controller.rs`: `remapped_search_next_moves_to_next_match` (config with `search_next = "m"`; after confirming a search with two matches, `m` reveals the second; `n` goes to scroll mode instead).

- [ ] **Step 2: Run** `cargo test --workspace`. Expected: FAIL (new signatures missing).
- [ ] **Step 3: Implement.** Replace the literal `match` arms with `keys.action_for(key)` / `keys.starts_with(key)`. Update every existing call and test to pass `&Default::default()` (or `&self.config.keys.*` in the controller).
- [ ] **Step 4: Run** `cargo test --workspace && cargo clippy --workspace --all-targets -- -D warnings`. Expected: PASS, with every pre-existing test unchanged apart from the extra argument.
- [ ] **Step 5: Commit** `git commit -m "core: modes look keys up in their keymaps"`.

### Task 4: Editing `config.toml` without disturbing it

**Files:**
- Create: `crates/core/src/config_edit.rs`
- Modify: `crates/core/Cargo.toml` (`toml_edit = "0.22"`), `crates/core/src/lib.rs`, `crates/vimos/src/config_path.rs`

**Interfaces:**
- Produces:
  - `pub struct ConfigDoc` wrapping `toml_edit::DocumentMut`: `pub fn parse(text: &str) -> Result<ConfigDoc, String>`, `pub fn set_str(&mut self, table: &[&str], key: &str, value: &str)`, `pub fn set_bool(&mut self, table: &[&str], key: &str, value: bool)`, `pub fn remove(&mut self, table: &[&str], key: &str)` (drops an emptied table), `pub fn to_string(&self) -> String`. Tables are created as standard (not inline) tables.
  - In `config_path.rs`: `pub fn write_config(text: &str) -> std::io::Result<()>` that writes `config.toml.tmp` and renames over `config_path()`, creating `~/.config/vimos/` if needed.
  - "Restore defaults" for a page = `remove` of every key that page owns, so the file only holds what differs from defaults.

- [ ] **Step 1: Write the failing tests:**

```rust
const HAND: &str = "# my vimos\n[hint]\nalphabet = \"asdf\"   # home row\n\n[apps.\"com.x\"]\nprefer = \"click\"\n[mystery]\nkeep = 1\n";
#[test]
fn set_preserves_comments_and_unknown_keys() {
    let mut d = ConfigDoc::parse(HAND).unwrap();
    d.set_str(&["keys", "scroll"], "down", "n");
    let out = d.to_string();
    assert!(out.starts_with(HAND), "{out}");
    assert!(out.contains("[keys.scroll]\ndown = \"n\""));
    assert_eq!(Config::parse(&out).0.keys.scroll.action_for(Key::Char { c: 'n', shift: false }), Some(ScrollAction::Down));
}
#[test]
fn changing_an_existing_value_keeps_its_comment() {
    let mut d = ConfigDoc::parse(HAND).unwrap();
    d.set_str(&["hint"], "alphabet", "jkl");
    assert!(d.to_string().contains("alphabet = \"jkl\"   # home row"));
}
#[test]
fn removing_last_key_drops_the_table() {
    let mut d = ConfigDoc::parse("[keys.grid]\nclick = \"enter\"\n").unwrap();
    d.remove(&["keys", "grid"], "click");
    assert!(!d.to_string().contains("keys.grid"));
}
#[test]
fn invalid_toml_is_an_error_not_a_wipe() {
    assert!(ConfigDoc::parse("[hint\n").is_err());
}
```

- [ ] **Step 2: Run** `cargo test -p vimos-core config_edit`. Expected: FAIL.
- [ ] **Step 3: Implement** with `toml_edit::DocumentMut`, keeping the existing value's decor when replacing.
- [ ] **Step 4: Run** `cargo test --workspace`. Expected: PASS.
- [ ] **Step 5: Commit** `git commit -m "core: edit config.toml in place, keeping comments"`.

### Task 5: Global hotkeys

**Files:**
- Create: `crates/macos/src/hotkeys.rs`
- Modify: `crates/macos/src/lib.rs`, `crates/macos/src/keys.rs` (add `pub fn code_for_char(c: char) -> Option<u16>`, the inverse of `key_from_code`), `crates/vimos/src/daemon.rs`, `crates/vimos/src/ipc.rs`, `crates/vimos/src/main.rs` (doctor)

**Interfaces:**
- Consumes: `Hotkeys`, `Hotkey`, `format_hotkey` (Tasks 1–2).
- Produces:
  - `pub struct HotkeyRegistry` (main thread): `pub fn new(on_fire: Box<dyn Fn(u32)>) -> HotkeyRegistry` (installs one Carbon `kEventHotKeyPressed` handler on `GetApplicationEventTarget()`), `pub fn register(&mut self, keys: &[(u32, Hotkey)]) -> Vec<(u32, bool)>` (unregisters everything first; `false` = `RegisterEventHotKey` refused it), `pub fn suspend(&mut self)`, `pub fn resume(&mut self) -> Vec<(u32, bool)>`.
  - Ids: `1 = hint, 2 = scroll, 3 = grid, 4 = visual`; firing sends the same `Command` as the socket.
  - Daemon status file `~/Library/Caches/vimos/status`, rewritten on each registration: one line per refused hotkey, `hotkey hint option+; in use by another app`. `vimos doctor` prints its lines as warnings.
  - Pure helper in `hotkeys.rs`, tested: `pub fn status_lines(results: &[(u32, bool)], keys: &[(u32, Hotkey)]) -> Vec<String>`.

- [ ] **Step 1: Write the failing tests:** `code_for_char_inverts_key_from_code` (every char `key_from_code` produces round-trips), and `failed_registration_is_reported_per_hotkey`:

```rust
#[test]
fn failed_registration_is_reported_per_hotkey() {
    let h = |s| parse_hotkey(s).unwrap().unwrap();
    let keys = [(1, h("option+;")), (2, h("option+."))];
    assert_eq!(status_lines(&[(1, false), (2, true)], &keys), vec!["hotkey hint option+; in use by another app"]);
}
```

- [ ] **Step 2: Run** `cargo test -p vimos-macos`. Expected: FAIL.
- [ ] **Step 3: Implement.** Carbon bindings by hand: `#[link(name = "Carbon", kind = "framework")] extern "C" { fn RegisterEventHotKey(..); fn UnregisterEventHotKey(..); fn InstallEventHandler(..); fn GetApplicationEventTarget() -> *mut c_void; fn GetEventParameter(..); }`, signature `'vmos'`, modifiers `cmdKey 0x100, shiftKey 0x200, optionKey 0x800, controlKey 0x1000`. The daemon registers from `config.hotkeys` at startup and on every reload.
- [ ] **Step 4: Live check.** `./scripts/install-macos.sh`. With no AeroSpace binding, `Option-;` shows hints in Finder. Bind `alt-semicolon` in AeroSpace too and reload vimos: `vimos doctor` shows the "in use" warning, or, if both register, write down which one won (this decides the install-script warning wording in Task 10).
- [ ] **Step 5: Run** `cargo test --workspace && cargo clippy --workspace --all-targets -- -D warnings`. Expected: PASS.
- [ ] **Step 6: Commit** `git commit -m "macos: global hotkeys via Carbon, reported by doctor"`.

### Task 6: Start without blocking on Accessibility

**Files:**
- Modify: `crates/vimos/src/daemon.rs`, `crates/vimos/src/main.rs`

**Interfaces:**
- Produces:
  - `pub enum Permission { Granted, Missing }` and `fn permissions() -> (Permission /* accessibility */, Permission /* screen recording */)` in `daemon.rs`, read by the Settings window (Task 8).
  - The controller is created only once trust is confirmed. Until then a hotkey or socket command logs `vimos: needs Accessibility permission` and opens Settings on General (Task 8's `SettingsWindow::open(PageId::General)`; until Task 8 lands, only log).
  - Re-exec after a grant passes `VIMOS_OPEN_SETTINGS=general` when the window was open, and the new process reopens it.

- [ ] **Step 1: Restructure `run()`:** `NSApplication` set up → hotkeys + socket listener → if `ax::is_trusted()` build the controller now; else call `prompt_for_trust()` once and start a 2 s `DispatchQueue::main().after` poll (15 s after a minute) that runs `vimos trusted` and re-execs on success, exactly as `wait_for_accessibility` does today, minus the blocking loop → `app.run()`.
- [ ] **Step 2: Live check.** Remove Vimos from the Accessibility list, `launchctl kickstart -k gui/$(id -u)/local.vimos`. `vimos doctor` reports the daemon running (the socket answers). `vimos hint` logs the permission line. Grant permission: within ~2 s the log shows the restart, and `Option-;` works.
- [ ] **Step 3: Run** `cargo test --workspace && cargo clippy --workspace --all-targets -- -D warnings`. Expected: PASS.
- [ ] **Step 4: Commit** `git commit -m "daemon: run loop starts before Accessibility is granted"`.

### Task 7: Menu bar icon, `vimos settings`, first launch

**Files:**
- Create: `crates/macos/src/status_item.rs`, `packaging/menubar.pdf` (template image from `packaging/icon.svg`: the V alone, black, 18 pt)
- Modify: `crates/vimos/src/daemon.rs`, `crates/vimos/src/ipc.rs`, `crates/vimos/src/main.rs`, `crates/vimos/src/controller.rs`, `scripts/install-macos.sh` (copy the image into `Contents/Resources`)

**Interfaces:**
- Produces:
  - `pub struct StatusItem` with `pub fn new(mtm, on_settings: Box<dyn Fn()>, on_quit: Box<dyn Fn()>) -> StatusItem` and `pub fn set_visible(&self, visible: bool)`. Menu: "Settings…" (⌘,), separator, "Quit vimos". Quit calls `std::process::exit(0)`, which the LaunchAgent doesn't restart.
  - `Command::Settings`, parsed from the socket line `settings`; the CLI accepts `vimos settings`; `USAGE` gains `settings`. The controller ignores it; the daemon handles it before the controller does.
  - `fn first_launch() -> bool` in `daemon.rs`: true when the onboarding marker is missing; the daemon then opens Settings on General and creates the marker.
  - Visibility follows `config.general.menu_bar_icon`, applied at startup and on every reload.

- [ ] **Step 1: Write the failing test** in `ipc.rs`: `parse_command("settings") == Some(Command::Settings)`.
- [ ] **Step 2: Run** `cargo test -p vimos ipc`. Expected: FAIL.
- [ ] **Step 3: Implement** the above. Until Task 8, `on_settings` logs `vimos: settings window not built yet`.
- [ ] **Step 4: Live check.** The icon shows. Quit stops the daemon and it stays stopped (`vimos doctor` says not running) until `launchctl kickstart`. `menu_bar_icon = false` + `vimos reload` hides it.
- [ ] **Step 5: Run** the workspace tests and clippy. Expected: PASS.
- [ ] **Step 6: Commit** `git commit -m "menu bar icon, vimos settings command, first-launch marker"`.

### Task 8: Settings window shell and General page

**Files:**
- Create: `crates/macos/src/settings/mod.rs` (window, sidebar, page switching), `crates/macos/src/settings/general.rs`
- Create: `crates/core/src/settings_model.rs` (only `PageId` for now; Task 9 fills it)
- Modify: `crates/macos/src/lib.rs`, `crates/core/src/lib.rs`, `crates/vimos/src/daemon.rs`

**Interfaces:**
- Consumes: `ConfigDoc`, `write_config` (Task 4), `Permission` (Task 6), `StatusItem::set_visible` (Task 7).
- Produces:
  - `pub enum PageId { General, Hint, Scroll, Visual, Grid }` in `vimos-core` (so Task 9's pure page model can use it).
  - `pub trait SettingsHost { fn config_text(&self) -> String; fn save(&self, text: String) -> Result<(), String>; fn permissions(&self) -> (bool, bool); fn suspend_hotkeys(&self); fn resume_hotkeys(&self) -> Vec<(u32, bool)>; fn hotkey_status(&self) -> Vec<(u32, bool)>; }`. The daemon implements it: `save` writes the file, re-parses, calls `set_config`, re-registers hotkeys and updates the status item and font size.
  - `pub struct SettingsWindow` with `pub fn open(&self, page: PageId)` (creates or focuses; the app activates itself because it's an accessory app).
  - Window: titled "vimos Settings", resizable, min 560×420, an `NSSplitViewController` with a source-list sidebar (General, Hint, Scroll, Visual, Grid) and a scrolling form on the right.
  - General page: the permission rows (Accessibility, then Screen Recording with "Needed for visual mode"), each a check mark or "vimos needs Accessibility" + "Open System Settings" (opens `x-apple.systempreferences:com.apple.preference.security?Privacy_Accessibility` / `?Privacy_ScreenCapture`), refreshed every 2 s while the window is open. Then "Show menu bar icon" (checkbox → `set_bool(["general"], "menu_bar_icon", …)` and save), then the config path with "Reveal in Finder".

- [ ] **Step 1: Implement** the window and General page, and wire `open_settings` into the status item, `Command::Settings`, first launch and the not-yet-trusted path from Task 6.
- [ ] **Step 2: Live check.** `vimos settings` opens on General with both permission rows correct. Toggling the menu bar icon hides and shows it, and `config.toml` gains `[general] menu_bar_icon = false` with the rest of the file untouched. Run Review Focus 4: revoke Accessibility, kickstart, the window opens; grant it, and the daemon restarts with the window back on General showing a check mark.
- [ ] **Step 3: Run** the workspace tests and clippy. Expected: PASS.
- [ ] **Step 4: Commit** `git commit -m "Settings window with General page and permission step"`.

### Task 9: Shortcut recorder and the mode pages

**Files:**
- Create: `crates/macos/src/settings/recorder.rs`, `crates/macos/src/settings/pages.rs`
- Modify: `crates/core/src/settings_model.rs`, `crates/macos/src/settings/mod.rs`

**Interfaces:**
- Consumes: Tasks 1, 2, 4, 5, 8.
- Produces:
  - Core (pure, tested): `pub struct PageModel { pub hotkey: Option<HotkeyRow>, pub groups: Vec<(&'static str, Vec<Row>)> }`, `pub struct Row { pub table: &'static [&'static str], pub key: &'static str, pub label: &'static str, pub value: String }`, `pub fn page_model(page: PageId, config: &Config) -> PageModel` (groups per the spec's page lists: Scroll → "Move", "Search", "Other"; Visual → "Move", "Select", "Other"; Grid → "Cells", "Actions"; Hint → alphabet + font size). And `pub fn clashes_after(text: &str, table: &[&str], key: &str, value: &str) -> Result<Vec<Clash>, String>`: applies the edit to a copy through `ConfigDoc`, then runs Task 2's clash checks on the result; `Err` for an unparsable value.
  - `recorder.rs`: an `NSView` subclass (`define_class!`) that becomes first responder on click, shows "Press keys…", and on `keyDown:` builds the binding from the keycode (`key_from_code`) or, for a hotkey field, from keycode + modifier flags. `Esc` cancels the recording. `Delete` clears, for hotkey fields only (sets `""`). Scroll `top` takes a second press within 0.6 s. It calls `host.suspend_hotkeys()` when recording starts and `resume_hotkeys()` when it ends.
  - On a recorded value: `clashes_after` → if empty, `ConfigDoc::set_str` + `host.save`; else the row shows red text under it ("Also used by “Up”") and nothing is saved. A hotkey row whose id is `false` in `hotkey_status()` shows "In use by another app".
  - "Restore defaults" per page removes the page's keys (Task 4) and saves.

- [ ] **Step 1: Write the failing tests** in `settings_model.rs`:

```rust
#[test]
fn scroll_page_shows_effective_keys_and_hotkey() {
    let (c, _) = Config::parse("[keys.scroll]\ndown = \"n\"\n");
    let m = page_model(PageId::Scroll, &c);
    assert_eq!(m.hotkey.unwrap().value, "⌥.");
    let down = m.groups.iter().flat_map(|g| &g.1).find(|r| r.key == "down").unwrap();
    assert_eq!(down.value, "n");
}
#[test]
fn clashing_edit_is_reported_not_applied() {
    let cl = clashes_after("", &["keys", "scroll"], "down", "k").unwrap();
    assert_eq!(cl.len(), 1);
    assert!(clashes_after("", &["keys", "scroll"], "down", "esc").is_err());
}
#[test]
fn page_shows_defaults_when_file_mode_clashed() {
    let (c, _) = Config::parse("[keys.scroll]\ndown = \"k\"\n");
    let m = page_model(PageId::Scroll, &c);
    let down = m.groups.iter().flat_map(|g| &g.1).find(|r| r.key == "down").unwrap();
    assert_eq!(down.value, "j");
}
```

- [ ] **Step 2: Run** `cargo test -p vimos-core settings_model`. Expected: FAIL.
- [ ] **Step 3: Implement** the model, then the recorder and the pages on top of it.
- [ ] **Step 4: Live check, including `recording_suspends_hotkeys`.** On the Hint page, click the hotkey field and press `⌥;`: it records `⌥;` and no hint labels appear. Set it to `⌃⌥H`: `config.toml` shows `hint = "ctrl+option+h"` and the new combo opens hints straight away. On Scroll, set Down to `k`: red "Also used by “Up”", file unchanged. Set Top to `t t`, then press `tt` in Finder's list: it jumps to the top. Restore defaults on Scroll removes `[keys.scroll]` from the file.
- [ ] **Step 5: Run** the workspace tests and clippy. Expected: PASS.
- [ ] **Step 6: Commit** `git commit -m "Settings: shortcut recorder and mode pages"`.

### Task 10: Install warning, README, doctor wording

**Files:**
- Modify: `scripts/install-macos.sh`, `README.md`

- [ ] **Step 1:** In `install-macos.sh`, after install: if `~/.aerospace.toml` or `~/.skhdrc` contains `vimos `, print `vimos now has its own hotkeys (Option-; . / v). Remove the vimos bindings from <file>, or clear the vimos hotkeys in Settings, so one key doesn't run a mode twice.` (Use Task 5's live-check finding to adjust the wording if Carbon refuses the duplicate outright.)
- [ ] **Step 2:** README:
  - The intro and "What you get" say the hotkeys are built in.
  - Install step 3 becomes "Press `Option-;`. Change any key in Settings (menu bar icon → Settings…, or `vimos settings`)".
  - "Hotkeys" becomes "Hotkeys and keys": Settings first, then the TOML for `[hotkeys]` and `[keys.*]` with every action name, then "Using AeroSpace or skhd instead" with the existing examples and `hint = ""`.
  - Troubleshooting adds "In use by another app".
  - The key tables gain a line saying every key except `Esc` can be changed.
- [ ] **Step 3: Verify** `bash -n scripts/install-macos.sh`, then re-run the install script on a machine with the AeroSpace bindings and confirm the warning prints once.
- [ ] **Step 4: Commit** `git commit -m "README and installer: built-in hotkeys and Settings"`.
