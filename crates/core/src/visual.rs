//! Visual mode: pick a start word, extend with vim motions, copy with `y`. It produces
//! mouse steps; the app draws the selection and copies its own text.
use crate::{
    Key, Point, Pos, Rect, TextGrid, VisualAction, VisualKeys, generate_labels, typed_char,
};

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum MouseStep {
    Down(Point),
    Drag(Point),
    Up(Point),
}

#[derive(Debug, PartialEq)]
pub enum VisualOutcome {
    /// Picking the start: show these labels, `typed` highlighted.
    Labels {
        labels: Vec<(Rect, String)>,
        typed: String,
    },
    /// Typing a `/` query: outline the matches.
    Prompt {
        query: String,
        matches: Vec<Rect>,
    },
    /// Send these steps; the cursor is now on `cursor`.
    Mouse {
        steps: Vec<MouseStep>,
        cursor: Rect,
        linewise: bool,
    },
    /// Send these steps, then copy, then exit.
    Yank {
        steps: Vec<MouseStep>,
    },
    /// Send these steps, then exit (after showing `message`, if any).
    Cancel {
        steps: Vec<MouseStep>,
        message: Option<String>,
    },
    Ignored,
}

const MOVED: &str = "text moved, selection cancelled";

enum Phase {
    Pick {
        labels: Vec<(String, Pos)>,
        typed: String,
    },
    Prompt {
        labels: Vec<(String, Pos)>,
        query: String,
    },
    Select {
        anchor: Pos,
        cursor: Pos,
        linewise: bool,
    },
    Done,
}

pub struct VisualMode {
    grid: TextGrid,
    start_linewise: bool,
    phase: Phase,
    /// Where the mouse went down, while it is down.
    held: Option<Point>,
    /// Where the last drag went.
    last: Point,
    keys: VisualKeys,
}

impl VisualMode {
    /// Starts by labelling every word; `linewise` starts in line selection (`V`).
    pub fn new(
        grid: TextGrid,
        alphabet: &[char],
        linewise: bool,
        keys: &VisualKeys,
    ) -> (VisualMode, VisualOutcome) {
        let starts = grid.word_starts();
        let labels: Vec<(String, Pos)> = generate_labels(alphabet, starts.len())
            .into_iter()
            .zip(starts)
            .collect();
        let empty = labels.is_empty();
        let mut mode = VisualMode {
            grid,
            start_linewise: linewise,
            phase: Phase::Pick {
                labels,
                typed: String::new(),
            },
            held: None,
            last: Point { x: 0., y: 0. },
            keys: keys.clone(),
        };
        if empty {
            mode.phase = Phase::Done;
            return (
                mode,
                VisualOutcome::Cancel {
                    steps: vec![],
                    message: None,
                },
            );
        }
        let out = mode.labels_outcome();
        (mode, out)
    }

    /// The key that copies the selection.
    pub fn copy_key(&self) -> Key {
        self.keys.get(VisualAction::Copy).first
    }

    pub fn held(&self) -> Option<Point> {
        self.held
    }

    /// Lets go of the mouse where it went down, so nothing new is selected.
    pub fn release(&mut self) -> Vec<MouseStep> {
        match self.held.take() {
            Some(p) => vec![MouseStep::Drag(p), MouseStep::Up(p)],
            None => vec![],
        }
    }

    /// Lets go of the mouse where the drag is now. For when a click of the user's ends
    /// the mode: their button is already down, and a drag back would move what they hit.
    pub fn release_in_place(&mut self) -> Vec<MouseStep> {
        match self.held.take() {
            Some(_) => vec![MouseStep::Up(self.last)],
            None => vec![],
        }
    }

    pub fn on_key(&mut self, key: Key) -> VisualOutcome {
        match std::mem::replace(&mut self.phase, Phase::Done) {
            Phase::Pick { labels, typed } => self.pick_key(labels, typed, key),
            Phase::Prompt { labels, query } => self.prompt_key(labels, query, key),
            Phase::Select {
                anchor,
                cursor,
                linewise,
            } => self.select_key(anchor, cursor, linewise, key),
            Phase::Done => VisualOutcome::Ignored,
        }
    }

