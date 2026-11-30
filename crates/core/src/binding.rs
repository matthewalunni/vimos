use crate::{Key, base_char, typed_char};

/// One or two key strokes bound to an in-mode action.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Binding {
    pub first: Key,
    pub second: Option<Key>,
}

fn parse_stroke(s: &str) -> Result<Key, String> {
    match s {
        "tab" => return Ok(Key::Tab),
        "space" => {
            return Ok(Key::Char {
                c: ' ',
                shift: false,
            });
        }
        "backspace" => return Ok(Key::Backspace),
        "enter" => return Ok(Key::Enter),
        "esc" => return Err("esc cannot be bound".into()),
        _ => {}
    }
    let mut chars = s.chars();
    match (chars.next(), chars.next()) {
        (Some(c), None) if !c.is_control() && !c.is_whitespace() => Ok(match base_char(c) {
            Some((c, shift)) => Key::Char { c, shift },
            None => Key::Char { c, shift: false },
        }),
        _ => Err(format!("unknown key \"{s}\"")),
    }
}

fn format_stroke(k: Key) -> String {
    match k {
        Key::Char { c: ' ', .. } => "space".into(),
        Key::Char { c, shift } => typed_char(c, shift).to_string(),
        Key::Tab => "tab".into(),
        Key::Backspace => "backspace".into(),
        Key::Enter => "enter".into(),
        Key::Esc => "esc".into(),
        Key::Other => "other".into(),
    }
}

/// Parse space-separated strokes, e.g. `"g g"`, `"G"`, `"$"`, `"tab"`.
pub fn parse_binding(s: &str) -> Result<Binding, String> {
    let strokes: Vec<&str> = s.split_whitespace().collect();
    match strokes.as_slice() {
        [] => Err("empty binding".into()),
        [a] => Ok(Binding {
            first: parse_stroke(a)?,
            second: None,
        }),
        [a, b] => Ok(Binding {
            first: parse_stroke(a)?,
            second: Some(parse_stroke(b)?),
        }),
        _ => Err("at most two keys".into()),
    }
}

/// Inverse of `parse_binding`.
pub fn format_binding(b: &Binding) -> String {
    match b.second {
        Some(second) => format!("{} {}", format_stroke(b.first), format_stroke(second)),
        None => format_stroke(b.first),
    }
}

/// Whether a pressed key triggers a bound key. Characters compare by what they type.
pub fn key_matches(bound: Key, pressed: Key) -> bool {
    match (bound, pressed) {
        (Key::Char { c: bc, shift: bs }, Key::Char { c: pc, shift: ps }) => {
            typed_char(bc, bs) == typed_char(pc, ps)
        }
        _ => bound == pressed,
    }
}

/// A global hotkey: a base key plus at least one of cmd, ctrl or option.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Hotkey {
    pub key: char,
    pub cmd: bool,
    pub ctrl: bool,
    pub option: bool,
    pub shift: bool,
}

/// Parse `"option+;"` or `"cmd+shift+k"`. An empty string means no hotkey.
pub fn parse_hotkey(s: &str) -> Result<Option<Hotkey>, String> {
    let s = s.trim();
    if s.is_empty() {
        return Ok(None);
    }
    let parts: Vec<&str> = s.split('+').collect();
    let (key, mods) = parts.split_last().expect("split yields one part");
    let mut chars = key.chars();
    let key = match (chars.next(), chars.next()) {
        (Some(c), None) if !c.is_control() && !c.is_whitespace() => c.to_ascii_lowercase(),
        _ => return Err(format!("unknown key \"{key}\"")),
    };
    if base_char(key).is_some() {
        return Err(format!("use the unshifted key with shift+, not \"{key}\""));
    }
    let mut h = Hotkey {
        key,
        cmd: false,
        ctrl: false,
        option: false,
        shift: false,
    };
    for m in mods {
        match *m {
            "cmd" => h.cmd = true,
            "ctrl" => h.ctrl = true,
            "option" => h.option = true,
            "shift" => h.shift = true,
            other => return Err(format!("unknown modifier \"{other}\"")),
        }
    }
    if !(h.cmd || h.ctrl || h.option) {
        return Err("a hotkey needs cmd, ctrl or option".into());
    }
    Ok(Some(h))
}

/// Inverse of `parse_hotkey`, modifiers in fixed order.
pub fn format_hotkey(h: &Hotkey) -> String {
    let mut out = String::new();
    for (on, name) in [
        (h.ctrl, "ctrl"),
        (h.option, "option"),
        (h.shift, "shift"),
        (h.cmd, "cmd"),
    ] {
        if on {
            out.push_str(name);
            out.push('+');
        }
    }
    out.push(h.key);
    out
}

