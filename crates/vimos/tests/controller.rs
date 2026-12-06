use std::cell::RefCell;
use std::sync::Arc;
use vimos::controller::{Command, Controller, TextRequest};
use vimos_core::{
    Action, Arrow, Config, Edge, Element, ElementId, Key, MouseStep, OcrLine, OcrWord, Point,
    Prefer, Rect, Role, ScrollArea, ScrollAreaId, SearchItem, SelectModifier, WINDOW_AREA,
};
use vimos_platform::{
    CaptureEvent, KeyCapture, Overlay, Platform, PlatformError, Result, WindowInfo,
};

#[derive(Debug, Clone, PartialEq)]
enum Rec {
    Labels(Vec<String>),
    Outline(Rect),
    Hide,
    Start,
    Stop,
    Perform(ElementId, Action, Prefer),
    Scroll(ScrollAreaId, f64, f64),
    ScrollTo(ScrollAreaId, Edge),
    Arrow(Arrow),
    Focus(ScrollAreaId),
    Search(String, usize, Option<Rect>),
    Reveal(u64),
    Grid(Rect, usize),
    ClickAt(f64, f64, bool),
    MoveTo(f64, f64),
    Display(Option<Rect>),
    Mouse(Vec<MouseStep>, SelectModifier),
    Copy,
}

const WIN: Rect = Rect {
    x: 0.,
    y: 0.,
    w: 1000.,
    h: 800.,
};

/// The display holding `WIN`: larger, and not at the origin.
const DISPLAY: Rect = Rect {
    x: -200.,
    y: 0.,
    w: 1600.,
    h: 1000.,
};

#[derive(Default)]
struct Fake {
    log: RefCell<Vec<Rec>>,
    elements: Vec<Element>,
    areas: Vec<ScrollArea>,
    focused: Option<Rect>,
    /// No focused window (an empty desktop).
    no_window: bool,
}

impl Fake {
    fn with_buttons(n: u64) -> Fake {
        let elements = (0..n)
            .map(|i| Element {
                id: ElementId(i),
                role: Role::Button,
                frame: Rect {
                    x: 10.,
                    y: 10. + i as f64 * 30.,
                    w: 100. - i as f64,
                    h: 20.,
                },
                pressable: true,
            })
            .collect();
        Fake {
            elements,
            areas: vec![ScrollArea {
                id: ScrollAreaId(7),
                frame: Rect {
                    x: 0.,
                    y: 0.,
                    w: 800.,
                    h: 600.,
                },
                wheel_only: false,
            }],
            ..Default::default()
        }
    }
    fn rec(&self, r: Rec) {
        self.log.borrow_mut().push(r);
    }
}

impl Overlay for Fake {
    fn show_labels(&self, labels: &[(Rect, String)], _typed: &str) {
        self.rec(Rec::Labels(labels.iter().map(|(_, l)| l.clone()).collect()));
    }
    fn show_outline(&self, frame: Rect) {
        self.rec(Rec::Outline(frame));
    }
    fn hide(&self) {
        self.rec(Rec::Hide);
    }
    fn show_search(&self, _area: Rect, prompt: &str, matches: &[Rect], current: Option<Rect>) {
        self.rec(Rec::Search(prompt.to_string(), matches.len(), current));
    }
    fn show_grid(&self, area: Rect, cells: &[(Rect, char)]) {
        self.rec(Rec::Grid(area, cells.len()));
    }
}

impl KeyCapture for Fake {
    fn start(&self, _: Box<dyn FnMut(CaptureEvent) + Send>) -> Result<()> {
        self.rec(Rec::Start);
        Ok(())
    }
    fn stop(&self) {
        self.rec(Rec::Stop);
    }
}

