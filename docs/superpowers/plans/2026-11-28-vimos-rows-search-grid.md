# vimos rows, search and grid Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** In scroll mode, `j`/`k` move one row and `/` searches like nvim; `alt-/` opens a 3×3 click grid.

**Architecture:** Three pure state machines in `vimos-core` (scroll mode changes, a new `Search` and a new `GridMode`). The controller routes keys between scroll mode and an active search, and starts grid mode. New `Platform` and `Overlay` methods carry the macOS side: arrow keys, focusing panes, search items, revealing a match, clicking a point, and drawing search outlines and grid cells.

**Tech Stack:** as before (Rust, objc2, core-graphics, accessibility-sys).

**Spec:** `docs/superpowers/specs/2026-11-27-vimos-design.md`, section "Addendum (2026-11-28)".

## Global Constraints

- Grid letters `q w e` / `a s d` / `z x c`, row-major from top-left. Grid uses the same 10 s idle timeout as hint mode.
- Search is smartcase: case-insensitive unless the query contains an uppercase letter.
- Synthetic arrow keys carry event user-data `0x766d6f73` ("vmos"), and capture keeps any event with that marker.
- `n`/`N` cycle matches and wrap. `Esc` clears a search first; a second `Esc` leaves scroll mode.
- Keys: `alt-slash = 'exec-and-forget ~/.local/bin/vimos grid'`, added in chezmoi (committed locally, never pushed).

## Review Focus

1. **Search with no matches, then `Enter`:** clears the search instead of jumping to nothing. Test: `enter_with_no_matches_clears` (Task 2).
2. **`Backspace` on an empty search prompt:** clears the search (like nvim leaving the prompt) rather than staying stuck. Test: `backspace_on_empty_prompt_clears` (Task 2).
3. **Grid zoomed until cells are tiny:** stops zooming once a cell is under 6 pt, and further letters are ignored. Test: `zoom_stops_at_tiny_cells` (Task 3).
4. **`n` in scroll mode with no search:** ignored, never sent to the app. Test: `n_without_search_does_nothing` (Task 4).
5. **Uppercase in the query:** turns case-sensitive (smartcase). Test: `capital_in_query_is_case_sensitive` (Task 2).

---

### Task 1: Scroll mode sends arrows and starts search (core)

**Files:** `crates/core/src/key.rs`, `crates/core/src/scroll.rs` (+ tests there)

**Interfaces:**
- `Key` gains `Enter` (other variants unchanged). Space is `Key::Char { c: ' ', .. }`.
- `#[derive(Clone, Copy, Debug, PartialEq, Eq)] pub enum Arrow { Up, Down, Left, Right }` in `scroll.rs`.
- `ScrollOutcome` gains `Arrow { area: ScrollAreaId, arrow: Arrow }` and `StartSearch { area: ScrollAreaId }`. `j/k/h/l` produce `Arrow` (Down/Up/Left/Right), and `/` produces `StartSearch`. `d/u/gg/G` are unchanged. `n`/`N` are ignored (`Active`).

- [ ] Replace `j_and_k_scroll_by_line` and `h_and_l_scroll_sideways` with `j_k_h_l_send_arrows`, and add `slash_starts_search`. Watch them fail, implement, see them pass, and commit.

### Task 2: Search state machine (core)

**Files:** create `crates/core/src/search.rs`

**Interfaces:**
- `#[derive(Clone, Debug, PartialEq)] pub struct SearchItem { pub id: u64, pub text: String, pub frame: Rect }` (items in document order)
- `pub fn smartcase_match(text: &str, query: &str) -> bool`. An empty query matches nothing.
- `#[derive(Debug, PartialEq)] pub enum SearchOutcome { Prompt { query: String, matches: Vec<u64>, current: Option<u64> }, Jump { id: u64, index: usize, total: usize }, Cleared }`
- `pub struct Search` with:
  - `fn new(items: Vec<SearchItem>) -> (Search, SearchOutcome)`, which starts with `Prompt { query: "", matches: [], current: None }`
  - `fn confirmed(&self) -> bool`
  - `fn query(&self) -> &str`
  - `fn item(&self, id: u64) -> Option<&SearchItem>`
  - `fn on_key(&mut self, key: Key) -> SearchOutcome` (prompt phase)
  - `fn next(&mut self) -> Option<SearchOutcome>` and `fn prev(&mut self) -> Option<SearchOutcome>` (confirmed phase, wrapping)
