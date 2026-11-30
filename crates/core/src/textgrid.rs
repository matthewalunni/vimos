//! Text read off the screen by OCR, as rows of character cells with screen positions.
//! Visual mode moves a cursor over these cells; only positions matter, since the app
//! itself copies the text.
use crate::Rect;

/// One word as OCR read it, with its frame in screen points.
#[derive(Clone, Debug, PartialEq)]
pub struct OcrWord {
    pub text: String,
    pub frame: Rect,
}

/// One line of OCR output, words in any order.
#[derive(Clone, Debug, PartialEq, Default)]
pub struct OcrLine {
    pub words: Vec<OcrWord>,
}

/// A cell in the grid: `col` counts the row's non-space characters.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Pos {
    pub row: usize,
    pub col: usize,
}

#[derive(Clone, Debug)]
struct Row {
    cells: Vec<Rect>,
    /// `[start, end)` cell ranges, one per word, in order.
    words: Vec<(usize, usize)>,
    text: String,
    frame: Rect,
}

#[derive(Clone, Debug, Default)]
pub struct TextGrid {
    rows: Vec<Row>,
}

impl TextGrid {
    /// Rows sorted by top edge, words by x. Each word's characters split its width
    /// evenly (exact for a terminal's monospace font); spaces split words but get no cell.
    pub fn new(lines: Vec<OcrLine>) -> TextGrid {
        let mut rows: Vec<Row> = lines.into_iter().filter_map(build_row).collect();
        rows.sort_by(|a, b| a.frame.y.total_cmp(&b.frame.y));
        TextGrid { rows }
    }

    pub fn is_empty(&self) -> bool {
        self.rows.is_empty()
    }

    pub fn rows(&self) -> usize {
        self.rows.len()
    }

    pub fn row_len(&self, row: usize) -> usize {
        self.rows.get(row).map_or(0, |r| r.cells.len())
    }

    pub fn cell(&self, p: Pos) -> Option<Rect> {
        self.rows.get(p.row)?.cells.get(p.col).copied()
    }

    /// The row's words joined by single spaces.
    pub fn row_text(&self, row: usize) -> String {
        self.rows.get(row).map_or_else(String::new, |r| r.text.clone())
    }

    pub fn row_frame(&self, row: usize) -> Rect {
        self.rows.get(row).map_or(Rect { x: 0., y: 0., w: 0., h: 0. }, |r| r.frame)
    }

    /// The first cell of every word, in document order.
    pub fn word_starts(&self) -> Vec<Pos> {
        self.rows
            .iter()
            .enumerate()
            .flat_map(|(row, r)| r.words.iter().map(move |&(col, _)| Pos { row, col }))
            .collect()
    }

    /// The start of each row's best fuzzy match for `query`, in document order.
    pub fn find(&self, query: &str) -> Vec<Pos> {
        (0..self.rows.len())
            .filter_map(|row| fuzzy_distance(&self.rows[row].text, query).map(|(col, _)| Pos { row, col }))
            .collect()
    }

    /// The row whose text is within 2 edits of `text` (whitespace ignored), nearest
    /// `near`; the earlier row on a tie. Finds a row again after the screen scrolled.
    pub fn find_row(&self, text: &str, near: usize) -> Option<usize> {
        let want: Vec<char> = text.chars().filter(|c| !c.is_whitespace()).collect();
        (0..self.rows.len())
            .filter(|&row| {
                let have: Vec<char> = self.rows[row].text.chars().filter(|c| !c.is_whitespace()).collect();
                levenshtein(&have, &want) <= 2
            })
            .min_by_key(|&row| row.abs_diff(near))
    }

    pub fn left(&self, p: Pos) -> Pos {
        Pos { row: p.row, col: p.col.saturating_sub(1) }
    }

    pub fn right(&self, p: Pos) -> Pos {
        Pos { row: p.row, col: (p.col + 1).min(self.row_len(p.row).saturating_sub(1)) }
    }

    /// `w`: the next word's first cell, on this row or a later one.
    pub fn word_next(&self, p: Pos) -> Pos {
        self.word_starts().into_iter().find(|&s| s > p).unwrap_or(p)
    }

    /// `b`: the start of the word under or before `p`, if `p` is past it; else the previous word's.
    pub fn word_prev(&self, p: Pos) -> Pos {
        self.word_starts().into_iter().rev().find(|&s| s < p).unwrap_or(p)
    }

