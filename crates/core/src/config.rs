use serde::Deserialize;
use std::collections::HashMap;
use std::path::Path;

const DEFAULT_ALPHABET: &str = "asdfghjkl";
const DEFAULT_FONT_SIZE: f64 = 13.0;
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

#[derive(Clone, Debug, PartialEq, Deserialize, Default)]
#[serde(default)]
pub struct Config {
    pub hint: HintConfig,
    pub scroll: ScrollConfig,
    /// Keyed by bundle id (macOS) or app id (Linux).
    pub apps: HashMap<String, AppConfig>,
}

impl Config {
    /// Parses config text. Never fails: anything unusable falls back to its default and
    /// adds a warning.
    pub fn parse(text: &str) -> (Config, Vec<String>) {
        let mut warnings = Vec::new();
        let mut config: Config = match toml::from_str(text) {
            Ok(c) => c,
            Err(e) => {
                warnings.push(format!("config is not valid TOML, using defaults: {e}"));
                return (Config::default(), warnings);
            }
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

/// True for finite numbers above zero (rejects NaN and infinity too).
fn positive(n: f64) -> bool {
    n.is_finite() && n > 0.0
}

/// Lowercases and drops repeated letters, keeping the first of each.
fn normalize_alphabet(raw: &str) -> String {
    let mut out = String::new();
    for c in raw.chars().flat_map(char::to_lowercase) {
        if !c.is_whitespace() && !out.contains(c) {
            out.push(c);
        }
    }
    out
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
}
