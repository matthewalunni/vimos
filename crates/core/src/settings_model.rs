//! What the Settings window shows, kept apart from AppKit so it can be tested.
use crate::{
    Binding, Clash, Config, ConfigDoc, GridAction, Hotkeys, KeyAction, Keymap, MIN_POINTS_SPACING,
    ScrollAction, VisualAction, format_binding, grid_clashes, hotkey_clashes, hotkey_symbols,
    parse_binding, parse_hotkey, scroll_clashes, visual_clashes,
};

/// A page of the Settings window, in sidebar order.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum PageId {
    #[default]
    General,
    Hint,
    Points,
    Scroll,
    Visual,
    Grid,
}

impl PageId {
    /// Every page, in sidebar order.
    pub const ALL: [PageId; 6] = [
        PageId::General,
        PageId::Hint,
        PageId::Points,
        PageId::Scroll,
        PageId::Visual,
        PageId::Grid,
    ];

    /// The page's name in the sidebar and at the top of the page.
    pub fn title(self) -> &'static str {
        match self {
            PageId::General => "General",
            PageId::Hint => "Hint",
            PageId::Points => "Points",
            PageId::Scroll => "Scroll",
            PageId::Visual => "Visual",
            PageId::Grid => "Grid",
        }
    }

    /// The page's sidebar row.
    pub fn index(self) -> usize {
        self as usize
    }

    /// The page at sidebar row `row`, if there is one.
    pub fn from_index(row: usize) -> Option<PageId> {
        PageId::ALL.get(row).copied()
    }
}

/// One change to `config.toml`, applied to the file as it is when the change is saved.
#[derive(Clone, Debug, PartialEq)]
pub enum Edit {
    Set {
        table: Vec<String>,
        key: String,
        value: String,
    },
    SetBool {
        table: Vec<String>,
        key: String,
        value: bool,
    },
    SetFloat {
        table: Vec<String>,
        key: String,
        value: f64,
    },
    /// Removes `keys` from `table`, and the table too if that empties it.
    Remove {
        table: Vec<String>,
        keys: Vec<String>,
    },
    /// Several edits, made in order and saved as one write.
    Batch(Vec<Edit>),
}

fn owned(table: &[&str]) -> Vec<String> {
    table.iter().map(|s| (*s).to_string()).collect()
}

impl Edit {
    pub fn set(table: &[&str], key: &str, value: &str) -> Edit {
        Edit::Set {
            table: owned(table),
            key: key.into(),
            value: value.into(),
        }
    }

    pub fn set_bool(table: &[&str], key: &str, value: bool) -> Edit {
        Edit::SetBool {
            table: owned(table),
            key: key.into(),
            value,
        }
    }

    pub fn set_float(table: &[&str], key: &str, value: f64) -> Edit {
        Edit::SetFloat {
            table: owned(table),
            key: key.into(),
            value,
        }
    }

    pub fn remove(table: &[&str], keys: &[&str]) -> Edit {
        Edit::Remove {
            table: owned(table),
            keys: owned(keys),
        }
    }

    /// `text` with this edit made, everything else kept. Refuses a file that doesn't parse.
    pub fn apply_to(&self, text: &str) -> Result<String, String> {
        let mut doc =
            ConfigDoc::parse(text).map_err(|e| format!("config.toml has an error: {e}"))?;
        self.apply_in(&mut doc);
        Ok(doc.to_string())
    }

    fn apply_in(&self, doc: &mut ConfigDoc) {
        fn path(t: &[String]) -> Vec<&str> {
            t.iter().map(String::as_str).collect()
        }
        match self {
            Edit::Set { table, key, value } => doc.set_str(&path(table), key, value),
            Edit::SetBool { table, key, value } => doc.set_bool(&path(table), key, *value),
            Edit::SetFloat { table, key, value } => doc.set_float(&path(table), key, *value),
            Edit::Remove { table, keys } => {
                for key in keys {
                    doc.remove(&path(table), key);
                }
            }
            Edit::Batch(edits) => {
                for e in edits {
                    e.apply_in(doc);
                }
            }
        }
    }
}

/// What a row's field takes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RowKind {
    /// One plain key.
    Key,
    /// One plain key, or two in a row (scroll `top`).
    TwoKeys,
    /// Grid cell `n` (0–8, row by row): one letter of `cells`.
    Cell(usize),
    /// Label letters (hint or points alphabet).
    Text,
    /// A number: the hint font size, or the points spacing.
    Number,
}

/// A mode's global hotkey.
#[derive(Clone, Debug, PartialEq)]
pub struct HotkeyRow {
    /// The id it's registered under (see `vimos_macos::hotkeys`).
    pub id: u32,
    /// The key in `[hotkeys]`.
    pub key: &'static str,
    /// Shown, e.g. `⌥;`; empty when it's off.
    pub value: String,
}

/// One setting on a page.
#[derive(Clone, Debug, PartialEq)]
pub struct Row {
    pub table: &'static [&'static str],
    pub key: &'static str,
    pub label: &'static str,
    /// Shown, e.g. `⇥ Tab`.
    pub value: String,
    pub kind: RowKind,
}

