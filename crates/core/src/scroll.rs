use crate::{DEFAULT_LINE, Key, Rect, ScrollAction, ScrollKeys, generate_labels, key_matches};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct ScrollAreaId(pub u64);

#[derive(Clone, Debug, PartialEq)]
pub struct ScrollArea {
    pub id: ScrollAreaId,
    pub frame: Rect,
    /// Only the mouse wheel moves it: arrow keys would go elsewhere (a text field), so
    /// `j`/`k`/`h`/`l` scroll by the configured line, it isn't given focus and can't be
    /// searched.
    pub wheel_only: bool,
}

/// Frames of panes, with any pane that also covers a full-height sidebar inside it cut
/// down to the part beside that sidebar. Catalyst apps (Messages) report the chat pane
/// as the whole window, under the conversation list.
pub fn uncover_sidebars(frames: &[Rect]) -> Vec<Rect> {
    const SLACK: f64 = 12.0;
    frames
        .iter()
        .map(|a| {
            let (mut left, mut right) = (a.x, a.x + a.w);
            for b in frames {
                let inside = b.x >= a.x - SLACK
                    && b.x + b.w <= a.x + a.w + SLACK
                    && b.y >= a.y - SLACK
                    && b.y + b.h <= a.y + a.h + SLACK;
                if b == a || !inside || b.h < a.h * 0.8 || b.w > a.w * 0.6 {
                    continue;
                }
                if (b.x - a.x).abs() <= SLACK {
                    left = left.max(b.x + b.w);
                } else if (b.x + b.w - (a.x + a.w)).abs() <= SLACK {
                    right = right.min(b.x);
                }
            }
            Rect {
                x: left,
                w: (right - left).max(0.0),
                ..*a
            }
        })
        .collect()
}

/// The smallest pane holding the centre of `focused`, the frame of the focused element.
pub fn area_containing(areas: &[ScrollArea], focused: Rect) -> Option<ScrollAreaId> {
    let (cx, cy) = (focused.x + focused.w / 2.0, focused.y + focused.h / 2.0);
    areas
        .iter()
        .filter(|a| {
            cx >= a.frame.x
                && cx <= a.frame.x + a.frame.w
                && cy >= a.frame.y
                && cy <= a.frame.y + a.frame.h
        })
        .min_by(|a, b| a.frame.area().total_cmp(&b.frame.area()))
        .map(|a| a.id)
}

