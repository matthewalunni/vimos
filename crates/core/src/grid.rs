//! Grid mode: split an area 3×3, zoom with a letter, click the centre with Space.
use crate::{GridAction, GridKeys, Key, Rect};

/// Row-major from the top-left: q w e / a s d / z x c.
pub const GRID_KEYS: [char; 9] = ['q', 'w', 'e', 'a', 's', 'd', 'z', 'x', 'c'];
/// Don't zoom into cells narrower or shorter than this.
pub const MIN_CELL: f64 = 6.0;

#[derive(Debug, PartialEq)]
pub enum GridOutcome {
    Show {
        area: Rect,
        cells: Vec<(Rect, char)>,
    },
    Click {
        x: f64,
        y: f64,
        right: bool,
    },
    Cancel,
}

pub struct GridMode {
    /// Zoom levels; the last is the current area. Never empty.
    stack: Vec<Rect>,
    done: bool,
    keys: GridKeys,
}

fn cells(area: Rect, letters: &[char; 9]) -> Vec<(Rect, char)> {
    let (w, h) = (area.w / 3.0, area.h / 3.0);
    letters
        .iter()
        .enumerate()
        .map(|(i, &k)| {
            (
                Rect {
                    x: area.x + (i % 3) as f64 * w,
                    y: area.y + (i / 3) as f64 * h,
                    w,
                    h,
                },
                k,
            )
        })
        .collect()
}

impl GridMode {
    pub fn new(area: Rect, keys: &GridKeys) -> (GridMode, GridOutcome) {
        let grid = GridMode {
            stack: vec![area],
            done: false,
            keys: keys.clone(),
        };
        let outcome = grid.show();
        (grid, outcome)
    }

    pub fn on_key(&mut self, key: Key) -> GridOutcome {
        if self.done {
            return GridOutcome::Cancel;
        }
        let area = *self.stack.last().expect("grid stack is never empty");
        match key {
            Key::Esc => {
                self.done = true;
                GridOutcome::Cancel
            }
            _ => {
                let bound = self.keys.actions.get(GridAction::Click).first;
                if let (Key::Char { c, shift: true }, Key::Char { c: bc, .. }) = (key, bound)
                    && c == bc
                    && !matches!(bound, Key::Char { shift: true, .. })
                {
                    return self.click(area, true);
                }
                match self.keys.actions.action_for(key) {
                    Some(GridAction::Click) => self.click(area, false),
                    Some(GridAction::ZoomOut) => {
                        if self.stack.len() > 1 {
                            self.stack.pop();
                        }
                        self.show()
                    }
                    None => {
                        if let Key::Char { c, .. } = key {
                            let c = c.to_ascii_lowercase();
                            let found = cells(area, &self.keys.cells)
                                .into_iter()
                                .find(|(_, k)| *k == c);
                            if let Some((cell, _)) = found {
                                self.push_if_big(cell);
                            }
                        }
                        self.show()
                    }
                }
            }
        }
    }

    fn click(&mut self, area: Rect, right: bool) -> GridOutcome {
        self.done = true;
        GridOutcome::Click {
            x: area.x + area.w / 2.0,
            y: area.y + area.h / 2.0,
            right,
        }
    }

    fn push_if_big(&mut self, cell: Rect) {
        if cell.w >= MIN_CELL && cell.h >= MIN_CELL {
            self.stack.push(cell);
        }
    }