    /// A fresh read of the screen. Follows the text if it scrolled (moving the labels
    /// while picking, the drag while selecting), or cancels if it can't be found.
    pub fn on_text(&mut self, grid: TextGrid) -> VisualOutcome {
        if matches!(self.phase, Phase::Pick { .. } | Phase::Prompt { .. }) {
            return self.pick_text(grid);
        }
        let Phase::Select {
            anchor,
            cursor,
            linewise,
        } = self.phase
        else {
            return VisualOutcome::Ignored;
        };
        let shifted = grid.offset_from(&self.grid).and_then(|delta| {
            let anchor_row = anchor
                .row
                .checked_add_signed(delta)
                .filter(|&r| r < grid.rows())?;
            let cursor_row = cursor
                .row
                .checked_add_signed(delta)
                .filter(|&r| r < grid.rows())?;
            Some((delta, anchor_row, cursor_row))
        });
        let Some((delta, anchor_row, cursor_row)) = shifted else {
            self.phase = Phase::Done;
            return VisualOutcome::Cancel {
                steps: self.release(),
                message: Some(MOVED.into()),
            };
        };
        if delta == 0 {
            // Keep the first read: the highlighted rows in this one may be misread.
            return VisualOutcome::Ignored;
        }
        self.grid = grid;
        let clamp = |row: usize, col: usize| Pos {
            row,
            col: col.min(self.grid.row_len(row).saturating_sub(1)),
        };
        let (anchor, cursor) = (clamp(anchor_row, anchor.col), clamp(cursor_row, cursor.col));
        self.held = Some(self.down_point(anchor, cursor, linewise));
        let to = self.cursor_point(anchor, cursor, linewise);
        self.last = to;
        self.phase = Phase::Select {
            anchor,
            cursor,
            linewise,
        };
        VisualOutcome::Mouse {
            steps: vec![MouseStep::Drag(to)],
            cursor: self.cell(cursor),
            linewise,
        }
    }

    /// While picking: shifts the labels with the text, so a label still means the word
    /// it was drawn on and the mouse goes down where that word is now.
    fn pick_text(&mut self, grid: TextGrid) -> VisualOutcome {
        let Some(delta) = grid.offset_from(&self.grid) else {
            self.phase = Phase::Done;
            return VisualOutcome::Cancel {
                steps: vec![],
                message: Some(MOVED.into()),
            };
        };
        if delta == 0 {
            return VisualOutcome::Ignored;
        }
        let shift = |labels: &mut Vec<(String, Pos)>| {
            labels.retain_mut(|(_, p)| {
                match p.row.checked_add_signed(delta).filter(|&r| r < grid.rows()) {
                    Some(row) => {
                        *p = Pos {
                            row,
                            col: p.col.min(grid.row_len(row).saturating_sub(1)),
                        };
                        true
                    }
                    None => false,
                }
            });
        };
        match &mut self.phase {
            Phase::Pick { labels, .. } | Phase::Prompt { labels, .. } => shift(labels),
            _ => {}
        }
        self.grid = grid;
        match &self.phase {
            Phase::Prompt { query, .. } => {
                let query = query.clone();
                let matches = self
                    .grid
                    .find(&query)
                    .into_iter()
                    .map(|p| self.cell(p))
                    .collect();
                VisualOutcome::Prompt { query, matches }
            }
            _ => self.labels_outcome(),
        }
    }

    fn pick_key(
        &mut self,
        labels: Vec<(String, Pos)>,
        mut typed: String,
        key: Key,
    ) -> VisualOutcome {
        match key {
            Key::Esc => VisualOutcome::Cancel {
                steps: vec![],
                message: None,
            },
            key if typed.is_empty() && self.keys.action_for(key) == Some(VisualAction::Search) => {
                self.phase = Phase::Prompt {
                    labels,
                    query: String::new(),
                };
                VisualOutcome::Prompt {
                    query: String::new(),
                    matches: vec![],
                }
            }
            Key::Char { c, .. } => {
                let candidate = format!("{typed}{}", c.to_ascii_lowercase());
                if let Some(&(_, at)) = labels.iter().find(|(l, _)| *l == candidate) {
                    return self.begin(at);
                }
                if labels.iter().any(|(l, _)| l.starts_with(&candidate)) {
                    typed = candidate;
                }
                self.phase = Phase::Pick { labels, typed };
                self.labels_outcome()
            }
            Key::Backspace => {
                typed.pop();
                self.phase = Phase::Pick { labels, typed };
                self.labels_outcome()
            }
            Key::Tab | Key::Enter | Key::Other => {
                self.phase = Phase::Pick { labels, typed };
                VisualOutcome::Ignored
            }
        }
    }

