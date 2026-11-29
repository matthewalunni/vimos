use crate::{Key, Rect, generate_labels};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct ScrollAreaId(pub u64);

#[derive(Clone, Debug, PartialEq)]
pub struct ScrollArea {
    pub id: ScrollAreaId,
    pub frame: Rect,
}

/// The stand-in pane for an app that reports no scroll areas (Messages): the whole
/// focused window, scrolled with wheel events at its centre.
pub const WINDOW_AREA: ScrollAreaId = ScrollAreaId(u64::MAX);

/// How far `j`/`k`/`h`/`l` scroll in the whole-window fallback, where arrow keys would
/// only move a text cursor.
pub const LINE_STEP: f64 = 40.0;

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
    Arrow { area: ScrollAreaId, arrow: Arrow },
    /// `/`: start an nvim-like search in `area`.
    StartSearch { area: ScrollAreaId },
    /// Several large panes: show these labels and wait for one to be typed.
    Picking { labels: Vec<(String, ScrollAreaId)>, typed: String },
    /// Outline `area`; it's the one that will scroll.
    Active { area: ScrollAreaId },
    /// Positive `dy` scrolls down, positive `dx` scrolls right.
    Scroll { area: ScrollAreaId, dx: f64, dy: f64 },
    ScrollTo { area: ScrollAreaId, edge: Edge },
    Exit,
}

pub struct ScrollMode {
    areas: Vec<ScrollArea>,
    state: State,
    /// Whole-window fallback: every key scrolls with the wheel, and there is nothing to
    /// search.
    wheel_only: bool,
}

enum State {
    Picking { labels: Vec<(String, ScrollAreaId)>, typed: String },
    Active { index: usize, pending_g: bool },
    Done,
}

impl ScrollMode {
    /// Picks the area to scroll: `focused` if given, else the only area at least half the
    /// size of the largest, else asks to pick among those big ones.
    pub fn new(areas: Vec<ScrollArea>, focused: Option<ScrollAreaId>, alphabet: &[char]) -> (ScrollMode, ScrollOutcome) {
        let largest = areas.iter().map(|a| a.frame.area()).fold(0.0, f64::max);
        let state = if areas.is_empty() {
            State::Done
        } else if let Some(index) = focused.and_then(|f| areas.iter().position(|a| a.id == f)) {
            State::Active { index, pending_g: false }
        } else {
            let big: Vec<ScrollAreaId> = areas.iter().filter(|a| a.frame.area() >= largest * 0.5).map(|a| a.id).collect();
            if big.len() == 1 {
                State::Active { index: areas.iter().position(|a| a.id == big[0]).unwrap(), pending_g: false }
            } else {
                let labels = generate_labels(alphabet, big.len()).into_iter().zip(big).collect();
                State::Picking { labels, typed: String::new() }
            }
        };
        let mode = ScrollMode { areas, state, wheel_only: false };
        let outcome = mode.current();
        (mode, outcome)
    }