/// Keys whose ⌘ (or ⌘⇧) combo is a standard app shortcut: Quit, Close, Hide, Minimize,
/// Copy, Paste, Cut, Undo, Select All, Save, New, New Tab, Print, Find, Settings and
/// Cycle Windows. ⌘Tab is the app switcher, and Tab can't be a hotkey anyway.
const APP_SHORTCUT_KEYS: &[char] = &[
    'q', 'w', 'h', 'm', 'c', 'v', 'x', 'z', 'a', 's', 'n', 't', 'p', 'f', ',', '`',
];

/// True when `h` is ⌘ or ⌘⇧ (no ⌃ or ⌥) on a key apps use for a standard shortcut: taking
/// it globally would break that shortcut in every app.
pub fn is_app_shortcut(h: &Hotkey) -> bool {
    h.cmd && !h.ctrl && !h.option && APP_SHORTCUT_KEYS.contains(&h.key)
}

/// Mac-style display, e.g. `⌥;`.
pub fn hotkey_symbols(h: &Hotkey) -> String {
    let mut out = String::new();
    for (on, sym) in [(h.ctrl, '⌃'), (h.option, '⌥'), (h.shift, '⇧'), (h.cmd, '⌘')] {
        if on {
            out.push(sym);
        }
    }
    out.push(h.key.to_ascii_uppercase());
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_plain_shifted_named_and_double() {
        assert_eq!(
            parse_binding("j").unwrap().first,
            Key::Char {
                c: 'j',
                shift: false
            }
        );
        assert_eq!(
            parse_binding("G").unwrap().first,
            Key::Char {
                c: 'g',
                shift: true
            }
        );
        assert_eq!(
            parse_binding("$").unwrap().first,
            Key::Char {
                c: '4',
                shift: true
            }
        );
        assert_eq!(parse_binding("tab").unwrap().first, Key::Tab);
        assert_eq!(
            parse_binding("space").unwrap().first,
            Key::Char {
                c: ' ',
                shift: false
            }
        );
        let gg = parse_binding("g g").unwrap();
        assert_eq!(
            gg.second,
            Some(Key::Char {
                c: 'g',
                shift: false
            })
        );
    }
    #[test]
    fn rejects_esc_modifiers_and_long_sequences() {
        for bad in ["", "esc", "ctrl+d", "a b c", "option+j"] {
            assert!(parse_binding(bad).is_err(), "{bad}");
        }
    }
    #[test]
    fn format_round_trips() {
        for s in [
            "j",
            "G",
            "$",
            "tab",
            "space",
            "backspace",
            "enter",
            "g g",
            "/",
            "0",
        ] {
            assert_eq!(format_binding(&parse_binding(s).unwrap()), s);
        }
    }
    #[test]
    fn shifted_letter_matches_capital_from_either_form() {
        let bound = parse_binding("G").unwrap().first;
        assert!(key_matches(
            bound,
            Key::Char {
                c: 'g',
                shift: true
            }
        ));
        assert!(key_matches(
            bound,
            Key::Char {
                c: 'G',
                shift: false
            }
        ));
        assert!(!key_matches(
            bound,
            Key::Char {
                c: 'g',
                shift: false
            }
        ));
    }
    #[test]
    fn hotkeys_parse_and_need_a_modifier() {
        let h = parse_hotkey("option+;").unwrap().unwrap();
        assert_eq!((h.key, h.option, h.cmd), (';', true, false));
        assert_eq!(parse_hotkey("").unwrap(), None);
        assert!(parse_hotkey(";").is_err());
        assert!(parse_hotkey("shift+k").is_err());
        assert_eq!(
            format_hotkey(&parse_hotkey("cmd+shift+k").unwrap().unwrap()),
            "shift+cmd+k"
        );
        assert_eq!(hotkey_symbols(&h), "⌥;");
    }

    #[test]
    fn command_only_standard_shortcuts_are_app_shortcuts() {
        let app = |s| is_app_shortcut(&parse_hotkey(s).unwrap().unwrap());
        for s in [
            "cmd+w",
            "cmd+q",
            "cmd+c",
            "cmd+v",
            "cmd+shift+z",
            "cmd+,",
            "cmd+`",
            "cmd+shift+t",
        ] {
            assert!(app(s), "{s}");
        }
        // ⌃ or ⌥ makes it vimos's own; other ⌘ keys are free.
        for s in [
            "cmd+option+w",
            "ctrl+cmd+q",
            "option+v",
            "ctrl+c",
            "cmd+j",
            "cmd+;",
        ] {
            assert!(!app(s), "{s}");
        }
    }
}