    fn prompt_key(
        &mut self,
        labels: Vec<(String, Pos)>,
        mut query: String,
        key: Key,
    ) -> VisualOutcome {
        match key {
            Key::Esc => {
                self.phase = Phase::Pick {
                    labels,
                    typed: String::new(),
                };
                return self.labels_outcome();
            }
            Key::Backspace if query.is_empty() => {
                self.phase = Phase::Pick {
                    labels,
                    typed: String::new(),
                };
                return self.labels_outcome();
            }
            Key::Backspace => {
                query.pop();
            }
            Key::Char { c, shift } => query.push(typed_char(c, shift)),
            Key::Enter => {
                if let Some(at) = self.grid.best_match(&query) {
                    return self.begin(at);
                }
            }
            Key::Tab | Key::Other => {}
        }
        let matches = self
            .grid
            .find(&query)
            .into_iter()
            .map(|p| self.cell(p))
            .collect();
        self.phase = Phase::Prompt {
            labels,
            query: query.clone(),
        };
        VisualOutcome::Prompt { query, matches }
    }

    fn select_key(&mut self, anchor: Pos, cursor: Pos, linewise: bool, key: Key) -> VisualOutcome {
        let g = &self.grid;
        let (next, lw) = match key {
            Key::Esc => {
                return VisualOutcome::Cancel {
                    steps: self.release(),
                    message: None,
                };
            }
            Key::Backspace | Key::Tab | Key::Enter | Key::Other | Key::Char { .. } => {
                match self.keys.action_for(key) {
                    Some(VisualAction::Left) => (g.left(cursor), linewise),
                    Some(VisualAction::Right) => (g.right(cursor), linewise),
                    Some(VisualAction::WordNext) => (g.word_next(cursor), linewise),
                    Some(VisualAction::WordPrev) => (g.word_prev(cursor), linewise),
                    Some(VisualAction::WordEnd) => (g.word_end(cursor), linewise),
                    Some(VisualAction::LineStart) => (g.line_start(cursor), linewise),
                    Some(VisualAction::LineEnd) => (g.line_end(cursor), linewise),
                    Some(VisualAction::Down) => (g.down(cursor), linewise),
                    Some(VisualAction::Up) => (g.up(cursor), linewise),
                    Some(VisualAction::Charwise) => (cursor, false),
                    Some(VisualAction::Linewise) => (cursor, true),
                    Some(VisualAction::Copy) => {
                        self.held = None;
                        return VisualOutcome::Yank {
                            steps: vec![MouseStep::Up(self.last)],
                        };
                    }
                    Some(VisualAction::Search) | None => (cursor, linewise),
                }
            }
        };
        self.phase = Phase::Select {
            anchor,
            cursor: next,
            linewise: lw,
        };
        if next == cursor && lw == linewise {
            return VisualOutcome::Ignored;
        }
        self.extend(anchor, next, lw)
    }

    /// Mouse down at `at` and drag over its first cell.
    fn begin(&mut self, at: Pos) -> VisualOutcome {
        let linewise = self.start_linewise;
        let down = self.down_point(at, at, linewise);
        let to = self.cursor_point(at, at, linewise);
        self.held = Some(down);
        self.last = to;
        self.phase = Phase::Select {
            anchor: at,
            cursor: at,
            linewise,
        };
        VisualOutcome::Mouse {
            steps: vec![MouseStep::Down(down), MouseStep::Drag(to)],
            cursor: self.cell(at),
            linewise,
        }
    }

    /// Drags to `cursor`. When the selection flips direction or kind, the mouse goes up
    /// and down again at the anchor's other edge, so the anchor stays selected as in vim.
    fn extend(&mut self, anchor: Pos, cursor: Pos, linewise: bool) -> VisualOutcome {
        let down = self.down_point(anchor, cursor, linewise);
        let to = self.cursor_point(anchor, cursor, linewise);
        let steps = if self.held == Some(down) {
            vec![MouseStep::Drag(to)]
        } else {
            vec![
                MouseStep::Up(self.last),
                MouseStep::Down(down),
                MouseStep::Drag(to),
            ]
        };
        self.held = Some(down);
        self.last = to;
        VisualOutcome::Mouse {
            steps,
            cursor: self.cell(cursor),
            linewise,
        }
    }

