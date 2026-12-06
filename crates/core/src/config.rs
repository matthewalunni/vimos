use crate::{
    GRID_KEYS, GridAction, GridKeys, Hotkeys, KeyAction, Keymap, ScrollKeys, VisualKeys,
    grid_clashes, hotkey_clashes, parse_binding, parse_hotkey, scroll_clashes, visual_clashes,
};
use serde::Deserialize;
use std::collections::HashMap;
use std::path::Path;

const DEFAULT_ALPHABET: &str = "asdfghjkl";
const DEFAULT_FONT_SIZE: f64 = 13.0;
/// Points mode: about this far apart (screen points), by default.
pub const DEFAULT_POINTS_SPACING: f64 = 50.0;
/// Closer than this, three-letter labels at the default font size would cover each other.
pub const MIN_POINTS_SPACING: f64 = 40.0;
/// How far `j`/`k`/`h`/`l` scroll in a pane only the wheel moves (`scroll.line`).
pub const DEFAULT_LINE: f64 = 40.0;

/// How to activate a hinted element in a given app.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum Prefer {
    /// Try the accessibility press action, fall back to a click.
    #[default]
    Press,
    /// Always synthesize a click at the element's center.
    Click,
}

/// The key a terminal wants held so a drag selects text even when the program inside
/// it has taken the mouse (vim, tmux, htop).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum SelectModifier {
    None,
    Shift,
    Option,
    Fn,
}

#[derive(Clone, Debug, PartialEq, Deserialize, Default)]
#[serde(default)]
pub struct AppConfig {
    pub prefer: Prefer,
    pub select_modifier: Option<SelectModifier>,
}

#[derive(Clone, Debug, PartialEq, Deserialize)]
#[serde(default)]
pub struct HintConfig {
    pub alphabet: String,
    pub font_size: f64,
}

