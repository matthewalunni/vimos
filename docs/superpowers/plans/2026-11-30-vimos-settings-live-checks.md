# vimos Settings: live checks

These need a real install, real key presses or permission changes, so no implementer ran
them. Run `./scripts/install-macos.sh` first. If you sign ad hoc, re-add Vimos to
Accessibility afterwards.

## Hotkeys
1. Remove any AeroSpace/skhd binding for `alt-semicolon`, then run `vimos reload`. Option-; shows hints in Finder. Also try Option-. (scroll), Option-/ (grid) and Option-v (visual).
2. Bind `alt-semicolon` in AeroSpace too, reload AeroSpace, then run `vimos reload`. Either `vimos doctor` warns `hotkey hint option+; in use by another app`, or both tools get the key and the mode opens and immediately closes. Note which one happens: it decides whether the installer warning needs rewording.
3. The installer prints the "vimos now has its own hotkeys" warning once if `~/.aerospace.toml` or `~/.skhdrc` still has vimos bindings.

## Menu bar, Quit, reopening
4. A V icon shows in the menu bar and is tinted correctly in light and dark mode.
5. Menu → Settings… opens the window. `vimos settings` does the same.
6. Menu → Quit vimos: `vimos doctor` says not running, and it stays stopped.
7. With vimos quit, open ~/Applications/Vimos.app from Finder or Spotlight. vimos starts and Settings opens. Open it again while vimos is running: Settings comes to the front.
8. Untick "Show menu bar icon": the icon disappears and config.toml gains `[general] menu_bar_icon = false`, with the rest of the file untouched.

## First launch and permissions
9. On the first start after this update, Settings opens once on General. That happens because existing installs have no `~/Library/Application Support/vimos/onboarded` marker yet.
10. Revoke Accessibility, then run `launchctl kickstart -k gui/$(id -u)/local.vimos`. Settings opens with "vimos needs Accessibility", and Option-; logs `vimos: needs Accessibility permission`. Grant it: within about 2 s vimos restarts, the window comes back on General with a check mark, and Option-; works.
11. Grant Screen Recording with Settings open. Check whether its check mark appears or needs a vimos restart: macOS may cache the answer.

## Recorder and pages
12. Hint page: click the hotkey field and press ⌥;. It records ⌥; and no hint labels appear.
13. Set the Hint hotkey to ⌃⌥H. config.toml shows `hint = "ctrl+option+h"`, and that combo opens hints straight away.
14. Click a hotkey field and press ⌘W. It shows "That's an app shortcut — add ⌥ or ⌃" and keeps recording. When nothing is recording, ⌘W closes the window and ⌘C/⌘V/⌘A work in the alphabet field.
15. Scroll page: set Down to `k`. Red "Also used by “Up”", and the file is unchanged.
16. Set Top to `t t`, then press `tt` in a Finder list. It jumps to the top.
17. Delete in a hotkey field shows "Off" and writes `hint = ""`.
18. Click a field, then click elsewhere (page, sidebar, another app). The recording cancels and the hotkeys work again.
19. Set Hint to ⌥V, then Restore defaults on Visual. It is refused with a clash note, and the file is unchanged.
20. Restore defaults on Scroll removes `[keys.scroll]` from the file.
21. Hand-edit `[keys.scroll] down = "k"` and run `vimos reload`. The Scroll page shows an orange note that it fell back to the defaults.
22. Break config.toml (e.g. `[general`). Settings shows "config.toml has an error: …" and its controls are disabled.

## Behavior change to know about
- Shift no longer passes through on scroll keys: Shift+j used to scroll, and now `J` does nothing. This is needed so that `G` and `V` can be distinct bindings.