    /// Linewise presses go just inside the text's left and right edges: a drag past a
    /// row's last character selects to its end, and the window's own edges (where a
    /// press would grab the resize border) are never touched.
    fn line_edges(&self) -> (f64, f64) {
        let b = self.grid.text_bounds();
        (b.x + 1., b.x + b.w - 1.)
    }

    fn down_point(&self, anchor: Pos, cursor: Pos, linewise: bool) -> Point {
        if linewise {
            let (left, right) = self.line_edges();
            let y = self.row_mid(anchor.row);
            if cursor.row >= anchor.row {
                Point { x: left, y }
            } else {
                Point { x: right, y }
            }
        } else {
            let c = self.cell(anchor);
            let y = c.y + c.h / 2.;
            if cursor >= anchor {
                Point { x: c.x + 1., y }
            } else {
                Point {
                    x: c.x + c.w - 1.,
                    y,
                }
            }
        }
    }

    fn cursor_point(&self, anchor: Pos, cursor: Pos, linewise: bool) -> Point {
        if linewise {
            let (left, right) = self.line_edges();
            let y = self.row_mid(cursor.row);
            if cursor.row >= anchor.row {
                Point { x: right, y }
            } else {
                Point { x: left, y }
            }
        } else {
            let c = self.cell(cursor);
            let y = c.y + c.h / 2.;
            if cursor >= anchor {
                // On a row's last character, drag just past it: OCR's cells are guesses
                // in proportional fonts, and a point inside the last one can land on
                // its left half, which leaves it out.
                let last = cursor.col + 1 >= self.grid.row_len(cursor.row);
                let x = if last { c.x + c.w + 2. } else { c.x + c.w - 1. };
                Point { x, y }
            } else {
                Point { x: c.x + 1., y }
            }
        }
    }

    fn row_mid(&self, row: usize) -> f64 {
        let f = self.grid.row_frame(row);
        f.y + f.h / 2.
    }

    fn cell(&self, p: Pos) -> Rect {
        self.grid.cell(p).unwrap_or(Rect {
            x: 0.,
            y: 0.,
            w: 0.,
            h: 0.,
        })
    }