/// What a mode page shows: its hotkey, then its settings in titled groups.
#[derive(Clone, Debug, PartialEq)]
pub struct PageModel {
    pub hotkey: Option<HotkeyRow>,
    pub groups: Vec<(&'static str, Vec<Row>)>,
}

const SCROLL: &[&str] = &["keys", "scroll"];
const VISUAL: &[&str] = &["keys", "visual"];
const GRID: &[&str] = &["keys", "grid"];
const HOTKEYS: &[&str] = &["hotkeys"];
const HINT: &[&str] = &["hint"];
const POINTS: &[&str] = &["points"];

/// Where grid cell `n` sits, for its row label.
const CELL_LABELS: [&str; 9] = [
    "Top left",
    "Top",
    "Top right",
    "Left",
    "Middle",
    "Right",
    "Bottom left",
    "Bottom",
    "Bottom right",
];

/// The mode hotkey name for `page`, and the id it registers under.
fn hotkey_of(page: PageId) -> Option<(&'static str, u32)> {
    match page {
        PageId::General => None,
        PageId::Hint => Some(("hint", 1)),
        PageId::Scroll => Some(("scroll", 2)),
        PageId::Grid => Some(("grid", 3)),
        PageId::Visual => Some(("visual", 4)),
        PageId::Points => Some(("points", 5)),
    }
}

fn key_rows<A: KeyAction>(table: &'static [&'static str], k: &Keymap<A>, of: &[A]) -> Vec<Row> {
    of.iter()
        .map(|&a| Row {
            table,
            key: a.name(),
            label: a.label(),
            value: display_binding(&k.get(a)),
            kind: if a.allows_two_keys() {
                RowKind::TwoKeys
            } else {
                RowKind::Key
            },
        })
        .collect()
}

/// What `page` shows for `config` (the effective config: clashed modes show defaults).
pub fn page_model(page: PageId, config: &Config) -> PageModel {
    use ScrollAction as S;
    use VisualAction as V;
    let hotkey = hotkey_of(page).map(|(key, id)| HotkeyRow {
        id,
        key,
        value: config
            .hotkeys
            .get(key)
            .map(|h| hotkey_symbols(&h))
            .unwrap_or_default(),
    });
    let keys = &config.keys;
    let groups = match page {
        PageId::General => Vec::new(),
        PageId::Hint => vec![(
            "Labels",
            vec![
                Row {
                    table: HINT,
                    key: "alphabet",
                    label: "Label letters",
                    value: config.hint.alphabet.clone(),
                    kind: RowKind::Text,
                },
                Row {
                    table: HINT,
                    key: "font_size",
                    label: "Font size",
                    value: config.hint.font_size.to_string(),
                    kind: RowKind::Number,
                },
            ],
        )],
        PageId::Points => vec![(
            "Labels",
            vec![
                Row {
                    table: POINTS,
                    key: "spacing",
                    label: "Spacing",
                    value: config.points.spacing.to_string(),
                    kind: RowKind::Number,
                },
                Row {
                    table: POINTS,
                    key: "alphabet",
                    label: "Label letters",
                    // Empty: the field shows the hint letters as a placeholder.
                    value: config.points.alphabet.clone(),
                    kind: RowKind::Text,
                },
            ],
        )],
        PageId::Scroll => {
            let s = &keys.scroll;
            vec![
                (
                    "Move",
                    key_rows(
                        SCROLL,
                        s,
                        &[
                            S::Down,
                            S::Up,
                            S::Left,
                            S::Right,
                            S::HalfDown,
                            S::HalfUp,
                            S::Top,
                            S::Bottom,
                            S::NextPane,
                        ],
                    ),
                ),
                (
                    "Search",
                    key_rows(SCROLL, s, &[S::Search, S::SearchNext, S::SearchPrev]),
                ),
                (
                    "Other",
                    key_rows(SCROLL, s, &[S::Visual, S::VisualLine, S::Exit]),
                ),
            ]
        }
        PageId::Visual => {
            let v = &keys.visual;
            vec![
                (
                    "Move",
                    key_rows(
                        VISUAL,
                        v,
                        &[
                            V::Left,
                            V::Right,
                            V::WordNext,
                            V::WordPrev,
                            V::WordEnd,
                            V::LineStart,
                            V::LineEnd,
                            V::Down,
                            V::Up,
                        ],
                    ),
                ),
                (
                    "Select",
                    key_rows(VISUAL, v, &[V::Charwise, V::Linewise, V::Copy]),
                ),
                ("Other", key_rows(VISUAL, v, &[V::Search])),
            ]
        }
        PageId::Grid => vec![
            (
                "Cells",
                keys.grid
                    .cells
                    .iter()
                    .enumerate()
                    .map(|(i, c)| Row {
                        table: GRID,
                        key: "cells",
                        label: CELL_LABELS[i],
                        value: c.to_string(),
                        kind: RowKind::Cell(i),
                    })
                    .collect(),
            ),
            (
                "Actions",
                key_rows(GRID, &keys.grid.actions, GridAction::ALL),
            ),
        ],
    };
    PageModel { hotkey, groups }
}

