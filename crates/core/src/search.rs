//! nvim-like search over a pane's items: type to narrow, Enter to jump, n/N to cycle.
use crate::{Key, Rect, typed_char};

/// Something searchable in a pane, in document order. `id` is the backend's handle.
#[derive(Clone, Debug, PartialEq)]
pub struct SearchItem {
    pub id: u64,
    pub text: String,
    pub frame: Rect,
}

#[derive(Debug, PartialEq)]
pub enum SearchOutcome {
    /// Still typing: outline `matches`, `current` most strongly.
    Prompt {
        query: String,
        matches: Vec<u64>,
        current: Option<u64>,
    },
    /// Scroll `id` into view and select it; it is match `index` of `total`.
    Jump { id: u64, index: usize, total: usize },
    /// The search is gone; go back to plain scroll mode.
    Cleared,
}

/// nvim smartcase: case-insensitive unless the query has an uppercase letter.
pub fn smartcase_match(text: &str, query: &str) -> bool {
    if query.is_empty() {
        false
    } else if query.chars().any(char::is_uppercase) {
        text.contains(query)
    } else {
        text.to_lowercase().contains(&query.to_lowercase())
    }
}

pub struct Search {
    items: Vec<SearchItem>,
    query: String,
    matches: Vec<usize>,
    current: usize,
    confirmed: bool,
}

impl Search {
    pub fn new(items: Vec<SearchItem>) -> (Search, SearchOutcome) {
        let search = Search {
            items,
            query: String::new(),
            matches: Vec::new(),
            current: 0,
            confirmed: false,
        };
        let outcome = search.prompt();
        (search, outcome)
    }

    pub fn confirmed(&self) -> bool {
        self.confirmed
    }

    pub fn query(&self) -> &str {
        &self.query
    }

    pub fn item(&self, id: u64) -> Option<&SearchItem> {
        self.items.iter().find(|i| i.id == id)
    }

    /// Keys while the prompt is open.
    pub fn on_key(&mut self, key: Key) -> SearchOutcome {
        match key {
            Key::Esc => SearchOutcome::Cleared,
            Key::Enter => {
                if self.matches.is_empty() {
                    SearchOutcome::Cleared
                } else {
                    self.confirmed = true;
                    self.jump()
                }
            }
            Key::Backspace => {
                if self.query.pop().is_none() {
                    return SearchOutcome::Cleared;
                }
                self.refresh();
                self.prompt()
            }
            Key::Char { c, shift } => {
                self.query.push(typed_char(c, shift));
                self.refresh();
                self.prompt()
            }
            Key::Tab | Key::Other => self.prompt(),
        }
    }

    /// `n` after confirming.
    pub fn next_match(&mut self) -> Option<SearchOutcome> {
        self.step(1)
    }

    /// `N` after confirming.
    pub fn prev_match(&mut self) -> Option<SearchOutcome> {
        self.step(self.matches.len().saturating_sub(1))
    }

    fn step(&mut self, by: usize) -> Option<SearchOutcome> {
        if !self.confirmed || self.matches.is_empty() {
            return None;
        }
        self.current = (self.current + by) % self.matches.len();
        Some(self.jump())
    }

    fn refresh(&mut self) {
        self.matches = self
            .items
            .iter()
            .enumerate()
            .filter(|(_, i)| smartcase_match(&i.text, &self.query))
            .map(|(n, _)| n)
            .collect();
        self.current = 0;
    }

    fn jump(&self) -> SearchOutcome {
        SearchOutcome::Jump {
            id: self.items[self.matches[self.current]].id,
            index: self.current,
            total: self.matches.len(),
        }
    }

