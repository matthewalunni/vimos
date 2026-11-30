# Visual-select spike

Throwaway prototype for visual mode (see the 2026-11-29 addendum in
`docs/superpowers/specs/2026-11-27-vimos-design.md`). It checks one idea: OCR finds
where text is, a held synthetic mouse drag selects it, and the app's own Cmd-C copies
the exact text.

`vsel` brings the app to the front, captures its focused window, runs Apple Vision OCR,
finds a start phrase and an end phrase, then holds the mouse down at the first character
and drags to the last one in six steps, the way motion keys would. Then it releases,
presses Cmd-C, and prints what landed on the clipboard. If OCR can't find both phrases, it
prints what OCR read and doesn't click.

## Run

```sh
swiftc -O vsel.swift -o vsel
# open sample.txt in a terminal, then:
./vsel <pid> <start phrase> <end phrase> [none|shift|option|fn] [step delay ms] [whole-drag|down-only|flags-only|per-event]
./vsel $(pgrep -nx ghostty) "Storage" "json" none
```

It needs Accessibility and Screen Recording permission for whatever runs it. It moves the
real mouse and overwrites the clipboard.

## Results (2026-11-29, macOS 26, M1)

| Terminal | Plain text | vim `mouse=a` | Bypass key |
|---|---|---|---|
| Ghostty 1.3.1 | exact | exact | Shift |
| Terminal.app | exact | exact | Fn (Shift and Option fail) |
| Herdr (Claude Code pane) | exact | not tested | none needed; Shift also works |

Capture took about 200–330 ms and OCR 80–225 ms per window. The details are in the spec addendum.

## How to hold the modifier (Task 1 of the plan, 2026-11-29)

Run against vim `mouse=a`:

| Hold strategy | Ghostty (Shift) | Terminal.app (Fn) | System modifier state during the drag |
|---|---|---|---|
| `whole-drag`: key down for the whole drag, flag on every mouse event | exact | exact | Shift on |
| `down-only`: key down across mouse-down only, flag on mouse-down only | clipboard unchanged | clipboard unchanged | off |
| `flags-only`: flag on every mouse event, no key events | exact | exact | Shift on (the flag alone sets it) |
| `per-event`: flag on every mouse event, modifier key-up right after each | exact | exact | **off** |

`per-event` is the one to use: the terminal sees the modifier on every mouse event, and
the system state is clear between them, so the user's next `l` doesn't arrive as `L`.
Not checked yet: whether a Shift drag extends an older selection in Herdr. The Herdr
window was showing another agent's pane.