impl Platform for Fake {
    fn focused_window(&self) -> Result<WindowInfo> {
        if self.no_window {
            return Err(PlatformError::NoFocusedWindow);
        }
        Ok(WindowInfo {
            app_id: "com.tinyspeck.slackmacgap".into(),
            frame: WIN,
        })
    }
    fn actionable_elements(&self, _: &WindowInfo) -> Result<Vec<Element>> {
        Ok(self.elements.clone())
    }
    fn scroll_areas(&self, _: &WindowInfo) -> Result<Vec<ScrollArea>> {
        Ok(self.areas.clone())
    }
    fn focused_frame(&self) -> Option<Rect> {
        self.focused
    }
    fn perform(&self, _: &WindowInfo, e: &Element, a: Action, p: Prefer) -> Result<()> {
        self.rec(Rec::Perform(e.id, a, p));
        Ok(())
    }
    fn scroll(&self, area: &ScrollArea, dx: f64, dy: f64) -> Result<()> {
        self.rec(Rec::Scroll(area.id, dx, dy));
        Ok(())
    }
    fn scroll_to(&self, area: &ScrollArea, edge: Edge) -> Result<()> {
        self.rec(Rec::ScrollTo(area.id, edge));
        Ok(())
    }
    fn send_arrow(&self, arrow: Arrow) -> Result<()> {
        self.rec(Rec::Arrow(arrow));
        Ok(())
    }
    fn focus_area(&self, area: &ScrollArea) -> Result<()> {
        self.rec(Rec::Focus(area.id));
        Ok(())
    }
    fn search_items(&self, _area: &ScrollArea) -> Result<Vec<SearchItem>> {
        Ok(["Downloads", "Desktop", "Documents", "Music"]
            .iter()
            .enumerate()
            .map(|(i, t)| SearchItem {
                id: i as u64,
                text: t.to_string(),
                frame: Rect {
                    x: 0.,
                    y: i as f64 * 20.,
                    w: 100.,
                    h: 20.,
                },
            })
            .collect())
    }
    fn reveal(&self, id: u64) -> Result<Option<Rect>> {
        self.rec(Rec::Reveal(id));
        Ok(Some(Rect {
            x: 0.,
            y: id as f64 * 20.,
            w: 100.,
            h: 20.,
        }))
    }
    fn display_frame(&self, near: Option<Rect>) -> Result<Rect> {
        self.rec(Rec::Display(near));
        Ok(DISPLAY)
    }
    fn click_at(&self, x: f64, y: f64, right: bool) -> Result<()> {
        self.rec(Rec::ClickAt(x, y, right));
        Ok(())
    }
    fn move_pointer(&self, x: f64, y: f64) -> Result<()> {
        self.rec(Rec::MoveTo(x, y));
        Ok(())
    }
    fn mouse(&self, steps: &[MouseStep], modifier: SelectModifier) -> Result<()> {
        self.rec(Rec::Mouse(steps.to_vec(), modifier));
        Ok(())
    }
    fn copy_selection(&self) -> Result<()> {
        self.rec(Rec::Copy);
        Ok(())
    }
    fn overlay(&self) -> &dyn Overlay {
        self
    }
    fn key_capture(&self) -> &dyn KeyCapture {
        self
    }
}

fn controller(fake: Fake, config_text: &str) -> Controller<Fake> {
    let (config, _) = Config::parse(config_text);
    Controller::new(fake, config, Arc::new(|_| {}))
}
fn ch(c: char) -> CaptureEvent {
    CaptureEvent::Key(Key::Char { c, shift: false })
}
fn log(c: &Controller<Fake>) -> Vec<Rec> {
    c.platform().log.borrow().clone()
}

#[test]
fn hint_shows_labels_and_starts_capture() {
    let mut c = controller(Fake::with_buttons(2), "");
    c.command(Command::Hint);
    assert_eq!(
        log(&c),
        vec![Rec::Labels(vec!["a".into(), "s".into()]), Rec::Start]
    );
}

#[test]
fn typing_label_performs_after_releasing_keys() {
    let mut c = controller(
        Fake::with_buttons(2),
        "[apps.\"com.tinyspeck.slackmacgap\"]\nprefer = \"click\"",
    );
    c.command(Command::Hint);
    c.on_event(ch('s'));
    assert_eq!(
        log(&c)[2..],
        [
            Rec::Stop,
            Rec::Hide,
            Rec::Perform(ElementId(1), Action::Activate, Prefer::Click)
        ]
    );
    assert_eq!(c.hint_idle_generation(), None);
}

#[test]
fn partial_label_redraws_narrowed() {
    let mut c = controller(Fake::with_buttons(12), "");
    c.command(Command::Hint);
    let before = log(&c).len();
    c.on_event(ch('a'));
    let Rec::Labels(shown) = &log(&c)[before] else {
        panic!("expected redraw")
    };
    assert!(!shown.is_empty() && shown.iter().all(|l| l.starts_with('a')));
}

#[test]
fn no_elements_does_nothing() {
    let mut c = controller(Fake::with_buttons(0), "");
    c.command(Command::Hint);
    assert!(log(&c).is_empty());
    assert_eq!(c.hint_idle_generation(), None);
}

#[test]
fn second_command_toggles_mode_off() {
    let mut c = controller(Fake::with_buttons(2), "");
    c.command(Command::Hint);
    c.command(Command::Hint);
    assert_eq!(log(&c)[2..], [Rec::Stop, Rec::Hide]);
    c.command(Command::Scroll);
    assert_eq!(
        log(&c)[4..],
        [
            Rec::Focus(ScrollAreaId(7)),
            Rec::Outline(Rect {
                x: 0.,
                y: 0.,
                w: 800.,
                h: 600.
            }),
            Rec::Start
        ]
    );
}

