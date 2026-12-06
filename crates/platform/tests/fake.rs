use std::cell::RefCell;
use std::sync::{Arc, Mutex};
use vimos_core::{
    Action, Arrow, Edge, Element, ElementId, HintMode, HintOutcome, Key, MouseStep, Prefer, Rect,
    Role, ScrollArea, ScrollAreaId, SearchItem, SelectModifier,
};
use vimos_platform::{CaptureEvent, KeyCapture, Overlay, Platform, Result, WindowInfo};

struct NoOverlay;
impl Overlay for NoOverlay {
    fn show_labels(&self, _: &[(Rect, String)], _: &str) {}
    fn show_outline(&self, _: Rect) {}
    fn hide(&self) {}
    fn show_search(&self, _: Rect, _: &str, _: &[Rect], _: Option<Rect>) {}
    fn show_grid(&self, _: Rect, _: &[(Rect, char)]) {}
}

/// Delivers one key, then reports that the OS turned the tap off.
struct ScriptedCapture;
impl KeyCapture for ScriptedCapture {
    fn start(&self, mut on_event: Box<dyn FnMut(CaptureEvent) + Send>) -> Result<()> {
        on_event(CaptureEvent::Key(Key::Char {
            c: 'j',
            shift: false,
        }));
        on_event(CaptureEvent::TapDisabled);
        Ok(())
    }
    fn stop(&self) {}
}

#[derive(Default)]
struct FakePlatform {
    performed: RefCell<Vec<(ElementId, Action, Prefer)>>,
}

const WINDOW: Rect = Rect {
    x: 0.0,
    y: 0.0,
    w: 800.0,
    h: 600.0,
};

impl Platform for FakePlatform {
    fn focused_window(&self) -> Result<WindowInfo> {
        Ok(WindowInfo {
            app_id: "com.tinyspeck.slackmacgap".into(),
            frame: WINDOW,
        })
    }
    fn actionable_elements(&self, _: &WindowInfo) -> Result<Vec<Element>> {
        Ok(vec![
            Element {
                id: ElementId(10),
                role: Role::Button,
                frame: Rect {
                    x: 0.,
                    y: 0.,
                    w: 100.,
                    h: 40.,
                },
                pressable: true,
            },
            Element {
                id: ElementId(11),
                role: Role::Link,
                frame: Rect {
                    x: 0.,
                    y: 50.,
                    w: 50.,
                    h: 20.,
                },
                pressable: true,
            },
        ])
    }
    fn scroll_areas(&self, _: &WindowInfo) -> Result<Vec<ScrollArea>> {
        Ok(vec![ScrollArea {
            id: ScrollAreaId(1),
            frame: WINDOW,
            wheel_only: false,
        }])
    }
    fn focused_frame(&self) -> Option<Rect> {
        None
    }
    fn perform(&self, _: &WindowInfo, e: &Element, action: Action, prefer: Prefer) -> Result<()> {
        self.performed.borrow_mut().push((e.id, action, prefer));
        Ok(())
    }
    fn scroll(&self, _: &ScrollArea, _: f64, _: f64) -> Result<()> {
        Ok(())
    }
    fn scroll_to(&self, _: &ScrollArea, _: Edge) -> Result<()> {
        Ok(())
    }
    fn send_arrow(&self, _: Arrow) -> Result<()> {
        Ok(())
    }
    fn focus_area(&self, _: &ScrollArea) -> Result<()> {
        Ok(())
    }
    fn search_items(&self, _: &ScrollArea) -> Result<Vec<SearchItem>> {
        Ok(vec![])
    }
    fn reveal(&self, _: u64) -> Result<Option<Rect>> {
        Ok(None)
    }
    fn display_frame(&self, _: Option<Rect>) -> Result<Rect> {
        Ok(WINDOW)
    }
    fn click_at(&self, _: f64, _: f64, _: bool) -> Result<()> {
        Ok(())
    }
    fn move_pointer(&self, _: f64, _: f64) -> Result<()> {
        Ok(())
    }
    fn mouse(&self, _: &[MouseStep], _: SelectModifier) -> Result<()> {
        Ok(())
    }
    fn copy_selection(&self) -> Result<()> {
        Ok(())
    }
    fn overlay(&self) -> &dyn Overlay {
        &NoOverlay
    }
    fn key_capture(&self) -> &dyn KeyCapture {
        &ScriptedCapture
    }
}

#[test]
fn hint_mode_drives_a_backend_through_the_trait() {
    let fake = FakePlatform::default();
    let platform: &dyn Platform = &fake; // proves the trait is object-safe
    let window = platform.focused_window().unwrap();
    let elements = platform.actionable_elements(&window).unwrap();
    let (mut mode, _) = HintMode::new(&elements, &['a', 's', 'd']);
    let HintOutcome::Act { id, action } = mode.on_key(Key::Char {
        c: 'a',
        shift: false,
    }) else {
        panic!("expected Act")
    };
    let element = elements.iter().find(|e| e.id == id).unwrap();
    platform
        .perform(&window, element, action, Prefer::Click)
        .unwrap();
    assert_eq!(
        *fake.performed.borrow(),
        vec![(ElementId(10), Action::Activate, Prefer::Click)]
    );
}

#[test]
fn capture_reports_interruptions_as_well_as_keys() {
    let fake = FakePlatform::default();
    let seen = Arc::new(Mutex::new(Vec::new()));
    let sink = seen.clone();
    fake.key_capture()
        .start(Box::new(move |e| sink.lock().unwrap().push(e)))
        .unwrap();
    let seen = seen.lock().unwrap();
    assert_eq!(
        *seen,
        vec![
            CaptureEvent::Key(Key::Char {
                c: 'j',
                shift: false
            }),
            CaptureEvent::TapDisabled
        ]
    );
    assert!(
        seen.iter()
            .filter(|e| e.ends_mode())
            .eq([&CaptureEvent::TapDisabled])
    );
}
