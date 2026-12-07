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
    /// OCR lines on the same visual row (split by a selection highlight or a wide gap)
    /// merge into one row.
    pub fn new(lines: Vec<OcrLine>) -> TextGrid {
        let mut rows: Vec<Row> = merge_same_row(lines)
            .into_iter()
            .filter_map(build_row)
            .collect();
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
        self.rows
            .get(row)
            .map_or_else(String::new, |r| r.text.clone())
    }

    pub fn row_frame(&self, row: usize) -> Rect {
        self.rows.get(row).map_or(
            Rect {
                x: 0.,
                y: 0.,
                w: 0.,
                h: 0.,
            },
            |r| r.frame,
        )
    }

    /// The smallest rect around all the text.
    pub fn text_bounds(&self) -> Rect {
        self.rows
            .iter()
            .map(|r| r.frame)
            .reduce(union)
            .unwrap_or(Rect {
                x: 0.,
                y: 0.,
                w: 0.,
                h: 0.,
            })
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
            .filter_map(|row| {
                fuzzy_distance(&self.rows[row].text, query).map(|(col, _)| Pos { row, col })
            })
            .collect()
    }

    /// The closest match to `query`: fewest edits first, then the first in document
    /// order. An exact match further down beats a near one above it, so a short fuzzy
    /// hit (a heading, a menu) doesn't take `Enter` away from the word that was typed.
    pub fn best_match(&self, query: &str) -> Option<Pos> {
        (0..self.rows.len())
            .filter_map(|row| {
                fuzzy_distance(&self.rows[row].text, query).map(|(col, e)| (e, Pos { row, col }))
            })
            .min_by_key(|&(e, p)| (e, p))
            .map(|(_, p)| p)
    }

    /// How many rows the text moved since `old` was read (positive: down), found as
    /// the shift under which the most rows still match: exact matches first (log lines
    /// often differ by one character, so near matches line up at every shift), then near
    /// ones (rows under a selection highlight often read differently), then the smallest
    /// shift. `None` when no row matches at any shift up to `MAX_SHIFT` rows.
    pub fn offset_from(&self, old: &TextGrid) -> Option<isize> {
        let norm = |g: &TextGrid| -> Vec<Vec<char>> {
            g.rows
                .iter()
                .map(|r| r.text.chars().filter(|c| !c.is_whitespace()).collect())
                .collect()
        };
        let (a, b) = (norm(old), norm(self));
        let near = |x: &[char], y: &[char]| {
            let allowed = (x.len().max(y.len()) / 4).max(2);
            x.len().abs_diff(y.len()) <= allowed && levenshtein(x, y) <= allowed
        };
        let mut best: Option<((usize, usize), isize)> = None;
        for delta in -MAX_SHIFT..=MAX_SHIFT {
            let (mut exact, mut fuzzy) = (0, 0);
            for (i, row) in a.iter().enumerate() {
                let Some(other) = i.checked_add_signed(delta).and_then(|j| b.get(j)) else {
                    continue;
                };
                if row == other {
                    exact += 1;
                } else if near(row, other) {
                    fuzzy += 1;
                }
            }
            let score = (exact, fuzzy);
            let better = match best {
                None => exact + fuzzy > 0,
                Some((s, d)) => score > s || (score == s && delta.abs() < d.abs()),
            };
            if better {
                best = Some((score, delta));
            }
        }
        best.map(|(_, d)| d)
    }

    pub fn left(&self, p: Pos) -> Pos {
        Pos {
            row: p.row,
            col: p.col.saturating_sub(1),
        }
    }

    pub fn right(&self, p: Pos) -> Pos {
        Pos {
            row: p.row,
            col: (p.col + 1).min(self.row_len(p.row).saturating_sub(1)),
        }
    }

    /// `w`: the next word's first cell, on this row or a later one.
    pub fn word_next(&self, p: Pos) -> Pos {
        self.word_starts().into_iter().find(|&s| s > p).unwrap_or(p)
    }

    /// `b`: the start of the word under or before `p`, if `p` is past it; else the previous word's.
    pub fn word_prev(&self, p: Pos) -> Pos {
        self.word_starts()
            .into_iter()
            .rev()
            .find(|&s| s < p)
            .unwrap_or(p)
    }

    /// `e`: the last cell of this word if `p` is before it, else of the next word.
    pub fn word_end(&self, p: Pos) -> Pos {
        self.rows
            .iter()
            .enumerate()
            .flat_map(|(row, r)| {
                r.words
                    .iter()
                    .map(move |&(_, end)| Pos { row, col: end - 1 })
            })
            .find(|&e| e > p)
            .unwrap_or(p)
    }

    pub fn line_start(&self, p: Pos) -> Pos {
        Pos { row: p.row, col: 0 }
    }

    pub fn line_end(&self, p: Pos) -> Pos {
        Pos {
            row: p.row,
            col: self.row_len(p.row).saturating_sub(1),
        }
    }

    pub fn up(&self, p: Pos) -> Pos {
        if p.row == 0 {
            p
        } else {
            self.nearest_in(p, p.row - 1)
        }
    }

    pub fn down(&self, p: Pos) -> Pos {
        if p.row + 1 >= self.rows.len() {
            p
        } else {
            self.nearest_in(p, p.row + 1)
        }
    }

    /// The cell on `row` whose centre x is nearest `p`'s; the earlier one on a tie.
    fn nearest_in(&self, p: Pos, row: usize) -> Pos {
        let Some(from) = self.cell(p) else {
            return Pos { row, col: 0 };
        };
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

/// The furthest visual mode follows text between two reads (300 ms apart).
const MAX_SHIFT: isize = 20;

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
        t.chars()
            .filter(|c| !c.is_whitespace())
            .flat_map(|c| {
                if fold {
                    c.to_lowercase().collect::<Vec<_>>()
                } else {
                    vec![c]
                }
            })
            .collect()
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
            cur[j] = [sub, del, ins]
                .into_iter()
                .min_by_key(|&(e, start)| (e, start))
                .unwrap();
        }
        prev = cur;
    }
    prev.iter()
        .skip(1)
        .map(|&(e, start)| (start, e))
        .filter(|&(_, e)| e <= k)
        .min_by_key(|&(start, e)| (e, start))
}