#[test]
fn interruption_ends_mode_and_releases_keys() {
    let mut c = controller(Fake::with_buttons(2), "");
    c.command(Command::Scroll);
    c.on_event(CaptureEvent::MouseDown);
    assert_eq!(log(&c)[3..], [Rec::Stop, Rec::Hide]);
    c.on_event(ch('j'));
    assert_eq!(
        log(&c).len(),
        5,
        "keys after the mode ended must do nothing"
    );
}

#[test]
fn stale_idle_check_is_ignored() {
    let mut c = controller(Fake::with_buttons(12), "");
    c.command(Command::Hint);
    let g = c.hint_idle_generation().unwrap();
    c.on_event(ch('a'));
    c.on_idle(g);
    assert!(c.hint_idle_generation().is_some());
    assert!(!log(&c).contains(&Rec::Hide));
}

#[test]
fn current_idle_check_cancels_hint() {
    let mut c = controller(Fake::with_buttons(2), "");
    c.command(Command::Hint);
    let g = c.hint_idle_generation().unwrap();
    c.on_idle(g);
    assert_eq!(log(&c)[2..], [Rec::Stop, Rec::Hide]);
}

#[test]
fn j_sends_down_arrow() {
    let mut c = controller(Fake::with_buttons(0), "");
    c.command(Command::Scroll);
    c.on_event(ch('j'));
    assert_eq!(log(&c).last(), Some(&Rec::Arrow(Arrow::Down)));
    assert_eq!(
        c.hint_idle_generation(),
        None,
        "scroll mode has no idle timeout"
    );
}

#[test]
fn scroll_start_focuses_pane() {
    let mut c = controller(Fake::with_buttons(0), "");
    c.command(Command::Scroll);
    assert_eq!(
        log(&c)[..2],
        [
            Rec::Focus(ScrollAreaId(7)),
            Rec::Outline(Rect {
                x: 0.,
                y: 0.,
                w: 800.,
                h: 600.
            })
        ]
    );
}

#[test]
fn slash_shows_search_prompt_and_enter_reveals() {
    let mut c = controller(Fake::with_buttons(0), "");
    c.command(Command::Scroll);
    c.on_event(ch('/'));
    assert_eq!(log(&c).last(), Some(&Rec::Search("/".into(), 0, None)));
    c.on_event(ch('d'));
    c.on_event(ch('o'));
    assert_eq!(
        log(&c).last(),
        Some(&Rec::Search(
            "/do".into(),
            2,
            Some(Rect {
                x: 0.,
                y: 0.,
                w: 100.,
                h: 20.
            })
        ))
    );
    c.on_event(CaptureEvent::Key(Key::Enter));
    let l = log(&c);
    assert_eq!(l[l.len() - 2], Rec::Reveal(0));
    assert_eq!(
        l[l.len() - 1],
        Rec::Search(
            "/do [1/2]".into(),
            0,
            Some(Rect {
                x: 0.,
                y: 0.,
                w: 100.,
                h: 20.
            })
        )
    );
}

#[test]
fn n_after_search_goes_to_next_match() {
    let mut c = controller(Fake::with_buttons(0), "");
    c.command(Command::Scroll);
    for k in ['/', 'd', 'o'] {
        c.on_event(ch(k));
    }
    c.on_event(CaptureEvent::Key(Key::Enter));
    c.on_event(ch('n'));
    assert!(log(&c).contains(&Rec::Reveal(2)));
    c.on_event(CaptureEvent::Key(Key::Char {
        c: 'n',
        shift: true,
    }));
    assert_eq!(log(&c).iter().filter(|r| **r == Rec::Reveal(0)).count(), 2);
    c.on_event(ch('j'));
    let l = log(&c);
    assert_eq!(
        l[l.len() - 2],
        Rec::Arrow(Arrow::Down),
        "other keys still scroll"
    );
    assert!(matches!(l[l.len() - 1], Rec::Outline(_)));
}

#[test]
fn n_without_search_does_nothing() {
    let mut c = controller(Fake::with_buttons(0), "");
    c.command(Command::Scroll);
    let before = log(&c).len();
    c.on_event(ch('n'));
    assert!(
        log(&c)[before..]
            .iter()
            .all(|r| matches!(r, Rec::Outline(_)))
    );
}

