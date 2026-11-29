# vimos macOS backend + daemon Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** A working `vimos` on Matt's Mac. Pressing `alt-;` in any app shows hint labels, and typing one clicks it. Pressing `alt-.` enters scroll mode.

**Architecture:**
- **`crates/vimos`** is the binary. It holds a `Controller`, generic over `Platform` and unit-tested against a fake, plus the CLI and the Unix-socket IPC.
- **`crates/macos`** implements `Platform`:
  - Accessibility (AX) enumeration and actions, with Electron priming done ahead of time.
  - A non-activating `NSPanel` overlay.
  - A `CGEventTap` that is enabled only while a mode is active.
  - Synthesized clicks and scrolls.
- **Daemon:** `vimos daemon` runs an `NSApplication` (accessory policy, no Dock icon) on the main thread. A listener thread hands commands to the main queue (`dispatch2`).
- **CLI:** `vimos hint` and `vimos scroll` write one line to the socket and exit.

**Tech Stack:** Rust 2024, `objc2` 0.6, `objc2-foundation`/`objc2-app-kit` 0.3, `core-graphics` 0.25 (`highsierra` feature), `core-foundation` 0.10, `accessibility-sys` 0.2, `dispatch2` 0.3.

**Spec:** `docs/superpowers/specs/2026-11-27-vimos-design.md` (including "Spike findings").

## Global Constraints

- Never set `AXEnhancedUserInterface`. Only `AXManualAccessibility`, and only on Electron apps (bundles containing `Contents/Frameworks/Electron Framework.framework`).
- Overlay never activates vimos or becomes key. Key capture swallows every key while a mode is active, and none while idle.
- Hint idle timeout 10 s (`HINT_IDLE_TIMEOUT`). Scroll mode: no idle timeout. Exits on `Esc`/`i`, any mouse-down, a tap-disabled event, or the frontmost app changing.
- AX messaging timeout 0.1 s for scans, 1.0 s for the priming call.
- Re-scan retry: if a scan of an app vimos primed in the last 10 s finds fewer than 5 actionable elements, call `activate` on that app once **only if it is already frontmost**, wait 300 ms, and scan again.
- Keys: US ANSI keycodes. `Key::Char.c` is the unshifted base character, and `shift` reports the Shift flag.
- Socket: `$HOME/Library/Caches/vimos/vimos.sock`. Config: `$HOME/.config/vimos/config.toml`.
- AeroSpace: `alt-semicolon = vimos hint`, `alt-period = vimos scroll`, edited in chezmoi source `dot_aerospace.toml.tmpl`. Commit to chezmoi locally and never push.

## Review Focus

1. **A hint or scroll command while a mode is already active:** it should end the current mode (toggle) rather than stack a second overlay or tap. Test: `second_command_toggles_mode_off` (Task 1).
2. **A mouse click or focus change mid-mode:** the overlay hides and capture stops, so keys flow normally again. Test: `interruption_ends_mode_and_releases_keys` (Task 1).
3. **A hint idle timeout firing after Matt already typed (stale timer):** must not cancel the mode. Test: `stale_idle_check_is_ignored` (Task 1).
4. **Overlay coordinates on a window that isn't on the primary screen, or a primary screen with a menu bar:** labels must land on their elements. Test: `ax_rect_to_cocoa_flips_against_primary_height` (Task 3).
5. **Modifier-held keys (Cmd/Ctrl/Option) while capturing:** swallowed but ignored, never typed as labels. Test: `command_held_maps_to_other` (Task 3).

---

### Task 1: Controller (TDD against a fake platform)

**Files:** Create `crates/vimos/Cargo.toml` (bin `vimos`, deps `vimos-core`, `vimos-platform`), `crates/vimos/src/controller.rs`, `crates/vimos/src/lib.rs`, `crates/vimos/tests/controller.rs`. Add `crates/vimos` to workspace members.

**Interfaces:**
- Produces:
  - `pub enum Command { Hint, Scroll, Reload }`
  - `pub struct Controller<P: Platform>` with:
    - `fn new(platform: P, config: Config, sink: Arc<dyn Fn(CaptureEvent) + Send + Sync>) -> Self`
    - `fn command(&mut self, c: Command)`
    - `fn on_event(&mut self, e: CaptureEvent)`
    - `fn on_idle(&mut self, generation: u64)`
    - `fn hint_idle_generation(&self) -> Option<u64>`, which is `Some(gen)` while hint mode is active
    - `fn set_config(&mut self, c: Config)`
    - `fn platform(&self) -> &P`