fn levenshtein(a: &[char], b: &[char]) -> usize {
    let mut prev: Vec<usize> = (0..=b.len()).collect();
    for (i, ca) in a.iter().enumerate() {
        let mut cur = vec![i + 1; b.len() + 1];
        for (j, cb) in b.iter().enumerate() {
            cur[j + 1] = (prev[j] + usize::from(ca != cb))
                .min(prev[j + 1] + 1)
                .min(cur[j] + 1);
        }
        prev = cur;
    }
    prev[b.len()]
}

/// Groups OCR lines whose vertical centres fall inside one another's height.
fn merge_same_row(lines: Vec<OcrLine>) -> Vec<OcrLine> {
    let mut framed: Vec<(Rect, OcrLine)> = lines
        .into_iter()
        .filter_map(|l| {
            l.words
                .iter()
                .map(|w| w.frame)
                .reduce(union)
                .map(|f| (f, l))
        })
        .collect();
    framed.sort_by(|a, b| (a.0.y + a.0.h / 2.).total_cmp(&(b.0.y + b.0.h / 2.)));
    let mut out: Vec<(Rect, OcrLine)> = Vec::new();
    for (frame, line) in framed {
        let mid = frame.y + frame.h / 2.;
        match out.last_mut() {
            Some((f, merged)) if mid >= f.y && mid <= f.y + f.h => {
                *f = union(*f, frame);
                merged.words.extend(line.words);
            }
            _ => out.push((frame, line)),
        }
    }
    out.into_iter().map(|(_, l)| l).collect()
}

