# vimos spike + core Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Prove that Slack's accessibility tree can be read quickly from Rust on Matt's Mac, then build the OS-independent core (labels, hint and scroll modes, config) and the platform traits that the macOS backend will implement.

**Architecture:** A throwaway spike binary (outside the workspace) checks the riskiest assumption first. Then a Cargo workspace with two crates: `vimos-core` (pure logic, no OS calls, fully unit-tested) and `vimos-platform` (traits each OS backend implements). The macOS backend, daemon, CLI and install are a follow-on plan, written after the spike decides whether that backend is Rust or Swift.

**Tech Stack:** Rust (edition 2024, stable via rustup), `serde` + `toml` for config. Spike only: `objc2-application-services` / `core-foundation` (or `accessibility-sys`) for macOS accessibility calls.

**Spec:** `docs/superpowers/specs/2026-11-27-vimos-design.md`

## Global Constraints

- Never set `AXEnhancedUserInterface` on any app. Only `AXManualAccessibility`.
- `vimos-core` makes no OS calls and has no platform dependencies.
- Default hint alphabet: `asdfghjkl`. Default font size: `13`. Default scroll line: `40` points.
- Hint mode idle timeout: 10 s. Scroll mode has no idle timeout.
- Hint target: labels on screen in under 150 ms on a large Slack window (a target, not a hard rule).
- Config path: `~/.config/vimos/config.toml`. Missing or bad config falls back to defaults and warns. It never fails.
- Slack bundle id: `com.tinyspeck.slackmacgap`.
- Commits end with the session attribution lines. Nothing gets pushed.

## Review Focus

1. **A window with zero actionable elements:** hint mode should cancel at once rather than capture keys with nothing on screen. Test: `hint_mode_with_no_elements_cancels_immediately` (Task 4).
2. **A huge Slack window (around 1,000 elements):** labels must stay unique and prefix-free, otherwise a label can never be reached. Test: `labels_unique_and_prefix_free_for_1000` (Task 3).
3. **A typed key that no label starts with:** ignore it, staying in the mode without exiting or passing the key through. Test: `unmatched_key_is_ignored` (Task 4).
4. **Shift held on the last character:** the match must be case-insensitive and still right-click, even if the backend reports an uppercase char. Test: `shift_uppercase_char_right_clicks` (Task 4).
5. **`Backspace` with nothing typed, and `g` followed by a different key in scroll mode:** neither should panic or get stuck half-way. Tests: `backspace_on_empty_input_is_noop` (Task 4), `g_then_other_key_resets_pending` (Task 5).

---

### Task 1: Spike — read Slack's tree from Rust (throwaway, decision gate)

Not TDD. This code gets deleted. Its output is findings written into the spec.

**Files:**
- Create: `spike/Cargo.toml`, `spike/src/main.rs` (its own package, not a workspace member)
- Modify: `.gitignore` (add `spike/target/`)
- Modify: `docs/superpowers/specs/2026-11-27-vimos-design.md` (add a "Spike findings" section)

**Interfaces:**
- Consumes: nothing
- Produces: a decision recorded in the spec: macOS backend in **Rust** or **Swift behind a C interface**, and Slack via **`AXManualAccessibility`** or the **`--force-renderer-accessibility` launcher**.

- [ ] **Step 1: Install the toolchain**

Run: `brew install rustup && rustup-init -y && source ~/.cargo/env && cargo --version`
Expected: prints `cargo 1.x`. If `rustup` is already present, just run `rustup update stable`.

- [ ] **Step 2: Write `spike/src/main.rs`**

