//! Edits to `config.toml` that leave the user's comments, spacing and
//! unknown keys alone.

use toml_edit::{DocumentMut, Item, Table, TableLike, Value};

pub struct ConfigDoc(DocumentMut);

impl ConfigDoc {
    pub fn parse(text: &str) -> Result<ConfigDoc, String> {
        text.parse::<DocumentMut>()
            .map(ConfigDoc)
            .map_err(|e| e.to_string())
    }

    pub fn set_str(&mut self, table: &[&str], key: &str, value: &str) {
        self.set(table, key, Value::from(value));
    }

    pub fn set_bool(&mut self, table: &[&str], key: &str, value: bool) {
        self.set(table, key, Value::from(value));
    }

    pub fn set_float(&mut self, table: &[&str], key: &str, value: f64) {
        self.set(table, key, Value::from(value));
    }

    /// Removes `key`, then drops any table that the removal left empty.
    pub fn remove(&mut self, table: &[&str], key: &str) {
        remove_in(self.0.as_table_mut(), table, key);
    }

    #[allow(clippy::inherent_to_string)]
    pub fn to_string(&self) -> String {
        self.0.to_string()
    }

    fn set(&mut self, path: &[&str], key: &str, mut value: Value) {
        let mut table = self.0.as_table_mut();
        for (i, name) in path.iter().enumerate() {
            let is_leaf = i + 1 == path.len();
            let entry = table.entry(name).or_insert_with(|| {
                let mut t = Table::new();
                // Only the innermost table gets a header of its own.
                t.set_implicit(!is_leaf);
                Item::Table(t)
            });
            if entry.is_inline_table() {
                // Keep what the user wrote inside it.
                let inline = std::mem::take(entry);
                let mut t = inline.into_table().expect("checked inline table");
                t.set_implicit(!is_leaf);
                *entry = Item::Table(t);
            } else if !entry.is_table() {
                *entry = Item::Table(Table::new());
            }
            table = entry.as_table_mut().expect("just made a table");
        }
        if let Some(old) = table.get(key).and_then(Item::as_value) {
            *value.decor_mut() = old.decor().clone();
        }
        table.insert(key, Item::Value(value));
    }
}

/// Inline tables (`keys = { scroll = { down = "m" } }`) and dotted keys are walked like
/// `[headers]`, so a key is found however the user wrote its table.
fn remove_in(table: &mut dyn TableLike, path: &[&str], key: &str) {
    match path.split_first() {
        None => {
            table.remove(key);
        }
        Some((head, rest)) => {
            let Some(child) = table.get_mut(head).and_then(Item::as_table_like_mut) else {
                return;
            };
            remove_in(child, rest, key);
            if child.is_empty() {
                table.remove(head);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::Config;
    use crate::{Key, ScrollAction};

    const HAND: &str = "# my vimos\n[hint]\nalphabet = \"asdf\"   # home row\n\n[apps.\"com.x\"]\nprefer = \"click\"\n[mystery]\nkeep = 1\n";

    #[test]
    fn set_preserves_comments_and_unknown_keys() {
        let mut d = ConfigDoc::parse(HAND).unwrap();
        d.set_str(&["keys", "scroll"], "down", "m");
        let out = d.to_string();
        assert!(out.starts_with(HAND), "{out}");
        assert!(out.contains("[keys.scroll]\ndown = \"m\""));
        assert_eq!(
            Config::parse(&out).0.keys.scroll.action_for(Key::Char {
                c: 'm',
                shift: false
            }),
            Some(ScrollAction::Down)
        );
    }

    #[test]
    fn changing_an_existing_value_keeps_its_comment() {
        let mut d = ConfigDoc::parse(HAND).unwrap();
        d.set_str(&["hint"], "alphabet", "jkl");
        assert!(d.to_string().contains("alphabet = \"jkl\"   # home row"));
    }

    #[test]
    fn removing_last_key_drops_the_table() {
        let mut d = ConfigDoc::parse("[keys.grid]\nclick = \"enter\"\n").unwrap();
        d.remove(&["keys", "grid"], "click");
        assert!(!d.to_string().contains("keys.grid"));
    }

    #[test]
    fn removing_last_key_drops_an_emptied_parent_too() {
        let mut d = ConfigDoc::parse("[keys.grid]\nclick = \"enter\"\n").unwrap();
        d.remove(&["keys", "grid"], "click");
        assert!(!d.to_string().contains("keys"));
    }

    #[test]
    fn removing_keeps_siblings() {
        let mut d = ConfigDoc::parse("[keys.grid]\nclick = \"enter\"\nup = \"k\"\n").unwrap();
        d.remove(&["keys", "grid"], "click");
        assert!(d.to_string().contains("up = \"k\""));
    }

    #[test]
    fn set_bool_writes_a_bool() {
        let mut d = ConfigDoc::parse("").unwrap();
        d.set_bool(&["hint"], "on", true);
        assert_eq!(d.to_string(), "[hint]\non = true\n");
    }

    #[test]
    fn inline_table_parents_keep_their_content() {
        let mut d = ConfigDoc::parse("keys = { scroll = { up = \"k\" } }\n").unwrap();
        d.set_str(&["keys", "scroll"], "down", "m");
        let out = d.to_string();
        let (c, warnings) = Config::parse(&out);
        assert!(warnings.is_empty(), "{warnings:?}\n{out}");
        let key = |ch| Key::Char {
            c: ch,
            shift: false,
        };
        assert_eq!(c.keys.scroll.action_for(key('k')), Some(ScrollAction::Up));
        assert_eq!(c.keys.scroll.action_for(key('m')), Some(ScrollAction::Down));
    }

    #[test]
    fn dotted_parents_keep_their_content() {
        let mut d = ConfigDoc::parse("keys.scroll.up = \"k\"\n").unwrap();
        d.set_str(&["keys", "grid"], "click", "enter");
        let out = d.to_string();
        let (c, warnings) = Config::parse(&out);
        assert!(warnings.is_empty(), "{warnings:?}\n{out}");
        assert_eq!(c.keys.grid, {
            let (g, _) = Config::parse("[keys.grid]\nclick = \"enter\"\n");
            g.keys.grid
        });
        assert!(out.contains("up = \"k\""), "{out}");
    }

    #[test]
    fn invalid_toml_is_an_error_not_a_wipe() {
        assert!(ConfigDoc::parse("[hint\n").is_err());
    }

    #[test]
    fn remove_reaches_into_inline_tables() {
        let mut d =
            ConfigDoc::parse("mystery = 1\nkeys = { scroll = { down = \"m\", up = \"i\" } }\n")
                .unwrap();
        d.remove(&["keys", "scroll"], "down");
        let out = d.to_string();
        assert!(!out.contains("down"), "{out}");
        assert!(out.contains("up = \"i\""), "{out}");
        d.remove(&["keys", "scroll"], "up");
        assert_eq!(
            d.to_string().trim(),
            "mystery = 1",
            "emptied inline tables go too"
        );
    }

    #[test]
    fn remove_reaches_into_an_inline_table_under_a_header() {
        let mut d = ConfigDoc::parse("[keys]\nvisual = { copy = \"c\" }\n").unwrap();
        d.remove(&["keys", "visual"], "copy");
        assert!(!d.to_string().contains("copy"), "{}", d.to_string());
    }
}
