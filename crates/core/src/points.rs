//! Points mode (like warpd's hint mode): labels on an even grid of points over a whole
//! display, whatever is under them. The points are synthetic `Element`s, so `HintMode`
//! and the label overlay drive them unchanged.
use crate::{Element, ElementId, Rect, Role};

/// Points are never closer than this (screen points), so their labels don't touch.
pub const POINTS_MIN_SPACING: f64 = 40.0;

/// Each point's frame: about one two-letter label, centred on the point, so the label
/// covers the spot it clicks.
pub const POINT_FRAME: (f64, f64) = (24.0, 18.0);

/// An even grid of points over `area`, as many as labels of at most two letters over an
/// alphabet of `letters` allow (`letters²`, or `letters` with fewer than two letters),
/// and fewer when that would put them closer than `POINTS_MIN_SPACING`. Rows and columns
/// follow the area's shape, so the gaps are about as wide as they are tall. Ids count
/// from 0, top-left to bottom-right; the click goes to each frame's centre.
pub fn point_grid(area: Rect, letters: usize) -> Vec<Element> {
    if area.w <= 0.0 || area.h <= 0.0 || letters == 0 {
        return Vec::new();
    }
    let capacity = if letters < 2 {
        letters
    } else {
        letters * letters
    };
    let fit = |len: f64| ((len / POINTS_MIN_SPACING).floor() as usize).max(1);
    let (max_cols, max_rows) = (fit(area.w), fit(area.h));
    // Square-ish cells: cols / rows ≈ w / h, then use what's left of the budget.
    let ideal = (capacity as f64 * area.w / area.h).sqrt().floor() as usize;
    let cols = ideal.clamp(1, capacity.min(max_cols));
    let rows = (capacity / cols).clamp(1, max_rows);
    let cols = (capacity / rows).clamp(1, max_cols);
    let (dx, dy) = (area.w / cols as f64, area.h / rows as f64);
    let (fw, fh) = POINT_FRAME;
    (0..rows)
        .flat_map(|r| (0..cols).map(move |c| (r, c)))
        .enumerate()
        .map(|(i, (r, c))| {
            let (x, y) = (
                area.x + (c as f64 + 0.5) * dx,
                area.y + (r as f64 + 0.5) * dy,
            );
            Element {
                id: ElementId(i as u64),
                role: Role::Other,
                frame: Rect {
                    x: x - fw / 2.0,
                    y: y - fh / 2.0,
                    w: fw,
                    h: fh,
                },
                pressable: true,
            }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Action, HintMode, HintOutcome, Key, assign_labels};

    const SCREEN: Rect = Rect {
        x: 0.,
        y: 0.,
        w: 1512.,
        h: 982.,
    };
    fn centre(e: &Element) -> (f64, f64) {
        (e.frame.x + e.frame.w / 2.0, e.frame.y + e.frame.h / 2.0)
    }
    fn home_row() -> Vec<char> {
        "asdfghjkl".chars().collect()
    }

    #[test]
    fn fits_two_letter_labels_and_fills_most_of_them() {
        let pts = point_grid(SCREEN, 9);
        assert!(pts.len() <= 81, "{}", pts.len());
        assert!(pts.len() >= 70, "{}", pts.len());
        let labels = assign_labels(&pts, &home_row());
        assert_eq!(labels.len(), pts.len());
        assert!(labels.iter().all(|(l, _)| (1..=2).contains(&l.len())));
    }

    #[test]
    fn points_are_evenly_spaced_and_inside_the_area() {
        let area = Rect {
            x: -1512.,
            y: 100.,
            w: 1512.,
            h: 982.,
        };
        let pts = point_grid(area, 9);
        let xs: Vec<f64> = pts.iter().map(|e| centre(e).0).collect();
        let ys: Vec<f64> = pts.iter().map(|e| centre(e).1).collect();
        let mut cols: Vec<f64> = xs.clone();
        cols.sort_by(f64::total_cmp);
        cols.dedup();
        let mut rows: Vec<f64> = ys.clone();
        rows.sort_by(f64::total_cmp);
        rows.dedup();
        assert_eq!(cols.len() * rows.len(), pts.len());
        let gap = |v: &[f64]| v.windows(2).map(|w| w[1] - w[0]).collect::<Vec<_>>();
        for g in gap(&cols) {
            assert!((g - (cols[1] - cols[0])).abs() < 1e-9);
        }
        for g in gap(&rows) {
            assert!((g - (rows[1] - rows[0])).abs() < 1e-9);
        }
        // Half a gap in from each edge: the grid is centred on the area.
        assert!((cols[0] - area.x - (cols[1] - cols[0]) / 2.0).abs() < 1e-9);
        assert!((rows[0] - area.y - (rows[1] - rows[0]) / 2.0).abs() < 1e-9);
        // Cells come out about square on a wide screen.
        let (gx, gy) = (cols[1] - cols[0], rows[1] - rows[0]);
        assert!(gx / gy > 0.7 && gx / gy < 1.4, "{gx} x {gy}");
    }

    #[test]
    fn bigger_alphabet_gives_more_points_but_never_crowds() {
        let alphabet = 26;
        let pts = point_grid(SCREEN, alphabet);
        assert!(pts.len() > 81 && pts.len() <= alphabet * alphabet);
        for a in &pts {
            for b in &pts {
                if a.id != b.id {
                    let ((ax, ay), (bx, by)) = (centre(a), centre(b));
                    assert!(
                        (ax - bx).abs() >= POINTS_MIN_SPACING - 1e-9
                            || (ay - by).abs() >= POINTS_MIN_SPACING - 1e-9
                    );
                }
            }
        }
    }

    #[test]
    fn ids_are_unique_and_read_top_left_to_bottom_right() {
        let pts = point_grid(SCREEN, 9);
        for (i, e) in pts.iter().enumerate() {
            assert_eq!(e.id, ElementId(i as u64));
        }
        // Equal frames: labels go top-to-bottom, then left-to-right, so "a" is top-left.
        let labels = assign_labels(&pts, &home_row());
        assert_eq!(labels[0].1, ElementId(0));
    }

    #[test]
    fn tiny_or_empty_areas() {
        let tiny = Rect {
            x: 0.,
            y: 0.,
            w: 30.,
            h: 30.,
        };
        assert_eq!(point_grid(tiny, 9).len(), 1);
        assert!(point_grid(Rect { w: 0., ..SCREEN }, 9).is_empty());
        assert!(point_grid(SCREEN, 0).is_empty());
        assert_eq!(point_grid(SCREEN, 1).len(), 1);
    }

    #[test]
    fn hint_mode_picks_a_point_and_shift_right_clicks() {
        let pts = point_grid(SCREEN, 9);
        let (mut m, _) = HintMode::new(&pts, &home_row());
        let (label, id) = m.labels().last().unwrap().clone();
        let mut chars = label.chars();
        let last = chars.next_back().unwrap();
        for c in chars {
            assert!(matches!(
                m.on_key(Key::Char { c, shift: false }),
                HintOutcome::Continue { .. }
            ));
        }
        assert_eq!(
            m.on_key(Key::Char {
                c: last.to_ascii_uppercase(),
                shift: true
            }),
            HintOutcome::Act {
                id,
                action: Action::RightClick
            }
        );
    }
}