#[test]
fn esc_clears_search_then_exits() {
    let mut c = controller(Fake::with_buttons(0), "");
    c.command(Command::Scroll);
    for k in ['/', 'd'] {
        c.on_event(ch(k));
    }
    c.on_event(CaptureEvent::Key(Key::Enter));
    c.on_event(CaptureEvent::Key(Key::Esc));
    assert!(c.is_active());
    assert!(matches!(log(&c).last(), Some(Rec::Outline(_))));
    c.on_event(CaptureEvent::Key(Key::Esc));
    assert!(!c.is_active());
}

#[test]
fn grid_click_releases_keys_before_clicking() {
    let mut c = controller(Fake::with_buttons(0), "");
    c.command(Command::Grid);
    assert_eq!(log(&c)[..2], [Rec::Grid(WIN, 9), Rec::Start]);
    c.on_event(ch('s'));
    c.on_event(ch(' '));
    let l = log(&c);
    assert_eq!(
        l[l.len() - 3..],
        [Rec::Stop, Rec::Hide, Rec::ClickAt(500., 400., false)]
    );
}

/// The labels points mode drew when it started.
fn points_labels(c: &Controller<Fake>) -> Vec<String> {
    log(c)
        .into_iter()
        .find_map(|r| match r {
            Rec::Labels(l) => Some(l),
            _ => None,
        })
        .expect("points mode drew labels")
}

#[test]
fn points_use_the_window_display_or_the_pointer_one_without_a_window() {
    let mut c = controller(Fake::with_buttons(0), "");
    c.command(Command::Points { move_only: false });
    assert_eq!(log(&c)[0], Rec::Display(Some(WIN)));
    let mut c = controller(
        Fake {
            no_window: true,
            ..Fake::default()
        },
        "",
    );
    c.command(Command::Points { move_only: false });
    assert_eq!(log(&c)[0], Rec::Display(None));
    assert!(c.is_active());
    assert_eq!(points_labels(&c).len(), 32 * 20);
}

#[test]
fn points_label_an_even_grid_over_the_display_and_click_one() {
    let mut c = controller(Fake::with_buttons(0), "");
    c.command(Command::Points { move_only: false });
    let labels = points_labels(&c);
    // Default spacing, 50: 32 × 20 points, which need up to three of the 9 letters.
    let expected = vimos_core::point_grid(DISPLAY, 50.0);
    assert_eq!(labels.len(), 32 * 20);
    assert_eq!(labels.len(), expected.len());
    assert!(labels.iter().all(|l| (2..=3).contains(&l.len())));
    assert_eq!(log(&c)[2], Rec::Start);
    // The last label is the bottom-right point.
    let last = labels.last().unwrap().clone();
    for ch_ in last.chars() {
        c.on_event(ch(ch_));
    }
    let f = expected.last().unwrap().frame;
    let l = log(&c);
    assert_eq!(
        l[l.len() - 3..],
        [
            Rec::Stop,
            Rec::Hide,
            Rec::ClickAt(f.x + f.w / 2.0, f.y + f.h / 2.0, false)
        ]
    );
    assert!(f.x + f.w / 2.0 > WIN.w, "points reach past the window");
    assert!(!c.is_active());
}

#[test]
fn points_shift_right_clicks_and_move_flag_only_moves() {
    let first = vimos_core::point_grid(DISPLAY, 50.0)[0].frame;
    let (x, y) = (first.x + first.w / 2.0, first.y + first.h / 2.0);
    let label = |c: &Controller<Fake>| points_labels(c)[0].clone();

    let mut c = controller(Fake::with_buttons(0), "");
    c.command(Command::Points { move_only: false });
    let l = label(&c);
    let (head, last) = l.split_at(l.len() - 1);
    for ch_ in head.chars() {
        c.on_event(ch(ch_));
    }
    c.on_event(CaptureEvent::Key(Key::Char {
        c: last.chars().next().unwrap().to_ascii_uppercase(),
        shift: true,
    }));
    assert_eq!(log(&c).last(), Some(&Rec::ClickAt(x, y, true)));

    let mut c = controller(Fake::with_buttons(0), "");
    c.command(Command::Points { move_only: true });
    for ch_ in label(&c).chars() {
        c.on_event(ch(ch_));
    }
    assert_eq!(log(&c).last(), Some(&Rec::MoveTo(x, y)));
    assert!(!log(&c).iter().any(|r| matches!(r, Rec::ClickAt(..))));
}

#[test]
fn points_spacing_and_letters_come_from_config() {
    let mut c = controller(
        Fake::with_buttons(0),
        "[points]\nspacing = 200\nalphabet = \"qwer\"\n",
    );
    c.command(Command::Points { move_only: false });
    let labels = points_labels(&c);
    // 1600 / 200 × 1000 / 200 = 8 × 5.
    assert_eq!(labels.len(), 40);
    assert!(
        labels
            .iter()
            .all(|l| l.len() <= 3 && l.chars().all(|ch| "qwer".contains(ch)))
    );
    // Hint mode keeps its own letters.
    let mut c = controller(Fake::with_buttons(2), "[points]\nalphabet = \"qwer\"\n");
    c.command(Command::Hint);
    assert_eq!(log(&c)[0], Rec::Labels(vec!["a".into(), "s".into()]));
}