    fn labels_outcome(&self) -> VisualOutcome {
        let (labels, typed) = match &self.phase {
            Phase::Pick { labels, typed } => (labels, typed.clone()),
            Phase::Prompt { labels, .. } => (labels, String::new()),
            _ => return VisualOutcome::Ignored,
        };
        let shown = labels
            .iter()
            .filter(|(l, _)| l.starts_with(&typed))
            .map(|(l, p)| (self.cell(*p), l.clone()))
            .collect();
        VisualOutcome::Labels {
            labels: shown,
            typed,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Key, OcrLine, OcrWord, Point, Rect, TextGrid};

    const CW: f64 = 8.0;
    const CH: f64 = 16.0;

    fn mono(lines: &[&str]) -> TextGrid {
        TextGrid::new(
            lines
                .iter()
                .enumerate()
                .map(|(row, text)| {
                    let mut words = Vec::new();
                    let mut col = 0;
                    for token in text.split(' ') {
                        if !token.is_empty() {
                            let n = token.chars().count() as f64;
                            words.push(OcrWord {
                                text: token.into(),
                                frame: Rect {
                                    x: col as f64 * CW,
                                    y: row as f64 * CH,
                                    w: n * CW,
                                    h: CH,
                                },
                            });
                        }
                        col += token.chars().count() + 1;
                    }
                    OcrLine { words }
                })
                .collect(),
        )
    }

    fn key(c: char) -> Key {
        Key::Char { c, shift: false }
    }

    fn shifted(c: char) -> Key {
        Key::Char { c, shift: true }
    }

    /// Left edge + 1 of the cell at text column `col` on `row` (monospace, so the
    /// screen column is the text column, spaces included).
    fn left(row: usize, text_col: usize) -> Point {
        Point {
            x: text_col as f64 * CW + 1.,
            y: row as f64 * CH + CH / 2.,
        }
    }

    fn right(row: usize, text_col: usize) -> Point {
        Point {
            x: (text_col + 1) as f64 * CW - 1.,
            y: row as f64 * CH + CH / 2.,
        }
    }

    /// Just past the right edge of the cell at `text_col`: where a forward drag ends on
    /// a row's last character.
    fn past(row: usize, text_col: usize) -> Point {
        Point {
            x: (text_col + 1) as f64 * CW + 2.,
            y: row as f64 * CH + CH / 2.,
        }
    }

    #[test]
    fn enter_in_prompt_takes_the_closest_match_not_the_first() {
        let (mut m, _) = VisualMode::new(
            mono(&["visuel", "the visual mode"]),
            &ABC,
            false,
            &Default::default(),
        );
        m.on_key(key('/'));
        for c in "visual".chars() {
            m.on_key(key(c));
        }
        assert_eq!(
            m.on_key(Key::Enter),
            VisualOutcome::Mouse {
                steps: vec![MouseStep::Down(left(1, 4)), MouseStep::Drag(right(1, 4))],
                cursor: cell(1, 4),
                linewise: false
            }
        );
    }

    fn cell(row: usize, text_col: usize) -> Rect {
        Rect {
            x: text_col as f64 * CW,
            y: row as f64 * CH,
            w: CW,
            h: CH,
        }
    }

    const ABC: [char; 3] = ['a', 's', 'd'];

    /// Grid "ab cde" / "fghij", started with the label on "cde" (row 0, text col 3).
    fn on_cde() -> VisualMode {
        let (mut m, _) =
            VisualMode::new(mono(&["ab cde", "fghij"]), &ABC, false, &Default::default());
        m.on_key(key('s'));
        m
    }

    #[test]
    fn starts_with_labels_on_words() {
        let (_, out) =
            VisualMode::new(mono(&["ab cde", "fghij"]), &ABC, false, &Default::default());
        assert_eq!(
            out,
            VisualOutcome::Labels {
                labels: vec![
                    (cell(0, 0), "a".into()),
                    (cell(0, 3), "s".into()),
                    (cell(1, 0), "d".into())
                ],
                typed: String::new()
            }
        );
    }

    #[test]
    fn label_presses_mouse_at_word() {
        let (mut m, _) =
            VisualMode::new(mono(&["ab cde", "fghij"]), &ABC, false, &Default::default());
        assert_eq!(
            m.on_key(key('s')),
            VisualOutcome::Mouse {
                steps: vec![MouseStep::Down(left(0, 3)), MouseStep::Drag(right(0, 3))],
                cursor: cell(0, 3),
                linewise: false
            }
        );
        assert_eq!(m.held(), Some(left(0, 3)));
    }

    #[test]
    fn l_drags_one_cell_right() {
        let mut m = on_cde();
        assert_eq!(
            m.on_key(key('l')),
            VisualOutcome::Mouse {
                steps: vec![MouseStep::Drag(right(0, 4))],
                cursor: cell(0, 4),
                linewise: false
            }
        );
    }

    #[test]
    fn backward_selection_uses_left_edges() {
        // Going left of the anchor presses again at the anchor's right edge, so the
        // anchor character stays selected (vim includes it), and drags to the left edge.
        let mut m = on_cde();
        assert_eq!(
            m.on_key(key('b')),
            VisualOutcome::Mouse {
                steps: vec![
                    MouseStep::Up(right(0, 3)),
                    MouseStep::Down(right(0, 3)),
                    MouseStep::Drag(left(0, 0))
                ],
                cursor: cell(0, 0),
                linewise: false
            }
        );
        assert_eq!(m.held(), Some(right(0, 3)));
        // Still before the anchor: a plain drag.
        assert_eq!(
            m.on_key(key('e')),
            VisualOutcome::Mouse {
                steps: vec![MouseStep::Drag(left(0, 1))],
                cursor: cell(0, 1),
                linewise: false
            }
        );
        // Back onto the anchor: press again at its left edge.
        assert_eq!(
            m.on_key(key('w')),
            VisualOutcome::Mouse {
                steps: vec![
                    MouseStep::Up(left(0, 1)),
                    MouseStep::Down(left(0, 3)),
                    MouseStep::Drag(right(0, 3))
                ],
                cursor: cell(0, 3),
                linewise: false
            }
        );
    }

    #[test]
    fn y_releases_then_yanks() {
        let mut m = on_cde();
        m.on_key(key('l'));
        assert_eq!(
            m.on_key(key('y')),
            VisualOutcome::Yank {
                steps: vec![MouseStep::Up(right(0, 4))]
            }
        );
        assert_eq!(m.held(), None);
        assert_eq!(m.on_key(key('l')), VisualOutcome::Ignored);
    }

    #[test]
    fn y_without_motion_selects_one_char() {
        let mut m = on_cde();
        assert_eq!(
            m.on_key(key('y')),
            VisualOutcome::Yank {
                steps: vec![MouseStep::Up(right(0, 3))]
            }
        );
    }

    #[test]
    fn esc_releases_at_anchor() {
        let mut m = on_cde();
        m.on_key(key('l'));
        assert_eq!(
            m.on_key(Key::Esc),
            VisualOutcome::Cancel {
                steps: vec![MouseStep::Drag(left(0, 3)), MouseStep::Up(left(0, 3))],
                message: None
            }
        );
        assert_eq!(m.held(), None);
        assert_eq!(m.release(), vec![]);
    }

    #[test]
    fn toggle_linewise_represses() {
        let mut m = on_cde();
        m.on_key(key('j'));
        let row_mid = |row: usize| row as f64 * CH + CH / 2.;
        assert_eq!(
            m.on_key(shifted('v')),
            VisualOutcome::Mouse {
                // Inside the text's left and right edges (x 0..48), never at the window's
                // edges, where a press would grab the resize border.
                steps: vec![
                    MouseStep::Up(right(1, 3)),
                    MouseStep::Down(Point {
                        x: 1.,
                        y: row_mid(0)
                    }),
                    MouseStep::Drag(Point {
                        x: 47.,
                        y: row_mid(1)
                    }),
                ],
                cursor: cell(1, 3),
                linewise: true
            }
        );
        // `v` goes back to characters.
        assert_eq!(
            m.on_key(key('v')),
            VisualOutcome::Mouse {
                steps: vec![
                    MouseStep::Up(Point {
                        x: 47.,
                        y: row_mid(1)
                    }),
                    MouseStep::Down(left(0, 3)),
                    MouseStep::Drag(right(1, 3))
                ],
                cursor: cell(1, 3),
                linewise: false
            }
        );
    }

    #[test]
    fn linewise_start_from_scroll_mode() {
        let (mut m, _) =
            VisualMode::new(mono(&["ab cde", "fghij"]), &ABC, true, &Default::default());
        assert_eq!(
            m.on_key(key('d')),
            VisualOutcome::Mouse {
                steps: vec![
                    MouseStep::Down(Point { x: 1., y: 24. }),
                    MouseStep::Drag(Point { x: 47., y: 24. })
                ],
                cursor: cell(1, 0),
                linewise: true
            }
        );
    }

    #[test]
    fn dollar_is_shift_4_and_drags_past_the_last_character() {
        let mut m = on_cde();
        assert_eq!(
            m.on_key(shifted('4')),
            VisualOutcome::Mouse {
                steps: vec![MouseStep::Drag(past(0, 5))],
                cursor: cell(0, 5),
                linewise: false
            }
        );
    }

    #[test]
    fn slash_enter_starts_at_fuzzy_match() {
        let (mut m, _) =
            VisualMode::new(mono(&["ab cde", "fghij"]), &ABC, false, &Default::default());
        assert_eq!(
            m.on_key(key('/')),
            VisualOutcome::Prompt {
                query: String::new(),
                matches: vec![]
            }
        );
        m.on_key(key('g'));
        m.on_key(key('h'));
        assert_eq!(
            m.on_key(key('i')),
            VisualOutcome::Prompt {
                query: "ghi".into(),
                matches: vec![cell(1, 1)]
            }
        );
        assert_eq!(
            m.on_key(Key::Enter),
            VisualOutcome::Mouse {
                steps: vec![MouseStep::Down(left(1, 1)), MouseStep::Drag(right(1, 1))],
                cursor: cell(1, 1),
                linewise: false
            }
        );
    }

    #[test]
    fn esc_in_prompt_returns_to_labels() {
        let (mut m, _) = VisualMode::new(mono(&["ab"]), &ABC, false, &Default::default());
        m.on_key(key('/'));
        assert_eq!(
            m.on_key(Key::Esc),
            VisualOutcome::Labels {
                labels: vec![(cell(0, 0), "a".into())],
                typed: String::new()
            }
        );
    }

    #[test]
    fn empty_grid_cancels_without_mouse() {
        let (m, out) = VisualMode::new(TextGrid::default(), &ABC, false, &Default::default());
        assert_eq!(
            out,
            VisualOutcome::Cancel {
                steps: vec![],
                message: None
            }
        );
        assert_eq!(m.held(), None);
    }

    #[test]
    fn on_text_follows_scrolled_rows() {
        let mut m = on_cde();
        m.on_key(key('l'));
        assert_eq!(
            m.on_text(mono(&["ab cde", "fghij"])),
            VisualOutcome::Ignored
        );
        // Output arrived above: everything moved down one row.
        assert_eq!(
            m.on_text(mono(&["new line", "ab cde", "fghij"])),
            VisualOutcome::Mouse {
                steps: vec![MouseStep::Drag(right(1, 4))],
                cursor: cell(1, 4),
                linewise: false
            }
        );
        assert_eq!(m.held(), Some(left(1, 3)));
    }

    #[test]
    fn anchor_scrolled_off_cancels() {
        let mut m = on_cde();
        assert_eq!(
            m.on_text(mono(&["fghij", "more"])),
            VisualOutcome::Cancel {
                steps: vec![MouseStep::Drag(left(0, 3)), MouseStep::Up(left(0, 3))],
                message: Some("text moved, selection cancelled".into())
            }
        );
        assert_eq!(m.held(), None);
    }

    #[test]
    fn on_text_ignores_a_misread_highlighted_row() {
        let nine = ['a', 's', 'd', 'f', 'g', 'h', 'j', 'k', 'l'];
        let (mut m, _) = VisualMode::new(
            mono(&["ab cde", "fghij", "klmno", "pqrst"]),
            &nine,
            false,
            &Default::default(),
        );
        m.on_key(key('s'));
        m.on_key(key('j'));
        // The selected rows read badly while highlighted; nothing scrolled.
        assert_eq!(
            m.on_text(mono(&["@b c#e", "f9h!j", "klmno", "pqrst"])),
            VisualOutcome::Ignored
        );
        assert_eq!(
            m.on_key(key('l')),
            VisualOutcome::Mouse {
                // "fghij" ends at col 4, so the drag goes just past it.
                steps: vec![MouseStep::Drag(past(1, 4))],
                cursor: cell(1, 4),
                linewise: false
            }
        );
    }

    #[test]
    fn pick_phase_follows_scrolling() {
        let nine = ['a', 's', 'd', 'f', 'g', 'h', 'j', 'k', 'l'];
        let (mut m, _) = VisualMode::new(
            mono(&["ab cde", "fghij", "klmno"]),
            &nine,
            false,
            &Default::default(),
        );
        // A line printed above while the user reads the labels: everything moved down.
        let out = m.on_text(mono(&["new", "ab cde", "fghij", "klmno"]));
        let VisualOutcome::Labels { labels, .. } = out else {
            panic!("expected a redraw, got {out:?}")
        };
        assert_eq!(labels[1], (cell(1, 3), "s".into()));
        // The label still means "cde", now on row 1.
        assert_eq!(
            m.on_key(key('s')),
            VisualOutcome::Mouse {
                steps: vec![MouseStep::Down(left(1, 3)), MouseStep::Drag(right(1, 3))],
                cursor: cell(1, 3),
                linewise: false
            }
        );
    }

    #[test]
    fn pick_phase_cancels_when_text_is_gone() {
        let (mut m, _) = VisualMode::new(mono(&["ab cde"]), &ABC, false, &Default::default());
        assert_eq!(
            m.on_text(TextGrid::default()),
            VisualOutcome::Cancel {
                steps: vec![],
                message: Some("text moved, selection cancelled".into())
            }
        );
    }

    #[test]
    fn release_in_place_only_lifts() {
        let mut m = on_cde();
        m.on_key(key('l'));
        assert_eq!(m.release_in_place(), vec![MouseStep::Up(right(0, 4))]);
        assert_eq!(m.held(), None);
        assert_eq!(m.release_in_place(), vec![]);
    }

    #[test]
    fn remapped_copy_key_yanks() {
        let mut keys = VisualKeys::default();
        keys.set(VisualAction::Copy, crate::parse_binding("c").unwrap());
        let (mut m, _) = VisualMode::new(mono(&["ab cde", "fghij"]), &ABC, false, &keys);
        m.on_key(key('a'));
        assert_eq!(m.copy_key(), key('c'));
        assert_eq!(m.on_key(key('y')), VisualOutcome::Ignored);
        assert!(matches!(m.on_key(key('c')), VisualOutcome::Yank { .. }));
    }
}