Usage: `cargo run --release -- <pid>` (Slack's pid from `pgrep -x Slack`). Behavior:
1. `AXIsProcessTrusted()`. If false, print "grant Accessibility to your terminal in System Settings" and exit 1.
2. `AXUIElementCreateApplication(pid)`, then set `AXManualAccessibility` to `kCFBooleanTrue` and print the returned AXError.
3. Get `AXFocusedWindow` and walk its tree through `AXChildren`. Use `AXUIElementCopyMultipleAttributeValues` for `AXRole`, `AXPosition`, `AXSize`, `AXChildren`, and `AXUIElementCopyActionNames` to check for `AXPress`. Set `AXUIElementSetMessagingTimeout(app, 0.1)`.
4. Count elements that are actionable: they have `AXPress`, or their role is one of `AXButton AXLink AXCheckBox AXRadioButton AXTab AXMenuItem AXRow AXCell AXTextField AXTextArea`.
5. Run the walk twice: right after priming, then again after `sleep(100ms)`. For each walk print the total nodes, the actionable count, a count per role, and the elapsed time in ms.

- [ ] **Step 3: Run it against Slack**

Bring Slack to the front with a busy channel open, then run: `cd spike && cargo run --release -- $(pgrep -x Slack)`
Expected (success): the second walk finds over 50 actionable elements, including `AXButton`/`AXLink`, in under 150 ms.

- [ ] **Step 4: If the actionable count is near zero, try the launcher flag**

Run: `osascript -e 'quit app "Slack"'; open -a Slack --args --force-renderer-accessibility`, wait for it to load, then repeat Step 3.

- [ ] **Step 5: Record the findings and the decision in the spec**

Add `## Spike findings (2026-11-27)` to the spec with the numbers from both walks. State which Slack path is used. State whether the Rust bindings were bearable: an honest read on how much `unsafe`/CF boilerplate a single attribute fetch took. If they weren't, the decision is the Swift backend (per the spec's fallback section).

- [ ] **Step 6: Commit and stop for Matt**

```bash
git add .gitignore spike docs/superpowers/specs/2026-11-27-vimos-design.md
git commit -m "spike: read Slack accessibility tree from Rust; record findings"
```
Report the findings to Matt before starting Task 2. Tasks 2–7 don't depend on the outcome, but the follow-on backend plan does.

---

### Task 2: Workspace, geometry and element filtering

**Files:**
- Create: `Cargo.toml` (workspace: `members = ["crates/core", "crates/platform"]`, `exclude = ["spike"]`, `resolver = "3"`)
- Create: `crates/core/Cargo.toml` (`name = "vimos-core"`, edition 2024, deps `serde = { version = "1", features = ["derive"] }`, `toml = "0.8"`)
- Create: `crates/core/src/lib.rs`, `crates/core/src/geometry.rs`, `crates/core/src/element.rs`

**Interfaces:**
- Produces (all `pub`, re-exported from `vimos_core`):
  - `#[derive(Clone, Copy, Debug, PartialEq)] struct Rect { x: f64, y: f64, w: f64, h: f64 }` with `fn area(&self) -> f64`, `fn intersection(&self, o: &Rect) -> Option<Rect>`, `fn iou(&self, o: &Rect) -> f64`
  - `#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)] struct ElementId(pub u64)`
  - `#[derive(Clone, Copy, Debug, PartialEq, Eq)] enum Role { Button, Link, CheckBox, RadioButton, Tab, MenuItem, Row, Cell, TextField, TextArea, Other }`
  - `#[derive(Clone, Debug, PartialEq)] struct Element { id: ElementId, role: Role, frame: Rect, pressable: bool }`
  - `fn visible(elements: Vec<Element>, window: Rect) -> Vec<Element>` drops zero-width/height elements and those with no intersection with `window`
  - `fn merge_overlapping(elements: Vec<Element>, iou_threshold: f64) -> Vec<Element>`: when two frames have IoU ≥ threshold, keep the one with the smaller area. Keep the original order otherwise.
  - `const DEFAULT_MERGE_IOU: f64 = 0.9`

- [ ] **Step 1: Write failing tests** in `crates/core/src/element.rs` (`#[cfg(test)] mod tests`)

```rust
#[test] fn visible_drops_zero_size_and_offscreen() {
    let win = Rect { x: 0.0, y: 0.0, w: 100.0, h: 100.0 };
    let els = vec![el(1, Rect{x:10.,y:10.,w:20.,h:20.}), el(2, Rect{x:10.,y:10.,w:0.,h:20.}), el(3, Rect{x:200.,y:200.,w:20.,h:20.})];
    assert_eq!(ids(visible(els, win)), vec![1]);
}
#[test] fn merge_keeps_smaller_of_near_identical_frames() {
    let row = el(1, Rect{x:0.,y:0.,w:100.,h:20.});
    let btn = el(2, Rect{x:1.,y:0.,w:98.,h:20.});
    let other = el(3, Rect{x:0.,y:50.,w:100.,h:20.});
    assert_eq!(ids(merge_overlapping(vec![row, btn, other], DEFAULT_MERGE_IOU)), vec![2, 3]);
}
#[test] fn iou_of_disjoint_is_zero() { /* two non-touching rects → 0.0 */ }
```
(`el(id, frame)` builds an `Element { role: Role::Button, pressable: true, .. }`; `ids` maps to `u64`s.)

