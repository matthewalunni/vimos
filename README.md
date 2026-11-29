# vimos

Keyboard hints for every app: click, scroll and focus anything on screen without the
mouse. Personal tool; macOS first, Hyprland and Windows later.

Design: [docs/superpowers/specs/2026-11-27-vimos-design.md](docs/superpowers/specs/2026-11-27-vimos-design.md)

## Install (macOS)

```sh
./scripts/install-macos.sh
```

This builds a release binary, wraps it in `~/Applications/Vimos.app`, signs it with your
`Apple Development` certificate (override with `VIMOS_SIGN_IDENTITY`), links the CLI to
`~/.local/bin/vimos` (replacing any `cargo install` copy), and starts it at login with a
LaunchAgent (`local.vimos`). Re-run it after every change.

The first time, allow **Vimos** in System Settings → Privacy & Security → Accessibility.
The daemon waits for that and restarts itself once it's granted. Because builds are
signed with the same certificate, rebuilds keep the permission.

`vimos doctor` checks the daemon and config. Logs: `~/Library/Logs/vimos.log`.
Stop it with `launchctl bootout gui/$(id -u)/local.vimos`.

## Keys

| Key (AeroSpace) | Does |
|---|---|
| `alt-;` | Label everything clickable in the focused window. Type a label to click it. `Shift` on the last letter right-clicks. `Esc` cancels. Press `alt-;` again to close. |
| `alt-.` | Scroll mode: `j`/`k` line, `d`/`u` half page, `gg`/`G` top/bottom, `h`/`l` sideways, `Tab` next pane, `Esc` or `i` to leave. |

Hint mode closes itself after 10 s without a key. Any mouse click or app switch ends either mode.

## Config

`~/.config/vimos/config.toml` (optional; `vimos reload` after editing):

```toml
[hint]
alphabet = "asdfghjkl"
font_size = 13

[scroll]
line = 40

[apps."com.tinyspeck.slackmacgap"]
prefer = "click"   # synthesize clicks instead of accessibility presses
```

## Debug

- `vimos dump 3`: waits 3 s (switch to an app), then prints what vimos can label there.
- `vimos dump --pid PID`: the same for any running app, without switching to it.
- `VIMOS_PROFILE=1 vimos dump …`: adds scan time, node count and roles seen.
- `VIMOS_TREE=1 vimos dump …`: the whole accessibility tree (role, subrole, frame, actions).