/// The stand-in pane for an app with no panes of any kind: the whole focused window,
/// scrolled with wheel events at its centre.
pub const WINDOW_AREA: ScrollAreaId = ScrollAreaId(u64::MAX);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Edge {
    Top,
    Bottom,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Arrow {
    Up,
    Down,
    Left,
    Right,
}

#[derive(Debug, PartialEq)]
pub enum ScrollOutcome {
    /// Send an arrow key to the app (moves a list selection one row, or scrolls a line).
    Arrow {
        area: ScrollAreaId,
        arrow: Arrow,
    },
    /// `/`: start an nvim-like search in `area`.
    StartSearch {
        area: ScrollAreaId,
    },
    /// `v`/`V`: start visual mode on this pane (`V`: whole lines).
    Visual {
        area: ScrollAreaId,
        linewise: bool,
    },
    /// Several large panes: show these labels and wait for one to be typed.
    Picking {
        labels: Vec<(String, ScrollAreaId)>,
        typed: String,
    },
    /// Outline `area`; it's the one that will scroll.
    Active {
        area: ScrollAreaId,
    },
    /// Positive `dy` scrolls down, positive `dx` scrolls right.
    Scroll {
        area: ScrollAreaId,
        dx: f64,
        dy: f64,
    },
    ScrollTo {
        area: ScrollAreaId,
        edge: Edge,
    },
    Exit,
}

pub struct ScrollMode {
    areas: Vec<ScrollArea>,
    state: State,
    /// How far `j`/`k`/`h`/`l` scroll in a wheel-only pane.
    line: f64,
    keys: ScrollKeys,
}

enum State {
    Picking {
        labels: Vec<(String, ScrollAreaId)>,
        typed: String,
    },
    Active {
        index: usize,
        /// The action whose two-key binding is half-typed.
        pending: Option<ScrollAction>,
    },
    Done,
}

impl ScrollMode {
    /// Picks the area to scroll: `focused` if given, else the only area at least half the
    /// size of the largest, else asks to pick among those big ones.
    pub fn new(
        areas: Vec<ScrollArea>,
        focused: Option<ScrollAreaId>,
        alphabet: &[char],
        keys: &ScrollKeys,
    ) -> (ScrollMode, ScrollOutcome) {
        let largest = areas.iter().map(|a| a.frame.area()).fold(0.0, f64::max);
        let state = if areas.is_empty() {
            State::Done
        } else if let Some(index) = focused.and_then(|f| areas.iter().position(|a| a.id == f)) {
            State::Active {
                index,
                pending: None,
            }
        } else {
            let big: Vec<ScrollAreaId> = areas
                .iter()
                .filter(|a| a.frame.area() >= largest * 0.5)
                .map(|a| a.id)
                .collect();
            if big.len() == 1 {
                State::Active {
                    index: areas.iter().position(|a| a.id == big[0]).unwrap(),
                    pending: None,
                }
            } else {
                let labels = generate_labels(alphabet, big.len())
                    .into_iter()
                    .zip(big)
                    .collect();
                State::Picking {
                    labels,
                    typed: String::new(),
                }
            }
        };
        let mode = ScrollMode {
            areas,
            state,
            line: DEFAULT_LINE,
            keys: keys.clone(),
        };
        let outcome = mode.current();
        (mode, outcome)
    }

    /// The fallback for an app with no scroll areas: scrolls the whole `window` frame.
    pub fn window(window: Rect, keys: &ScrollKeys) -> (ScrollMode, ScrollOutcome) {
        let areas = vec![ScrollArea {
            id: WINDOW_AREA,
            frame: window,
            wheel_only: true,
        }];
        let mode = ScrollMode {
            areas,
            state: State::Active {
                index: 0,
                pending: None,
            },
            line: DEFAULT_LINE,
            keys: keys.clone(),
        };
        let outcome = mode.current();
        (mode, outcome)
    }

    /// Sets how far `j`/`k`/`h`/`l` scroll in a wheel-only pane (`scroll.line`).
    pub fn set_line(&mut self, line: f64) {
        self.line = line;
    }

    /// The areas this mode moves between (the window itself in the fallback).
    pub fn areas(&self) -> &[ScrollArea] {
        &self.areas
    }

    pub fn on_key(&mut self, key: Key) -> ScrollOutcome {
        match &mut self.state {
            State::Done => ScrollOutcome::Exit,
            State::Picking { labels, typed } => match key {
                Key::Esc => self.exit(),
                Key::Backspace => {
                    typed.pop();
                    self.current()
                }
                Key::Char { c, .. } => {
                    let candidate = format!("{typed}{}", c.to_ascii_lowercase());
                    if let Some((_, id)) = labels.iter().find(|(l, _)| *l == candidate) {
                        let index = self.areas.iter().position(|a| a.id == *id).unwrap();
                        self.state = State::Active {
                            index,
                            pending: None,
                        };
                    } else if labels.iter().any(|(l, _)| l.starts_with(&candidate)) {
                        *typed = candidate;
                    }
                    self.current()
                }
                Key::Tab | Key::Enter | Key::Other => self.current(),
            },
            State::Active { index, pending } => {
                let was_pending = pending.take();
                let area = &self.areas[*index];
                let (id, half) = (area.id, area.frame.h / 2.0);
                let (wheel_only, line) = (area.wheel_only, self.line);
                let scroll = |dx, dy| ScrollOutcome::Scroll { area: id, dx, dy };
                let arrow = |arrow| {
                    if !wheel_only {
                        return ScrollOutcome::Arrow { area: id, arrow };
                    }
                    let (dx, dy) = match arrow {
                        Arrow::Down => (0.0, line),
                        Arrow::Up => (0.0, -line),
                        Arrow::Right => (line, 0.0),
                        Arrow::Left => (-line, 0.0),
                    };
                    ScrollOutcome::Scroll { area: id, dx, dy }
                };
                if key == Key::Esc {
                    return self.exit();
                }
                let completes = was_pending.filter(|&a| {
                    self.keys
                        .get(a)
                        .second
                        .is_some_and(|second| key_matches(second, key))
                });
                let action = match completes.or_else(|| self.keys.action_for(key)) {
                    Some(a) => a,
                    None => {
                        if let Some(a) = self.keys.starts_with(key) {
                            *pending = Some(a);
                        }
                        return ScrollOutcome::Active { area: id };
                    }
                };
                match action {
                    ScrollAction::Down => arrow(Arrow::Down),
                    ScrollAction::Up => arrow(Arrow::Up),
                    ScrollAction::Left => arrow(Arrow::Left),
                    ScrollAction::Right => arrow(Arrow::Right),
                    ScrollAction::HalfDown => scroll(0.0, half),
                    ScrollAction::HalfUp => scroll(0.0, -half),
                    ScrollAction::Top => ScrollOutcome::ScrollTo {
                        area: id,
                        edge: Edge::Top,
                    },
                    ScrollAction::Bottom => ScrollOutcome::ScrollTo {
                        area: id,
                        edge: Edge::Bottom,
                    },
                    ScrollAction::NextPane => {
                        *index = (*index + 1) % self.areas.len();
                        self.current()
                    }
                    ScrollAction::Search if wheel_only => ScrollOutcome::Active { area: id },
                    ScrollAction::Search => ScrollOutcome::StartSearch { area: id },
                    ScrollAction::Visual => ScrollOutcome::Visual {
                        area: id,
                        linewise: false,
                    },
                    ScrollAction::VisualLine => ScrollOutcome::Visual {
                        area: id,
                        linewise: true,
                    },
                    ScrollAction::Exit => self.exit(),
                    // The controller handles these while a search is confirmed.
                    ScrollAction::SearchNext | ScrollAction::SearchPrev => {
                        ScrollOutcome::Active { area: id }
                    }
                }
            }
        }
    }

    fn exit(&mut self) -> ScrollOutcome {
        self.state = State::Done;
        ScrollOutcome::Exit
    }

    fn current(&self) -> ScrollOutcome {
        match &self.state {
            State::Done => ScrollOutcome::Exit,
            State::Picking { labels, typed } => ScrollOutcome::Picking {
                labels: labels.clone(),
                typed: typed.clone(),
            },
            State::Active { index, .. } => ScrollOutcome::Active {
                area: self.areas[*index].id,
            },
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Key, Rect, parse_binding};

    const ABC: [char; 3] = ['a', 's', 'd'];
    fn area(id: u64, w: f64, h: f64) -> ScrollArea {
        ScrollArea {
            id: ScrollAreaId(id),
            frame: Rect {
                x: id as f64 * 1000.,
                y: 0.,
                w,
                h,
            },
            wheel_only: false,
        }
    }
    fn ch(c: char) -> Key {
        Key::Char { c, shift: false }
    }
    fn active_on(id: u64) -> ScrollMode {
        let (m, o) = ScrollMode::new(vec![area(id, 800., 600.)], None, &ABC, &Default::default());
        assert_eq!(
            o,
            ScrollOutcome::Active {
                area: ScrollAreaId(id)
            }
        );
        m
    }

    #[test]
    fn focused_element_picks_the_smallest_pane_around_it() {
        let outer = ScrollArea {
            id: ScrollAreaId(1),
            frame: Rect {
                x: 0.,
                y: 0.,
                w: 1000.,
                h: 800.,
            },
            wheel_only: false,
        };
        let inner = ScrollArea {
            id: ScrollAreaId(2),
            frame: Rect {
                x: 600.,
                y: 0.,
                w: 400.,
                h: 800.,
            },
            wheel_only: false,
        };
        let field = |x| Rect {
            x,
            y: 700.,
            w: 100.,
            h: 30.,
        };
        assert_eq!(
            area_containing(&[outer.clone(), inner.clone()], field(700.)),
            Some(ScrollAreaId(2))
        );
        assert_eq!(
            area_containing(&[outer.clone(), inner.clone()], field(100.)),
            Some(ScrollAreaId(1))
        );
        assert_eq!(area_containing(&[inner], field(100.)), None);
    }

    #[test]
    fn no_areas_exits() {
        let (_, o) = ScrollMode::new(vec![], None, &ABC, &Default::default());
        assert_eq!(o, ScrollOutcome::Exit);
    }

    #[test]
    fn window_fallback_scrolls_with_the_wheel() {
        let frame = Rect {
            x: 0.,
            y: 0.,
            w: 1000.,
            h: 800.,
        };
        let (mut m, o) = ScrollMode::window(frame, &Default::default());
        assert_eq!(o, ScrollOutcome::Active { area: WINDOW_AREA });
        let scroll = |dx, dy| ScrollOutcome::Scroll {
            area: WINDOW_AREA,
            dx,
            dy,
        };
        assert_eq!(m.on_key(ch('j')), scroll(0., DEFAULT_LINE));
        assert_eq!(m.on_key(ch('k')), scroll(0., -DEFAULT_LINE));
        assert_eq!(m.on_key(ch('h')), scroll(-DEFAULT_LINE, 0.));
        assert_eq!(m.on_key(ch('l')), scroll(DEFAULT_LINE, 0.));
        assert_eq!(m.on_key(ch('d')), scroll(0., 400.));
        assert_eq!(
            m.on_key(ch('/')),
            ScrollOutcome::Active { area: WINDOW_AREA },
            "nothing to search"
        );
        assert_eq!(
            m.on_key(Key::Char {
                c: 'G',
                shift: true
            }),
            ScrollOutcome::ScrollTo {
                area: WINDOW_AREA,
                edge: Edge::Bottom
            }
        );
        assert_eq!(
            m.on_key(Key::Tab),
            ScrollOutcome::Active { area: WINDOW_AREA }
        );
    }

    #[test]
    fn wheel_only_pane_scrolls_j_with_the_wheel_and_others_still_arrow() {
        let chat = ScrollArea {
            wheel_only: true,
            ..area(2, 600., 800.)
        };
        let (mut m, _) = ScrollMode::new(
            vec![area(1, 800., 900.), chat],
            Some(ScrollAreaId(1)),
            &ABC,
            &Default::default(),
        );
        assert_eq!(
            m.on_key(ch('j')),
            ScrollOutcome::Arrow {
                area: ScrollAreaId(1),
                arrow: Arrow::Down
            }
        );
        m.on_key(Key::Tab);
        assert_eq!(
            m.on_key(ch('j')),
            ScrollOutcome::Scroll {
                area: ScrollAreaId(2),
                dx: 0.,
                dy: DEFAULT_LINE
            }
        );
        assert_eq!(
            m.on_key(ch('/')),
            ScrollOutcome::Active {
                area: ScrollAreaId(2)
            }
        );
    }

    fn r(x: f64, y: f64, w: f64, h: f64) -> Rect {
        Rect { x, y, w, h }
    }

    #[test]
    fn chat_pane_under_a_sidebar_is_cut_to_beside_it() {
        // Messages: the chat reports the whole window; the conversation list sits inside
        // it on the left, a little inset.
        let window_wide = r(2932., 1480., 948., 1029.);
        let sidebar = r(2940., 1488., 320., 1013.);
        assert_eq!(
            uncover_sidebars(&[sidebar, window_wide]),
            vec![sidebar, r(3260., 1480., 620., 1029.)]
        );
    }

    #[test]
    fn sidebar_on_the_right_cuts_from_the_right() {
        let out = uncover_sidebars(&[r(0., 0., 1000., 800.), r(700., 0., 300., 800.)]);
        assert_eq!(out[0], r(0., 0., 700., 800.));
    }

    #[test]
    fn side_by_side_and_short_panes_are_left_alone() {
        let side_by_side = [r(0., 0., 300., 800.), r(300., 0., 700., 800.)];
        assert_eq!(uncover_sidebars(&side_by_side), side_by_side.to_vec());
        // A short strip (a toolbar's scroller) inside a pane doesn't cut it.
        let strip = [r(0., 0., 1000., 800.), r(0., 0., 300., 100.)];
        assert_eq!(uncover_sidebars(&strip), strip.to_vec());
    }

    #[test]
    fn single_large_area_is_active_immediately() {
        let (_, o) = ScrollMode::new(
            vec![area(1, 800., 600.), area(2, 100., 100.)],
            None,
            &ABC,
            &Default::default(),
        );
        assert_eq!(
            o,
            ScrollOutcome::Active {
                area: ScrollAreaId(1)
            }
        );
    }

    #[test]
    fn focused_area_wins() {
        let (_, o) = ScrollMode::new(
            vec![area(1, 800., 600.), area(2, 100., 100.)],
            Some(ScrollAreaId(2)),
            &ABC,
            &Default::default(),
        );
        assert_eq!(
            o,
            ScrollOutcome::Active {
                area: ScrollAreaId(2)
            }
        );
    }

    #[test]
    fn two_large_areas_ask_to_pick() {
        let sidebar = area(1, 300., 800.);
        let messages = area(2, 600., 800.);
        let (mut m, o) = ScrollMode::new(vec![sidebar, messages], None, &ABC, &Default::default());
        let ScrollOutcome::Picking { labels, typed } = o else {
            panic!("expected Picking, got {o:?}")
        };
        assert_eq!(labels.len(), 2);
        assert_eq!(typed, "");
        let (label, id) = labels
            .iter()
            .find(|(_, id)| *id == ScrollAreaId(2))
            .unwrap()
            .clone();
        assert_eq!(
            m.on_key(ch(label.chars().next().unwrap())),
            ScrollOutcome::Active { area: id }
        );
    }

    #[test]
    fn esc_while_picking_exits() {
        let (mut m, _) = ScrollMode::new(
            vec![area(1, 300., 800.), area(2, 600., 800.)],
            None,
            &ABC,
            &Default::default(),
        );
        assert_eq!(m.on_key(Key::Esc), ScrollOutcome::Exit);
    }

    #[test]
    fn j_k_h_l_send_arrows() {
        let mut m = active_on(1);
        let arrow = |arrow| ScrollOutcome::Arrow {
            area: ScrollAreaId(1),
            arrow,
        };
        assert_eq!(m.on_key(ch('j')), arrow(Arrow::Down));
        assert_eq!(m.on_key(ch('k')), arrow(Arrow::Up));
        assert_eq!(m.on_key(ch('h')), arrow(Arrow::Left));
        assert_eq!(m.on_key(ch('l')), arrow(Arrow::Right));
    }

    #[test]
    fn v_and_shift_v_start_visual() {
        let mut m = active_on(1);
        assert_eq!(
            m.on_key(ch('v')),
            ScrollOutcome::Visual {
                area: ScrollAreaId(1),
                linewise: false
            }
        );
        let mut m = active_on(1);
        assert_eq!(
            m.on_key(Key::Char {
                c: 'v',
                shift: true
            }),
            ScrollOutcome::Visual {
                area: ScrollAreaId(1),
                linewise: true
            }
        );
    }

    #[test]
    fn slash_starts_search() {
        let mut m = active_on(1);
        assert_eq!(
            m.on_key(ch('/')),
            ScrollOutcome::StartSearch {
                area: ScrollAreaId(1)
            }
        );
        assert_eq!(
            m.on_key(ch('n')),
            ScrollOutcome::Active {
                area: ScrollAreaId(1)
            }
        );
    }

    #[test]
    fn d_scrolls_half_frame() {
        let mut m = active_on(1);
        assert_eq!(
            m.on_key(ch('d')),
            ScrollOutcome::Scroll {
                area: ScrollAreaId(1),
                dx: 0.,
                dy: 300.
            }
        );
        assert_eq!(
            m.on_key(ch('u')),
            ScrollOutcome::Scroll {
                area: ScrollAreaId(1),
                dx: 0.,
                dy: -300.
            }
        );
    }

    #[test]
    fn gg_goes_top_and_shift_g_bottom() {
        let mut m = active_on(1);
        assert_eq!(
            m.on_key(ch('g')),
            ScrollOutcome::Active {
                area: ScrollAreaId(1)
            }
        );
        assert_eq!(
            m.on_key(ch('g')),
            ScrollOutcome::ScrollTo {
                area: ScrollAreaId(1),
                edge: Edge::Top
            }
        );
        assert_eq!(
            m.on_key(Key::Char {
                c: 'G',
                shift: true
            }),
            ScrollOutcome::ScrollTo {
                area: ScrollAreaId(1),
                edge: Edge::Bottom
            }
        );
    }

    #[test]
    fn g_then_other_key_resets_pending() {
        let mut m = active_on(1);
        m.on_key(ch('g'));
        assert_eq!(
            m.on_key(ch('d')),
            ScrollOutcome::Scroll {
                area: ScrollAreaId(1),
                dx: 0.,
                dy: 300.
            }
        );
        assert_eq!(
            m.on_key(ch('g')),
            ScrollOutcome::Active {
                area: ScrollAreaId(1)
            }
        );
        assert_eq!(
            m.on_key(ch('g')),
            ScrollOutcome::ScrollTo {
                area: ScrollAreaId(1),
                edge: Edge::Top
            }
        );
    }

    #[test]
    fn tab_cycles_areas() {
        let (mut m, _) = ScrollMode::new(
            vec![area(1, 800., 600.), area(2, 100., 100.)],
            None,
            &ABC,
            &Default::default(),
        );
        assert_eq!(
            m.on_key(Key::Tab),
            ScrollOutcome::Active {
                area: ScrollAreaId(2)
            }
        );
        assert_eq!(
            m.on_key(Key::Tab),
            ScrollOutcome::Active {
                area: ScrollAreaId(1)
            }
        );
    }

    #[test]
    fn esc_and_i_exit() {
        assert_eq!(active_on(1).on_key(Key::Esc), ScrollOutcome::Exit);
        assert_eq!(active_on(1).on_key(ch('i')), ScrollOutcome::Exit);
    }

    #[test]
    fn other_keys_are_ignored() {
        let mut m = active_on(1);
        assert_eq!(
            m.on_key(ch('z')),
            ScrollOutcome::Active {
                area: ScrollAreaId(1)
            }
        );
        assert_eq!(
            m.on_key(Key::Backspace),
            ScrollOutcome::Active {
                area: ScrollAreaId(1)
            }
        );
    }

    #[test]
    fn remapped_down_and_two_key_top() {
        let mut keys = ScrollKeys::default();
        keys.set(ScrollAction::Down, parse_binding("n").unwrap());
        keys.set(ScrollAction::Top, parse_binding("t t").unwrap());
        let (mut m, _) = ScrollMode::new(vec![area(1, 800., 600.)], None, &ABC, &keys);
        assert_eq!(
            m.on_key(ch('n')),
            ScrollOutcome::Arrow {
                area: ScrollAreaId(1),
                arrow: Arrow::Down
            }
        );
        assert_eq!(
            m.on_key(ch('j')),
            ScrollOutcome::Active {
                area: ScrollAreaId(1)
            }
        );
        m.on_key(ch('t'));
        assert_eq!(
            m.on_key(ch('t')),
            ScrollOutcome::ScrollTo {
                area: ScrollAreaId(1),
                edge: Edge::Top
            }
        );
    }

    #[test]
    fn esc_exits_whatever_the_keymap() {
        let mut keys = ScrollKeys::default();
        keys.set(ScrollAction::Exit, parse_binding("q").unwrap());
        let (mut m, _) = ScrollMode::new(vec![area(1, 800., 600.)], None, &ABC, &keys);
        assert_eq!(m.on_key(Key::Esc), ScrollOutcome::Exit);
    }
}