- [ ] **Step 2: Run them and see them fail.** Run: `cargo test -p vimos-core`. Expected: compile errors for the missing items.
- [ ] **Step 3: Implement the items listed in the Interfaces block.** `merge_overlapping` is O(n²) over the list, which is fine for around 1,000 elements.
- [ ] **Step 4: Run them and see them pass.** Run: `cargo test -p vimos-core`. Expected: all pass.
- [ ] **Step 5: Commit.** `git add Cargo.toml crates && git commit -m "core: geometry, elements, visibility and overlap merge"`

---

### Task 3: Label generation and assignment

**Files:**
- Create: `crates/core/src/labels.rs`

**Interfaces:**
- Consumes: `Element`, `ElementId`, `Rect` (Task 2)
- Produces:
  - `fn generate_labels(alphabet: &[char], n: usize) -> Vec<String>`: n unique, prefix-free labels, shortest first
  - `fn assign_labels(elements: &[Element], alphabet: &[char]) -> Vec<(String, ElementId)>`: larger elements (by `frame.area()`) get earlier (shorter) labels; ties go top-to-bottom, then left-to-right.

- [ ] **Step 1: Write failing tests**

```rust
#[test] fn single_chars_when_enough() { assert_eq!(generate_labels(&['a','s','d'], 3), vec!["a","s","d"]); }
#[test] fn mixes_lengths_minimally() {
    let l = generate_labels(&['a','s','d'], 5);
    assert_eq!(l.len(), 5);
    assert!(l.iter().filter(|s| s.len() == 1).count() == 2); // e.g. s,d + aa,as,ad
}
#[test] fn zero_gives_empty() { assert!(generate_labels(&['a','s'], 0).is_empty()); }
#[test] fn labels_unique_and_prefix_free_for_1000() {
    let a: Vec<char> = "asdfghjkl".chars().collect();
    let l = generate_labels(&a, 1000);
    assert_eq!(l.len(), 1000);
    for (i, x) in l.iter().enumerate() { for (j, y) in l.iter().enumerate() {
        if i != j { assert!(!y.starts_with(x.as_str())); } } }
}
#[test] fn bigger_element_gets_shorter_label() { /* 4 elements, alphabet ['a','s','d']; largest gets a 1-char label */ }
```

- [ ] **Step 2: Run them and see them fail.** Run: `cargo test -p vimos-core labels`. Expected: FAIL (missing functions).
- [ ] **Step 3: Implement.** For `generate_labels`, use the Vimium expansion:

```rust
let mut labels = vec![String::new()];
let mut offset = 0;
while labels.len() - offset < n || labels.len() == 1 {
    let p = labels[offset].clone();
    offset += 1;
    for c in alphabet { labels.push(format!("{p}{c}")); }
}
labels[offset..offset + n].to_vec()
```
Guard `n == 0` up front.

- [ ] **Step 4: Run them and see them pass.** Run: `cargo test -p vimos-core labels`. Expected: PASS.
- [ ] **Step 5: Commit.** `git add crates/core && git commit -m "core: prefix-free label generation and assignment"`

---

### Task 4: Hint mode state machine

**Files:**
- Create: `crates/core/src/key.rs`, `crates/core/src/hint.rs`

**Interfaces:**
- Consumes: `assign_labels`, `Element`, `ElementId`, `Role`
- Produces:
  - `#[derive(Clone, Copy, Debug, PartialEq)] enum Key { Char { c: char, shift: bool }, Esc, Backspace, Tab, Other }` (in `key.rs`, shared with scroll mode)
  - `#[derive(Clone, Copy, Debug, PartialEq, Eq)] enum Action { Activate, RightClick, Focus }`
  - `#[derive(Debug, PartialEq)] enum HintOutcome { Continue { typed: String, visible: Vec<ElementId> }, Act { id: ElementId, action: Action }, Cancel }`
  - `struct HintMode` with `fn new(elements: &[Element], alphabet: &[char]) -> (HintMode, HintOutcome)` (the initial outcome is `Cancel` when there are no elements, else `Continue` with all visible), `fn labels(&self) -> &[(String, ElementId)]`, `fn on_key(&mut self, key: Key) -> HintOutcome`
  - `const HINT_IDLE_TIMEOUT: std::time::Duration = Duration::from_secs(10)`