#[test]
fn points_esc_cancels_and_idle_timer_applies() {
    let mut c = controller(Fake::with_buttons(0), "");
    c.command(Command::Points { move_only: false });
    c.on_event(CaptureEvent::Key(Key::Esc));
    assert!(!c.is_active());
    assert!(!log(&c).iter().any(|r| matches!(r, Rec::ClickAt(..))));

    let mut c = controller(Fake::with_buttons(0), "");
    c.command(Command::Points { move_only: false });
    let g = c.hint_idle_generation().expect("points has an idle timer");
    c.on_idle(g);
    assert!(!c.is_active());
}

#[test]
fn grid_idle_timer_applies() {
    let mut c = controller(Fake::with_buttons(0), "");
    c.command(Command::Grid);
    let g = c.hint_idle_generation().expect("grid has an idle timer");
    c.on_idle(g);
    assert!(!c.is_active());
}

#[test]
fn scroll_starts_on_the_pane_holding_the_focused_element() {
    // Messages: list and chat both large, the compose field in the chat.
    let pane = |id, x, w| ScrollArea {
        id: ScrollAreaId(id),
        frame: Rect {
            x,
            y: 0.,
            w,
            h: 800.,
        },
        wheel_only: true,
    };
    let fake = Fake {
        areas: vec![pane(0, 0., 400.), pane(1, 400., 600.)],
        focused: Some(Rect {
            x: 450.,
            y: 760.,
            w: 500.,
            h: 30.,
        }),
        ..Default::default()
    };
    let mut c = controller(fake, "");
    c.command(Command::Scroll);
    assert_eq!(
        log(&c)[0],
        Rec::Outline(Rect {
            x: 400.,
            y: 0.,
            w: 600.,
            h: 800.
        }),
        "no labels: the chat is chosen"
    );
}

#[test]
fn scroll_without_panes_falls_back_to_the_window() {
    let mut c = controller(Fake::default(), "");
    c.command(Command::Scroll);
    assert!(c.is_active());
    assert_eq!(
        log(&c),
        [Rec::Outline(WIN), Rec::Start],
        "outlines the window and focuses nothing"
    );
    c.on_event(ch('j'));
    c.on_event(ch('u'));
    assert_eq!(
        log(&c)[2..],
        [
            Rec::Scroll(WINDOW_AREA, 0., 40.),
            Rec::Scroll(WINDOW_AREA, 0., -400.)
        ],
        "j scrolls the wheel, no arrow key"
    );
}

#[test]
fn wheel_only_pane_is_not_focused() {
    let chat = ScrollArea {
        id: ScrollAreaId(3),
        frame: Rect {
            x: 300.,
            y: 0.,
            w: 700.,
            h: 800.,
        },
        wheel_only: true,
    };
    let mut c = controller(
        Fake {
            areas: vec![chat.clone()],
            ..Default::default()
        },
        "",
    );
    c.command(Command::Scroll);
    assert_eq!(
        log(&c),
        [Rec::Outline(chat.frame), Rec::Start],
        "typing must still reach the compose field"
    );
    c.on_event(ch('k'));
    assert_eq!(log(&c)[2], Rec::Scroll(ScrollAreaId(3), 0., -40.));
}

#[test]
fn wheel_only_line_comes_from_config() {
    let mut c = controller(Fake::default(), "[scroll]\nline = 25");
    c.command(Command::Scroll);
    c.on_event(ch('j'));
    assert_eq!(log(&c).last(), Some(&Rec::Scroll(WINDOW_AREA, 0., 25.)));
}

#[test]
fn scroll_esc_exits() {
    let mut c = controller(Fake::with_buttons(0), "");
    c.command(Command::Scroll);
    c.on_event(CaptureEvent::Key(Key::Esc));
    assert_eq!(log(&c)[3..], [Rec::Stop, Rec::Hide]);
}

#[test]
fn idle_timer_from_an_earlier_mode_does_not_close_the_next_one() {
    let mut c = controller(Fake::with_buttons(2), "");
    c.command(Command::Hint);
    let old = c.hint_idle_generation().unwrap();
    c.on_event(CaptureEvent::MouseDown);
    c.command(Command::Hint);
    c.on_idle(old);
    assert!(
        c.hint_idle_generation().is_some(),
        "the second hint mode must survive the first mode's timer"
    );
}

