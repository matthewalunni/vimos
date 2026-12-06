use crate::{Element, ElementId, Key, Role, assign_labels};
use std::collections::HashMap;
use std::time::Duration;

/// Hint mode gives up after this long with no key press, so the keyboard can't get stuck.
pub const HINT_IDLE_TIMEOUT: Duration = Duration::from_secs(10);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Action {
    Activate,
    RightClick,
    Focus,
}

#[derive(Debug, PartialEq)]
pub enum HintOutcome {
    /// Still typing: show only the labels in `visible`, with `typed` highlighted.
    Continue {
        typed: String,
        visible: Vec<ElementId>,
    },
    Act {
        id: ElementId,
        action: Action,
    },
    Cancel,
}

pub struct HintMode {
    labels: Vec<(String, ElementId)>,
    roles: Vec<Role>,
    typed: String,
    /// Set once the mode has returned `Act` or `Cancel`; later keys only cancel.
    done: bool,
}

impl HintMode {
    pub fn new(elements: &[Element], alphabet: &[char]) -> (HintMode, HintOutcome) {
        let labels = assign_labels(elements, alphabet);
        let role_of: HashMap<ElementId, Role> = elements.iter().map(|e| (e.id, e.role)).collect();
        let roles = labels
            .iter()
            .map(|(_, id)| role_of.get(id).copied().unwrap_or(Role::Other))
            .collect();
        let done = labels.is_empty();
        let mode = HintMode {
            labels,
            roles,
            typed: String::new(),
            done,
        };
        let outcome = if mode.done {
            HintOutcome::Cancel
        } else {
            mode.progress()
        };
        (mode, outcome)
    }

    /// Labels in display order, shortest first.
    pub fn labels(&self) -> &[(String, ElementId)] {
        &self.labels
    }

    pub fn on_key(&mut self, key: Key) -> HintOutcome {
        if self.done {
            return HintOutcome::Cancel;
        }
        let outcome = self.handle(key);
        self.done = matches!(outcome, HintOutcome::Act { .. } | HintOutcome::Cancel);
        outcome
    }

    fn handle(&mut self, key: Key) -> HintOutcome {
        match key {
            Key::Esc => HintOutcome::Cancel,
            Key::Backspace => {
                self.typed.pop();
                self.progress()
            }
            Key::Char { c, shift } => {
                let candidate = format!("{}{}", self.typed, c.to_ascii_lowercase());
                if let Some(i) = self.labels.iter().position(|(l, _)| *l == candidate) {
                    let action = if shift {
                        Action::RightClick
                    } else if matches!(self.roles[i], Role::TextField | Role::TextArea) {
                        Action::Focus
                    } else {
                        Action::Activate
                    };
                    return HintOutcome::Act {
                        id: self.labels[i].1,
                        action,
                    };
                }
                if self.labels.iter().any(|(l, _)| l.starts_with(&candidate)) {
                    self.typed = candidate;
                }
                self.progress()
            }
            Key::Tab | Key::Enter | Key::Other => self.progress(),
        }
    }