- Rules:
  - Chars are lowercased before matching.
  - A char that no label starts with (with the typed prefix) is ignored, and the outcome is `Continue` unchanged.
  - When the typed text equals a label, the outcome is `Act`. `shift` on that final key gives `RightClick`. Otherwise `TextField`/`TextArea` give `Focus` and everything else gives `Activate`.
  - `Esc` gives `Cancel`. `Backspace` pops one char (a no-op when empty). `Tab` and `Other` are ignored.

- [ ] **Step 1: Write failing tests**

```rust
#[test] fn hint_mode_with_no_elements_cancels_immediately() { let (_, o) = HintMode::new(&[], &abc()); assert_eq!(o, HintOutcome::Cancel); }
#[test] fn typing_full_label_activates() { /* 2 buttons → labels "a","s"; on_key('s') → Act{id of 2nd-largest, Activate} */ }
#[test] fn text_field_gets_focus() { /* single TextField → on_key('a') → Act{.., Focus} */ }
#[test] fn shift_uppercase_char_right_clicks() { /* on_key(Char{c:'A', shift:true}) → Act{.., RightClick} */ }
#[test] fn prefix_narrows_visible() { /* alphabet ['a','s'], 3 elements → labels s,aa,as; 'a' → Continue{typed:"a", visible:[ids for aa, as]} */ }
#[test] fn unmatched_key_is_ignored() { /* 'z' → Continue with typed "" and all visible */ }
#[test] fn backspace_on_empty_input_is_noop() { /* Backspace → Continue{typed:"", all visible} */ }
#[test] fn esc_cancels() { /* → Cancel */ }
```

- [ ] **Step 2: Run them and see them fail.** Run: `cargo test -p vimos-core hint`. Expected: FAIL.
- [ ] **Step 3: Implement `key.rs` and `hint.rs` following the rules above.**
- [ ] **Step 4: Run them and see them pass.** Run: `cargo test -p vimos-core`. Expected: all pass.
- [ ] **Step 5: Commit.** `git add crates/core && git commit -m "core: hint mode state machine"`

---

### Task 5: Scroll mode state machine

**Files:**
- Create: `crates/core/src/scroll.rs`

**Interfaces:**
- Consumes: `Key`, `Rect`, `generate_labels`
- Produces:
  - `#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)] struct ScrollAreaId(pub u64)`
  - `#[derive(Clone, Debug, PartialEq)] struct ScrollArea { id: ScrollAreaId, frame: Rect }`
  - `#[derive(Debug, PartialEq)] enum Edge { Top, Bottom }`
  - `#[derive(Debug, PartialEq)] enum ScrollOutcome { Picking { labels: Vec<(String, ScrollAreaId)>, typed: String }, Active { area: ScrollAreaId }, Scroll { area: ScrollAreaId, dx: f64, dy: f64 }, ScrollTo { area: ScrollAreaId, edge: Edge }, Exit }`
  - `struct ScrollMode` with `fn new(areas: Vec<ScrollArea>, focused: Option<ScrollAreaId>, line: f64, alphabet: &[char]) -> (ScrollMode, ScrollOutcome)` and `fn on_key(&mut self, key: Key) -> ScrollOutcome`
- Rules:
  - **Start:** with no areas, the outcome is `Exit`. If `focused` is set, that area is active. Otherwise the candidates are the areas with area ≥ 50% of the largest. One candidate becomes active. Several give `Picking`, with labels from `generate_labels`, and typing a full label activates that area. `Esc` exits while picking.
  - **Keys while active:**
    - `j`/`k` give `Scroll { dy: ±line }`, with positive dy meaning down.
    - `h`/`l` give `dx: ∓/±line`.
    - `d`/`u` give `dy: ±frame.h / 2`.
    - `g` then `g` gives `ScrollTo Top`. `G` (or `g` with shift) gives `ScrollTo Bottom`.
    - `g` followed by any other key clears the pending `g` and handles that key normally.
    - `Tab` cycles to the next area in the `areas` order and outputs `Active`.
    - `Esc` or `i` gives `Exit`. Every other key is ignored and outputs `Active { area }`.