- Prompt rules:
  - Chars append and recompute matches; `current` is the first match.
  - `Backspace` pops a char, or clears the search when the query is already empty.
  - `Esc` clears.
  - `Enter` confirms and jumps to `current`, or clears when there are no matches.
  - `Tab` and `Other` keys are ignored.

- [ ] Tests:
  - `typing_narrows_matches_in_order`
  - `capital_in_query_is_case_sensitive`
  - `enter_jumps_to_first_match_and_confirms`
  - `enter_with_no_matches_clears`
  - `backspace_on_empty_prompt_clears`
  - `next_and_prev_wrap`
  - `esc_clears`
- [ ] Watch them fail, implement, see them pass, and commit.

### Task 3: Grid state machine (core)

**Files:** create `crates/core/src/grid.rs`

**Interfaces:**
- `pub const GRID_KEYS: [char; 9] = ['q','w','e','a','s','d','z','x','c'];`
- `pub const MIN_CELL: f64 = 6.0;`
- `#[derive(Debug, PartialEq)] pub enum GridOutcome { Show { area: Rect, cells: Vec<(Rect, char)> }, Click { x: f64, y: f64, right: bool }, Cancel }`
- `pub struct GridMode` with `fn new(area: Rect) -> (GridMode, GridOutcome)` and `fn on_key(&mut self, key: Key) -> GridOutcome`.
- Rules:
  - A grid key zooms into its cell, unless that cell would be under `MIN_CELL` on either side, in which case the key is ignored.
  - `Backspace` pops a zoom level (a no-op at the top).
  - Space clicks the centre of the current area, and Shift+Space right-clicks it.
  - `Esc` cancels. Other keys are ignored.
  - After `Click` or `Cancel`, later keys return `Cancel`.

- [ ] Tests:
  - `starts_with_nine_lettered_cells`
  - `key_zooms_into_its_cell`
  - `backspace_zooms_out`
  - `space_clicks_centre_shift_right_clicks`
  - `zoom_stops_at_tiny_cells`
  - `keys_after_click_cancel`
- [ ] Watch them fail, implement, see them pass, and commit.

### Task 4: Controller routing + platform/overlay interface

**Files:** `crates/platform/src/lib.rs`, `crates/vimos/src/controller.rs`, `crates/vimos/src/ipc.rs`, `crates/vimos/tests/controller.rs`, `crates/platform/tests/fake.rs` (update the fake)

**Interfaces (added to traits):**
- `Platform`:
  - `fn send_arrow(&self, arrow: Arrow) -> Result<()>`
  - `fn focus_area(&self, area: &ScrollArea) -> Result<()>`
  - `fn search_items(&self, area: &ScrollArea) -> Result<Vec<SearchItem>>`
  - `fn reveal(&self, id: u64) -> Result<Option<Rect>>` (scroll into view and select; returns the new frame)
  - `fn click_at(&self, x: f64, y: f64, right: bool) -> Result<()>`
- `Overlay`:
  - `fn show_search(&self, area: Rect, prompt: &str, matches: &[Rect], current: Option<Rect>)`
  - `fn show_grid(&self, area: Rect, cells: &[(Rect, char)])`
- `Command::Grid`; `parse_command("grid")`.