/// A binding as the window shows it: named keys get their symbol, `g g` stays as is.
pub fn display_binding(b: &Binding) -> String {
    format_binding(b)
        .split(' ')
        .map(|stroke| match stroke {
            "tab" => "⇥ Tab",
            "space" => "Space",
            "backspace" => "⌫",
            "enter" => "↩",
            other => other,
        })
        .collect::<Vec<_>>()
        .join(" ")
}

/// The edit that puts `page` back to its defaults: its hotkey and its keys, in one write.
/// `None` for General, which has nothing to restore.
pub fn restore_defaults(page: PageId) -> Option<Edit> {
    fn names<A: KeyAction>() -> Vec<&'static str> {
        A::ALL.iter().map(|a| a.name()).collect()
    }
    let (hotkey, _) = hotkey_of(page)?;
    let (table, keys) = match page {
        PageId::General => return None,
        PageId::Hint => (HINT, vec!["alphabet", "font_size"]),
        PageId::Points => (POINTS, vec!["alphabet", "spacing"]),
        PageId::Scroll => (SCROLL, names::<ScrollAction>()),
        PageId::Visual => (VISUAL, names::<VisualAction>()),
        PageId::Grid => (GRID, {
            let mut k = vec!["cells"];
            k.extend(names::<GridAction>());
            k
        }),
    };
    Some(Edit::Batch(vec![
        Edit::remove(HOTKEYS, &[hotkey]),
        Edit::remove(table, &keys),
    ]))
}

/// Every clash in `config`, in every mode and between the hotkeys.
fn all_clashes(config: &Config) -> Vec<Clash> {
    let keys = &config.keys;
    let mut out = scroll_clashes(&keys.scroll);
    out.extend(visual_clashes(&keys.visual, &config.alphabet()));
    out.extend(grid_clashes(&keys.grid));
    out.extend(hotkey_clashes(&config.hotkeys));
    out
}

/// Whether `clash` involves something on `page`, so restoring `page` would leave it
/// clashing (and falling back to the defaults).
fn clash_on_page(page: PageId, clash: &Clash) -> bool {
    let hint_letter = |s: &str| s.starts_with("Hint letter");
    match (page, clash.mode) {
        (_, "hotkeys") => {
            hotkey_of(page).is_some_and(|(name, _)| clash.a == name || clash.b == name)
        }
        (PageId::Scroll, "scroll") | (PageId::Visual, "visual") | (PageId::Grid, "grid") => true,
        // The alphabet meets visual `search`.
        (PageId::Hint, "visual") => hint_letter(&clash.a) || hint_letter(&clash.b),
        _ => false,
    }
}

/// The clashes restoring `page` would leave on it, checked against `config.toml` as it is
/// (`text`) with every change of the restore made. Empty means it's safe to save. `Err`
/// when the file doesn't parse.
pub fn restore_clashes(text: &str, page: PageId) -> Result<Vec<Clash>, String> {
    let Some(edit) = restore_defaults(page) else {
        return Ok(Vec::new());
    };
    let (config, _) = Config::parse_unchecked(&edit.apply_to(text)?);
    Ok(all_clashes(&config)
        .into_iter()
        .filter(|c| clash_on_page(page, c))
        .collect())
}

/// The red line under Restore defaults when restoring would clash.
pub fn restore_note(clashes: &[Clash]) -> String {
    let Some(c) = clashes.first() else {
        return String::new();
    };
    let shown = parse_hotkey(&c.key)
        .ok()
        .flatten()
        .map_or_else(|| c.key.clone(), |h| hotkey_symbols(&h));
    if c.mode == "hotkeys" {
        format!(
            "Not restored: the {} and {} hotkeys would both be {shown}. Change one of them first.",
            capitalized(&c.a),
            capitalized(&c.b)
        )
    } else {
        format!(
            "Not restored: \u{201c}{}\u{201d} and \u{201c}{}\u{201d} would both be on {}. Change one of them first.",
            c.a, c.b, c.key
        )
    }
}

/// The lines of `warnings` (from `Config::parse`) about `page`: what it fell back on and
/// why. Problems with the whole file or all hotkeys go on every mode page.
pub fn page_warnings(page: PageId, warnings: &[String]) -> Vec<String> {
    let Some((hotkey, _)) = hotkey_of(page) else {
        return Vec::new();
    };
    let everywhere = |w: &str| {
        w.starts_with("config is not valid TOML")
            || w.starts_with("hotkeys: ")
            || w.starts_with("hotkeys must be a table")
    };
    let keys_table = |w: &str| w.starts_with("keys must be a table");
    let mine = |w: &str| {
        let hk = format!("hotkeys.{hotkey}");
        let hotkey_line = w
            .strip_prefix(hk.as_str())
            .is_some_and(|rest| rest.starts_with(':') || rest.starts_with(' '));
        hotkey_line
            || match page {
                PageId::General => false,
                PageId::Hint => w.starts_with("hint.") || w.contains("Hint letter"),
                PageId::Points => w.starts_with("points."),
                PageId::Scroll => w.starts_with("keys.scroll") || w.starts_with("scroll: "),
                PageId::Visual => w.starts_with("keys.visual") || w.starts_with("visual: "),
                PageId::Grid => w.starts_with("keys.grid") || w.starts_with("grid: "),
            }
    };
    warnings
        .iter()
        .filter(|w| everywhere(w) || (page != PageId::Hint && keys_table(w)) || mine(w))
        .cloned()
        .collect()
}