#[test]
fn is_active_tracks_modes() {
    let mut c = controller(Fake::with_buttons(2), "");
    assert!(!c.is_active());
    c.command(Command::Hint);
    assert!(c.is_active());
    c.on_event(CaptureEvent::Key(Key::Esc));
    assert!(!c.is_active());
}

#[test]
fn shifted_letters_reach_the_search_query() {
    let mut c = controller(Fake::with_buttons(0), "");
    c.command(Command::Scroll);
    c.on_event(ch('/'));
    c.on_event(CaptureEvent::Key(Key::Char {
        c: 'd',
        shift: true,
    }));
    c.on_event(ch('o'));
    // "Do" is case-sensitive (smartcase): Downloads and Documents, not "down".
    assert_eq!(
        log(&c).last(),
        Some(&Rec::Search(
            "/Do".into(),
            2,
            Some(Rect {
                x: 0.,
                y: 0.,
                w: 100.,
                h: 20.
            })
        ))
    );
}

#[test]
fn tab_to_another_pane_drops_the_search() {
    let mut fake = Fake::with_buttons(0);
    fake.areas.push(ScrollArea {
        id: ScrollAreaId(8),
        frame: Rect {
            x: 800.,
            y: 0.,
            w: 200.,
            h: 600.,
        },
        wheel_only: false,
    });
    let mut c = controller(fake, "");
    c.command(Command::Scroll);
    for k in ['/', 'd'] {
        c.on_event(ch(k));
    }
    c.on_event(CaptureEvent::Key(Key::Enter));
    c.on_event(CaptureEvent::Key(Key::Tab));
    let before = log(&c).len();
    c.on_event(ch('n'));
    assert!(
        !log(&c)[before..]
            .iter()
            .any(|r| matches!(r, Rec::Reveal(_))),
        "n must not jump in the pane we left"
    );
}

#[test]
fn scrolling_after_a_jump_drops_the_stale_match_outline() {
    let mut c = controller(Fake::with_buttons(0), "");
    c.command(Command::Scroll);
    for k in ['/', 'd'] {
        c.on_event(ch(k));
    }
    c.on_event(CaptureEvent::Key(Key::Enter));
    c.on_event(ch('d'));
    assert!(matches!(log(&c).last(), Some(Rec::Outline(_))));
}

/// "ab cde" / "fghij" on 8×16 pt cells at the window's top-left.
fn screen_text() -> Vec<OcrLine> {
    let word = |t: &str, col: usize, row: usize| OcrWord {
        text: t.into(),
        frame: Rect {
            x: col as f64 * 8.,
            y: row as f64 * 16.,
            w: t.len() as f64 * 8.,
            h: 16.,
        },
    };
    vec![
        OcrLine {
            words: vec![word("ab", 0, 0), word("cde", 3, 0)],
        },
        OcrLine {
            words: vec![word("fghij", 0, 1)],
        },
    ]
}

/// Starts visual mode and answers its first screen read.
fn visual_with_text(c: &mut Controller<Fake>) -> TextRequest {
    c.command(Command::Visual);
    let req = c.take_text_request().expect("a read");
    c.on_text(req.generation, Ok(screen_text()));
    req
}

fn mouse_recs(c: &Controller<Fake>) -> Vec<Vec<MouseStep>> {
    log(c)
        .into_iter()
        .filter_map(|r| {
            if let Rec::Mouse(steps, _) = r {
                Some(steps)
            } else {
                None
            }
        })
        .collect()
}

#[test]
fn visual_command_requests_a_read_without_mouse() {
    let mut c = controller(Fake::with_buttons(0), "");
    c.command(Command::Visual);
    assert_eq!(log(&c), vec![Rec::Start]);
    let req = c.take_text_request().expect("a read");
    assert_eq!((req.area, req.delay_ms), (WIN, 0));
    assert_eq!(c.take_text_request(), None);
}

#[test]
fn first_read_shows_labels() {
    let mut c = controller(Fake::with_buttons(0), "");
    visual_with_text(&mut c);
    assert_eq!(
        log(&c).last(),
        Some(&Rec::Labels(vec!["a".into(), "s".into(), "d".into()]))
    );
}

