//! US ANSI virtual keycodes → core `Key`. `c` is the unshifted base character.
use vimos_core::Key;

/// Keycode → unshifted base character, for every key that types one.
const CHARS: [(u16, char); 48] = [
    (0, 'a'),
    (1, 's'),
    (2, 'd'),
    (3, 'f'),
    (4, 'h'),
    (5, 'g'),
    (6, 'z'),
    (7, 'x'),
    (8, 'c'),
    (9, 'v'),
    (11, 'b'),
    (12, 'q'),
    (13, 'w'),
    (14, 'e'),
    (15, 'r'),
    (16, 'y'),
    (17, 't'),
    (18, '1'),
    (19, '2'),
    (20, '3'),
    (21, '4'),
    (22, '6'),
    (23, '5'),
    (24, '='),
    (25, '9'),
    (26, '7'),
    (27, '-'),
    (28, '8'),
    (29, '0'),
    (30, ']'),
    (31, 'o'),
    (32, 'u'),
    (33, '['),
    (34, 'i'),
    (35, 'p'),
    (37, 'l'),
    (38, 'j'),
    (39, '\''),
    (40, 'k'),
    (41, ';'),
    (42, '\\'),
    (43, ','),
    (44, '/'),
    (45, 'n'),
    (46, 'm'),
    (47, '.'),
    (50, '`'),
    (49, ' '),
];

pub fn key_from_code(keycode: u16, shift: bool, cmd_ctrl_opt: bool) -> Key {
    if keycode == 53 {
        return Key::Esc;
    }
    if cmd_ctrl_opt {
        return Key::Other;
    }
    match keycode {
        51 => return Key::Backspace,
        48 => return Key::Tab,
        36 | 76 => return Key::Enter,
        _ => {}
    }
    match CHARS.iter().find(|&&(k, _)| k == keycode) {
        Some(&(_, c)) => Key::Char { c, shift },
        None => Key::Other,
    }
}

/// The keycode that types the unshifted base character `c`: the inverse of `key_from_code`.
pub fn code_for_char(c: char) -> Option<u16> {
    CHARS.iter().find(|&&(_, ch)| ch == c).map(|&(k, _)| k)
}

#[cfg(test)]
mod tests {
    use super::*;
    use vimos_core::Key;

    #[test]
    fn code_for_char_inverts_key_from_code() {
        let mut seen = 0;
        for code in 0..128u16 {
            if let Key::Char { c, .. } = key_from_code(code, false, false) {
                assert_eq!(code_for_char(c), Some(code), "{c:?}");
                seen += 1;
            }
        }
        assert_eq!(seen, CHARS.len());
        assert_eq!(code_for_char('A'), None);
    }

    #[test]
    fn letters_map_to_base_char() {
        assert_eq!(
            key_from_code(0, false, false),
            Key::Char {
                c: 'a',
                shift: false
            }
        );
        assert_eq!(
            key_from_code(38, false, false),
            Key::Char {
                c: 'j',
                shift: false
            }
        );
        assert_eq!(
            key_from_code(41, false, false),
            Key::Char {
                c: ';',
                shift: false
            }
        );
    }

    #[test]
    fn escape_backspace_tab() {
        assert_eq!(key_from_code(53, false, false), Key::Esc);
        assert_eq!(key_from_code(51, false, false), Key::Backspace);
        assert_eq!(key_from_code(48, false, false), Key::Tab);
        assert_eq!(key_from_code(122, false, false), Key::Other); // F1
    }

    #[test]
    fn enter_and_space_map() {
        assert_eq!(key_from_code(36, false, false), Key::Enter);
        assert_eq!(
            key_from_code(49, true, false),
            Key::Char {
                c: ' ',
                shift: true
            }
        );
    }

    #[test]
    fn shift_is_reported_not_applied() {
        assert_eq!(
            key_from_code(5, true, false),
            Key::Char {
                c: 'g',
                shift: true
            }
        );
    }

    #[test]
    fn chords_are_other_even_for_tab_and_backspace() {
        assert_eq!(key_from_code(48, false, true), Key::Other);
        assert_eq!(key_from_code(51, false, true), Key::Other);
    }

    #[test]
    fn command_held_maps_to_other() {
        assert_eq!(key_from_code(0, false, true), Key::Other);
        assert_eq!(
            key_from_code(53, false, true),
            Key::Esc,
            "Esc always cancels"
        );
    }
}
