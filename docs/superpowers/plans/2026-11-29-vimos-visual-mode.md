# vimos visual mode Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Select and copy text with the keyboard in any terminal (and any app where a drag selects text): OCR places a held synthetic mouse drag, and the app's own Cmd-C copies the exact text.

**Architecture:**
- **`vimos-core`:** two pure pieces. A `TextGrid` built from OCR words (positions, motions, fuzzy find, realigning after the screen scrolls), and a `VisualMode` state machine that turns keys into mouse steps.
- **Controller:** runs visual mode. It asks the daemon for screen reads through a polled `TextRequest`, the same way the idle timer works, so OCR never runs on the main thread.
- **`vimos-macos`:** ScreenCaptureKit capture (excluding vimos's own windows), Vision OCR, held-drag input with a per-app modifier, and Cmd-C with a clipboard check.

**Tech Stack:** as before (Rust, objc2 0.6, core-graphics, accessibility-sys), plus `objc2-vision` and `objc2-screen-capture-kit` (0.3, same family as `objc2-app-kit`). If these bindings prove painful, use a small Swift helper binary instead, per the spike rule.

**Spec:** `docs/superpowers/specs/2026-11-27-vimos-design.md`, section "Addendum (2026-11-29): visual mode". Prototype: `spike/visual-select/vsel.swift`.

## Global Constraints

- Entry points:
  - `vimos visual` covers the whole focused window, bound to `alt-v`.
  - `v`/`V` in scroll mode cover the active pane.
- **Deviation from the spec, flagged to Matt:** the spec says `v` in scroll mode. But scroll mode exits at once when a window has no scroll areas, and Herdr has none, so the standalone command is required.
- Keys:
  - In visual mode: `h l w b e 0 $ j k` move, `v`/`V` switch between character and line selection, `y` copies and exits, `Esc` cancels.
  - While picking the start point: label letters, `/` for a fuzzy search, `Esc`.
- OCR: Vision `.fast` with language correction off.
- The capture excludes vimos's own windows, so labels and the prompt are never read back.
- `y`: mouse-up, Cmd-C, then wait for the clipboard's change count to move. Timeout 500 ms, then log `vimos: copy didn't reach the clipboard`.
- `Esc` and every other exit (idle, app switch, user click, tap disabled) release the mouse where the drag started. vimos never leaves the button down.
- While a selection is active, re-read the screen every 300 ms. If the start row moved, follow it. If it can't be found, or scrolled off screen, cancel with the prompt `text moved, selection cancelled`.
- `select_modifier` is set per app (`none | shift | option | fn`). Defaults:
  - `shift`: `com.mitchellh.ghostty`, `dev.herdr.app`, `net.kovidgoyal.kitty`, `com.github.wez.wezterm`, `org.alacritty`
  - `fn`: `com.apple.Terminal`
  - `option`: `com.googlecode.iterm2`
  - `none`: everything else
- Fuzzy matching:
  - Whitespace is ignored and smartcase applies.
  - Allowed edits: 0 for queries of 1–2 characters, 1 for 3–5, 2 for 6 or more.
- Synthetic mouse and key events carry the existing `MARKER` (`0x766d6f73`), so capture lets them through and they don't end the mode.
- Same 10 s idle timeout as hint mode.
- Screen Recording permission:
  - when it's missing, visual mode shows `vimos needs Screen Recording permission (System Settings → Privacy & Security)` and exits on the next key or at the idle timeout;
  - `vimos doctor` reports it.

## Review Focus

1. **A key typed while vimos holds a modifier:** a Shift that vimos holds must not turn the user's `l` into `L`. Task 1 decides how the modifier is held, and Task 7's live check pins it.
2. **Leaving visual mode any way other than `y`/`Esc`:** a click, an app switch or the idle timeout releases the held mouse. Test: `every_exit_releases_the_mouse` (Task 5).
3. **An empty screen, or OCR finding no words:** exits cleanly with no mouse-down. Test: `empty_grid_cancels_without_mouse` (Task 4).
4. **The start row scrolls off the top while selecting:** cancels; never drags to the wrong row. Test: `anchor_scrolled_off_cancels` (Task 4).
5. **`y` before any motion:** copies the single start character (a drag across one cell), not nothing. Test: `y_without_motion_selects_one_char` (Task 4).

---

### Task 1: Spike checks that decide the input details

**Files:** `spike/visual-select/vsel.swift`, `spike/visual-select/README.md`, and the "Spike evidence" part of the spec addendum.

- [ ] **Modifier holding.** Add a `hold` argument (`down-only | whole-drag`) to `vsel`. Test in Ghostty (Shift) and Terminal.app (Fn) with vim `mouse=a`:
  - `down-only`: the real modifier key goes down just before the mouse-down and up just after it, and every mouse event carries the flag.
  - `whole-drag`: the current behaviour.
  - Record which works. If `down-only` works, use it, so the user's keys don't get Shift added (Review Focus 1). If only `whole-drag` works, Task 6 must ignore the Shift flag on captured keys while vimos holds Shift, and `$` must also accept a plain `4` in visual mode. Write down whichever applies.
- [ ] **Old selections.** In Herdr, select with a plain drag, then try a Shift drag elsewhere. If Shift extends the old selection, add a zero-length modifier click before the mouse-down and confirm that fixes it. Record whether `clear_first` is needed, and per which modifier.
- [ ] **Capture that excludes vimos.** A short Swift check: capture a window with ScreenCaptureKit, using `SCContentFilter` with vimos's app excluded. Confirm the 300–550 ms timing holds or improves on the `screencapture` numbers.
- [ ] Update the README results and the spec's spike evidence, then commit.

### Task 2: Text grid (core)

**Files:** create `crates/core/src/textgrid.rs`; add `Point` to `crates/core/src/geometry.rs`; export both from `lib.rs`.

**Interfaces (produces):**
- `#[derive(Clone, Copy, Debug, PartialEq)] pub struct Point { pub x: f64, pub y: f64 }`
- `#[derive(Clone, Debug, PartialEq)] pub struct OcrWord { pub text: String, pub frame: Rect }`, with `pub struct OcrLine { pub words: Vec<OcrWord> }`
- `#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)] pub struct Pos { pub row: usize, pub col: usize }` (`col` indexes the row's non-space characters)
- `pub struct TextGrid`:
  - `fn new(lines: Vec<OcrLine>) -> TextGrid`: rows sorted by top edge, words by x. Each word's characters split its width evenly; spaces get no cell.
  - `fn is_empty(&self) -> bool`, `fn rows(&self) -> usize`, `fn row_len(&self, row: usize) -> usize`
  - `fn cell(&self, p: Pos) -> Option<Rect>`
  - `fn row_text(&self, row: usize) -> String` (words joined by single spaces)
  - `fn row_frame(&self, row: usize) -> Rect`
  - `fn word_starts(&self) -> Vec<Pos>` (document order)
  - Motions, all returning `Pos` and clamped at the edges of the grid:
    - `fn left(&self, p: Pos) -> Pos` and `fn right(&self, p: Pos) -> Pos` stay within the row.
    - `fn word_next(&self, p: Pos) -> Pos` (`w`), `fn word_prev(&self, p: Pos) -> Pos` (`b`) and `fn word_end(&self, p: Pos) -> Pos` (`e`) cross rows.
    - `fn line_start(&self, p: Pos) -> Pos` and `fn line_end(&self, p: Pos) -> Pos`.
    - `fn up(&self, p: Pos) -> Pos` and `fn down(&self, p: Pos) -> Pos` move to the cell whose centre x is nearest.
- [ ] Tests, using a hand-built grid of three monospace rows (8 pt cells):
  - `cells_split_words_evenly`
  - `rows_sort_by_y_words_by_x`
  - `right_stops_at_row_end`
  - `w_crosses_to_next_row`
  - `b_and_e_follow_word_bounds`
  - `zero_and_dollar`
  - `j_keeps_nearest_column_on_shorter_row`
  - `row_text_joins_words`
- [ ] Watch them fail, implement, see them pass, and commit.

### Task 3: Fuzzy find and realign (core)

**Files:** `crates/core/src/textgrid.rs`

**Interfaces (produces):**
- `pub fn fuzzy_distance(hay: &str, needle: &str) -> Option<(usize, usize)>`:
  - Approximate substring match (Sellers' edit distance). It returns `(start char index in hay, distance)` for the best match within the allowed edits from Global Constraints, else `None`.
  - Both sides have whitespace removed first, and smartcase applies.
- `impl TextGrid`:
  - `fn find(&self, query: &str) -> Vec<Pos>`: the start of every row's best match, in document order. The position maps back through the cells, ignoring removed spaces.
  - `fn find_row(&self, text: &str, near: usize) -> Option<usize>`: rows whose `row_text` is within 2 edits of `text` (whitespace ignored). Ties go to the row nearest `near`.
- [ ] Tests:
  - `fuzzy_ignores_ocr_spaces`: `"Storage. getCookies"` matches `"Storage.getCookies"` at distance 0.
  - `fuzzy_allows_one_edit_for_short`: `"c0mmit"` vs `"commit"` gives `Some((0, 1))`.
  - `fuzzy_rejects_too_many_edits`: `"conThit"` vs `"commit"` gives `None` (a known limit; see the spec).
  - `smartcase_in_fuzzy`
  - `find_returns_document_order`
  - `find_row_prefers_nearest_duplicate`
  - `find_row_none_when_gone`
- [ ] Watch them fail, implement, see them pass, and commit.

### Task 4: Visual mode state machine (core)

**Files:** create `crates/core/src/visual.rs`

**Interfaces:**
- **Consumes:** `TextGrid`, `Pos`, `Point`, `generate_labels`, `Key`.
- **Produces:**
  - `#[derive(Clone, Copy, Debug, PartialEq)] pub enum MouseStep { Down(Point), Drag(Point), Up(Point) }`
  - The outcome enum:

    ```rust
    #[derive(Debug, PartialEq)]
    pub enum VisualOutcome {
        Labels { labels: Vec<(Rect, String)>, typed: String },
        Prompt { query: String, matches: Vec<Rect> },
        Mouse { steps: Vec<MouseStep>, cursor: Rect, linewise: bool },
        Yank { steps: Vec<MouseStep> },
        Cancel { steps: Vec<MouseStep>, message: Option<String> },
        Ignored,
    }
    ```

  - `pub struct VisualMode` with:
    - `fn new(grid: TextGrid, area: Rect, alphabet: &[char], linewise: bool) -> (VisualMode, VisualOutcome)`
    - `fn on_key(&mut self, key: Key) -> VisualOutcome`
    - `fn on_text(&mut self, grid: TextGrid) -> VisualOutcome`
    - `fn held(&self) -> Option<Point>`: where the mouse is down, if it is.
    - `fn release(&mut self) -> Vec<MouseStep>`: `[Drag(anchor), Up(anchor)]` when held, else empty. Afterwards `held()` is `None`.

**Rules:**
- **Pick phase:**
  - Starts with labels on every `word_starts()` cell, using `generate_labels`.
  - Typing a full label moves to the select phase with that position as both anchor and cursor, and returns `Mouse { steps: [Down(anchor_pt), Drag(cursor_pt)] }`.
  - `/` opens a prompt: chars append, `Backspace` pops, `Enter` selects the first `find` match (or does nothing if there's none), and `Esc` returns to the labels.
  - An empty grid returns `Cancel { steps: [], message: None }` from `new`.
- **Points:**
  - The anchor point is the anchor cell's left edge + 1 pt, at the vertical middle.
  - The cursor point is the cursor cell's right edge − 1 pt when the cursor is at or after the anchor, else its left edge + 1 pt.
  - Linewise: Down at `(area.x + 2, row middle)` of the anchor row, then Drag to `(area.x + area.w − 2, row middle)` of the cursor row (or the left edge, if the cursor row is above the anchor row).
- **Select phase:**
  - Each motion returns `Mouse` with one `Drag` to the new cursor point.
  - Pressing `v`/`V` to switch to the other selection type releases and presses again: `[Up(current), Down(new_anchor_pt), Drag(cursor_pt)]`.
  - `y` returns `Yank { steps: [Up(cursor_pt)] }`.
  - `Esc` returns `Cancel { steps: release() }`.
  - Other keys are `Ignored`.
- **`on_text` (select phase only):**
  1. `find_row(old row_text(anchor.row), anchor.row)` on the new grid gives a row delta.
  2. Delta 0: `Ignored`.
  3. Otherwise shift the anchor and cursor rows by the delta, keep the new grid, clamp the columns, and return `Mouse` with a `Drag` to the new cursor point.
  4. Row not found, or the shifted anchor isn't in the new grid: `Cancel { steps: release(), message: Some("text moved, selection cancelled") }`.
- [ ] Tests:
  - `starts_with_labels_on_words`
  - `label_presses_mouse_at_word`
  - `l_drags_one_cell_right`
  - `backward_selection_uses_left_edges`
  - `y_releases_then_yanks`
  - `y_without_motion_selects_one_char`
  - `esc_releases_at_anchor`
  - `toggle_linewise_represses`
  - `slash_enter_starts_at_fuzzy_match`
  - `empty_grid_cancels_without_mouse`
  - `on_text_follows_scrolled_rows`
  - `anchor_scrolled_off_cancels`
- [ ] Watch them fail, implement, see them pass, and commit.

### Task 5: Config and controller

**Files:** `crates/core/src/config.rs`, `crates/platform/src/lib.rs`, `crates/vimos/src/controller.rs`, `crates/vimos/src/ipc.rs`, `crates/vimos/src/main.rs` (CLI `visual`), `crates/core/src/scroll.rs`, `crates/vimos/tests/controller.rs`, `crates/platform/tests/fake.rs`

**Interfaces:**
- **Config:**
  - `#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)] #[serde(rename_all = "lowercase")] pub enum SelectModifier { None, Shift, Option, Fn }`
  - `AppConfig` gains `pub select_modifier: Option<SelectModifier>`.
  - `Config::select_modifier_for(&self, app_id: &str) -> SelectModifier`: the config value, else the defaults table in Global Constraints.
- **Scroll mode:** `ScrollOutcome` gains `Visual { area: ScrollAreaId, linewise: bool }`, produced by `v`/`V` in the active state.
- **`Platform` gains:**
  - `fn mouse(&self, steps: &[MouseStep], modifier: SelectModifier) -> Result<()>`
  - `fn copy_selection(&self) -> Result<()>`: Cmd-C, then wait for the clipboard (`Err(Timeout)` after 500 ms).
- **`PlatformError` gains `NoScreenRecording`.** Its message is the copy in Global Constraints.
- **`Command::Visual`**, with `parse_command("visual")`.
- **Controller:**
  - `pub struct TextRequest { pub generation: u64, pub area: Rect, pub delay_ms: u64 }`
  - `pub fn take_text_request(&mut self) -> Option<TextRequest>`
  - `pub fn on_text(&mut self, generation: u64, result: vimos_platform::Result<Vec<OcrLine>>)`
  - `Mode::Visual { mode: Option<VisualMode>, window: WindowInfo, area: Rect, linewise: bool }` (`None` while waiting for the first read).

**Controller behaviour:**
- `Command::Visual` and `ScrollOutcome::Visual` start key capture and queue `TextRequest { delay_ms: 0 }`. The area is the window frame, or the active pane's frame.
- `on_text`:
  - Ignored if the generation is stale or the mode isn't visual.
  - The first read builds `VisualMode`.
  - Later reads call `VisualMode::on_text`.
  - `Err(NoScreenRecording)` shows the message with `show_search(area, msg, &[], None)`; the next key or the idle timeout ends the mode.
  - After any read in the select phase, queue the next `TextRequest { delay_ms: 300 }`.
- **Outcomes:**
  - `Labels`: `show_labels`.
  - `Prompt`: `show_search(area, "/" + query, matches, None)`.
  - `Mouse`: `platform.mouse(steps, select_modifier_for(window.app_id))`, then `show_search(area, "-- VISUAL --" or "-- VISUAL LINE --", &[], Some(cursor))`.
  - `Yank`: `mouse` steps, then `copy_selection` (log any error), then end.
  - `Cancel`: `mouse` steps; if there's a message, log it and show it until the next key; otherwise end.
- `end()` always runs `VisualMode::release()` through `platform.mouse` before stopping capture. That covers idle, `MouseDown`, `FocusChanged` and `TapDisabled`.
- Visual mode shares the hint idle timer (`hint_idle_generation`). Reads don't bump the generation.
- [ ] Tests (the fake records `Mouse(Vec<MouseStep>, SelectModifier)`, `Copy`, and the queued requests; tests call `on_text` with canned `OcrLine`s):
  - `visual_command_requests_a_read_without_mouse`
  - `first_read_shows_labels`
  - `label_then_l_then_y_drags_and_copies`
  - `ghostty_uses_shift_by_default`
  - `config_overrides_select_modifier`
  - `every_exit_releases_the_mouse` (covering idle, a mouse-down and a focus change)
  - `stale_read_is_ignored`
  - `select_phase_queues_refresh_every_300ms`
  - `no_screen_recording_shows_message_then_exits`
  - `scroll_v_starts_visual_on_pane`
  - `parse_accepts_visual`
- [ ] Watch them fail, implement, see them pass, and commit.

### Task 6: macOS implementation

**Files:**
- create `crates/macos/src/ocr.rs`
- `crates/macos/src/{input.rs, capture.rs, platform.rs, lib.rs}`
- `crates/macos/Cargo.toml`
- `crates/vimos/src/{daemon.rs, main.rs}`

**Interfaces:**
- **`ocr.rs`:**
  - `pub fn read_text(area: Rect) -> Result<Vec<OcrLine>>`. It must be safe to call off the main thread.
  - Capture: ScreenCaptureKit, using the display that contains `area`, with vimos's own app excluded and `sourceRect = area`, at the display's scale.
  - OCR: Vision `.fast`, language correction off.
  - Each observation becomes an `OcrLine`. Its words are the top candidate split on whitespace, each with `boundingBoxForRange` converted to screen points (top-left origin).
  - Screen Recording denied: `Err(NoScreenRecording)`.
  - `pub fn screen_recording_allowed() -> bool` (`CGPreflightScreenCaptureAccess`).
- **`input.rs`:**
  - `pub fn mouse(steps: &[MouseStep], modifier: SelectModifier)`. Every event carries the modifier's flag and `MARKER`. The real modifier key is held as Task 1 decided, and the zero-length clear-first click is added only if Task 1 found it necessary. Pause 15 ms between steps.
  - `pub fn copy()`: Cmd-C (keycode 8) with `MARKER`, then poll `NSPasteboard.generalPasteboard.changeCount` every 20 ms for up to 500 ms.
- **`capture.rs`:** only if Task 1 chose `whole-drag`, ignore the Shift flag on keys while `input` reports a held Shift (and the matching rule for `$`).
- **`daemon.rs`:** after each `run_on_controller` job, `take_text_request()`. When there is one, wait `delay_ms`, run `ocr::read_text` on a global queue, then `with_controller(|c| c.on_text(generation, result))`.
- **`main.rs`:**
  - CLI `vimos visual`.
  - `doctor` prints `screen recording permission (this terminal): granted|missing`.
  - On startup, the daemon calls `CGRequestScreenCaptureAccess` once.
- [ ] `cargo test --workspace` passes, then commit.

### Task 7: Live verification, key binding, README

- [ ] Run `./scripts/install-macos.sh`. Grant Screen Recording to Vimos. `vimos doctor` shows both permissions.
- [ ] Add `alt-v = 'exec-and-forget ~/.local/bin/vimos visual'` in `~/.local/share/chezmoi/dot_aerospace.toml.tmpl` next to the vimos keys. Run `chezmoi apply ~/.aerospace.toml` and `aerospace reload-config`, then commit to chezmoi locally (never push).
- [ ] Use `spike/visual-select/sample.txt` and check each of the following, pasting the result into a file and comparing it byte for byte with the sample:
  - **Herdr pane:** `alt-v`, a label, `w w`, `y`.
  - **Ghostty with vim `mouse=a`:** `alt-v`, `/Storage` `Enter`, `$`, `y`.
  - **Terminal.app with vim `mouse=a`:** `alt-v`, `V`, `j`, `y`.
- [ ] Type `l` while a Shift-terminal selection is active and confirm it moves right (Review Focus 1).
- [ ] With an agent printing in a Herdr pane, start a selection and watch the row follow or the selection cancel.
- [ ] Press `Esc` mid-selection, then click elsewhere. Neither leaves the mouse stuck down.
- [ ] Add visual mode to the README: the keys table, a Screen Recording note under Install, and the `select_modifier` example under Config.
- [ ] Commit.