#[test]
fn label_then_l_then_y_drags_and_copies() {
    let mut c = controller(Fake::with_buttons(0), "");
    visual_with_text(&mut c);
    c.on_event(ch('s'));
    c.on_event(ch('l'));
    c.on_event(ch('y'));
    // y waits for a fresh read, so a line printed meanwhile can't shift the end.
    let fresh = c.take_text_request().expect("a read before copying");
    assert_eq!(fresh.delay_ms, 0);
    assert!(!log(&c).contains(&Rec::Copy));
    c.on_text(fresh.generation, Ok(screen_text()));
    let p = |x: f64| Point { x, y: 8. };
    assert_eq!(
        mouse_recs(&c),
        vec![
            vec![MouseStep::Down(p(25.)), MouseStep::Drag(p(31.))],
            vec![MouseStep::Drag(p(39.))],
            vec![MouseStep::Up(p(39.))]
        ]
    );
    // Capture stops first: its tap runs on the main thread, so our own Cmd-C would sit
    // in it while copy_selection waits for the clipboard.
    let tail = &log(&c)[log(&c).len() - 4..];
    assert_eq!(
        tail,
        [
            Rec::Stop,
            Rec::Hide,
            Rec::Mouse(vec![MouseStep::Up(p(39.))], SelectModifier::None),
            Rec::Copy
        ]
    );
    assert_eq!(c.hint_idle_generation(), None);
}

#[test]
fn select_modifier_comes_from_config() {
    let mut c = controller(
        Fake::with_buttons(0),
        "[apps.\"com.tinyspeck.slackmacgap\"]\nselect_modifier = \"fn\"",
    );
    visual_with_text(&mut c);
    c.on_event(ch('s'));
    assert!(matches!(
        log(&c).iter().find(|r| matches!(r, Rec::Mouse(..))),
        Some(Rec::Mouse(_, SelectModifier::Fn))
    ));
}

#[test]
fn every_exit_releases_the_mouse() {
    let anchor = Point { x: 25., y: 8. };
    let back_to_anchor = Rec::Mouse(
        vec![MouseStep::Drag(anchor), MouseStep::Up(anchor)],
        SelectModifier::None,
    );
    // A user's click is already a mouse-down of its own: dragging back would turn it
    // into a drag, so only lift the button where it is.
    let lift = Rec::Mouse(
        vec![MouseStep::Up(Point { x: 39., y: 8. })],
        SelectModifier::None,
    );
    for exit in ["idle", "mouse", "focus", "tap"] {
        let release = if exit == "mouse" {
            &lift
        } else {
            &back_to_anchor
        };
        let mut c = controller(Fake::with_buttons(0), "");
        visual_with_text(&mut c);
        c.on_event(ch('s'));
        c.on_event(ch('l'));
        match exit {
            "idle" => c.on_idle(c.hint_idle_generation().expect("idle timer")),
            "mouse" => c.on_event(CaptureEvent::MouseDown),
            "focus" => c.on_event(CaptureEvent::FocusChanged),
            _ => c.on_event(CaptureEvent::TapDisabled),
        }
        let l = log(&c);
        let at = l
            .iter()
            .position(|r| r == release)
            .unwrap_or_else(|| panic!("{exit}: no release in {l:?}"));
        assert_eq!(
            l[at + 1],
            Rec::Stop,
            "{exit}: release must come before capture stops"
        );
    }
}

#[test]
fn stale_read_is_ignored() {
    let mut c = controller(Fake::with_buttons(0), "");
    c.command(Command::Visual);
    let old = c.take_text_request().unwrap();
    c.command(Command::Visual); // toggles off
    c.command(Command::Visual);
    let before = log(&c).len();
    c.on_text(old.generation, Ok(screen_text()));
    assert_eq!(log(&c).len(), before);
}

#[test]
fn select_phase_queues_refresh_every_300ms() {
    let mut c = controller(Fake::with_buttons(0), "");
    visual_with_text(&mut c);
    // Picking re-reads too, so labels follow scrolling text.
    let picking = c.take_text_request().expect("refresh while picking");
    assert_eq!(picking.delay_ms, 300);
    c.on_text(picking.generation, Ok(screen_text()));
    c.on_event(ch('s'));
    let r = c.take_text_request().expect("refresh");
    assert_eq!(r.delay_ms, 300);
    assert_eq!(c.take_text_request(), None, "one read at a time");
    c.on_event(ch('l'));
    assert_eq!(c.take_text_request(), None, "still one read at a time");
    c.on_text(r.generation, Ok(screen_text()));
    assert_eq!(c.take_text_request().map(|r| r.delay_ms), Some(300));
}

#[test]
fn no_screen_recording_shows_message_then_exits() {
    let mut c = controller(Fake::with_buttons(0), "");
    c.command(Command::Visual);
    let req = c.take_text_request().unwrap();
    c.on_text(req.generation, Err(PlatformError::NoScreenRecording));
    let msg = PlatformError::NoScreenRecording.to_string();
    assert!(msg.contains("Screen Recording"), "{msg}");
    assert_eq!(log(&c).last(), Some(&Rec::Search(msg, 0, None)));
    c.on_event(ch('x'));
    assert_eq!(log(&c)[log(&c).len() - 2..], [Rec::Stop, Rec::Hide]);
}

