//! Points mode (like warpd's hint mode): labels on an even grid of points over a whole
//! display, whatever is under them. The points are synthetic `Element`s, so `HintMode`
//! and the label overlay drive them unchanged.
use crate::{Element, ElementId, Rect, Role};

/// Each point's frame: about one label, centred on the point, so the label covers the
/// spot it clicks. (The overlay draws a label from its frame's top-left corner.)
pub const POINT_FRAME: (f64, f64) = (28.0, 18.0);

/// An even grid of points over `area`, about `spacing` apart: as many columns and rows as
/// fit at that spacing (rounded, at least one each), stretched to fill the area, so each
/// point sits in the middle of its cell. Ids count from 0, top-left to bottom-right; a
/// click goes to each frame's centre. Labels get longer as the grid gets finer: with `n`
/// letters, up to `n²` points keep two-letter labels and up to `n³` three.
pub fn point_grid(area: Rect, spacing: f64) -> Vec<Element> {
    if area.w <= 0.0 || area.h <= 0.0 || spacing.is_nan() || spacing <= 0.0 {
        return Vec::new();
    }
    let count = |len: f64| ((len / spacing).round() as usize).max(1);
    let (cols, rows) = (count(area.w), count(area.h));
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
        w: 1440.,
        h: 900.,
    };
    fn centre(e: &Element) -> (f64, f64) {
        (e.frame.x + e.frame.w / 2.0, e.frame.y + e.frame.h / 2.0)
    }
    fn home_row() -> Vec<char> {
        "asdfghjkl".chars().collect()
    }
    fn distinct(mut v: Vec<f64>) -> Vec<f64> {
        v.sort_by(f64::total_cmp);
        v.dedup();
        v
    }

    #[test]
    fn spacing_sets_the_grid() {
        // 1440 / 50 = 28.8 → 29 columns; 900 / 50 = 18 rows.
        assert_eq!(point_grid(SCREEN, 50.0).len(), 29 * 18);
        assert_eq!(point_grid(SCREEN, 130.0).len(), 11 * 7);
    }

    #[test]
    fn points_are_evenly_spaced_and_centred_in_the_area() {
        let area = Rect {
            x: -1512.,
            y: 100.,
            w: 1512.,
            h: 982.,
        };
        let pts = point_grid(area, 50.0);
        let cols = distinct(pts.iter().map(|e| centre(e).0).collect());
        let rows = distinct(pts.iter().map(|e| centre(e).1).collect());
        assert_eq!(cols.len() * rows.len(), pts.len());
        let (gx, gy) = (cols[1] - cols[0], rows[1] - rows[0]);
        for w in cols.windows(2) {
            assert!((w[1] - w[0] - gx).abs() < 1e-9);
        }
        for w in rows.windows(2) {
            assert!((w[1] - w[0] - gy).abs() < 1e-9);
        }
        // About the asked spacing, and half a gap in from every edge.
        assert!(
            (gx - 50.0).abs() < 2.0 && (gy - 50.0).abs() < 2.0,
            "{gx} x {gy}"
        );
        assert!((cols[0] - area.x - gx / 2.0).abs() < 1e-9);
        assert!((rows[0] - area.y - gy / 2.0).abs() < 1e-9);
        let last = *cols.last().unwrap();
        assert!((area.x + area.w - last - gx / 2.0).abs() < 1e-9);
    }

    #[test]
    fn label_length_grows_only_as_far_as_the_grid_needs() {
        let len = |spacing| {
            let pts = point_grid(SCREEN, spacing);
            let labels = assign_labels(&pts, &home_row());
            assert_eq!(labels.len(), pts.len());
            labels.iter().map(|(l, _)| l.len()).max().unwrap()
        };
        assert_eq!(len(130.0), 2); // 77 points ≤ 81
        assert_eq!(len(50.0), 3); // 522 points ≤ 729
        // More letters: the same grid fits in two.
        let pts = point_grid(SCREEN, 50.0);
        let abc: Vec<char> = "abcdefghijklmnopqrstuvwxyz".chars().collect();
        assert!(assign_labels(&pts, &abc).iter().all(|(l, _)| l.len() <= 2));
    }

    #[test]
    fn ids_are_unique_and_read_top_left_to_bottom_right() {
        let pts = point_grid(SCREEN, 50.0);
        for (i, e) in pts.iter().enumerate() {
            assert_eq!(e.id, ElementId(i as u64));
        }
        // Equal frames: labels go top-to-bottom, then left-to-right, so "a…" is top-left.
        let labels = assign_labels(&pts, &home_row());
        assert_eq!(labels[0].1, ElementId(0));
    }

    #[test]
    fn tiny_or_empty_areas() {
        let tiny = Rect {
            x: 0.,
            y: 0.,
            w: 20.,
            h: 20.,
        };
        assert_eq!(point_grid(tiny, 50.0).len(), 1);
        assert!(point_grid(Rect { w: 0., ..SCREEN }, 50.0).is_empty());
        assert!(point_grid(SCREEN, 0.0).is_empty());
        assert!(point_grid(SCREEN, f64::NAN).is_empty());
    }

    #[test]
    fn hint_mode_picks_a_point_and_shift_right_clicks() {
        let pts = point_grid(SCREEN, 50.0);
        let (mut m, _) = HintMode::new(&pts, &home_row());
        let (label, id) = m.labels().last().unwrap().clone();
        assert_eq!(label.len(), 3);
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