impl Default for HintConfig {
    fn default() -> Self {
        HintConfig {
            alphabet: DEFAULT_ALPHABET.into(),
            font_size: DEFAULT_FONT_SIZE,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct PointsConfig {
    /// Label letters for points mode; empty means the hint alphabet.
    pub alphabet: String,
    /// About how far apart the points are, in screen points.
    pub spacing: f64,
}

impl Default for PointsConfig {
    fn default() -> Self {
        PointsConfig {
            alphabet: String::new(),
            spacing: DEFAULT_POINTS_SPACING,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Deserialize)]
#[serde(default)]
pub struct ScrollConfig {
    pub line: f64,
}

impl Default for ScrollConfig {
    fn default() -> Self {
        ScrollConfig { line: DEFAULT_LINE }
    }
}

#[derive(Clone, Debug, PartialEq, Deserialize)]
#[serde(default)]
pub struct GeneralConfig {
    pub menu_bar_icon: bool,
}

impl Default for GeneralConfig {
    fn default() -> Self {
        GeneralConfig {
            menu_bar_icon: true,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Default)]
pub struct KeysConfig {
    pub scroll: ScrollKeys,
    pub visual: VisualKeys,
    pub grid: GridKeys,
}

#[derive(Clone, Debug, PartialEq, Default)]
pub struct Config {
    pub general: GeneralConfig,
    pub hint: HintConfig,
    pub points: PointsConfig,
    pub scroll: ScrollConfig,
    pub hotkeys: Hotkeys,
    pub keys: KeysConfig,
    /// Keyed by bundle id (macOS) or app id (Linux).
    pub apps: HashMap<String, AppConfig>,
}

type RawTable = HashMap<String, String>;

/// Keys and hotkeys stay loose TOML here so a bad value, or a section of the wrong type,
/// becomes a warning instead of failing the whole config.
#[derive(Deserialize, Default)]
#[serde(default)]
struct RawConfig {
    general: GeneralConfig,
    hint: HintConfig,
    /// Loose like `hotkeys`: a value of the wrong type warns instead of resetting the file.
    points: Option<toml::Value>,
    scroll: ScrollConfig,
    hotkeys: Option<toml::Value>,
    keys: Option<toml::Value>,
    apps: HashMap<String, AppConfig>,
}

/// The string entries of `value`, which should be a table named `path`. Anything else
/// adds a warning and is left out, so that part keeps its defaults.
fn string_table(value: Option<&toml::Value>, path: &str, warnings: &mut Vec<String>) -> RawTable {
    let mut out = RawTable::new();
    match value {
        None => {}
        Some(toml::Value::Table(t)) => {
            for (k, v) in t {
                match v {
                    toml::Value::String(s) => {
                        out.insert(k.clone(), s.clone());
                    }
                    _ => warnings.push(format!("{path}.{k} must be a string, using the default")),
                }
            }
        }
        Some(_) => warnings.push(format!("{path} must be a table, using the defaults")),
    }
    out
}

impl Config {
    /// Like `parse`, but keys that clash are kept as written instead of falling back to
    /// the defaults, so the clash can be reported.
    pub(crate) fn parse_unchecked(text: &str) -> (Config, Vec<String>) {
        let mut warnings = Vec::new();
        let raw: RawConfig = match toml::from_str(text) {
            Ok(c) => c,
            Err(e) => {
                warnings.push(format!("config is not valid TOML, using defaults: {e}"));
                return (Config::default(), warnings);
            }
        };
        let mut config = Config {
            general: raw.general,
            hint: raw.hint,
            scroll: raw.scroll,
            apps: raw.apps,
            ..Config::default()
        };
        let alphabet = normalize_alphabet(&config.hint.alphabet);
        if alphabet.chars().count() < 2 {
            warnings.push(format!(
                "hint.alphabet {:?} needs at least 2 different letters, using {DEFAULT_ALPHABET:?}",
                config.hint.alphabet
            ));
            config.hint.alphabet = DEFAULT_ALPHABET.into();
        } else {
            config.hint.alphabet = alphabet;
        }
        config.points = parse_points(raw.points.as_ref(), &mut warnings);
        if !config.points.alphabet.trim().is_empty() {
            let alphabet = normalize_alphabet(&config.points.alphabet);
            if alphabet.chars().count() < 2 {
                warnings.push(format!(
                    "points.alphabet {:?} needs at least 2 different letters, using the hint letters",
                    config.points.alphabet
                ));
                config.points.alphabet = String::new();
            } else {
                config.points.alphabet = alphabet;
            }
        } else {
            config.points.alphabet = String::new();
        }
        let spacing = config.points.spacing;
        if spacing.is_nan() || spacing.is_infinite() || spacing < MIN_POINTS_SPACING {
            warnings.push(format!(
                "points.spacing must be at least {MIN_POINTS_SPACING}, using {DEFAULT_POINTS_SPACING}"
            ));
            config.points.spacing = DEFAULT_POINTS_SPACING;
        }
        if !positive(config.hint.font_size) {
            warnings.push(format!(
                "hint.font_size must be positive, using {DEFAULT_FONT_SIZE}"
            ));
            config.hint.font_size = DEFAULT_FONT_SIZE;
        }
        if !positive(config.scroll.line) {
            warnings.push(format!(
                "scroll.line must be positive, using {DEFAULT_LINE}"
            ));
            config.scroll.line = DEFAULT_LINE;
        }
        let hotkeys = string_table(raw.hotkeys.as_ref(), "hotkeys", &mut warnings);
        config.hotkeys = parse_hotkeys(&hotkeys, &mut warnings);
        let keys_raw = match &raw.keys {
            Some(toml::Value::Table(t)) => Some(t),
            Some(_) => {
                warnings.push("keys must be a table, using the default keys".into());
                None
            }
            None => None,
        };
        let mut section = |name: &str| {
            let path = format!("keys.{name}");
            string_table(keys_raw.and_then(|t| t.get(name)), &path, &mut warnings)
        };
        let (scroll_raw, visual_raw, grid_raw) =
            (section("scroll"), section("visual"), section("grid"));
        let keys = &mut config.keys;
        keys.scroll = parse_keymap("scroll", &scroll_raw, &mut warnings);
        keys.visual = parse_keymap("visual", &visual_raw, &mut warnings);
        keys.grid = parse_grid(&grid_raw, &mut warnings);
        (config, warnings)
    }

    /// Parses config text. Never fails: anything unusable falls back to its default and
    /// adds a warning.
    pub fn parse(text: &str) -> (Config, Vec<String>) {
        let (mut config, mut warnings) = Config::parse_unchecked(text);
        let alphabet = config.alphabet();
        let keys = &mut config.keys;
        if fall_back_on_clash(scroll_clashes(&keys.scroll), &mut warnings) {
            keys.scroll = ScrollKeys::default();
        }
        if fall_back_on_clash(visual_clashes(&keys.visual, &alphabet), &mut warnings) {
            keys.visual = VisualKeys::default();
        }
        if fall_back_on_clash(grid_clashes(&keys.grid), &mut warnings) {
            keys.grid = GridKeys::default();
        }
        if fall_back_on_clash(hotkey_clashes(&config.hotkeys), &mut warnings) {
            config.hotkeys = Hotkeys::default();
        }
        (config, warnings)
    }

    /// Loads `path`. A missing file means defaults, silently.
    pub fn load(path: &Path) -> (Config, Vec<String>) {
        match std::fs::read_to_string(path) {
            Ok(text) => Config::parse(&text),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => (Config::default(), Vec::new()),
            Err(e) => (
                Config::default(),
                vec![format!(
                    "can't read {}: {e}, using defaults",
                    path.display()
                )],
            ),
        }
    }

    pub fn alphabet(&self) -> Vec<char> {
        self.hint.alphabet.chars().collect()
    }

    /// Points mode's label letters: its own, or the hint alphabet when it has none.
    pub fn points_alphabet(&self) -> Vec<char> {
        if self.points.alphabet.is_empty() {
            self.alphabet()
        } else {
            self.points.alphabet.chars().collect()
        }
    }

    /// The configured modifier for `app_id`, else the known default for its terminal.
    pub fn select_modifier_for(&self, app_id: &str) -> SelectModifier {
        if let Some(m) = self.apps.get(app_id).and_then(|a| a.select_modifier) {
            return m;
        }
        match app_id {
            "com.mitchellh.ghostty"
            | "dev.herdr.app"
            | "net.kovidgoyal.kitty"
            | "com.github.wez.wezterm"
            | "org.alacritty" => SelectModifier::Shift,
            "com.apple.Terminal" => SelectModifier::Fn,
            "com.googlecode.iterm2" => SelectModifier::Option,
            _ => SelectModifier::None,
        }
    }

    pub fn prefer_for(&self, app_id: &str) -> Prefer {
        self.apps.get(app_id).map_or(Prefer::Press, |a| a.prefer)
    }
}

/// Warns about each clash. True when there was one, so the caller uses the defaults.
fn fall_back_on_clash(clashes: Vec<crate::Clash>, warnings: &mut Vec<String>) -> bool {
    for c in &clashes {
        warnings.push(format!("{c}, using the default keys for {}", c.mode));
    }
    !clashes.is_empty()
}

/// `[points]`, field by field: anything of the wrong type warns and keeps its default.
fn parse_points(value: Option<&toml::Value>, warnings: &mut Vec<String>) -> PointsConfig {
    let mut points = PointsConfig::default();
    let table = match value {
        None => return points,
        Some(toml::Value::Table(t)) => t,
        Some(_) => {
            warnings.push("points must be a table, using the defaults".into());
            return points;
        }
    };
    for (key, v) in table {
        match (key.as_str(), v) {
            ("alphabet", toml::Value::String(s)) => points.alphabet = s.clone(),
            ("spacing", toml::Value::Float(f)) => points.spacing = *f,
            ("spacing", toml::Value::Integer(i)) => points.spacing = *i as f64,
            ("alphabet" | "spacing", _) => warnings.push(format!(
                "points.{key} has the wrong type, using the default"
            )),
            _ => warnings.push(format!("points.{key} is not a known setting, ignoring it")),
        }
    }
    points
}

fn parse_hotkeys(raw: &RawTable, warnings: &mut Vec<String>) -> Hotkeys {
    let mut hotkeys = Hotkeys::default();
    for (name, value) in raw {
        if !Hotkeys::NAMES.contains(&name.as_str()) {
            warnings.push(format!("hotkeys.{name} is not a known hotkey, ignoring it"));
            continue;
        }
        match parse_hotkey(value) {
            Ok(h) => hotkeys.set(name, h),
            Err(e) => warnings.push(format!("hotkeys.{name}: {e}, using the default")),
        }
    }
    hotkeys
}

fn parse_keymap<A: KeyAction>(mode: &str, raw: &RawTable, warnings: &mut Vec<String>) -> Keymap<A> {
    let mut map = Keymap::default();
    for name in raw.keys() {
        if !A::ALL.iter().any(|a| a.name() == name) {
            warnings.push(format!(
                "keys.{mode}.{name} is not a known action, ignoring it"
            ));
        }
    }
    for &a in A::ALL {
        let Some(value) = raw.get(a.name()) else {
            continue;
        };
        match parse_binding(value) {
            Ok(b) if b.second.is_some() && !a.allows_two_keys() => warnings.push(format!(
                "keys.{mode}.{}: only one key is allowed here, using the default",
                a.name()
            )),
            Ok(b) => map.set(a, b),
            Err(e) => warnings.push(format!("keys.{mode}.{}: {e}, using the default", a.name())),
        }
    }
    map
}

fn parse_grid(raw: &RawTable, warnings: &mut Vec<String>) -> GridKeys {
    let mut grid = GridKeys::default();
    let actions_raw: RawTable = raw
        .iter()
        .filter(|(k, _)| k.as_str() != "cells")
        .map(|(k, v)| (k.clone(), v.clone()))
        .collect();
    grid.actions = parse_keymap::<GridAction>("grid", &actions_raw, warnings);
    if let Some(cells) = raw.get("cells") {
        let letters: Vec<char> = cells.chars().flat_map(char::to_lowercase).collect();
        let distinct = letters
            .iter()
            .enumerate()
            .all(|(i, c)| !letters[..i].contains(c));
        match <[char; 9]>::try_from(letters) {
            Ok(l) if distinct && l.iter().all(char::is_ascii_alphabetic) => grid.cells = l,
            _ => warnings.push(format!(
                "keys.grid.cells {cells:?} needs 9 different letters, using {:?}",
                GRID_KEYS.iter().collect::<String>()
            )),
        }
    }
    grid
}

/// True for finite numbers above zero (rejects NaN and infinity too).
fn positive(n: f64) -> bool {
    n.is_finite() && n > 0.0
}

/// Lowercases and drops repeated letters, keeping the first of each.
/// The distinct label letters in `raw`, lowercased, keeping only keys typed without
/// Shift on a US layout (vimos reads keys that way; Shift on a label's last letter
/// right-clicks). Anything else could never complete a label.
fn normalize_alphabet(raw: &str) -> String {
    let mut out = String::new();
    for c in raw.chars().flat_map(char::to_lowercase) {
        if typeable_letter(c) && !out.contains(c) {
            out.push(c);
        }
    }
    out
}

/// A character a single unshifted key types on a US layout.
pub(crate) fn typeable_letter(c: char) -> bool {
    c.is_ascii_graphic() && crate::base_char(c).is_none()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::Path;

    fn default_alphabet() -> Vec<char> {
        "asdfghjkl".chars().collect()
    }

    #[test]
    fn empty_text_is_defaults() {
        let (c, w) = Config::parse("");
        assert_eq!(c.alphabet(), default_alphabet());
        assert_eq!(c.hint.font_size, 13.0);
        assert_eq!(c.scroll.line, 40.0);
        assert!(w.is_empty());
    }

    #[test]
    fn terminals_get_their_select_modifier_by_default() {
        let (c, _) = Config::parse("");
        assert_eq!(
            c.select_modifier_for("com.mitchellh.ghostty"),
            SelectModifier::Shift
        );
        assert_eq!(
            c.select_modifier_for("dev.herdr.app"),
            SelectModifier::Shift
        );
        assert_eq!(
            c.select_modifier_for("com.apple.Terminal"),
            SelectModifier::Fn
        );
        assert_eq!(
            c.select_modifier_for("com.googlecode.iterm2"),
            SelectModifier::Option
        );
        assert_eq!(
            c.select_modifier_for("com.google.Chrome"),
            SelectModifier::None
        );
    }

    #[test]
    fn config_overrides_select_modifier() {
        let (c, w) = Config::parse("[apps.\"com.mitchellh.ghostty\"]\nselect_modifier = \"none\"");
        assert!(w.is_empty(), "{w:?}");
        assert_eq!(
            c.select_modifier_for("com.mitchellh.ghostty"),
            SelectModifier::None
        );
        assert_eq!(c.prefer_for("com.mitchellh.ghostty"), Prefer::Press);
    }

    #[test]
    fn slack_override_parses() {
        let (c, w) = Config::parse("[apps.\"com.tinyspeck.slackmacgap\"]\nprefer = \"click\"");
        assert!(w.is_empty(), "{w:?}");
        assert_eq!(c.prefer_for("com.tinyspeck.slackmacgap"), Prefer::Click);
        assert_eq!(c.prefer_for("com.apple.finder"), Prefer::Press);
    }

    #[test]
    fn broken_toml_falls_back_with_warning() {
        let (c, w) = Config::parse("[hint\nalphabet=");
        assert_eq!(c.scroll.line, 40.0);
        assert_eq!(c.alphabet(), default_alphabet());
        assert_eq!(w.len(), 1);
    }

    #[test]
    fn one_char_alphabet_falls_back() {
        let (c, w) = Config::parse("[hint]\nalphabet = \"aaa\"");
        assert_eq!(c.alphabet(), default_alphabet());
        assert_eq!(w.len(), 1);
    }

    #[test]
    fn alphabet_dedupes_and_lowercases() {
        let (c, w) = Config::parse("[hint]\nalphabet = \"AsSdf\"");
        assert_eq!(c.alphabet(), vec!['a', 's', 'd', 'f']);
        assert!(w.is_empty());
    }

    #[test]
    fn non_positive_numbers_fall_back() {
        let (c, w) = Config::parse("[hint]\nfont_size = 0\n[scroll]\nline = -5");
        assert_eq!(c.hint.font_size, 13.0);
        assert_eq!(c.scroll.line, 40.0);
        assert_eq!(w.len(), 2);
    }

    #[test]
    fn partial_sections_keep_other_defaults() {
        let (c, _) = Config::parse("[scroll]\nline = 25");
        assert_eq!(c.scroll.line, 25.0);
        assert_eq!(c.alphabet(), default_alphabet());
    }

    #[test]
    fn missing_file_is_defaults_without_warning() {
        let (c, w) = Config::load(Path::new("/nonexistent/vimos.toml"));
        assert_eq!(c.scroll.line, 40.0);
        assert!(w.is_empty());
    }

    use crate::{
        GRID_KEYS, Key, ScrollAction, ScrollKeys, VisualAction, VisualKeys, format_binding,
        format_hotkey, parse_binding, scroll_clashes, visual_clashes,
    };

    #[test]
    fn defaults_are_todays_keys_and_hotkeys() {
        let (c, w) = Config::parse("");
        assert!(w.is_empty());
        assert_eq!(format_binding(&c.keys.scroll.get(ScrollAction::Top)), "g g");
        assert_eq!(
            format_binding(&c.keys.visual.get(VisualAction::LineEnd)),
            "$"
        );
        assert_eq!(c.keys.grid.cells, GRID_KEYS);
        let hk = |h: &Option<crate::Hotkey>| format_hotkey(h.as_ref().unwrap());
        assert_eq!(hk(&c.hotkeys.hint), "option+;");
        assert_eq!(hk(&c.hotkeys.scroll), "option+.");
        assert_eq!(hk(&c.hotkeys.grid), "option+/");
        assert_eq!(hk(&c.hotkeys.visual), "option+v");
        assert_eq!(hk(&c.hotkeys.points), "option+'");
        assert!(c.general.menu_bar_icon);
        assert_eq!(c.points.spacing, DEFAULT_POINTS_SPACING);
        assert_eq!(c.points_alphabet(), c.alphabet());
    }

    #[test]
    fn points_has_its_own_letters_or_falls_back_to_the_hint_ones() {
        let (c, w) = Config::parse(
            "[hint]\nalphabet = \"asdf\"\n[points]\nalphabet = \"Q W E R\"\nspacing = 80\n",
        );
        assert!(w.is_empty(), "{w:?}");
        assert_eq!(c.points_alphabet(), vec!['q', 'w', 'e', 'r']);
        assert_eq!(c.alphabet(), vec!['a', 's', 'd', 'f']);
        assert_eq!(c.points.spacing, 80.0);
        let (c, w) = Config::parse("[hint]\nalphabet = \"asdf\"\n[points]\nalphabet = \"\"\n");
        assert!(w.is_empty(), "{w:?}");
        assert_eq!(c.points_alphabet(), vec!['a', 's', 'd', 'f']);
    }

    #[test]
    fn wrong_type_in_points_warns_and_keeps_the_rest_of_the_file() {
        let text =
            "[hotkeys]\nhint = \"cmd+j\"\n[points]\nspacing = \"60\"\nalphabet = 5\nsize = 1\n";
        let (c, w) = Config::parse(text);
        assert_eq!(
            format_hotkey(c.hotkeys.hint.as_ref().unwrap()),
            "cmd+j",
            "{w:?}"
        );
        assert_eq!(c.points, PointsConfig::default());
        assert_eq!(w.len(), 3, "{w:?}");
        let (c, w) = Config::parse("points = 3\n[hint]\nfont_size = 20\n");
        assert_eq!(c.hint.font_size, 20.0);
        assert_eq!(w.len(), 1, "{w:?}");
        let (c, _) = Config::parse("[points]\nspacing = 60\n");
        assert_eq!(c.points.spacing, 60.0);
    }

    #[test]
    fn alphabets_keep_only_letters_a_key_can_type() {
        let (c, w) =
            Config::parse("[hint]\nalphabet = \"a!s:dé;\"\n[points]\nalphabet = \"Q@W\"\n");
        assert!(w.is_empty(), "{w:?}");
        assert_eq!(c.alphabet(), vec!['a', 's', 'd', ';']);
        assert_eq!(c.points_alphabet(), vec!['q', 'w']);
        // Too few typeable letters left: the usual fallback.
        let (c, w) = Config::parse("[points]\nalphabet = \"q!@#\"\n");
        assert_eq!(c.points_alphabet(), c.alphabet());
        assert_eq!(w.len(), 1, "{w:?}");
    }

    #[test]
    fn bad_points_settings_warn_and_fall_back() {
        let (c, w) = Config::parse("[points]\nalphabet = \"qq\"\nspacing = 10\n");
        assert_eq!(c.points_alphabet(), c.alphabet());
        assert_eq!(c.points.spacing, DEFAULT_POINTS_SPACING);
        assert!(w.iter().any(|w| w.starts_with("points.alphabet")), "{w:?}");
        assert!(w.iter().any(|w| w.starts_with("points.spacing")), "{w:?}");
    }
    #[test]
    fn remapped_key_is_used() {
        let (c, w) = Config::parse("[keys.scroll]\ndown = \"n\"\nsearch_next = \"m\"\n");
        assert!(w.is_empty(), "{w:?}");
        assert_eq!(
            c.keys.scroll.action_for(Key::Char {
                c: 'n',
                shift: false
            }),
            Some(ScrollAction::Down)
        );
    }
    #[test]
    fn garbage_key_falls_back_with_warning() {
        let (c, w) = Config::parse("[keys.visual]\ncopy = \"ctrl+c\"\nfrobnicate = \"x\"\n");
        assert_eq!(format_binding(&c.keys.visual.get(VisualAction::Copy)), "y");
        assert_eq!(w.len(), 2);
    }
    #[test]
    fn two_key_binding_only_allowed_on_top() {
        let (c, w) = Config::parse("[keys.scroll]\ndown = \"x y\"\ntop = \"t t\"\n");
        assert_eq!(format_binding(&c.keys.scroll.get(ScrollAction::Down)), "j");
        assert_eq!(format_binding(&c.keys.scroll.get(ScrollAction::Top)), "t t");
        assert_eq!(w.len(), 1);
    }
    #[test]
    fn clashing_mode_falls_back_to_defaults() {
        let (c, w) = Config::parse("[keys.scroll]\ndown = \"k\"\n");
        assert_eq!(format_binding(&c.keys.scroll.get(ScrollAction::Down)), "j");
        assert!(
            w.iter().any(|w| w.contains("Down") && w.contains("Up")),
            "{w:?}"
        );
    }
    #[test]
    fn single_key_on_first_key_of_top_clashes() {
        let mut k = ScrollKeys::default();
        k.set(ScrollAction::Down, parse_binding("g").unwrap());
        assert_eq!(scroll_clashes(&k).len(), 1);
    }
    #[test]
    fn visual_search_key_clashes_with_alphabet() {
        let mut k = VisualKeys::default();
        k.set(VisualAction::Search, parse_binding("a").unwrap());
        assert_eq!(visual_clashes(&k, &['a', 's']).len(), 1);
    }
    #[test]
    fn empty_hotkey_disables_and_duplicate_hotkeys_clash() {
        let (c, _) = Config::parse("[hotkeys]\nhint = \"\"\n");
        assert!(c.hotkeys.hint.is_none());
        let (_, w) = Config::parse("[hotkeys]\ngrid = \"option+.\"\n");
        assert!(w.iter().any(|w| w.contains("hotkeys")), "{w:?}");
    }
    #[test]
    fn grid_cells_need_nine_distinct_plain_letters() {
        let (c, w) = Config::parse("[keys.grid]\ncells = \"qwe\"\n");
        assert_eq!(c.keys.grid.cells, GRID_KEYS);
        assert_eq!(w.len(), 1);
    }
    #[test]
    fn non_string_key_value_warns_and_keeps_other_settings() {
        let (c, w) =
            Config::parse("[keys.scroll]\ndown = 5\ntop = [\"g\", \"g\"]\n[scroll]\nline = 25");
        assert_eq!(c.scroll.line, 25.0);
        assert_eq!(format_binding(&c.keys.scroll.get(ScrollAction::Down)), "j");
        assert_eq!(w.len(), 2, "{w:?}");
        let (c, w) = Config::parse("[keys.scroll]\ndown = 5\n[scroll]\nline = 25");
        assert_eq!(c.scroll.line, 25.0);
        assert_eq!(w.len(), 1, "{w:?}");
    }
    #[test]
    fn non_table_sections_warn_and_keep_other_settings() {
        let (c, w) = Config::parse("[scroll]\nline = 25\n[keys]\nscroll = 1");
        assert_eq!(c.scroll.line, 25.0);
        assert_eq!(c.keys, KeysConfig::default());
        assert_eq!(w.len(), 1, "{w:?}");
        let (c, w) = Config::parse("keys = 3\nhotkeys = 1\n");
        assert_eq!(c.keys, KeysConfig::default());
        assert_eq!(c.hotkeys, crate::Hotkeys::default());
        assert_eq!(w.len(), 2, "{w:?}");
    }
    #[test]
    fn non_string_hotkey_warns_and_uses_default() {
        let (c, w) = Config::parse("[hotkeys]\nhint = 1\n[scroll]\nline = 25");
        assert_eq!(c.scroll.line, 25.0);
        assert_eq!(c.hotkeys, crate::Hotkeys::default());
        assert_eq!(w.len(), 1, "{w:?}");
    }
}
