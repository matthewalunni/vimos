use std::cell::RefCell;
use std::sync::Arc;
use vimos::controller::{Command, Controller};
use vimos_core::{
    Action, Arrow, Config, Edge, Element, ElementId, Key, Prefer, Rect, Role, ScrollArea,
    ScrollAreaId, SearchItem, WINDOW_AREA,
};
use vimos_platform::{CaptureEvent, KeyCapture, Overlay, Platform, Result, WindowInfo};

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
}

const WIN: Rect = Rect {
    x: 0.,
    y: 0.,
    w: 1000.,
    h: 800.,
};

#[derive(Default)]
struct Fake {
    log: RefCell<Vec<Rec>>,
    elements: Vec<Element>,
    areas: Vec<ScrollArea>,
    focused: Option<Rect>,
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
    fn click_at(&self, x: f64, y: f64, right: bool) -> Result<()> {
        self.rec(Rec::ClickAt(x, y, right));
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
