use crate::{Element, ElementId};

/// `n` unique, prefix-free labels over `alphabet`, shortest first (Vimium's expansion).
/// With fewer than two letters prefix-free labels run out, so at most `alphabet.len()` come back.
pub fn generate_labels(alphabet: &[char], n: usize) -> Vec<String> {
    if n == 0 || alphabet.is_empty() {
        return Vec::new();
    }
    if alphabet.len() < 2 {
        return alphabet.iter().take(n).map(|c| c.to_string()).collect();
    }
    let mut labels = vec![String::new()];
    let mut offset = 0;
    while labels.len() - offset < n || labels.len() == 1 {
        let prefix = labels[offset].clone();
        offset += 1;
        for c in alphabet {
            labels.push(format!("{prefix}{c}"));
        }
    }
    labels[offset..offset + n].to_vec()
}

/// Pairs each element with a label. Larger elements get the earlier (shorter) labels;
/// equal sizes go top-to-bottom, then left-to-right.
pub fn assign_labels(elements: &[Element], alphabet: &[char]) -> Vec<(String, ElementId)> {
    let mut order: Vec<&Element> = elements.iter().collect();
    order.sort_by(|a, b| {
        b.frame
            .area()
            .total_cmp(&a.frame.area())
            .then(a.frame.y.total_cmp(&b.frame.y))
            .then(a.frame.x.total_cmp(&b.frame.x))
    });
    generate_labels(alphabet, order.len())
        .into_iter()
        .zip(order)
        .map(|(l, e)| (l, e.id))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Element, ElementId, Rect, Role};

    fn el(id: u64, x: f64, y: f64, side: f64) -> Element {
        Element {
            id: ElementId(id),
            role: Role::Button,
            frame: Rect {
                x,
                y,
                w: side,
                h: side,
            },
            pressable: true,
        }
    }

    #[test]
    fn single_chars_when_enough() {
        assert_eq!(generate_labels(&['a', 's', 'd'], 3), vec!["a", "s", "d"]);
    }

    #[test]
    fn mixes_lengths_minimally() {
        let l = generate_labels(&['a', 's', 'd'], 5);
        assert_eq!(l.len(), 5);
        assert_eq!(l.iter().filter(|s| s.len() == 1).count(), 2);
    }

    #[test]
    fn zero_gives_empty() {
        assert!(generate_labels(&['a', 's'], 0).is_empty());
    }

    #[test]
    fn labels_unique_and_prefix_free_for_1000() {
        let a: Vec<char> = "asdfghjkl".chars().collect();
        let l = generate_labels(&a, 1000);
        assert_eq!(l.len(), 1000);
        for (i, x) in l.iter().enumerate() {
            for (j, y) in l.iter().enumerate() {
                if i != j {
                    assert!(!y.starts_with(x.as_str()), "{x} is a prefix of {y}");
                }
            }
        }
    }

    #[test]
    fn single_char_alphabet_does_not_hang() {
        assert_eq!(generate_labels(&['a'], 3), vec!["a"]);
    }

    #[test]
    fn bigger_element_gets_shorter_label() {
        let els = vec![
            el(1, 0., 0., 10.),
            el(2, 0., 20., 10.),
            el(3, 0., 40., 10.),
            el(4, 0., 60., 50.),
        ];
        let assigned = assign_labels(&els, &['a', 's', 'd']);
        let label_of = |id| {
            assigned
                .iter()
                .find(|(_, e)| *e == ElementId(id))
                .unwrap()
                .0
                .clone()
        };
        assert_eq!(label_of(4).len(), 1);
        assert_eq!(assigned.len(), 4);
    }

    #[test]
    fn equal_sizes_label_top_to_bottom_then_left_to_right() {
        let els = vec![el(1, 50., 0., 10.), el(2, 0., 30., 10.), el(3, 0., 0., 10.)];
        let assigned = assign_labels(&els, &['a', 's', 'd']);
        let order: Vec<u64> = assigned.iter().map(|(_, e)| e.0).collect();
        assert_eq!(order, vec![3, 1, 2]);
        assert_eq!(assigned[0].0, "a");
    }
}