- Behavior:
  - **Hint command:** filter elements with `visible(.., window.frame)` and then `merge_overlapping(.., DEFAULT_MERGE_IOU)`, then build a `HintMode`.
    - If it cancels at once, do nothing.
    - Otherwise call `overlay.show_labels` with the visible labels' frames, then `key_capture.start(sink)`.
  - **Key events:**
    - `Continue` redraws.
    - `Act` stops capture and hides the overlay *before* calling `perform(window, el, action, config.prefer_for(app_id))`.
    - `Cancel` stops capture and hides the overlay.
  - **Scroll command:**
    - `Picking` shows labels at the area frames.
    - `Active` calls `show_outline`.
    - `Scroll`/`ScrollTo` call the platform and keep the outline.
    - `Exit` stops capture and hides the overlay.
  - **Events that end a mode** (`ends_mode()`) stop capture, hide the overlay and clear the mode.
  - **A command while a mode is active** ends that mode and starts nothing.
  - **Generation counter:** incremented on every key. `on_idle(g)` cancels hint mode only when `g` is current.
  - **Platform errors** end the mode, hide the overlay, and are logged to stderr.

- [ ] Write tests in `tests/controller.rs` with a recording fake (it records overlay labels, outlines and hides, capture starts and stops, performs and scrolls):
  - `hint_shows_labels_and_starts_capture`
  - `typing_label_performs_after_releasing_keys` (the recorded order must be `stop`, `hide`, then `perform` with `Prefer::Click` for `com.tinyspeck.slackmacgap` when config says click)
  - `no_elements_does_nothing`
  - `second_command_toggles_mode_off`
  - `interruption_ends_mode_and_releases_keys`
  - `stale_idle_check_is_ignored`
  - `current_idle_check_cancels_hint`
  - `scroll_j_scrolls_active_area_by_line`
  - `scroll_esc_exits`
- [ ] Run `cargo test -p vimos` and see them fail. Expected: compile errors.
- [ ] Implement `controller.rs`.
- [ ] Run `cargo test --workspace` and see it pass. Commit with the message `vimos: controller drives modes through the platform`.

### Task 2: IPC and CLI

**Files:** Create `crates/vimos/src/ipc.rs` and `crates/vimos/src/main.rs`.

**Interfaces:**
- Produces:
  - `pub fn socket_path() -> PathBuf`
  - `pub fn parse_command(line: &str) -> Option<Command>`, which trims and accepts `hint`, `scroll` and `reload`
  - `pub fn send(c: &str) -> io::Result<()>`
  - `pub fn listen(on_command: impl Fn(Command) + Send + 'static) -> io::Result<()>`, which spawns a thread, removes a stale socket file first, and reads one line per connection
- CLI:
  - `vimos daemon` runs the macOS daemon (Task 5).
  - `vimos hint|scroll|reload` send the command. If the daemon isn't running, print `vimos daemon isn't running` and exit 1.
  - `vimos dump` prints the focused window's actionable elements and their timing (debug, Task 4).
  - `vimos doctor` prints whether Accessibility is trusted, whether the daemon socket exists, and the config path plus its warnings.
- [ ] Write tests: `parse_accepts_known_commands_with_whitespace`, `parse_rejects_unknown`, `send_and_listen_round_trip` (uses a temporary socket path via `listen_at`/`send_to` variants that take a path).
- [ ] Watch them fail, then implement.
- [ ] Run the tests and see them pass. Commit.

### Task 3: macOS pure helpers (TDD)

**Files:** Create `crates/macos/Cargo.toml` (`vimos-macos`) and `crates/macos/src/{lib.rs,keys.rs,roles.rs,coords.rs}`.

**Interfaces:**
- `keys::key_from_code(keycode: u16, shift: bool, cmd_ctrl_opt: bool) -> Key`:
  - ANSI letters, digits and `;,./'[]-=` map to their base char.
  - 53 maps to `Esc`, 51 to `Backspace`, 48 to `Tab`. Anything unmapped is `Other`.
  - `cmd_ctrl_opt` gives `Other`.
- `roles::role_from_ax(role: &str, pressable: bool) -> Option<Role>`:
  - `AXButton`, `AXPopUpButton`, `AXMenuButton` and `AXDisclosureTriangle` map to `Button`. The other roles map to their own variant.
  - `AXLink` maps to `Link`, `AXCheckBox` to `CheckBox`, `AXRadioButton` to `RadioButton`, `AXTab` to `Tab`, `AXMenuItem`/`AXMenuBarItem` to `MenuItem`, `AXRow` to `Row`, `AXCell` to `Cell`, `AXTextField`/`AXSearchField`/`AXComboBox` to `TextField`, and `AXTextArea` to `TextArea`.
  - Any other role with `pressable` is `Other`. Anything else is `None`.
- `coords::ax_to_cocoa(r: Rect, primary_height: f64) -> Rect` returns `y' = primary_height - (r.y + r.h)`.
- `coords::label_origin_in(window: Rect, el: Rect, label_h: f64) -> (f64, f64)` gives the label's bottom-left inside a panel covering `window`, at the element's top-left corner (AX coordinates in, panel-local Cocoa coordinates out).
- `coords::wheel_delta(d: f64) -> i32` returns `-(d.round())`. Positive core dy means down, and a negative wheel value scrolls down.
- [ ] Tests:
  - keys: `letters_map_to_base_char`, `escape_backspace_tab`, `shift_is_reported_not_applied`, `command_held_maps_to_other`
  - roles: `known_roles_map`, `pressable_group_is_other`, `plain_group_is_none`
  - coords: `ax_rect_to_cocoa_flips_against_primary_height`, `label_sits_at_element_top_left`, `wheel_delta_inverts`