    fn progress(&self) -> HintOutcome {
        let visible = self
            .labels
            .iter()
            .filter(|(l, _)| l.starts_with(&self.typed))
            .map(|(_, id)| *id)
            .collect();
        HintOutcome::Continue {
            typed: self.typed.clone(),
            visible,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Element, ElementId, Key, Rect, Role};

    fn abc() -> Vec<char> {
        vec!['a', 's', 'd']
    }
    fn el(id: u64, role: Role, side: f64) -> Element {
        Element {
            id: ElementId(id),
            role,
            frame: Rect {
                x: 0.,
                y: id as f64 * 100.,
                w: side,
                h: side,
            },
            pressable: true,
        }
    }
    fn ch(c: char) -> Key {
        Key::Char { c, shift: false }
    }
    fn all_ids(m: &HintMode) -> Vec<ElementId> {
        m.labels().iter().map(|(_, id)| *id).collect()
    }

    #[test]
    fn hint_mode_with_no_elements_cancels_immediately() {
        let (_, o) = HintMode::new(&[], &abc());
        assert_eq!(o, HintOutcome::Cancel);
    }

    #[test]
    fn starts_with_everything_visible() {
        let (m, o) = HintMode::new(&[el(1, Role::Button, 20.), el(2, Role::Link, 10.)], &abc());
        assert_eq!(
            o,
            HintOutcome::Continue {
                typed: String::new(),
                visible: all_ids(&m)
            }
        );
    }

    #[test]
    fn typing_full_label_activates() {
        let (mut m, _) = HintMode::new(
            &[el(1, Role::Button, 20.), el(2, Role::Button, 10.)],
            &abc(),
        );
        assert_eq!(
            m.on_key(ch('s')),
            HintOutcome::Act {
                id: ElementId(2),
                action: Action::Activate
            }
        );
    }

    #[test]
    fn text_field_gets_focus() {
        let (mut m, _) = HintMode::new(&[el(1, Role::TextField, 20.)], &abc());
        assert_eq!(
            m.on_key(ch('a')),
            HintOutcome::Act {
                id: ElementId(1),
                action: Action::Focus
            }
        );
    }

    #[test]
    fn shift_uppercase_char_right_clicks() {
        let (mut m, _) = HintMode::new(&[el(1, Role::Button, 20.)], &abc());
        assert_eq!(
            m.on_key(Key::Char {
                c: 'A',
                shift: true
            }),
            HintOutcome::Act {
                id: ElementId(1),
                action: Action::RightClick
            }
        );
    }

    #[test]
    fn prefix_narrows_visible() {
        let els = [
            el(1, Role::Button, 30.),
            el(2, Role::Button, 20.),
            el(3, Role::Button, 10.),
        ];
        let (mut m, _) = HintMode::new(&els, &['a', 's']);
        // labels by size: 1→"s", 2→"aa", 3→"as"
        assert_eq!(
            m.on_key(ch('a')),
            HintOutcome::Continue {
                typed: "a".into(),
                visible: vec![ElementId(2), ElementId(3)]
            }
        );
        assert_eq!(
            m.on_key(ch('s')),
            HintOutcome::Act {
                id: ElementId(3),
                action: Action::Activate
            }
        );
    }

    #[test]
    fn unmatched_key_is_ignored() {
        let (mut m, _) = HintMode::new(
            &[el(1, Role::Button, 20.), el(2, Role::Button, 10.)],
            &abc(),
        );
        assert_eq!(
            m.on_key(ch('z')),
            HintOutcome::Continue {
                typed: String::new(),
                visible: all_ids(&m)
            }
        );
    }

    #[test]
    fn backspace_on_empty_input_is_noop() {
        let (mut m, _) = HintMode::new(
            &[el(1, Role::Button, 20.), el(2, Role::Button, 10.)],
            &abc(),
        );
        assert_eq!(
            m.on_key(Key::Backspace),
            HintOutcome::Continue {
                typed: String::new(),
                visible: all_ids(&m)
            }
        );
    }

    #[test]
    fn backspace_widens_again() {
        let els = [
            el(1, Role::Button, 30.),
            el(2, Role::Button, 20.),
            el(3, Role::Button, 10.),
        ];
        let (mut m, _) = HintMode::new(&els, &['a', 's']);
        m.on_key(ch('a'));
        assert_eq!(
            m.on_key(Key::Backspace),
            HintOutcome::Continue {
                typed: String::new(),
                visible: all_ids(&m)
            }
        );
    }

    #[test]
    fn esc_cancels() {
        let (mut m, _) = HintMode::new(&[el(1, Role::Button, 20.)], &abc());
        assert_eq!(m.on_key(Key::Esc), HintOutcome::Cancel);
    }

    #[test]
    fn keys_after_cancel_or_act_do_nothing() {
        let (mut m, _) = HintMode::new(&[el(1, Role::Button, 20.)], &abc());
        assert_eq!(m.on_key(Key::Esc), HintOutcome::Cancel);
        assert_eq!(m.on_key(ch('a')), HintOutcome::Cancel);
        let (mut m, _) = HintMode::new(&[el(1, Role::Button, 20.)], &abc());
        assert!(matches!(m.on_key(ch('a')), HintOutcome::Act { .. }));
        assert_eq!(m.on_key(ch('a')), HintOutcome::Cancel);
    }

    #[test]
    fn empty_mode_stays_cancelled() {
        let (mut m, _) = HintMode::new(&[], &abc());
        assert_eq!(m.on_key(ch('a')), HintOutcome::Cancel);
    }

    #[test]
    fn idle_timeout_is_ten_seconds() {
        assert_eq!(HINT_IDLE_TIMEOUT, std::time::Duration::from_secs(10));
    }
}