- [ ] **Step 1: Write failing tests**

```rust
#[test] fn no_areas_exits() { ... }
#[test] fn single_large_area_is_active_immediately() { ... }
#[test] fn two_large_areas_ask_to_pick() { /* sidebar 30%-of-window and message list; both ≥50% of largest → Picking with 2 labels */ }
#[test] fn j_and_k_scroll_by_line() { /* line 40 → Scroll{dy:40.0} and Scroll{dy:-40.0} */ }
#[test] fn d_scrolls_half_frame() { /* frame.h 600 → dy 300 */ }
#[test] fn gg_goes_top_and_shift_g_bottom() { ... }
#[test] fn g_then_other_key_resets_pending() { /* g, j → Scroll{dy:40}; then single g, g → ScrollTo Top (proves pending was cleared, not left over) */ }
#[test] fn tab_cycles_areas() { ... }
#[test] fn esc_and_i_exit() { ... }
```

- [ ] **Step 2: Run them and see them fail.** Run: `cargo test -p vimos-core scroll`. Expected: FAIL.
- [ ] **Step 3: Implement `scroll.rs` following the rules above.**
- [ ] **Step 4: Run them and see them pass.** Run: `cargo test -p vimos-core`. Expected: all pass.
- [ ] **Step 5: Commit.** `git add crates/core && git commit -m "core: scroll mode state machine"`

---

### Task 6: Config loading with fallbacks

**Files:**
- Create: `crates/core/src/config.rs`

**Interfaces:**
- Produces:
  - `#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize, Default)] #[serde(rename_all = "lowercase")] enum Prefer { #[default] Press, Click }`
  - `struct AppConfig { prefer: Prefer }`
  - `struct HintConfig { alphabet: String, font_size: f64 }` (defaults `"asdfghjkl"`, `13.0`)
  - `struct ScrollConfig { line: f64 }` (default `40.0`)
  - `struct Config { hint: HintConfig, scroll: ScrollConfig, apps: HashMap<String, AppConfig> }` (all `#[serde(default)]`), plus `impl Default`
  - `fn Config::parse(text: &str) -> (Config, Vec<String>)` and `fn Config::load(path: &Path) -> (Config, Vec<String>)`. The `Vec<String>` holds warnings.
  - `fn Config::alphabet(&self) -> Vec<char>`
  - `fn Config::prefer_for(&self, app_id: &str) -> Prefer`
- Rules:
  - A missing file gives defaults and no warnings.
  - A TOML parse error gives all defaults plus one warning that includes the error text.
  - An alphabet with fewer than 2 unique chars falls back to the default alphabet with a warning.
  - Duplicate chars are removed, keeping their first occurrence, and the alphabet is lowercased.
  - `line` ≤ 0 or `font_size` ≤ 0 fall back to their defaults with a warning.

- [ ] **Step 1: Write failing tests**

```rust
#[test] fn empty_text_is_defaults() { let (c, w) = Config::parse(""); assert_eq!(c.alphabet(), "asdfghjkl".chars().collect::<Vec<_>>()); assert!(w.is_empty()); }
#[test] fn slack_override_parses() { let (c, _) = Config::parse("[apps.\"com.tinyspeck.slackmacgap\"]\nprefer = \"click\""); assert_eq!(c.prefer_for("com.tinyspeck.slackmacgap"), Prefer::Click); assert_eq!(c.prefer_for("com.apple.finder"), Prefer::Press); }
#[test] fn broken_toml_falls_back_with_warning() { let (c, w) = Config::parse("[hint\nalphabet="); assert_eq!(c.scroll.line, 40.0); assert_eq!(w.len(), 1); }
#[test] fn one_char_alphabet_falls_back() { /* alphabet = "aaa" → default alphabet + warning */ }
#[test] fn alphabet_dedupes_and_lowercases() { /* "AsSdf" → ['a','s','d','f'] */ }
#[test] fn missing_file_is_defaults_without_warning() { let (_, w) = Config::load(Path::new("/nonexistent/vimos.toml")); assert!(w.is_empty()); }
```