fn build_row(mut line: OcrLine) -> Option<Row> {
    line.words.sort_by(|a, b| a.frame.x.total_cmp(&b.frame.x));
    let mut row = Row {
        cells: Vec::new(),
        words: Vec::new(),
        text: String::new(),
        frame: Rect {
            x: 0.,
            y: 0.,
            w: 0.,
            h: 0.,
        },
    };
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
            row.cells.push(Rect {
                x: word.frame.x + cw * i as f64,
                y: word.frame.y,
                w: cw,
                h: word.frame.h,
            });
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
    Rect {
        x,
        y,
        w: (a.x + a.w).max(b.x + b.w) - x,
        h: (a.y + a.h).max(b.y + b.h) - y,
    }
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
        let g = TextGrid::new(vec![OcrLine {
            words: vec![OcrWord {
                text: "abc".into(),
                frame: Rect {
                    x: 100.,
                    y: 50.,
                    w: 30.,
                    h: 12.,
                },
            }],
        }]);
        assert_eq!(g.row_len(0), 3);
        assert_eq!(
            g.cell(pos(0, 1)),
            Some(Rect {
                x: 110.,
                y: 50.,
                w: 10.,
                h: 12.
            })
        );
        assert_eq!(g.cell(pos(0, 3)), None);
    }

    #[test]
    fn rows_sort_by_y_words_by_x() {
        let mut lines = mono(&[("second", 1), ("first", 0)]);
        lines[1].words.push(OcrWord {
            text: "a".into(),
            frame: Rect {
                x: -20.,
                y: 0.,
                w: 8.,
                h: CH,
            },
        });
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
        assert_eq!(
            g.row_frame(1),
            Rect {
                x: 0.,
                y: CH,
                w: 5. * CW,
                h: CH
            }
        );
        assert_eq!(
            g.text_bounds(),
            Rect {
                x: 0.,
                y: 0.,
                w: 8. * CW,
                h: 3. * CH
            }
        );
        assert_eq!(
            g.word_starts(),
            vec![
                pos(0, 0),
                pos(0, 2),
                pos(1, 0),
                pos(2, 0),
                pos(2, 1),
                pos(2, 3)
            ]
        );
    }

    #[test]
    fn fuzzy_ignores_ocr_spaces() {
        assert_eq!(
            fuzzy_distance("in (Storage. getCookies /", "Storage.getCookies"),
            Some((3, 0))
        );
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
        let g = TextGrid::new(mono(&[
            ("see error", 0),
            ("nothing", 1),
            ("error again", 2),
        ]));
        assert_eq!(g.find("error"), vec![pos(0, 3), pos(2, 0)]);
    }

    #[test]
    fn best_match_prefers_fewer_edits_over_document_order() {
        let g = TextGrid::new(mono(&[
            ("visuel", 0),
            ("nothing", 1),
            ("the visual mode", 2),
        ]));
        // Row 0 is one edit away, row 2 exact: `find` lists row 0 first, Enter takes row 2.
        assert_eq!(g.find("visual")[0], pos(0, 0));
        assert_eq!(g.best_match("visual"), Some(pos(2, 3)));
        // Equal matches: the first one.
        let g = TextGrid::new(mono(&[("error", 0), ("error", 1)]));
        assert_eq!(g.best_match("error"), Some(pos(0, 0)));
        assert_eq!(g.best_match("zzzzzz"), None);
    }

    #[test]
    fn lines_on_the_same_row_merge() {
        // OCR splits a row where a selection highlight starts, or at a wide gap.
        let mut lines = mono(&[("error: could not", 0), ("next row", 1)]);
        lines.push(OcrLine {
            words: vec![OcrWord {
                text: "find".into(),
                frame: Rect {
                    x: 17. * CW,
                    y: 1.5,
                    w: 4. * CW,
                    h: CH - 2.,
                },
            }],
        });
        let g = TextGrid::new(lines);
        assert_eq!(g.rows(), 2);
        assert_eq!(g.row_text(0), "error: could not find");
        assert_eq!(g.row_text(1), "next row");
    }

    #[test]
    fn offset_is_zero_when_only_highlighted_rows_changed() {
        let old = TextGrid::new(mono(&[
            ("one row", 0),
            ("two row", 1),
            ("three row", 2),
            ("four row", 3),
        ]));
        // Rows 1 and 2 are highlighted and read as garbage; rows 0 and 3 didn't move.
        let new = TextGrid::new(mono(&[
            ("one row", 0),
            ("Mvo r0w", 1),
            ("thrce rcw", 2),
            ("four row", 3),
        ]));
        assert_eq!(new.offset_from(&old), Some(0));
    }

    #[test]
    fn offset_follows_scrolling() {
        let old = TextGrid::new(mono(&[("alpha", 0), ("beta", 1), ("gamma", 2)]));
        let up = TextGrid::new(mono(&[("beta", 0), ("gamma", 1), ("delta", 2)]));
        let down = TextGrid::new(mono(&[("new", 0), ("alpha", 1), ("beta", 2)]));
        assert_eq!(up.offset_from(&old), Some(-1));
        assert_eq!(down.offset_from(&old), Some(1));
    }

    #[test]
    fn offset_none_when_nothing_matches() {
        let old = TextGrid::new(mono(&[("alpha", 0), ("beta", 1)]));
        assert_eq!(
            TextGrid::new(mono(&[("zzz qqq", 0)])).offset_from(&old),
            None
        );
        assert_eq!(TextGrid::default().offset_from(&old), None);
    }

    #[test]
    fn offset_prefers_exact_matches_over_near_ones() {
        // Log lines differ by one character, so every shift matches fuzzily.
        let rows = |from: usize| {
            (from..from + 6)
                .map(|i| format!("line {i}"))
                .collect::<Vec<_>>()
        };
        let grid = |r: &[String]| {
            TextGrid::new(mono(
                &r.iter()
                    .enumerate()
                    .map(|(i, t)| (t.as_str(), i))
                    .collect::<Vec<_>>(),
            ))
        };
        assert_eq!(grid(&rows(2)).offset_from(&grid(&rows(1))), Some(-1));
        assert_eq!(grid(&rows(4)).offset_from(&grid(&rows(1))), Some(-3));
    }
}