    fn prompt(&self) -> SearchOutcome {
        SearchOutcome::Prompt {
            query: self.query.clone(),
            matches: self.matches.iter().map(|&n| self.items[n].id).collect(),
            current: self.matches.get(self.current).map(|&n| self.items[n].id),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Key, Rect};

    fn items(texts: &[&str]) -> Vec<SearchItem> {
        texts
            .iter()
            .enumerate()
            .map(|(i, t)| SearchItem {
                id: i as u64,
                text: t.to_string(),
                frame: Rect {
                    x: 0.,
                    y: i as f64 * 20.,
                    w: 100.,
                    h: 20.,
                },
            })
            .collect()
    }
    /// What a real keyboard sends: the base key plus a Shift flag.
    fn ch(c: char) -> Key {
        Key::Char {
            c: c.to_ascii_lowercase(),
            shift: c.is_ascii_uppercase(),
        }
    }
    fn typed(s: &mut Search, text: &str) -> SearchOutcome {
        let mut last = SearchOutcome::Cleared;
        for c in text.chars() {
            last = s.on_key(ch(c));
        }
        last
    }

    #[test]
    fn starts_with_empty_prompt() {
        let (_, o) = Search::new(items(&["a"]));
        assert_eq!(
            o,
            SearchOutcome::Prompt {
                query: String::new(),
                matches: vec![],
                current: None
            }
        );
    }

    #[test]
    fn typing_narrows_matches_in_order() {
        let (mut s, _) = Search::new(items(&["Downloads", "Desktop", "Documents", "down.txt"]));
        assert_eq!(
            typed(&mut s, "do"),
            SearchOutcome::Prompt {
                query: "do".into(),
                matches: vec![0, 2, 3],
                current: Some(0)
            }
        );
        assert_eq!(
            typed(&mut s, "w"),
            SearchOutcome::Prompt {
                query: "dow".into(),
                matches: vec![0, 3],
                current: Some(0)
            }
        );
    }

    #[test]
    fn capital_in_query_is_case_sensitive() {
        assert!(smartcase_match("Downloads", "down"));
        assert!(!smartcase_match("downloads", "Down"));
        assert!(smartcase_match("Downloads", "Down"));
        assert!(!smartcase_match("anything", ""));
    }

    #[test]
    fn shift_types_capitals_and_symbols() {
        let (mut s, _) = Search::new(items(&["Kettle", "kettle", "my_file (2)"]));
        assert_eq!(
            typed(&mut s, "Ke"),
            SearchOutcome::Prompt {
                query: "Ke".into(),
                matches: vec![0],
                current: Some(0)
            }
        );
        let (mut s, _) = Search::new(items(&["my_file (2)"]));
        s.on_key(Key::Char {
            c: '-',
            shift: true,
        });
        s.on_key(Key::Char {
            c: '9',
            shift: true,
        });
        assert_eq!(s.query(), "_(");
    }

    #[test]
    fn enter_jumps_to_first_match_and_confirms() {
        let (mut s, _) = Search::new(items(&["x", "photo", "photos"]));
        typed(&mut s, "pho");
        assert_eq!(
            s.on_key(Key::Enter),
            SearchOutcome::Jump {
                id: 1,
                index: 0,
                total: 2
            }
        );
        assert!(s.confirmed());
        assert_eq!(s.query(), "pho");
    }

    #[test]
    fn enter_with_no_matches_clears() {
        let (mut s, _) = Search::new(items(&["x"]));
        typed(&mut s, "zz");
        assert_eq!(s.on_key(Key::Enter), SearchOutcome::Cleared);
    }

    #[test]
    fn backspace_on_empty_prompt_clears() {
        let (mut s, _) = Search::new(items(&["abc"]));
        typed(&mut s, "a");
        assert!(matches!(
            s.on_key(Key::Backspace),
            SearchOutcome::Prompt { .. }
        ));
        assert_eq!(s.on_key(Key::Backspace), SearchOutcome::Cleared);
    }

    #[test]
    fn next_and_prev_wrap() {
        let (mut s, _) = Search::new(items(&["ab", "x", "ab", "ab"]));
        typed(&mut s, "ab");
        s.on_key(Key::Enter);
        assert_eq!(
            s.next_match(),
            Some(SearchOutcome::Jump {
                id: 2,
                index: 1,
                total: 3
            })
        );
        assert_eq!(
            s.next_match(),
            Some(SearchOutcome::Jump {
                id: 3,
                index: 2,
                total: 3
            })
        );
        assert_eq!(
            s.next_match(),
            Some(SearchOutcome::Jump {
                id: 0,
                index: 0,
                total: 3
            })
        );
        assert_eq!(
            s.prev_match(),
            Some(SearchOutcome::Jump {
                id: 3,
                index: 2,
                total: 3
            })
        );
    }

    #[test]
    fn next_before_confirming_does_nothing() {
        let (mut s, _) = Search::new(items(&["ab"]));
        typed(&mut s, "a");
        assert_eq!(s.next_match(), None);
    }

    #[test]
    fn esc_clears() {
        let (mut s, _) = Search::new(items(&["ab"]));
        typed(&mut s, "a");
        assert_eq!(s.on_key(Key::Esc), SearchOutcome::Cleared);
    }

    #[test]
    fn item_lookup_by_id() {
        let (s, _) = Search::new(items(&["ab", "cd"]));
        assert_eq!(s.item(1).map(|i| i.text.as_str()), Some("cd"));
    }
}