    /// The fallback for an app with no scroll areas: scrolls the whole `window` frame.
    pub fn window(window: Rect) -> (ScrollMode, ScrollOutcome) {
        let areas = vec![ScrollArea { id: WINDOW_AREA, frame: window }];
        let mode = ScrollMode { areas, state: State::Active { index: 0, pending_g: false }, wheel_only: true };
        let outcome = mode.current();
        (mode, outcome)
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
                        self.state = State::Active { index, pending_g: false };
                    } else if labels.iter().any(|(l, _)| l.starts_with(&candidate)) {
                        *typed = candidate;
                    }
                    self.current()
                }
                Key::Tab | Key::Enter | Key::Other => self.current(),
            },
            State::Active { index, pending_g } => {
                let was_g = std::mem::take(pending_g);
                let area = &self.areas[*index];
                let (id, half) = (area.id, area.frame.h / 2.0);
                let wheel_only = self.wheel_only;
                let scroll = |dx, dy| ScrollOutcome::Scroll { area: id, dx, dy };
                let arrow = |arrow| {
                    if !wheel_only {
                        return ScrollOutcome::Arrow { area: id, arrow };
                    }
                    let (dx, dy) = match arrow {
                        Arrow::Down => (0.0, LINE_STEP),
                        Arrow::Up => (0.0, -LINE_STEP),
                        Arrow::Right => (LINE_STEP, 0.0),
                        Arrow::Left => (-LINE_STEP, 0.0),
                    };
                    ScrollOutcome::Scroll { area: id, dx, dy }
                };
                match key {
                    Key::Esc => self.exit(),
                    Key::Tab => {
                        *index = (*index + 1) % self.areas.len();
                        self.current()
                    }
                    Key::Char { c: 'G', .. } | Key::Char { c: 'g', shift: true } => ScrollOutcome::ScrollTo { area: id, edge: Edge::Bottom },
                    Key::Char { c, .. } => match c {
                        'g' if was_g => ScrollOutcome::ScrollTo { area: id, edge: Edge::Top },
                        'g' => {
                            *pending_g = true;
                            ScrollOutcome::Active { area: id }
                        }
                        'j' => arrow(Arrow::Down),
                        'k' => arrow(Arrow::Up),
                        'h' => arrow(Arrow::Left),
                        'l' => arrow(Arrow::Right),
                        '/' if wheel_only => ScrollOutcome::Active { area: id },
                        '/' => ScrollOutcome::StartSearch { area: id },
                        'd' => scroll(0.0, half),
                        'u' => scroll(0.0, -half),
                        'i' => self.exit(),
                        _ => ScrollOutcome::Active { area: id },
                    },
                    Key::Backspace | Key::Enter | Key::Other => ScrollOutcome::Active { area: id },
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
            State::Picking { labels, typed } => ScrollOutcome::Picking { labels: labels.clone(), typed: typed.clone() },
            State::Active { index, .. } => ScrollOutcome::Active { area: self.areas[*index].id },
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Key, Rect};

    const ABC: [char; 3] = ['a', 's', 'd'];
    fn area(id: u64, w: f64, h: f64) -> ScrollArea {
        ScrollArea { id: ScrollAreaId(id), frame: Rect { x: id as f64 * 1000., y: 0., w, h } }
    }
    fn ch(c: char) -> Key {
        Key::Char { c, shift: false }
    }
    fn active_on(id: u64) -> ScrollMode {
        let (m, o) = ScrollMode::new(vec![area(id, 800., 600.)], None, &ABC);
        assert_eq!(o, ScrollOutcome::Active { area: ScrollAreaId(id) });
        m
    }

    #[test]
    fn no_areas_exits() {
        let (_, o) = ScrollMode::new(vec![], None, &ABC);
        assert_eq!(o, ScrollOutcome::Exit);
    }

    #[test]
    fn window_fallback_scrolls_with_the_wheel() {
        let frame = Rect { x: 0., y: 0., w: 1000., h: 800. };
        let (mut m, o) = ScrollMode::window(frame);
        assert_eq!(o, ScrollOutcome::Active { area: WINDOW_AREA });
        let scroll = |dx, dy| ScrollOutcome::Scroll { area: WINDOW_AREA, dx, dy };
        assert_eq!(m.on_key(ch('j')), scroll(0., LINE_STEP));
        assert_eq!(m.on_key(ch('k')), scroll(0., -LINE_STEP));
        assert_eq!(m.on_key(ch('h')), scroll(-LINE_STEP, 0.));
        assert_eq!(m.on_key(ch('l')), scroll(LINE_STEP, 0.));
        assert_eq!(m.on_key(ch('d')), scroll(0., 400.));
        assert_eq!(m.on_key(ch('/')), ScrollOutcome::Active { area: WINDOW_AREA }, "nothing to search");
        assert_eq!(m.on_key(Key::Char { c: 'G', shift: true }), ScrollOutcome::ScrollTo { area: WINDOW_AREA, edge: Edge::Bottom });
        assert_eq!(m.on_key(Key::Tab), ScrollOutcome::Active { area: WINDOW_AREA });
    }

    #[test]
    fn single_large_area_is_active_immediately() {
        let (_, o) = ScrollMode::new(vec![area(1, 800., 600.), area(2, 100., 100.)], None, &ABC);
        assert_eq!(o, ScrollOutcome::Active { area: ScrollAreaId(1) });
    }

    #[test]
    fn focused_area_wins() {
        let (_, o) = ScrollMode::new(vec![area(1, 800., 600.), area(2, 100., 100.)], Some(ScrollAreaId(2)), &ABC);
        assert_eq!(o, ScrollOutcome::Active { area: ScrollAreaId(2) });
    }

    #[test]
    fn two_large_areas_ask_to_pick() {
        let sidebar = area(1, 300., 800.);
        let messages = area(2, 600., 800.);
        let (mut m, o) = ScrollMode::new(vec![sidebar, messages], None, &ABC);
        let ScrollOutcome::Picking { labels, typed } = o else { panic!("expected Picking, got {o:?}") };
        assert_eq!(labels.len(), 2);
        assert_eq!(typed, "");
        let (label, id) = labels.iter().find(|(_, id)| *id == ScrollAreaId(2)).unwrap().clone();
        assert_eq!(m.on_key(ch(label.chars().next().unwrap())), ScrollOutcome::Active { area: id });
    }

    #[test]
    fn esc_while_picking_exits() {
        let (mut m, _) = ScrollMode::new(vec![area(1, 300., 800.), area(2, 600., 800.)], None, &ABC);
        assert_eq!(m.on_key(Key::Esc), ScrollOutcome::Exit);
    }

    #[test]
    fn j_k_h_l_send_arrows() {
        let mut m = active_on(1);
        let arrow = |arrow| ScrollOutcome::Arrow { area: ScrollAreaId(1), arrow };
        assert_eq!(m.on_key(ch('j')), arrow(Arrow::Down));
        assert_eq!(m.on_key(ch('k')), arrow(Arrow::Up));
        assert_eq!(m.on_key(ch('h')), arrow(Arrow::Left));
        assert_eq!(m.on_key(ch('l')), arrow(Arrow::Right));
    }

    #[test]
    fn slash_starts_search() {
        let mut m = active_on(1);
        assert_eq!(m.on_key(ch('/')), ScrollOutcome::StartSearch { area: ScrollAreaId(1) });
        assert_eq!(m.on_key(ch('n')), ScrollOutcome::Active { area: ScrollAreaId(1) });
    }

    #[test]
    fn d_scrolls_half_frame() {
        let mut m = active_on(1);
        assert_eq!(m.on_key(ch('d')), ScrollOutcome::Scroll { area: ScrollAreaId(1), dx: 0., dy: 300. });
        assert_eq!(m.on_key(ch('u')), ScrollOutcome::Scroll { area: ScrollAreaId(1), dx: 0., dy: -300. });
    }

    #[test]
    fn gg_goes_top_and_shift_g_bottom() {
        let mut m = active_on(1);
        assert_eq!(m.on_key(ch('g')), ScrollOutcome::Active { area: ScrollAreaId(1) });
        assert_eq!(m.on_key(ch('g')), ScrollOutcome::ScrollTo { area: ScrollAreaId(1), edge: Edge::Top });
        assert_eq!(m.on_key(Key::Char { c: 'G', shift: true }), ScrollOutcome::ScrollTo { area: ScrollAreaId(1), edge: Edge::Bottom });
    }

    #[test]
    fn g_then_other_key_resets_pending() {
        let mut m = active_on(1);
        m.on_key(ch('g'));
        assert_eq!(m.on_key(ch('d')), ScrollOutcome::Scroll { area: ScrollAreaId(1), dx: 0., dy: 300. });
        assert_eq!(m.on_key(ch('g')), ScrollOutcome::Active { area: ScrollAreaId(1) });
        assert_eq!(m.on_key(ch('g')), ScrollOutcome::ScrollTo { area: ScrollAreaId(1), edge: Edge::Top });
    }

    #[test]
    fn tab_cycles_areas() {
        let (mut m, _) = ScrollMode::new(vec![area(1, 800., 600.), area(2, 100., 100.)], None, &ABC);
        assert_eq!(m.on_key(Key::Tab), ScrollOutcome::Active { area: ScrollAreaId(2) });
        assert_eq!(m.on_key(Key::Tab), ScrollOutcome::Active { area: ScrollAreaId(1) });
    }

    #[test]
    fn esc_and_i_exit() {
        assert_eq!(active_on(1).on_key(Key::Esc), ScrollOutcome::Exit);
        assert_eq!(active_on(1).on_key(ch('i')), ScrollOutcome::Exit);
    }

    #[test]
    fn other_keys_are_ignored() {
        let mut m = active_on(1);
        assert_eq!(m.on_key(ch('z')), ScrollOutcome::Active { area: ScrollAreaId(1) });
        assert_eq!(m.on_key(Key::Backspace), ScrollOutcome::Active { area: ScrollAreaId(1) });
    }
}