/// Why `value` can't go in `table.key`, if it can't. For `cells`, the letters (repeats
/// allowed here: a repeat is a clash, reported as one).
fn check_value(table: &[&str], key: &str, value: &str) -> Result<Option<[char; 9]>, String> {
    fn action<A: KeyAction>(key: &str, value: &str) -> Result<(), String> {
        let a = A::ALL
            .iter()
            .find(|a| a.name() == key)
            .ok_or_else(|| format!("\"{key}\" is not a known action"))?;
        let b = parse_binding(value)?;
        if b.second.is_some() && !a.allows_two_keys() {
            return Err("only one key is allowed here".into());
        }
        Ok(())
    }
    match (table, key) {
        (["hotkeys"], name) if Hotkeys::NAMES.contains(&name) => parse_hotkey(value).map(|_| ()),
        (["keys", "scroll"], key) => action::<ScrollAction>(key, value),
        (["keys", "visual"], key) => action::<VisualAction>(key, value),
        (["keys", "grid"], "cells") => {
            let letters: Vec<char> = value.chars().flat_map(char::to_lowercase).collect();
            return match <[char; 9]>::try_from(letters) {
                Ok(l) if l.iter().all(char::is_ascii_alphabetic) => Ok(Some(l)),
                _ => Err("the grid needs 9 letters".into()),
            };
        }
        (["keys", "grid"], key) => action::<GridAction>(key, value),
        // Empty: points mode uses the hint letters.
        (["points"], "alphabet") if value.trim().is_empty() => Ok(()),
        (["hint"] | ["points"], "alphabet") => {
            let mut distinct: Vec<char> = Vec::new();
            for c in value.chars().flat_map(char::to_lowercase) {
                if c.is_whitespace() {
                    continue;
                }
                if !crate::config::typeable_letter(c) {
                    return Err(format!(
                        "\u{201c}{c}\u{201d} needs Shift or isn't on the keyboard, so no label could use it"
                    ));
                }
                if !distinct.contains(&c) {
                    distinct.push(c);
                }
            }
            if distinct.len() < 2 {
                return Err("the alphabet needs at least 2 different letters".into());
            }
            Ok(())
        }
        _ => Err(format!("{}.{key} can't be set here", table.join("."))),
    }
    .map(|()| None)
}

/// The clashes `config.toml` would have if `table.key` were set to `value`. `Err` when the
/// value isn't valid there, or the file doesn't parse.
pub fn clashes_after(
    text: &str,
    table: &[&str],
    key: &str,
    value: &str,
) -> Result<Vec<Clash>, String> {
    let cells = check_value(table, key, value)?;
    let edited = Edit::set(table, key, value).apply_to(text)?;
    let (mut config, _) = Config::parse_unchecked(&edited);
    if let Some(cells) = cells {
        // Parsing drops repeated letters; keep them so they show up as a clash.
        config.keys.grid.cells = cells;
    }
    let keys = &config.keys;
    Ok(match table {
        ["hotkeys"] => hotkey_clashes(&config.hotkeys),
        ["keys", "scroll"] => scroll_clashes(&keys.scroll),
        ["keys", "visual"] | ["hint"] => visual_clashes(&keys.visual, &config.alphabet()),
        ["keys", "grid"] => grid_clashes(&keys.grid),
        _ => Vec::new(),
    })
}

/// The red line under a row whose new value clashes. `mine` is the row's name in the
/// clashes: its label, its hotkey name, or `Cell x` for a grid cell.
pub fn clash_note(clashes: &[Clash], mine: &str) -> String {
    let other = clashes.iter().find_map(|c| {
        if c.a == mine {
            Some((c, &c.b))
        } else if c.b == mine {
            Some((c, &c.a))
        } else {
            None
        }
    });
    match other {
        Some((c, name)) if c.mode == "hotkeys" => {
            format!("Also used by the {} hotkey", capitalized(name))
        }
        Some((_, name)) => format!("Also used by \u{201c}{name}\u{201d}"),
        None => clashes.first().map(ToString::to_string).unwrap_or_default(),
    }
}

fn capitalized(s: &str) -> String {
    let mut chars = s.chars();
    match chars.next() {
        Some(first) => first.to_uppercase().chain(chars).collect(),
        None => String::new(),
    }
}

/// A font size typed into the Hint page.
pub fn parse_font_size(s: &str) -> Result<f64, String> {
    match s.trim().parse::<f64>() {
        Ok(n) if n.is_finite() && n > 0.0 => Ok(n),
        _ => Err("the font size must be a number above 0".into()),
    }
}

