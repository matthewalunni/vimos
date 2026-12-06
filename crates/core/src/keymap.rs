//! Remappable in-mode keys and global hotkeys, with the rules for when two of them clash.
use crate::{
    Binding, GRID_KEYS, Hotkey, Key, format_binding, format_hotkey, key_matches, parse_binding,
    parse_hotkey,
};
use std::fmt;

/// An in-mode action that can be bound to a key.
pub trait KeyAction: Copy + PartialEq + 'static {
    const ALL: &'static [Self];
    /// The TOML key.
    fn name(self) -> &'static str;
    /// The text shown in the UI.
    fn label(self) -> &'static str;
    fn default_key(self) -> &'static str;
    /// Only scroll `top` takes a two-key binding.
    fn allows_two_keys(self) -> bool {
        false
    }
}

macro_rules! actions {
    ($(#[$m:meta])* $enum:ident { $($v:ident: $name:literal, $label:literal, $key:literal;)+ }) => {
        $(#[$m])*
        #[derive(Clone, Copy, Debug, PartialEq, Eq)]
        pub enum $enum { $($v),+ }

        impl $enum {
            pub const ALL: &[Self] = &[$(Self::$v),+];
            pub fn name(self) -> &'static str {
                match self { $(Self::$v => $name),+ }
            }
            pub fn label(self) -> &'static str {
                match self { $(Self::$v => $label),+ }
            }
            fn default_key(self) -> &'static str {
                match self { $(Self::$v => $key),+ }
            }
        }
    };
}

actions!(ScrollAction {
    Down: "down", "Down", "j";
    Up: "up", "Up", "k";
    Left: "left", "Left", "h";
    Right: "right", "Right", "l";
    HalfDown: "half_down", "Half page down", "d";
    HalfUp: "half_up", "Half page up", "u";
    Top: "top", "Top", "g g";
    Bottom: "bottom", "Bottom", "G";
    NextPane: "next_pane", "Next pane", "tab";
    Search: "search", "Search", "/";
    Visual: "visual", "Visual mode", "v";
    VisualLine: "visual_line", "Visual line mode", "V";
    Exit: "exit", "Exit", "i";
    SearchNext: "search_next", "Next match", "n";
    SearchPrev: "search_prev", "Previous match", "N";
});

actions!(VisualAction {
    Left: "left", "Left", "h";
    Right: "right", "Right", "l";
    WordNext: "word_next", "Next word", "w";
    WordPrev: "word_prev", "Previous word", "b";
    WordEnd: "word_end", "Word end", "e";
    LineStart: "line_start", "Line start", "0";
    LineEnd: "line_end", "Line end", "$";
    Down: "down", "Down", "j";
    Up: "up", "Up", "k";
    Charwise: "charwise", "Select characters", "v";
    Linewise: "linewise", "Select lines", "V";
    Copy: "copy", "Copy", "y";
    Search: "search", "Search", "/";
});

actions!(GridAction {
    Click: "click", "Click", "space";
    ZoomOut: "zoom_out", "Zoom out", "backspace";
});

impl KeyAction for ScrollAction {
    const ALL: &'static [Self] = ScrollAction::ALL;
    fn name(self) -> &'static str {
        self.name()
    }
    fn label(self) -> &'static str {
        self.label()
    }
    fn default_key(self) -> &'static str {
        self.default_key()
    }
    fn allows_two_keys(self) -> bool {
        self == ScrollAction::Top
    }
}

impl KeyAction for VisualAction {
    const ALL: &'static [Self] = VisualAction::ALL;
    fn name(self) -> &'static str {
        self.name()
    }
    fn label(self) -> &'static str {
        self.label()
    }
    fn default_key(self) -> &'static str {
        self.default_key()
    }
}

impl KeyAction for GridAction {
    const ALL: &'static [Self] = GridAction::ALL;
    fn name(self) -> &'static str {
        self.name()
    }
    fn label(self) -> &'static str {
        self.label()
    }
    fn default_key(self) -> &'static str {
        self.default_key()
    }
}

/// KeyAction to binding, one entry per action.
#[derive(Clone, Debug, PartialEq)]
pub struct Keymap<A> {
    bindings: Vec<(A, Binding)>,
}

impl<A: KeyAction> Default for Keymap<A> {
    fn default() -> Self {
        Keymap {
            bindings: A::ALL
                .iter()
                .map(|&a| {
                    (
                        a,
                        parse_binding(a.default_key()).expect("valid default key"),
                    )
                })
                .collect(),
        }
    }
}

impl<A: KeyAction> Keymap<A> {
    pub fn get(&self, a: A) -> Binding {
        self.bindings
            .iter()
            .find(|(x, _)| *x == a)
            .map(|(_, b)| *b)
            .expect("keymap holds every action")
    }

    pub fn set(&mut self, a: A, b: Binding) {
        if let Some(entry) = self.bindings.iter_mut().find(|(x, _)| *x == a) {
            entry.1 = b;
        }
    }

    /// The action bound to the single key `pressed`.
    pub fn action_for(&self, pressed: Key) -> Option<A> {
        self.bindings
            .iter()
            .find(|(_, b)| b.second.is_none() && key_matches(b.first, pressed))
            .map(|(a, _)| *a)
    }

    /// The action whose two-key binding starts with `pressed`.
    pub fn starts_with(&self, pressed: Key) -> Option<A> {
        self.bindings
            .iter()
            .find(|(_, b)| b.second.is_some() && key_matches(b.first, pressed))
            .map(|(a, _)| *a)
    }
}