    /// `e`: the last cell of this word if `p` is before it, else of the next word.
    pub fn word_end(&self, p: Pos) -> Pos {
        self.rows
            .iter()
            .enumerate()
            .flat_map(|(row, r)| r.words.iter().map(move |&(_, end)| Pos { row, col: end - 1 }))
            .find(|&e| e > p)
            .unwrap_or(p)
    }

    pub fn line_start(&self, p: Pos) -> Pos {
        Pos { row: p.row, col: 0 }
    }

    pub fn line_end(&self, p: Pos) -> Pos {
        Pos { row: p.row, col: self.row_len(p.row).saturating_sub(1) }
    }

    pub fn up(&self, p: Pos) -> Pos {
        if p.row == 0 { p } else { self.nearest_in(p, p.row - 1) }
    }

    pub fn down(&self, p: Pos) -> Pos {
        if p.row + 1 >= self.rows.len() { p } else { self.nearest_in(p, p.row + 1) }
    }

    /// The cell on `row` whose centre x is nearest `p`'s; the earlier one on a tie.
    fn nearest_in(&self, p: Pos, row: usize) -> Pos {
        let Some(from) = self.cell(p) else { return Pos { row, col: 0 } };
        let x = from.x + from.w / 2.0;
        let mut best = (0, f64::INFINITY);
        for (col, c) in self.rows[row].cells.iter().enumerate() {
            let d = (c.x + c.w / 2.0 - x).abs();
            if d < best.1 {
                best = (col, d);
            }
        }
        Pos { row, col: best.0 }
    }
}

/// Edits allowed for a query of `len` characters (whitespace excluded).
fn allowed_edits(len: usize) -> usize {
    match len {
        0..=2 => 0,
        3..=5 => 1,
        _ => 2,
    }
}

/// Approximate substring search (Sellers): the best match of `needle` anywhere in
/// `hay`, as `(start, edits)`, or `None` past the allowed edits. Whitespace is removed
/// from both first, so `start` indexes `hay`'s non-space characters, which are a
/// row's cells. Smartcase: case-insensitive unless `needle` has a capital.
pub fn fuzzy_distance(hay: &str, needle: &str) -> Option<(usize, usize)> {
    let fold = !needle.chars().any(char::is_uppercase);
    let prep = |t: &str| -> Vec<char> {
        t.chars().filter(|c| !c.is_whitespace()).flat_map(|c| if fold { c.to_lowercase().collect::<Vec<_>>() } else { vec![c] }).collect()
    };
    let (h, n) = (prep(hay), prep(needle));
    if n.is_empty() {
        return None;
    }
    let k = allowed_edits(n.len());
    // prev[j] = (edits, start) for needle[..i] ending at hay[..j]; a match may start anywhere.
    let mut prev: Vec<(usize, usize)> = (0..=h.len()).map(|j| (0, j)).collect();
    for (i, &nc) in n.iter().enumerate() {
        let mut cur = vec![(i + 1, 0); h.len() + 1];
        for j in 1..=h.len() {
            let sub = (prev[j - 1].0 + usize::from(h[j - 1] != nc), prev[j - 1].1);
            let del = (prev[j].0 + 1, prev[j].1);
            let ins = (cur[j - 1].0 + 1, cur[j - 1].1);
            cur[j] = [sub, del, ins].into_iter().min_by_key(|&(e, start)| (e, start)).unwrap();
        }
        prev = cur;
    }
    prev.iter().skip(1).map(|&(e, start)| (start, e)).filter(|&(_, e)| e <= k).min_by_key(|&(start, e)| (e, start))
}

fn levenshtein(a: &[char], b: &[char]) -> usize {
    let mut prev: Vec<usize> = (0..=b.len()).collect();
    for (i, ca) in a.iter().enumerate() {
        let mut cur = vec![i + 1; b.len() + 1];
        for (j, cb) in b.iter().enumerate() {
            cur[j + 1] = (prev[j] + usize::from(ca != cb)).min(prev[j + 1] + 1).min(cur[j] + 1);
        }
        prev = cur;
    }
    prev[b.len()]
}