**Controller behaviour:**
- **Scroll mode** keeps an `Option<Search>`.
  - `StartSearch` calls `search_items`, then `Search::new`, then draws.
  - While the search is not confirmed, keys go to the search.
  - While it is confirmed:
    - `n` calls `next`; `N` (or `n` with Shift) calls `prev`.
    - `Esc` clears the search and redraws the outline.
    - Any other key goes to scroll mode.
  - `Jump` calls `reveal`, then `show_search` with only the current frame and the prompt `"/query [i/n]"`.
  - `Prompt` calls `show_search(area.frame, "/" + query, match frames, current frame)`.
  - `Cleared` sets the search to `None` and calls `show_outline`.
  - `Arrow` calls `send_arrow`.
  - `Active` calls `focus_area` (first time and on `Tab`), then `show_outline`.
- **Grid command:** `GridMode::new(window.frame)`, then `show_grid` and start capture.
  - `Click` ends the mode (stops capture, hides the overlay) *before* calling `click_at`.
  - Grid shares the hint idle timer (`hint_idle_generation` returns `Some` for grid too).
- [ ] Tests (fake records the new calls):
  - `j_sends_down_arrow`
  - `scroll_start_focuses_pane`
  - `slash_shows_search_prompt_and_enter_reveals`
  - `n_after_search_goes_to_next_match`
  - `n_without_search_does_nothing`
  - `esc_clears_search_then_exits`
  - `grid_click_releases_keys_before_clicking`
  - `grid_idle_timer_applies`
  - `parse_accepts_grid`
- [ ] Watch them fail, implement, see them pass, and commit.

### Task 5: macOS implementation (manual verification)

**Files:** `crates/macos/src/{keys.rs, input.rs, capture.rs, platform.rs, overlay.rs, ax.rs}`, `crates/vimos/src/main.rs`

- **`keys.rs`:** keycode 36 maps to `Enter`, and 49 to `' '`.
  - Test: `enter_and_space_map`.
- **`input.rs`:**
  - `send_arrow`: keycodes 126 up, 125 down, 123 left, 124 right. Post key down and key up at HID with `EventField::EVENT_SOURCE_USER_DATA = 0x766d6f73`.
  - `click_at`: reuses `click`.
- **`capture.rs`:** if a key event's user data is the marker, return `Keep` before anything else.
- **`platform.rs`:**
  - `focus_area`: set `AXFocused` on the first child with role `AXOutline|AXTable|AXList|AXTextArea|AXWebArea`, else on the area itself.
  - `search_items`: `ax::search_items(area_element, area_frame)` walks the whole pane subtree (cap 5000 nodes, no visible-rows pruning). Each `AXRow` becomes one item: its descendants' `AXTitle`/`AXValue` (string)/`AXDescription` joined with spaces, without walking further inside it. Other nodes with non-empty text become items too.
  - `reveal(id)`: perform `AXScrollToVisible` on the item, then set `AXSelected` true. If that fails, click the item's refreshed frame centre. Return the refreshed frame.
- **`overlay.rs`:**
  - `show_search`: a thin outline on each match frame that lies inside the area, a 3 pt outline on the current one, and a prompt label at the area's bottom-left (same yellow style).
  - `show_grid`: an `NSBox` border per cell plus a centred letter label.
- **`main.rs`:** CLI `vimos grid`.
- [ ] Verify live in Finder:
  - scroll mode `j`/`k` moves the selected row
  - `/` plus a few letters outlines matches
  - `Enter` selects the first match
  - `n` moves to the next match
  - `alt-/` shows the grid, and `s` then `Space` clicks the centre
- [ ] Commit.

### Task 6: AeroSpace key, install, README

- Add `alt-slash` in `~/.local/share/chezmoi/dot_aerospace.toml.tmpl` next to the vimos keys. Run `chezmoi apply ~/.aerospace.toml` and `aerospace reload-config`, then commit to chezmoi locally.
- Run `./scripts/install-macos.sh`.
- Add the grid and search keys to the README's keys table.
- [ ] `alt-/` works, then commit.