pub type ScrollKeys = Keymap<ScrollAction>;
pub type VisualKeys = Keymap<VisualAction>;

#[derive(Clone, Debug, PartialEq)]
pub struct GridKeys {
    pub cells: [char; 9],
    pub actions: Keymap<GridAction>,
}

impl Default for GridKeys {
    fn default() -> Self {
        GridKeys {
            cells: GRID_KEYS,
            actions: Keymap::default(),
        }
    }
}

/// `None` means that hotkey is turned off.
#[derive(Clone, Debug, PartialEq)]
pub struct Hotkeys {
    pub hint: Option<Hotkey>,
    pub scroll: Option<Hotkey>,
    pub grid: Option<Hotkey>,
    pub visual: Option<Hotkey>,
    pub points: Option<Hotkey>,
}

impl Hotkeys {
    /// In registration-id order: a hotkey's id is its index here plus one.
    pub const NAMES: [&'static str; 5] = ["hint", "scroll", "grid", "visual", "points"];

    pub fn get(&self, name: &str) -> Option<Hotkey> {
        match name {
            "hint" => self.hint,
            "scroll" => self.scroll,
            "grid" => self.grid,
            "visual" => self.visual,
            "points" => self.points,
            _ => None,
        }
    }

    pub fn set(&mut self, name: &str, h: Option<Hotkey>) {
        match name {
            "hint" => self.hint = h,
            "scroll" => self.scroll = h,
            "grid" => self.grid = h,
            "visual" => self.visual = h,
            "points" => self.points = h,
            _ => {}
        }
    }
}

impl Default for Hotkeys {
    fn default() -> Self {
        let p = |s| parse_hotkey(s).expect("valid default hotkey");
        Hotkeys {
            hint: p("option+;"),
            scroll: p("option+."),
            grid: p("option+/"),
            visual: p("option+v"),
            points: p("option+'"),
        }
    }
}

/// Two things on the same key in one mode.
#[derive(Clone, Debug, PartialEq)]
pub struct Clash {
    pub mode: &'static str,
    pub a: String,
    pub b: String,
    pub key: String,
}

impl fmt::Display for Clash {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "{}: \u{201c}{}\u{201d} and \u{201c}{}\u{201d} are both on {}",
            self.mode, self.a, self.b, self.key
        )
    }
}

fn stroke(k: Key) -> String {
    format_binding(&Binding {
        first: k,
        second: None,
    })
}

/// Same first key, and at least one side is a single key (or both are the same two keys).
fn bindings_clash(a: &Binding, b: &Binding) -> bool {
    key_matches(a.first, b.first)
        && (a.second.is_none()
            || b.second.is_none()
            || matches!((a.second, b.second), (Some(x), Some(y)) if key_matches(x, y)))
}

fn keymap_clashes<A: KeyAction>(mode: &'static str, k: &Keymap<A>, out: &mut Vec<Clash>) {
    for (i, (a, ba)) in k.bindings.iter().enumerate() {
        for (b, bb) in &k.bindings[i + 1..] {
            if bindings_clash(ba, bb) {
                out.push(Clash {
                    mode,
                    a: a.label().into(),
                    b: b.label().into(),
                    key: stroke(ba.first),
                });
            }
        }
    }
}

pub fn scroll_clashes(k: &ScrollKeys) -> Vec<Clash> {
    let mut out = Vec::new();
    keymap_clashes("scroll", k, &mut out);
    out
}

/// Also checks visual `search` against the hint alphabet: the pick phase reads both.
pub fn visual_clashes(k: &VisualKeys, alphabet: &[char]) -> Vec<Clash> {
    let mut out = Vec::new();
    keymap_clashes("visual", k, &mut out);
    let search = k.get(VisualAction::Search);
    if search.second.is_none() {
        for &c in alphabet {
            let letter = Key::Char { c, shift: false };
            if key_matches(search.first, letter) {
                out.push(Clash {
                    mode: "visual",
                    a: VisualAction::Search.label().into(),
                    b: format!("Hint letter {c}"),
                    key: stroke(letter),
                });
            }
        }
    }
    out
}

pub fn grid_clashes(k: &GridKeys) -> Vec<Clash> {
    let mut out = Vec::new();
    keymap_clashes("grid", &k.actions, &mut out);
    let cell = |c: char| Key::Char { c, shift: false };
    for (i, &c) in k.cells.iter().enumerate() {
        for &d in &k.cells[i + 1..] {
            if c == d {
                out.push(Clash {
                    mode: "grid",
                    a: format!("Cell {c}"),
                    b: format!("Cell {d}"),
                    key: stroke(cell(c)),
                });
            }
        }
        for &a in GridAction::ALL {
            let b = k.actions.get(a);
            if b.second.is_none() && key_matches(b.first, cell(c)) {
                out.push(Clash {
                    mode: "grid",
                    a: format!("Cell {c}"),
                    b: a.label().into(),
                    key: stroke(cell(c)),
                });
            }
        }
    }
    out
}

pub fn hotkey_clashes(h: &Hotkeys) -> Vec<Clash> {
    let mut out = Vec::new();
    for (i, a) in Hotkeys::NAMES.iter().enumerate() {
        for b in &Hotkeys::NAMES[i + 1..] {
            if let (Some(x), Some(y)) = (h.get(a), h.get(b))
                && x == y
            {
                out.push(Clash {
                    mode: "hotkeys",
                    a: (*a).into(),
                    b: (*b).into(),
                    key: format_hotkey(&x),
                });
            }
        }
    }
    out
}
