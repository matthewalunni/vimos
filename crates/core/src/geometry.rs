/// An axis-aligned rectangle in screen points, origin at the top-left.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Rect {
    pub x: f64,
    pub y: f64,
    pub w: f64,
    pub h: f64,
}

/// A point in screen points, origin at the top-left.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Point {
    pub x: f64,
    pub y: f64,
}

impl Rect {
    pub fn area(&self) -> f64 {
        self.w.max(0.0) * self.h.max(0.0)
    }

    /// The overlapping part of two rects, or `None` when they don't overlap with positive area.
    pub fn intersection(&self, o: &Rect) -> Option<Rect> {
        let x0 = self.x.max(o.x);
        let y0 = self.y.max(o.y);
        let x1 = (self.x + self.w).min(o.x + o.w);
        let y1 = (self.y + self.h).min(o.y + o.h);
        (x1 > x0 && y1 > y0).then_some(Rect {
            x: x0,
            y: y0,
            w: x1 - x0,
            h: y1 - y0,
        })
    }

    /// Intersection over union: 0.0 for disjoint rects, 1.0 for identical ones.
    pub fn iou(&self, o: &Rect) -> f64 {
        let inter = self.intersection(o).map_or(0.0, |r| r.area());
        let union = self.area() + o.area() - inter;
        if union <= 0.0 { 0.0 } else { inter / union }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn iou_of_disjoint_is_zero() {
        let a = Rect {
            x: 0.0,
            y: 0.0,
            w: 10.0,
            h: 10.0,
        };
        let b = Rect {
            x: 20.0,
            y: 20.0,
            w: 10.0,
            h: 10.0,
        };
        assert_eq!(a.iou(&b), 0.0);
        assert_eq!(a.intersection(&b), None);
    }

    #[test]
    fn iou_of_identical_is_one() {
        let a = Rect {
            x: 5.0,
            y: 5.0,
            w: 10.0,
            h: 4.0,
        };
        assert_eq!(a.iou(&a), 1.0);
        assert_eq!(a.area(), 40.0);
    }
}
