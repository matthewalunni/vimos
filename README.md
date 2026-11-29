# vimos

Keyboard hints for every app: click, scroll and focus anything on screen without the
mouse. Personal tool; macOS first, Hyprland and Windows later.

Design: [docs/superpowers/specs/2026-11-27-vimos-design.md](docs/superpowers/specs/2026-11-27-vimos-design.md)

## Run it (macOS)

```sh
cargo install --path crates/vimos --root ~/.local   # → ~/.local/bin/vimos
vimos daemon                                        # leave running in a terminal pane
vimos doctor                                        # permission, daemon, config
```

The daemon needs Accessibility permission. Run from a terminal, it uses that terminal's
permission (System Settings → Privacy & Security → Accessibility).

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

`vimos dump 3` waits 3 s (switch to an app), then prints what vimos can see there.
Daemon logs: `~/Library/Logs/vimos.log` when started with nohup, else the terminal.
