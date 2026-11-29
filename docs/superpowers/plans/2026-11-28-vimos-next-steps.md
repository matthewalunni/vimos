# vimos next steps Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Faster scans, labels that highlight the letters you've typed, and vimos as a signed app that starts at login.

**Architecture:**
- **Scan pruning** lives in two pure functions in `crates/macos/src/roles.rs`, which `ax::scan` uses: which roles need an action lookup, and which roles' children are worth walking. Rows and cells with no frame are skipped along with their children.
- **The highlight** is an attributed string on each label. The typed prefix is dimmed, and its range comes from a pure function.
- **The app** is a bundle script, `scripts/install-macos.sh`. It builds a release binary, assembles `~/Applications/Vimos.app` (`LSUIElement`), signs it with the Apple Development identity, symlinks the CLI to `~/.local/bin/vimos`, and installs a LaunchAgent.
- **Missing permission:** if the daemon starts without Accessibility permission, it asks for it and waits instead of exiting.

**Tech Stack:** as before, plus `codesign`, `launchctl` and `plutil`.

**Spec:** `docs/superpowers/specs/2026-11-27-vimos-design.md` (the "Running on macOS" section and the speed target).

## Global Constraints

- Bundle id `local.vimos`. The app goes to `~/Applications/Vimos.app`, the LaunchAgent label is `local.vimos`, and logs go to `~/Library/Logs/vimos.log`.
- Signing identity: `Apple Development` (override with `VIMOS_SIGN_IDENTITY`). Never ad-hoc, because ad-hoc builds lose the permission on every rebuild.
- The scan target is 150 ms. Measure with `VIMOS_PROFILE=1 vimos dump` in Messages and in a large Finder folder.
- Pruning must not lose targets that work today:
  - Finder: rows, sidebar items, toolbar buttons.
  - Messages: conversation rows (`AXGroup`) and pinned tiles.
  - Discord: buttons and links.

## Review Focus

1. **A web link that wraps a button or an image:** links are leaves now, so the link itself is the target. Test: `links_are_leaves` (Task 1).
2. **Messages conversation rows** are `AXGroup`s and still need the action lookup. Test: `groups_still_get_press_lookup` (Task 1).
3. **Typing narrows to one label prefix**, so the highlight range must not go past the label. Test: `highlight_range_never_exceeds_label` (Task 2).
4. **The daemon starts without permission:** it waits and prompts rather than exiting, so launchd doesn't restart it in a loop. This is checked manually (Task 3).
5. **Reinstalling over a running agent:** the script unloads the old agent first, so two daemons never fight over the socket. This is checked manually (Task 3).

---

### Task 1: Scan pruning

**Files:** `crates/macos/src/roles.rs`, `crates/macos/src/ax.rs`

**Interfaces:**
- `pub fn needs_press_lookup(ax_role: &str) -> bool` is false for `AXStaticText AXImage AXWindow AXToolbar AXScrollBar AXValueIndicator AXSplitter AXSplitGroup AXColumn AXList AXOutline AXTable AXScrollArea AXRadioGroup AXUnknown AXLayoutArea AXHeading` and for every role that `role_from_ax(role, false)` already knows.
- `pub fn walk_children(ax_role: &str) -> bool` is false for leaves: buttons (all four button roles), `AXCheckBox AXRadioButton AXTextField AXSearchField AXTextArea AXComboBox AXStaticText AXImage AXScrollBar AXLink AXMenuItem`.
- In `scan`: a node whose role is `AXRow` or `AXCell` and that has no frame is skipped together with its children.

- [ ] Write the tests `static_text_and_images_skip_press_lookup`, `groups_still_get_press_lookup`, `links_are_leaves`, `rows_and_groups_are_walked`, and watch them fail.
- [ ] Implement, then run `cargo test --workspace`.
- [ ] Profile Messages and Finder Downloads. Expected: well under the previous 305 ms and 239 ms, with the same targets still present.
- [ ] Commit.

### Task 2: Highlight the typed prefix

**Files:** `crates/macos/src/coords.rs` (pure helper), `crates/macos/src/overlay.rs`

**Interfaces:**
- `pub fn typed_range(label: &str, typed: &str) -> Option<(usize, usize)>` returns `(start, len)` in UTF-16 units within the displayed text `" {LABEL} "`. The start is 1 (after the leading space), and the length is `min(typed, label)` chars. It returns `None` when `typed` is empty or isn't a prefix of the label.
- `show_labels` builds an `NSMutableAttributedString` for each label and colours that range a dimmed dark grey (`#8a6d1a`).

- [ ] Write the tests `no_range_without_typing`, `range_covers_typed_prefix`, `highlight_range_never_exceeds_label`, and watch them fail.
- [ ] Implement, then run the tests.
- [ ] Check live: in Finder, type the first letter. The remaining labels show that letter dimmed.
- [ ] Commit.

### Task 3: Signed app and start at login

**Files:**
- `scripts/install-macos.sh`
- `packaging/Info.plist`
- `packaging/local.vimos.plist.in`
- `crates/vimos/src/daemon.rs` (wait for permission)
- `crates/macos/src/ax.rs` (`prompt_for_trust()` using `AXIsProcessTrustedWithOptions` with `kAXTrustedCheckOptionPrompt`)
- `README.md`

What the script does:
1. `cargo build --release -p vimos`.
2. Build the bundle at `target/Vimos.app`: `Contents/Info.plist` and `Contents/MacOS/vimos`.
3. Sign it: `codesign --force --options runtime --sign "$VIMOS_SIGN_IDENTITY"`.
4. Copy it to `~/Applications/Vimos.app`.
5. Symlink `~/.local/bin/vimos` to `~/Applications/Vimos.app/Contents/MacOS/vimos`.
6. Write the LaunchAgent to `~/Library/LaunchAgents/local.vimos.plist`. It runs `<app>/Contents/MacOS/vimos daemon` with `RunAtLoad` and `KeepAlive`, and sends stdout and stderr to the log.
7. Reload the agent: `launchctl bootout gui/$UID/local.vimos` (ignoring errors), then `launchctl bootstrap gui/$UID <plist>`.
8. Print the next step: allow Vimos under Accessibility, if `vimos doctor` says the permission is missing.

Daemon behaviour without permission: it calls `prompt_for_trust()` once, then polls `is_trusted()` every 2 s, logging once, until permission is granted. Then it continues.

- [ ] Run the script. Expected: `codesign -dv ~/Applications/Vimos.app` shows `Authority=Apple Development`, `launchctl print gui/$UID/local.vimos` shows the agent running, and the log shows it waiting for permission or running.
- [ ] Once Matt has allowed Vimos, `vimos doctor` reports the permission granted and the daemon running, and `alt-;` works with no terminal pane open.
- [ ] Commit.