/// A number typed into `table.key` (a `RowKind::Number` row).
pub fn parse_number(table: &[&str], key: &str, s: &str) -> Result<f64, String> {
    match (table, key) {
        (["points"], "spacing") => match s.trim().parse::<f64>() {
            Ok(n) if n.is_finite() && n >= MIN_POINTS_SPACING => Ok(n),
            _ => Err(format!(
                "the spacing must be a number of at least {MIN_POINTS_SPACING}"
            )),
        },
        _ => parse_font_size(s),
    }
}

/// What `table.key` holds in `config`, as its row shows it: so a field left as it was
/// isn't saved again.
pub fn current_value(config: &Config, table: &[&str], key: &str) -> Option<String> {
    PageId::ALL
        .iter()
        .flat_map(|&p| page_model(p, config).groups)
        .flat_map(|(_, rows)| rows)
        .find(|r| r.table == table && r.key == key)
        .map(|r| r.value)
}

/// The edit that saves `value` in `table.key`: an empty points alphabet is taken out of
/// the file, so points mode follows the hint letters again.
pub fn edit_for(table: &[&str], key: &str, value: &str) -> Edit {
    if table == POINTS && key == "alphabet" && value.trim().is_empty() {
        Edit::remove(table, &[key])
    } else {
        Edit::set(table, key, value)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::parse_binding;

    #[test]
    fn sidebar_order_and_titles() {
        let titles: Vec<_> = PageId::ALL.iter().map(|p| p.title()).collect();
        assert_eq!(
            titles,
            ["General", "Hint", "Points", "Scroll", "Visual", "Grid"]
        );
    }

    #[test]
    fn rows_round_trip() {
        for (row, page) in PageId::ALL.iter().enumerate() {
            assert_eq!(page.index(), row);
            assert_eq!(PageId::from_index(row), Some(*page));
        }
        assert_eq!(PageId::from_index(PageId::ALL.len()), None);
    }

    #[test]
    fn defaults_to_general() {
        assert_eq!(PageId::default(), PageId::General);
    }

    #[test]
    fn scroll_page_shows_effective_keys_and_hotkey() {
        // The brief had `n` here, but `n` is scroll's "Next match": that file clashes and
        // shows the defaults (see the test below). `m` is free.
        let (c, _) = Config::parse("[keys.scroll]\ndown = \"m\"\n");
        let m = page_model(PageId::Scroll, &c);
        assert_eq!(m.hotkey.unwrap().value, "⌥.");
        let down = m
            .groups
            .iter()
            .flat_map(|g| &g.1)
            .find(|r| r.key == "down")
            .unwrap();
        assert_eq!(down.value, "m");
    }

    #[test]
    fn clashing_edit_is_reported_not_applied() {
        let cl = clashes_after("", &["keys", "scroll"], "down", "k").unwrap();
        assert_eq!(cl.len(), 1);
        assert!(clashes_after("", &["keys", "scroll"], "down", "esc").is_err());
    }

    #[test]
    fn page_shows_defaults_when_file_mode_clashed() {
        let (c, _) = Config::parse("[keys.scroll]\ndown = \"k\"\n");
        let m = page_model(PageId::Scroll, &c);
        let down = m
            .groups
            .iter()
            .flat_map(|g| &g.1)
            .find(|r| r.key == "down")
            .unwrap();
        assert_eq!(down.value, "j");
    }

    fn row<'a>(m: &'a PageModel, key: &str) -> &'a Row {
        m.groups
            .iter()
            .flat_map(|g| &g.1)
            .find(|r| r.key == key)
            .unwrap()
    }

    #[test]
    fn groups_follow_the_spec() {
        let c = Config::default();
        let titles = |p| {
            page_model(p, &c)
                .groups
                .iter()
                .map(|g| g.0)
                .collect::<Vec<_>>()
        };
        assert_eq!(titles(PageId::Scroll), ["Move", "Search", "Other"]);
        assert_eq!(titles(PageId::Visual), ["Move", "Select", "Other"]);
        assert_eq!(titles(PageId::Grid), ["Cells", "Actions"]);
        assert_eq!(titles(PageId::Hint), ["Labels"]);
        assert_eq!(page_model(PageId::General, &c).hotkey, None);
        // Every action appears exactly once.
        let count = |p| {
            page_model(p, &c)
                .groups
                .iter()
                .map(|g| g.1.len())
                .sum::<usize>()
        };
        assert_eq!(count(PageId::Scroll), ScrollAction::ALL.len());
        assert_eq!(count(PageId::Visual), VisualAction::ALL.len());
        assert_eq!(count(PageId::Grid), 9 + GridAction::ALL.len());
    }

    #[test]
    fn hotkey_rows_carry_their_registration_id() {
        let c = Config::default();
        let ids: Vec<_> = [
            PageId::Hint,
            PageId::Scroll,
            PageId::Grid,
            PageId::Visual,
            PageId::Points,
        ]
        .iter()
        .map(|&p| page_model(p, &c).hotkey.unwrap())
        .map(|h| (h.key, h.id))
        .collect();
        assert_eq!(
            ids,
            [
                ("hint", 1),
                ("scroll", 2),
                ("grid", 3),
                ("visual", 4),
                ("points", 5)
            ]
        );
        // The id is the position in `Hotkeys::NAMES`, plus one.
        for (key, id) in ids {
            assert_eq!(Hotkeys::NAMES[id as usize - 1], key);
        }
        let (off, _) = Config::parse("[hotkeys]\nhint = \"\"\n");
        assert_eq!(page_model(PageId::Hint, &off).hotkey.unwrap().value, "");
    }

    #[test]
    fn named_keys_display_nicely() {
        let c = Config::default();
        let s = page_model(PageId::Scroll, &c);
        assert_eq!(row(&s, "next_pane").value, "⇥ Tab");
        assert_eq!(row(&s, "top").value, "g g");
        assert_eq!(row(&s, "top").kind, RowKind::TwoKeys);
        assert_eq!(row(&s, "bottom").value, "G");
        let g = page_model(PageId::Grid, &c);
        assert_eq!(row(&g, "click").value, "Space");
        assert_eq!(row(&g, "zoom_out").value, "⌫");
        assert_eq!(display_binding(&parse_binding("enter").unwrap()), "↩");
        let cells: Vec<_> = g.groups[0].1.iter().map(|r| r.value.as_str()).collect();
        assert_eq!(cells, ["q", "w", "e", "a", "s", "d", "z", "x", "c"]);
        assert_eq!(g.groups[0].1[4].kind, RowKind::Cell(4));
        let h = page_model(PageId::Hint, &c);
        assert_eq!(row(&h, "alphabet").value, "asdfghjkl");
        assert_eq!(row(&h, "font_size").value, "13");
    }

    #[test]
    fn edits_apply_to_the_file_as_it_is() {
        let text = "# mine\n[keys.scroll]\nup = \"k\" # keep\n";
        let out = Edit::set(&["keys", "scroll"], "down", "m")
            .apply_to(text)
            .unwrap();
        assert!(out.starts_with(text), "{out}");
        assert!(out.contains("down = \"m\""), "{out}");
        let out = Edit::set_bool(&["general"], "menu_bar_icon", false)
            .apply_to("")
            .unwrap();
        assert_eq!(out, "[general]\nmenu_bar_icon = false\n");
        let out = Edit::set_float(&["hint"], "font_size", 15.0)
            .apply_to("")
            .unwrap();
        assert_eq!(Config::parse(&out).0.hint.font_size, 15.0);
        assert!(
            Edit::set(&["hint"], "alphabet", "ab")
                .apply_to("[hint\n")
                .is_err()
        );
    }

    #[test]
    fn remove_takes_only_the_named_keys() {
        let text = "[keys.scroll]\ndown = \"m\"\nmystery = 1\n[hotkeys]\nscroll = \"cmd+k\"\nhint = \"cmd+j\"\n";
        let out = restore_defaults(PageId::Scroll)
            .unwrap()
            .apply_to(text)
            .unwrap();
        assert!(!out.contains("down"), "{out}");
        assert!(!out.contains("scroll = "), "{out}");
        assert!(out.contains("mystery = 1"), "{out}");
        assert!(out.contains("hint = \"cmd+j\""), "{out}");
    }

    #[test]
    fn restore_defaults_empties_each_page() {
        let text = "[hotkeys]\nhint = \"cmd+j\"\nscroll = \"cmd+k\"\ngrid = \"cmd+l\"\nvisual = \"cmd+m\"\n\
            points = \"cmd+n\"\n[points]\nalphabet = \"qwer\"\nspacing = 80.0\n[hint]\nalphabet = \"ab\"\nfont_size = 20.0\n\
            [keys.scroll]\ntop = \"t t\"\n[keys.visual]\ncopy = \"c\"\n\
            [keys.grid]\ncells = \"abcdefghi\"\nclick = \"enter\"\n";
        let mut out = text.to_string();
        for p in [
            PageId::Hint,
            PageId::Points,
            PageId::Scroll,
            PageId::Visual,
            PageId::Grid,
        ] {
            out = restore_defaults(p).unwrap().apply_to(&out).unwrap();
        }
        assert_eq!(out.trim(), "", "{out}");
        assert!(restore_defaults(PageId::General).is_none());
    }

    #[test]
    fn clashes_after_checks_the_edited_mode() {
        // Hotkeys.
        let c = clashes_after("", &["hotkeys"], "hint", "option+.").unwrap();
        assert_eq!(clash_note(&c, "hint"), "Also used by the Scroll hotkey");
        assert!(
            clashes_after("", &["hotkeys"], "hint", "")
                .unwrap()
                .is_empty()
        );
        assert!(clashes_after("", &["hotkeys"], "hint", ";").is_err());
        // Two keys only for top.
        assert!(
            clashes_after("", &["keys", "scroll"], "top", "t t")
                .unwrap()
                .is_empty()
        );
        assert!(clashes_after("", &["keys", "scroll"], "down", "t t").is_err());
        assert!(clashes_after("", &["keys", "scroll"], "nope", "t").is_err());
        // A key on the first key of top.
        let c = clashes_after("", &["keys", "scroll"], "down", "g").unwrap();
        assert_eq!(clash_note(&c, "Down"), "Also used by \u{201c}Top\u{201d}");
        // Visual search against the alphabet, from either side.
        let c = clashes_after("", &["keys", "visual"], "search", "a").unwrap();
        assert_eq!(
            clash_note(&c, "Search"),
            "Also used by \u{201c}Hint letter a\u{201d}"
        );
        let c = clashes_after("", &["hint"], "alphabet", "ab/").unwrap();
        assert_eq!(c.len(), 1);
        assert!(clashes_after("", &["hint"], "alphabet", "aa").is_err());
        // Grid cells: a repeat, and a cell on an action's key.
        let c = clashes_after("", &["keys", "grid"], "cells", "qwqasdzxc").unwrap();
        assert_eq!(
            clash_note(&c, "Cell q"),
            "Also used by \u{201c}Cell q\u{201d}"
        );
        assert!(clashes_after("", &["keys", "grid"], "cells", "qwe").is_err());
        let c = clashes_after(
            "[keys.grid]\nclick = \"m\"\n",
            &["keys", "grid"],
            "cells",
            "mweasdzxc",
        )
        .unwrap();
        assert_eq!(
            clash_note(&c, "Cell m"),
            "Also used by \u{201c}Click\u{201d}"
        );
        // A broken file is an error, not a clash.
        assert!(clashes_after("[hint\n", &["hint"], "alphabet", "ab").is_err());
    }

    #[test]
    fn clash_note_falls_back_to_the_whole_clash() {
        let c = clashes_after("", &["keys", "scroll"], "down", "k").unwrap();
        assert_eq!(clash_note(&c, "Down"), "Also used by \u{201c}Up\u{201d}");
        assert_eq!(clash_note(&c, "Left"), c[0].to_string());
    }

    #[test]
    fn points_page_shows_hotkey_spacing_and_letters() {
        let c = Config::default();
        let m = page_model(PageId::Points, &c);
        assert_eq!(m.hotkey.as_ref().unwrap().value, "⌥'");
        assert_eq!(row(&m, "spacing").value, "50");
        assert_eq!(row(&m, "spacing").kind, RowKind::Number);
        // Unset: empty, so the field shows the hint letters as its placeholder.
        assert_eq!(row(&m, "alphabet").value, "");
        assert_eq!(row(&m, "alphabet").kind, RowKind::Text);
        let (c, _) = Config::parse("[points]\nalphabet = \"qwer\"\nspacing = 70\n");
        let m = page_model(PageId::Points, &c);
        assert_eq!(row(&m, "alphabet").value, "qwer");
        assert_eq!(row(&m, "spacing").value, "70");
        assert_eq!(
            current_value(&c, &["points"], "spacing").as_deref(),
            Some("70")
        );
        assert_eq!(
            current_value(&c, &["hint"], "alphabet").as_deref(),
            Some("asdfghjkl")
        );
    }

    #[test]
    fn points_letters_can_be_cleared_back_to_the_hint_letters() {
        assert!(
            clashes_after("", &["points"], "alphabet", "")
                .unwrap()
                .is_empty()
        );
        assert!(clashes_after("", &["points"], "alphabet", "qq").is_err());
        let e = clashes_after("", &["points"], "alphabet", "ab!").unwrap_err();
        assert!(e.contains('!'), "{e}");
        assert!(clashes_after("", &["hint"], "alphabet", "asdé").is_err());
        let text = "[points]\nalphabet = \"qwer\"\n";
        let out = edit_for(&["points"], "alphabet", " ")
            .apply_to(text)
            .unwrap();
        assert_eq!(out.trim(), "");
        let out = edit_for(&["points"], "alphabet", "zxcv")
            .apply_to("")
            .unwrap();
        assert_eq!(
            Config::parse(&out).0.points_alphabet(),
            vec!['z', 'x', 'c', 'v']
        );
        // Points letters never meet visual mode's keys: no clash on `/`.
        assert!(
            clashes_after("", &["points"], "alphabet", "ab/")
                .unwrap()
                .is_empty()
        );
    }

    #[test]
    fn spacing_has_a_floor() {
        assert_eq!(parse_number(&["points"], "spacing", " 60 "), Ok(60.0));
        assert!(parse_number(&["points"], "spacing", "10").is_err());
        assert!(parse_number(&["points"], "spacing", "wide").is_err());
        assert_eq!(parse_number(&["hint"], "font_size", "15"), Ok(15.0));
    }

    #[test]
    fn points_warnings_go_to_the_points_page() {
        let (_, w) = Config::parse("[points]\nspacing = 5\n");
        assert_eq!(page_warnings(PageId::Points, &w).len(), 1, "{w:?}");
        assert!(page_warnings(PageId::Hint, &w).is_empty());
    }

    #[test]
    fn font_size_must_be_positive() {
        assert_eq!(parse_font_size(" 15 "), Ok(15.0));
        assert!(parse_font_size("0").is_err());
        assert!(parse_font_size("big").is_err());
        assert!(parse_font_size("NaN").is_err());
    }

    #[test]
    fn restore_is_one_batch_applied_in_one_go() {
        let edit = restore_defaults(PageId::Visual).unwrap();
        let Edit::Batch(parts) = &edit else {
            panic!("not a batch: {edit:?}");
        };
        assert_eq!(parts.len(), 2);
        let text = "[hotkeys]\nvisual = \"option+b\"\n[keys.visual]\ncopy = \"c\"\n";
        assert_eq!(edit.apply_to(text).unwrap().trim(), "");
        // A broken file refuses the whole batch: nothing half-done.
        assert!(edit.apply_to("[hint\n").is_err());
    }

    #[test]
    fn restore_reaches_inline_tables() {
        let text = "keys = { scroll = { down = \"m\" } }\nhotkeys = { scroll = \"cmd+k\" }\n";
        let out = restore_defaults(PageId::Scroll)
            .unwrap()
            .apply_to(text)
            .unwrap();
        assert_eq!(out.trim(), "", "{out}");
    }

    #[test]
    fn restore_that_creates_a_hotkey_clash_is_refused() {
        // Hint was moved onto Visual's default; restoring Visual would put both on ⌥V.
        let text = "[hotkeys]\nhint = \"option+v\"\nvisual = \"option+b\"\n";
        let c = restore_clashes(text, PageId::Visual).unwrap();
        assert_eq!(c.len(), 1, "{c:?}");
        assert_eq!(
            restore_note(&c),
            "Not restored: the Hint and Visual hotkeys would both be ⌥V. Change one of them first."
        );
        // Restoring Hint instead is fine.
        assert!(restore_clashes(text, PageId::Hint).unwrap().is_empty());
        assert!(restore_clashes("", PageId::General).unwrap().is_empty());
        assert!(restore_clashes("[hint\n", PageId::Visual).is_err());
    }

    #[test]
    fn restoring_the_alphabet_onto_a_remapped_search_key_is_refused() {
        let text = "[hint]\nalphabet = \"qwe\"\n[keys.visual]\nsearch = \"a\"\n";
        let c = restore_clashes(text, PageId::Hint).unwrap();
        assert_eq!(c.len(), 1, "{c:?}");
        assert!(
            restore_note(&c).contains("Hint letter a"),
            "{}",
            restore_note(&c)
        );
        // Restoring Visual puts search back on `/`: fine.
        assert!(restore_clashes(text, PageId::Visual).unwrap().is_empty());
    }

    #[test]
    fn clashes_elsewhere_dont_block_a_restore() {
        // Grid already clashes; restoring Scroll doesn't touch it.
        let text = "[keys.grid]\nclick = \"q\"\n";
        assert!(restore_clashes(text, PageId::Scroll).unwrap().is_empty());
    }

    #[test]
    fn warnings_go_to_their_page() {
        let text = "[hint]\nalphabet = \"a\"\n\
            [hotkeys]\nhint = \"option+v\"\nscroll = \";\"\n\
            [keys.scroll]\ndown = \"k\"\n[keys.visual]\ncopy = \"ctrl+c\"\n\
            [keys.grid]\ncells = \"qwe\"\n";
        let (_, w) = Config::parse(text);
        let on = |p| page_warnings(p, &w);
        let has = |p, s: &str| on(p).iter().any(|w| w.starts_with(s));
        assert!(has(PageId::Hint, "hint.alphabet"), "{:?}", on(PageId::Hint));
        assert!(
            has(PageId::Scroll, "hotkeys.scroll"),
            "{:?}",
            on(PageId::Scroll)
        );
        assert!(has(PageId::Scroll, "scroll: "), "{:?}", on(PageId::Scroll));
        assert!(
            has(PageId::Visual, "keys.visual.copy"),
            "{:?}",
            on(PageId::Visual)
        );
        assert!(
            has(PageId::Grid, "keys.grid.cells"),
            "{:?}",
            on(PageId::Grid)
        );
        // Hint and Visual share ⌥V: every mode page says so.
        for p in [PageId::Hint, PageId::Scroll, PageId::Visual, PageId::Grid] {
            assert!(has(p, "hotkeys: "), "{p:?}: {:?}", on(p));
        }
        // Nothing leaks onto another page.
        assert!(!has(PageId::Grid, "scroll: ") && !has(PageId::Grid, "hint."));
        assert!(!has(PageId::Hint, "keys.") && !has(PageId::Hint, "hotkeys.scroll"));
        assert!(page_warnings(PageId::General, &w).is_empty());
    }

    #[test]
    fn alphabet_clash_shows_on_hint_and_visual() {
        let (_, w) = Config::parse("[keys.visual]\nsearch = \"a\"\n");
        assert_eq!(page_warnings(PageId::Visual, &w).len(), 1, "{w:?}");
        assert_eq!(page_warnings(PageId::Hint, &w).len(), 1, "{w:?}");
        assert!(page_warnings(PageId::Scroll, &w).is_empty());
    }

    #[test]
    fn a_broken_file_or_keys_table_warns_where_it_matters() {
        let (_, w) = Config::parse("[hint\n");
        assert_eq!(page_warnings(PageId::Grid, &w).len(), 1);
        let (_, w) = Config::parse("keys = 3\n");
        assert_eq!(page_warnings(PageId::Scroll, &w).len(), 1);
        assert!(page_warnings(PageId::Hint, &w).is_empty());
    }
}