    fn show(&self) -> GridOutcome {
        let area = *self.stack.last().expect("grid stack is never empty");
        GridOutcome::Show {
            area,
            cells: cells(area, &self.keys.cells),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Key, Rect, parse_binding};

    const AREA: Rect = Rect {
        x: 0.,
        y: 0.,
        w: 900.,
        h: 600.,
    };
    fn ch(c: char) -> Key {
        Key::Char { c, shift: false }
    }
    fn cells(o: &GridOutcome) -> Vec<(Rect, char)> {
        match o {
            GridOutcome::Show { cells, .. } => cells.clone(),
            other => panic!("expected Show, got {other:?}"),
        }
    }

    #[test]
    fn starts_with_nine_lettered_cells() {
        let (_, o) = GridMode::new(AREA, &Default::default());
        let c = cells(&o);
        assert_eq!(c.len(), 9);
        assert_eq!(
            c[0],
            (
                Rect {
                    x: 0.,
                    y: 0.,
                    w: 300.,
                    h: 200.
                },
                'q'
            )
        );
        assert_eq!(
            c[4],
            (
                Rect {
                    x: 300.,
                    y: 200.,
                    w: 300.,
                    h: 200.
                },
                's'
            )
        );
        assert_eq!(
            c[8],
            (
                Rect {
                    x: 600.,
                    y: 400.,
                    w: 300.,
                    h: 200.
                },
                'c'
            )
        );
    }

    #[test]
    fn key_zooms_into_its_cell() {
        let (mut g, _) = GridMode::new(AREA, &Default::default());
        let o = g.on_key(ch('d'));
        assert!(matches!(
            o,
            GridOutcome::Show {
                area: Rect {
                    x: 600.,
                    y: 200.,
                    w: 300.,
                    h: 200.
                },
                ..
            }
        ));
        assert_eq!(
            cells(&o)[0].0,
            Rect {
                x: 600.,
                y: 200.,
                w: 100.,
                h: 200. / 3.
            }
        );
    }

    #[test]
    fn backspace_zooms_out() {
        let (mut g, _) = GridMode::new(AREA, &Default::default());
        g.on_key(ch('d'));
        assert!(matches!(
            g.on_key(Key::Backspace),
            GridOutcome::Show { area: AREA, .. }
        ));
        assert!(matches!(
            g.on_key(Key::Backspace),
            GridOutcome::Show { area: AREA, .. }
        ));
    }

    #[test]
    fn space_clicks_centre_shift_right_clicks() {
        let (mut g, _) = GridMode::new(AREA, &Default::default());
        g.on_key(ch('s'));
        assert_eq!(
            g.on_key(ch(' ')),
            GridOutcome::Click {
                x: 450.,
                y: 300.,
                right: false
            }
        );
        let (mut g, _) = GridMode::new(AREA, &Default::default());
        assert_eq!(
            g.on_key(Key::Char {
                c: ' ',
                shift: true
            }),
            GridOutcome::Click {
                x: 450.,
                y: 300.,
                right: true
            }
        );
    }

    #[test]
    fn zoom_stops_at_tiny_cells() {
        let (mut g, _) = GridMode::new(
            Rect {
                x: 0.,
                y: 0.,
                w: 30.,
                h: 30.,
            },
            &Default::default(),
        );
        assert!(matches!(
            g.on_key(ch('q')),
            GridOutcome::Show {
                area: Rect { w: 10., .. },
                ..
            }
        ));
        // The next cells would be 3.3 pt wide, under MIN_CELL: stay put.
        assert!(matches!(
            g.on_key(ch('q')),
            GridOutcome::Show {
                area: Rect { w: 10., .. },
                ..
            }
        ));
    }

    #[test]
    fn keys_after_click_cancel() {
        let (mut g, _) = GridMode::new(AREA, &Default::default());
        g.on_key(ch(' '));
        assert_eq!(g.on_key(ch('q')), GridOutcome::Cancel);
        let (mut g, _) = GridMode::new(AREA, &Default::default());
        assert_eq!(g.on_key(Key::Esc), GridOutcome::Cancel);
        assert_eq!(g.on_key(ch('q')), GridOutcome::Cancel);
    }

    #[test]
    fn other_keys_are_ignored() {
        let (mut g, _) = GridMode::new(AREA, &Default::default());
        assert!(matches!(
            g.on_key(ch('p')),
            GridOutcome::Show { area: AREA, .. }
        ));
    }

    #[test]
    fn custom_cells_and_click_key() {
        let mut keys = GridKeys {
            cells: ['u', 'i', 'o', 'j', 'k', 'l', 'm', ',', '.'],
            ..Default::default()
        };
        keys.actions
            .set(GridAction::Click, parse_binding("enter").unwrap());
        let (mut g, o) = GridMode::new(AREA, &keys);
        assert_eq!(cells(&o)[0].1, 'u');
        assert!(matches!(
            g.on_key(Key::Enter),
            GridOutcome::Click { right: false, .. }
        ));
    }
}