- [ ] **Step 2: Run them and see them fail.** Run: `cargo test -p vimos-core config`. Expected: FAIL.
- [ ] **Step 3: Implement `config.rs` following the rules above.**
- [ ] **Step 4: Run them and see them pass.** Run: `cargo test -p vimos-core`. Expected: all pass.
- [ ] **Step 5: Commit.** `git add crates/core && git commit -m "core: config with defaults and warnings"`

---

### Task 7: Platform traits

**Files:**
- Create: `crates/platform/Cargo.toml` (`name = "vimos-platform"`, depends on `vimos-core = { path = "../core" }`)
- Create: `crates/platform/src/lib.rs`
- Test: `crates/platform/tests/fake.rs`

**Interfaces:**
- Consumes: `Element`, `Rect`, `Action`, `Key`, `ScrollArea` (Tasks 2–5)
- Produces:

```rust
pub type Result<T> = std::result::Result<T, PlatformError>;
#[derive(Debug)] pub enum PlatformError { NotTrusted, NoFocusedWindow, Timeout, Other(String) }
#[derive(Clone, Debug)] pub struct WindowInfo { pub app_id: String, pub frame: Rect }
pub trait Overlay { fn show_labels(&self, labels: &[(Rect, String)], typed: &str); fn show_outline(&self, frame: Rect); fn hide(&self); }
pub trait KeyCapture { fn start(&self, on_key: Box<dyn FnMut(Key) + Send>) -> Result<()>; fn stop(&self); }
pub trait Platform {
    fn focused_window(&self) -> Result<WindowInfo>;
    fn actionable_elements(&self, w: &WindowInfo) -> Result<Vec<Element>>;
    fn scroll_areas(&self, w: &WindowInfo) -> Result<Vec<ScrollArea>>;
    fn focused_scroll_area(&self, w: &WindowInfo) -> Option<vimos_core::ScrollAreaId>;
    fn perform(&self, w: &WindowInfo, e: &Element, action: Action, prefer: vimos_core::Prefer) -> Result<()>;
    fn scroll(&self, area: &ScrollArea, dx: f64, dy: f64) -> Result<()>;
    fn scroll_to(&self, area: &ScrollArea, edge: vimos_core::Edge) -> Result<()>;
    fn overlay(&self) -> &dyn Overlay;
    fn key_capture(&self) -> &dyn KeyCapture;
}
```
Note on `perform`: `Activate` with `Prefer::Press` means try `AXPress` and fall back to a click. With `Prefer::Click` it always clicks at the center. That is the backend's job.

- [ ] **Step 1: Write a failing test** in `crates/platform/tests/fake.rs`. A `FakePlatform` returns two fixed elements and records `perform` calls. The test drives `HintMode` from its `actionable_elements`, feeds `Key::Char{c:'a',shift:false}`, passes the resulting `Act` to `perform`, and asserts the recorded call is `(ElementId(..), Action::Activate)`. It also asserts `&FakePlatform` coerces to `&dyn Platform`, which proves the trait is object-safe.
- [ ] **Step 2: Run it and see it fail.** Run: `cargo test -p vimos-platform`. Expected: FAIL (missing crate items).
- [ ] **Step 3: Implement `lib.rs` exactly as in the Interfaces block.**
- [ ] **Step 4: Run all tests and see them pass.** Run: `cargo test --workspace && cargo clippy --workspace -- -D warnings`. Expected: all pass, no warnings.
- [ ] **Step 5: Commit.** `git add Cargo.toml crates && git commit -m "platform: backend traits with fake-backend test"`

---

## After this plan

Write `docs/superpowers/plans/<date>-vimos-macos-backend.md` using the spike decision. It covers the macOS backend (enumeration, overlay panel, `CGEventTap` capture with the failsafe, actions), the daemon/CLI/socket, the signed `Vimos.app` and LaunchAgent, `vimos doctor`, the AeroSpace bindings in chezmoi, and the manual Slack/Finder/System Settings/Xcode/Simulator checklist. Grid mode (v1.1) and the `vim-everywhere` README come after that.