fn build_row(mut line: OcrLine) -> Option<Row> {
    line.words.sort_by(|a, b| a.frame.x.total_cmp(&b.frame.x));
    let mut row = Row { cells: Vec::new(), words: Vec::new(), text: String::new(), frame: Rect { x: 0., y: 0., w: 0., h: 0. } };
    let mut texts: Vec<String> = Vec::new();
    let mut frame: Option<Rect> = None;
    for word in &line.words {
        let chars: Vec<char> = word.text.chars().collect();
        if chars.is_empty() {
            continue;
        }
        let cw = word.frame.w / chars.len() as f64;
        let mut start: Option<usize> = None;
        for (i, ch) in chars.iter().enumerate() {
            if ch.is_whitespace() {
                if let Some(s) = start.take() {
                    row.words.push((s, row.cells.len()));
                }
                continue;
            }
            start.get_or_insert(row.cells.len());
            row.cells.push(Rect { x: word.frame.x + cw * i as f64, y: word.frame.y, w: cw, h: word.frame.h });
        }
        if let Some(s) = start {
            row.words.push((s, row.cells.len()));
        }
        texts.extend(word.text.split_whitespace().map(String::from));
        frame = Some(match frame {
            None => word.frame,
            Some(f) => union(f, word.frame),
        });
    }
    row.text = texts.join(" ");
    row.frame = frame?;
    (!row.cells.is_empty()).then_some(row)
}

fn union(a: Rect, b: Rect) -> Rect {
    let x = a.x.min(b.x);
    let y = a.y.min(b.y);
    Rect { x, y, w: (a.x + a.w).max(b.x + b.w) - x, h: (a.y + a.h).max(b.y + b.h) - y }
}

#[cfg(test)]
mod tests {
    use super::*;

    const CW: f64 = 8.0;
    const CH: f64 = 16.0;

    /// One OCR line per `(text, row)`: each space-separated token becomes a word placed
    /// on a monospace grid of 8×16 pt cells, at its column in `text`.
    fn mono(lines: &[(&str, usize)]) -> Vec<OcrLine> {
        lines
            .iter()
            .map(|&(text, row)| {
                let mut words = Vec::new();
                let mut col = 0;
                for token in text.split(' ') {
                    if !token.is_empty() {
                        let n = token.chars().count() as f64;
                        words.push(OcrWord { text: token.into(), frame: Rect { x: col as f64 * CW, y: row as f64 * CH, w: n * CW, h: CH } });
                    }
                    col += token.chars().count() + 1;
                }
                OcrLine { words }
            })
            .collect()
    }

    fn grid() -> TextGrid {
        TextGrid::new(mono(&[("ab cde", 0), ("fghij", 1), ("k lm nop", 2)]))
    }

    fn pos(row: usize, col: usize) -> Pos {
        Pos { row, col }
    }

    #[test]
    fn cells_split_words_evenly() {
        let g = TextGrid::new(vec![OcrLine { words: vec![OcrWord { text: "abc".into(), frame: Rect { x: 100., y: 50., w: 30., h: 12. } }] }]);
        assert_eq!(g.row_len(0), 3);
        assert_eq!(g.cell(pos(0, 1)), Some(Rect { x: 110., y: 50., w: 10., h: 12. }));
        assert_eq!(g.cell(pos(0, 3)), None);
    }

    #[test]
    fn rows_sort_by_y_words_by_x() {
        let mut lines = mono(&[("second", 1), ("first", 0)]);
        lines[1].words.push(OcrWord { text: "a".into(), frame: Rect { x: -20., y: 0., w: 8., h: CH } });
        let g = TextGrid::new(lines);
        assert_eq!(g.rows(), 2);
        assert_eq!(g.row_text(0), "a first");
        assert_eq!(g.row_text(1), "second");
    }

    #[test]
    fn right_stops_at_row_end() {
        let g = grid();
        assert_eq!(g.right(pos(0, 3)), pos(0, 4));
        assert_eq!(g.right(pos(0, 4)), pos(0, 4));
        assert_eq!(g.left(pos(0, 0)), pos(0, 0));
        assert_eq!(g.left(pos(0, 2)), pos(0, 1));
    }

    #[test]
    fn w_crosses_to_next_row() {
        let g = grid();
        assert_eq!(g.word_next(pos(0, 0)), pos(0, 2));
        assert_eq!(g.word_next(pos(0, 3)), pos(1, 0));
        assert_eq!(g.word_next(pos(2, 4)), pos(2, 4));
    }