#[test]
fn text_moved_shows_message_then_exits() {
    let mut c = controller(Fake::with_buttons(0), "");
    visual_with_text(&mut c);
    c.on_event(ch('s'));
    let r = c.take_text_request().unwrap();
    c.on_text(r.generation, Ok(vec![]));
    assert_eq!(
        log(&c).last(),
        Some(&Rec::Search(
            "text moved, selection cancelled".into(),
            0,
            None
        ))
    );
    assert!(log(&c).iter().any(
        |r| matches!(r, Rec::Mouse(steps, _) if matches!(steps.last(), Some(MouseStep::Up(_))))
    ));
    c.on_event(ch('x'));
    assert_eq!(log(&c).last(), Some(&Rec::Hide));
}

#[test]
fn scroll_v_starts_visual_on_pane() {
    let mut c = controller(Fake::with_buttons(0), "");
    c.command(Command::Scroll);
    c.on_event(ch('v'));
    let req = c.take_text_request().expect("a read");
    assert_eq!(
        req.area,
        Rect {
            x: 0.,
            y: 0.,
            w: 800.,
            h: 600.
        }
    );
    assert_eq!(
        req.window, WIN,
        "the capture is of the window, read within the pane"
    );
    assert_eq!(
        log(&c).iter().filter(|r| **r == Rec::Start).count(),
        1,
        "capture keeps running"
    );
}

#[test]
fn y_follows_scrolling_seen_by_the_fresh_read() {
    let mut c = controller(Fake::with_buttons(0), "");
    visual_with_text(&mut c);
    c.on_event(ch('s'));
    c.on_event(ch('y'));
    let fresh = c.take_text_request().unwrap();
    // A line was printed above: the text is one row (16 pt) lower now.
    let mut moved = vec![OcrLine {
        words: vec![OcrWord {
            text: "new".into(),
            frame: Rect {
                x: 0.,
                y: 0.,
                w: 24.,
                h: 16.,
            },
        }],
    }];
    for mut l in screen_text() {
        for w in &mut l.words {
            w.frame.y += 16.;
        }
        moved.push(l);
    }
    c.on_text(fresh.generation, Ok(moved));
    let l = log(&c);
    assert_eq!(l.last(), Some(&Rec::Copy));
    assert_eq!(
        l[l.len() - 2],
        Rec::Mouse(
            vec![MouseStep::Up(Point { x: 31., y: 24. })],
            SelectModifier::None
        )
    );
}

#[test]
fn y_waits_for_the_read_already_out() {
    let mut c = controller(Fake::with_buttons(0), "");
    visual_with_text(&mut c);
    c.on_event(ch('s'));
    let out = c.take_text_request().unwrap();
    c.on_event(ch('y'));
    assert_eq!(c.take_text_request(), None, "one read at a time");
    c.on_text(out.generation, Ok(screen_text()));
    assert_eq!(log(&c).last(), Some(&Rec::Copy));
}

#[test]
fn failed_refresh_keeps_the_selection() {
    let mut c = controller(Fake::with_buttons(0), "");
    visual_with_text(&mut c);
    c.on_event(ch('s'));
    let r = c.take_text_request().unwrap();
    c.on_text(r.generation, Err(PlatformError::Timeout));
    assert!(
        !log(&c).contains(&Rec::Stop),
        "a slow re-read must not drop the selection"
    );
    assert_eq!(c.take_text_request().map(|r| r.delay_ms), Some(300));
}

#[test]
fn esc_while_loading_ends() {
    let mut c = controller(Fake::with_buttons(0), "");
    c.command(Command::Visual);
    c.on_event(CaptureEvent::Key(Key::Esc));
    assert_eq!(log(&c), vec![Rec::Start, Rec::Stop, Rec::Hide]);
}

#[test]
fn remapped_search_next_moves_to_next_match() {
    let mut c = controller(
        Fake::with_buttons(0),
        "[keys.scroll]\nsearch_next = \"m\"\nsearch_prev = \"p\"\n",
    );
    c.command(Command::Scroll);
    for k in ['/', 'd', 'o'] {
        c.on_event(ch(k));
    }
    c.on_event(CaptureEvent::Key(Key::Enter));
    c.on_event(ch('m'));
    assert!(log(&c).contains(&Rec::Reveal(2)));
    let before = log(&c).len();
    c.on_event(ch('n'));
    assert!(
        log(&c)[before..]
            .iter()
            .all(|r| matches!(r, Rec::Outline(_))),
        "n no longer searches"
    );
}