- [ ] Watch them fail, implement, see them pass. Commit.

### Task 4: AX enumeration, actions, priming (manual verification)

**Files:** Create `crates/macos/src/{ax.rs,input.rs,prime.rs,platform.rs}`.

- `ax.rs` holds the CF/AX helpers, adapted from the spike:
  - `attrs` batch fetch, `focused_window()` (frontmost app via `NSWorkspace.frontmostApplication`, its pid, `AXFocusedWindow`), and `walk(window) -> Vec<(CFType, Element)>` using `role_from_ax`.
  - Skip subtrees that have `AXHidden` true, and the element itself when `AXEnabled` is false.
  - Node cap 5,000, depth cap 60.
- `input.rs`:
  - `click(point, right: bool)`: move the cursor, then post mouse down and up at the HID tap.
  - `scroll_at(point, dx, dy)`: warp the cursor, then post a pixel scroll event.
  - `scroll_to(point, edge)`: a ±100,000 px scroll.
- `prime.rs`:
  - `is_electron(bundle_path)`.
  - `prime(pid)` with a 1.0 s timeout. It records the time it primed.
  - `prime_running()` at daemon start.
  - Re-scan retry per the Global Constraints.
- `platform.rs`: `MacPlatform` implements `Platform`. Element ids index into the last scan's `Vec<CFType>`. For `perform`:
  - `Activate` with `Press` tries `AXPress` and falls back to a click at the center.
  - `Click` always clicks.
  - `RightClick` right-clicks.
  - `Focus` sets `AXFocused` true and falls back to a click.
- `vimos dump` (from Task 2) uses it.
- [ ] Run `cargo build`, then `vimos dump` with Finder in front, then with Discord in front. Expected: labels and roles printed, timing under 150 ms. Commit.

### Task 5: Overlay, key capture, daemon wiring (manual verification)

**Files:** Create `crates/macos/src/{overlay.rs,capture.rs,daemon.rs}`.

- `overlay.rs`:
  - One borderless, non-activating `NSPanel` covering the target window (converted with `ax_to_cocoa`). Clear background, `ignoresMouseEvents`, level `NSStatusWindowLevel + 1`, joins all Spaces, `orderFrontRegardless`, never key.
  - Labels are `NSTextField`s: monospaced bold, 13 pt from config, black on `#f7d154`, rounded corners, 1 pt dark border.
  - The outline is a view with a 3 pt `#f7d154` border around the area.
- `capture.rs`:
  - A `CGEventTap` (session, head-insert, default/active) for key down/up, flags changed, and left/right/other mouse down. Created once and disabled until `start`.
  - Key down: maps through `key_from_code` and is forwarded as `CaptureEvent::Key`, and dropped. Key up: dropped. Mouse down: forwards `MouseDown` and keeps the event.
  - `TapDisabledByTimeout`/`ByUserInput`: forward `TapDisabled`.
  - `stop` disables the tap.
- `daemon.rs`:
  - Start `NSApplication` with the accessory policy and `prime_running()`.
  - Observe `NSWorkspace` app-launch notifications (prime 1 s after) and app-activation notifications (`FocusChanged` to the controller).
  - The `ipc::listen` callback dispatches to the main queue. The controller lives in a main-thread `thread_local`.
  - After each command or event, if `hint_idle_generation()` is `Some(g)`, schedule `on_idle(g)` after 10 s on the main queue.
- [ ] Run `vimos daemon &`, then `vimos hint` with Finder in front. Expected: labels appear, and typing one opens that item. `Esc` hides the labels, and typing then reaches Finder again.
- [ ] Test Discord the same way, and `vimos scroll` in a Discord channel (`j`/`k`/`gg`/`G`/`Esc`).
- [ ] Commit.

### Task 6: AeroSpace bindings and README

- Install the binary with `cargo install --path crates/vimos --root ~/.local`, which gives `~/.local/bin/vimos`.
- Add these to `[mode.main.binding]` in `~/.local/share/chezmoi/dot_aerospace.toml.tmpl`:
  - `alt-semicolon = 'exec-and-forget ~/.local/bin/vimos hint'`
  - `alt-period = 'exec-and-forget ~/.local/bin/vimos scroll'`
- Run `chezmoi apply ~/.aerospace.toml` and `aerospace reload-config`. Commit to chezmoi locally without pushing.
- Update the vimos README with run instructions: install, start the daemon from a terminal that has Accessibility permission, the keys, and `vimos doctor`.
- [ ] Expected: `alt-;` in Finder shows labels.

## Deferred to the next plan

- The signed `Vimos.app` bundle and a LaunchAgent at login. For now the daemon runs from a terminal and uses that terminal's Accessibility permission.
- Highlighting the typed prefix in labels. For now non-matching labels just disappear.
- Grid mode.
