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
