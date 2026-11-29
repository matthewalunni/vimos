/// A key press as the core sees it. Backends translate OS key events into this.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Key {
    Char { c: char, shift: bool },
    Esc,
    Backspace,
    Tab,
    Enter,
    Other,
}

/// The character a US layout types for `c` (the unshifted key) with or without Shift.
pub fn typed_char(c: char, shift: bool) -> char {
    if !shift {
        return c;
    }
    match c {
        'a'..='z' => c.to_ascii_uppercase(),
        '1' => '!',
        '2' => '@',
        '3' => '#',
        '4' => '$',
        '5' => '%',
        '6' => '^',
        '7' => '&',
        '8' => '*',
        '9' => '(',
        '0' => ')',
        '-' => '_',
        '=' => '+',
        '[' => '{',
        ']' => '}',
        '\\' => '|',
        ';' => ':',
        '\'' => '"',
        ',' => '<',
        '.' => '>',
        '/' => '?',
        '`' => '~',
        other => other,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shift_applies_us_layout() {
        assert_eq!(typed_char('k', true), 'K');
        assert_eq!(typed_char('k', false), 'k');
        assert_eq!(typed_char('-', true), '_');
        assert_eq!(typed_char('9', true), '(');
        assert_eq!(typed_char('/', true), '?');
        assert_eq!(typed_char(';', true), ':');
    }
}
