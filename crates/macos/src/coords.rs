//! Accessibility uses top-left origin coordinates; AppKit uses bottom-left of the primary screen.
use vimos_core::Rect;

pub fn ax_to_cocoa(r: Rect, primary_height: f64) -> Rect {
    Rect {
        x: r.x,
        y: primary_height - (r.y + r.h),
        ..r
    }
}

/// Bottom-left of a label placed at `el`'s top-left corner, in the local coordinates of a
/// panel that covers `window`. Both rects are in accessibility coordinates.
pub fn label_origin_in(window: Rect, el: Rect, label_h: f64) -> (f64, f64) {
    let x = (el.x - window.x).clamp(0.0, window.w.max(0.0));
    let y = (window.h - (el.y - window.y) - label_h).clamp(0.0, (window.h - label_h).max(0.0));
    (x, y)
}

/// UTF-16 `(start, len)` of the typed prefix inside the displayed label text `" {LABEL} "`,
/// or `None` when nothing is typed or `typed` isn't a prefix of `label`.
pub fn typed_range(label: &str, typed: &str) -> Option<(usize, usize)> {
    if typed.is_empty() || !label.to_lowercase().starts_with(&typed.to_lowercase()) {
        return None;
    }
    Some((1, typed.encode_utf16().count()))
}

/// Core `dy > 0` means scroll down; a negative wheel value scrolls down.
pub fn wheel_delta(d: f64) -> i32 {
    -(d.round() as i32)
}

#[cfg(test)]
mod tests {
    use super::*;
    use vimos_core::Rect;

    #[test]
    fn ax_rect_to_cocoa_flips_against_primary_height() {
        // Primary screen 1117 tall. A window 25 pt below the top (under the menu bar).
        let ax = Rect {
            x: 100.,
            y: 25.,
            w: 800.,
            h: 600.,
        };
        assert_eq!(
            ax_to_cocoa(ax, 1117.),
            Rect {
                x: 100.,
                y: 492.,
                w: 800.,
                h: 600.
            }
        );
        // A window on a screen above the primary one has negative AX y.
        let above = Rect {
            x: 0.,
            y: -900.,
            w: 500.,
            h: 400.,
        };
        assert_eq!(ax_to_cocoa(above, 1117.).y, 1617.);
    }

    #[test]
    fn label_sits_at_element_top_left() {
        let window = Rect {
            x: 100.,
            y: 50.,
            w: 800.,
            h: 600.,
        };
        let el = Rect {
            x: 150.,
            y: 80.,
            w: 60.,
            h: 20.,
        };
        assert_eq!(label_origin_in(window, el, 18.), (50., 552.));
    }

    #[test]
    fn label_is_clamped_inside_the_panel() {
        let window = Rect {
            x: 0.,
            y: 0.,
            w: 800.,
            h: 600.,
        };
        let el = Rect {
            x: -20.,
            y: 595.,
            w: 60.,
            h: 20.,
        };
        assert_eq!(label_origin_in(window, el, 18.), (0., 0.));
    }

    #[test]
    fn no_range_without_typing() {
        assert_eq!(typed_range("sa", ""), None);
        assert_eq!(typed_range("sa", "d"), None);
    }

    #[test]
    fn range_covers_typed_prefix() {
        // Displayed text is " SA ": the typed "s" is at UTF-16 offset 1, length 1.
        assert_eq!(typed_range("sa", "s"), Some((1, 1)));
        assert_eq!(typed_range("sad", "sa"), Some((1, 2)));
    }

    #[test]
    fn highlight_range_never_exceeds_label() {
        assert_eq!(typed_range("sa", "sa"), Some((1, 2)));
        assert_eq!(typed_range("sa", "sad"), None);
    }

    #[test]
    fn wheel_delta_inverts() {
        assert_eq!(wheel_delta(40.), -40);
        assert_eq!(wheel_delta(-12.6), 13);
    }
}