    #[test]
    fn b_and_e_follow_word_bounds() {
        let g = grid();
        // row 2 cells: k | l m | n o p  -> cols 0 | 1 2 | 3 4 5
        assert_eq!(g.word_prev(pos(2, 4)), pos(2, 3));
        assert_eq!(g.word_prev(pos(2, 3)), pos(2, 1));
        assert_eq!(g.word_prev(pos(1, 0)), pos(0, 2));
        assert_eq!(g.word_prev(pos(0, 0)), pos(0, 0));
        assert_eq!(g.word_end(pos(2, 1)), pos(2, 2));
        assert_eq!(g.word_end(pos(2, 2)), pos(2, 5));
        assert_eq!(g.word_end(pos(0, 4)), pos(1, 4));
        assert_eq!(g.word_end(pos(2, 5)), pos(2, 5));
    }

    #[test]
    fn zero_and_dollar() {
        let g = grid();
        assert_eq!(g.line_start(pos(1, 3)), pos(1, 0));
        assert_eq!(g.line_end(pos(1, 0)), pos(1, 4));
    }

    #[test]
    fn j_keeps_nearest_column_on_shorter_row() {
        // row 0 "ab cde": col 4 ('e') sits at x 40..48; row 1 "fghij" ends at x 40.
        let g = grid();
        assert_eq!(g.down(pos(0, 4)), pos(1, 4));
        // 'g' centre x 12; row 2 has 'k' centre 4 and 'l' centre 20, both 8 pt away: the earlier wins.
        assert_eq!(g.down(pos(1, 1)), pos(2, 0));
        // 'h' centre x 20 lands exactly on 'l'.
        assert_eq!(g.down(pos(1, 2)), pos(2, 1));
        assert_eq!(g.up(pos(0, 2)), pos(0, 2));
        assert_eq!(g.down(pos(2, 0)), pos(2, 0));
        let short = TextGrid::new(mono(&[("abcdefgh", 0), ("ab", 1)]));
        assert_eq!(short.down(pos(0, 7)), pos(1, 1));
    }

    #[test]
    fn row_text_joins_words() {
        let g = grid();
        assert_eq!(g.row_text(2), "k lm nop");
        assert_eq!(g.row_frame(1), Rect { x: 0., y: CH, w: 5. * CW, h: CH });
        assert_eq!(g.word_starts(), vec![pos(0, 0), pos(0, 2), pos(1, 0), pos(2, 0), pos(2, 1), pos(2, 3)]);
    }

    #[test]
    fn fuzzy_ignores_ocr_spaces() {
        assert_eq!(fuzzy_distance("in (Storage. getCookies /", "Storage.getCookies"), Some((3, 0)));
    }

    #[test]
    fn fuzzy_allows_one_edit_for_short() {
        assert_eq!(fuzzy_distance("c0mmit", "commit"), Some((0, 1)));
        assert_eq!(fuzzy_distance("xx fxo", "fox"), Some((2, 1)));
        assert_eq!(fuzzy_distance("ab", "ax"), None);
    }

    #[test]
    fn fuzzy_rejects_too_many_edits() {
        assert_eq!(fuzzy_distance("conThit", "commit"), None);
        assert_eq!(fuzzy_distance("anything", ""), None);
    }

    #[test]
    fn smartcase_in_fuzzy() {
        assert_eq!(fuzzy_distance("Error here", "error"), Some((0, 0)));
        assert_eq!(fuzzy_distance("error here", "ERROR"), None);
    }

    #[test]
    fn find_returns_document_order() {
        let g = TextGrid::new(mono(&[("see error", 0), ("nothing", 1), ("error again", 2)]));
        assert_eq!(g.find("error"), vec![pos(0, 3), pos(2, 0)]);
    }

    #[test]
    fn find_row_prefers_nearest_duplicate() {
        let g = TextGrid::new(mono(&[("$ ls", 0), ("other", 1), ("$ ls", 2), ("x", 3), ("$ ls", 4)]));
        assert_eq!(g.find_row("$ ls", 3), Some(2));
        assert_eq!(g.find_row("$  1s", 4), Some(4));
    }

    #[test]
    fn find_row_none_when_gone() {
        let g = TextGrid::new(mono(&[("alpha beta", 0)]));
        assert_eq!(g.find_row("completely different", 0), None);
    }
}
