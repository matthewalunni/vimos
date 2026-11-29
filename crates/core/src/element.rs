use crate::Rect;

/// Opaque handle the platform backend uses to find the real element again.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct ElementId(pub u64);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Role {
    Button,
    Link,
    CheckBox,
    RadioButton,
    Tab,
    MenuItem,
    Row,
    Cell,
    TextField,
    TextArea,
    Other,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Element {
    pub id: ElementId,
    pub role: Role,
    pub frame: Rect,
    pub pressable: bool,
}

/// Frames that overlap at least this much are treated as the same target.
pub const DEFAULT_MERGE_IOU: f64 = 0.9;

/// Drops elements with no size or that lie entirely outside `window`.
pub fn visible(elements: Vec<Element>, window: Rect) -> Vec<Element> {
    elements
        .into_iter()
        .filter(|e| e.frame.w > 0.0 && e.frame.h > 0.0 && e.frame.intersection(&window).is_some())
        .collect()
}

/// Collapses near-identical frames (IoU ≥ `iou_threshold`) to the smaller element,
/// e.g. a row and the single button that fills it. Otherwise keeps the input order.
pub fn merge_overlapping(elements: Vec<Element>, iou_threshold: f64) -> Vec<Element> {
    let mut keep = vec![true; elements.len()];
    for i in 0..elements.len() {
        for j in (i + 1)..elements.len() {
            if !keep[i] || !keep[j] {
                continue;
            }
            let (a, b) = (&elements[i].frame, &elements[j].frame);
            if a.iou(b) >= iou_threshold {
                if a.area() <= b.area() {
                    keep[j] = false
                } else {
                    keep[i] = false
                }
            }
        }
    }
    elements
        .into_iter()
        .zip(keep)
        .filter_map(|(e, k)| k.then_some(e))
        .collect()
}

/// Inside a list or table row, keeps the row itself and real controls (buttons, links,
/// checkboxes) but drops its cells, text fields and generic pressable groups, which would
/// otherwise put several labels on every row.
pub fn collapse_rows(elements: Vec<Element>) -> Vec<Element> {
    let rows: Vec<Rect> = elements
        .iter()
        .filter(|e| e.role == Role::Row)
        .map(|e| e.frame)
        .collect();
    let inside_row = |r: &Rect| {
        let (cx, cy) = (r.x + r.w / 2.0, r.y + r.h / 2.0);
        rows.iter()
            .any(|row| cx >= row.x && cx <= row.x + row.w && cy >= row.y && cy <= row.y + row.h)
    };
    elements
        .into_iter()
        .filter(|e| {
            !(matches!(e.role, Role::Cell | Role::TextField | Role::Other) && inside_row(&e.frame))
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn el(id: u64, frame: Rect) -> Element {
        Element {
            id: ElementId(id),
            role: Role::Button,
            frame,
            pressable: true,
        }
    }
    fn ids(els: Vec<Element>) -> Vec<u64> {
        els.into_iter().map(|e| e.id.0).collect()
    }

    #[test]
    fn visible_drops_zero_size_and_offscreen() {
        let win = Rect {
            x: 0.0,
            y: 0.0,
            w: 100.0,
            h: 100.0,
        };
        let els = vec![
            el(
                1,
                Rect {
                    x: 10.,
                    y: 10.,
                    w: 20.,
                    h: 20.,
                },
            ),
            el(
                2,
                Rect {
                    x: 10.,
                    y: 10.,
                    w: 0.,
                    h: 20.,
                },
            ),
            el(
                3,
                Rect {
                    x: 200.,
                    y: 200.,
                    w: 20.,
                    h: 20.,
                },
            ),
        ];
        assert_eq!(ids(visible(els, win)), vec![1]);
    }

    #[test]
    fn rows_swallow_their_cells_and_fields_but_keep_buttons() {
        let mut row = el(
            1,
            Rect {
                x: 0.,
                y: 0.,
                w: 400.,
                h: 20.,
            },
        );
        row.role = Role::Row;
        let mut cell = el(
            2,
            Rect {
                x: 0.,
                y: 0.,
                w: 200.,
                h: 20.,
            },
        );
        cell.role = Role::Cell;
        let mut field = el(
            3,
            Rect {
                x: 210.,
                y: 2.,
                w: 80.,
                h: 16.,
            },
        );
        field.role = Role::TextField;
        let button = el(
            4,
            Rect {
                x: 300.,
                y: 2.,
                w: 16.,
                h: 16.,
            },
        );
        let mut outside = el(
            5,
            Rect {
                x: 0.,
                y: 40.,
                w: 200.,
                h: 20.,
            },
        );
        outside.role = Role::Cell;
        assert_eq!(
            ids(collapse_rows(vec![row, cell, field, button, outside])),
            vec![1, 4, 5]
        );
    }

    #[test]
    fn merge_keeps_smaller_of_near_identical_frames() {
        let row = el(
            1,
            Rect {
                x: 0.,
                y: 0.,
                w: 100.,
                h: 20.,
            },
        );
        let btn = el(
            2,
            Rect {
                x: 1.,
                y: 0.,
                w: 98.,
                h: 20.,
            },
        );
        let other = el(
            3,
            Rect {
                x: 0.,
                y: 50.,
                w: 100.,
                h: 20.,
            },
        );
        assert_eq!(
            ids(merge_overlapping(vec![row, btn, other], DEFAULT_MERGE_IOU)),
            vec![2, 3]
        );
    }
}
