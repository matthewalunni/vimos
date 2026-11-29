//! Synthesized mouse clicks and scrolls, posted at the HID level like real input.
use crate::coords::wheel_delta;
use core_graphics::event::{CGEvent, CGEventTapLocation, CGEventType, CGMouseButton, ScrollEventUnit};
use core_graphics::event_source::{CGEventSource, CGEventSourceStateID};
use core_graphics::geometry::CGPoint;
use vimos_core::{Edge, Rect};

fn source() -> Option<CGEventSource> {
    CGEventSource::new(CGEventSourceStateID::HIDSystemState).ok()
}

pub fn center(r: Rect) -> CGPoint {
    CGPoint::new(r.x + r.w / 2.0, r.y + r.h / 2.0)
}

fn post_mouse(kind: CGEventType, at: CGPoint, button: CGMouseButton) {
    if let Some(e) = source().and_then(|s| CGEvent::new_mouse_event(s, kind, at, button).ok()) {
        e.post(CGEventTapLocation::HID);
    }
}

pub fn move_to(at: CGPoint) {
    post_mouse(CGEventType::MouseMoved, at, CGMouseButton::Left);
}

pub fn click(at: CGPoint, right: bool) {
    move_to(at);
    let (down, up, button) = if right {
        (CGEventType::RightMouseDown, CGEventType::RightMouseUp, CGMouseButton::Right)
    } else {
        (CGEventType::LeftMouseDown, CGEventType::LeftMouseUp, CGMouseButton::Left)
    };
    post_mouse(down, at, button);
    post_mouse(up, at, button);
}

/// Scrolls the view under `at`. Core convention: `dy > 0` scrolls down, `dx > 0` right.
pub fn scroll_at(at: CGPoint, dx: f64, dy: f64) {
    move_to(at);
    let Some(e) = source().and_then(|s| CGEvent::new_scroll_event(s, ScrollEventUnit::PIXEL, 2, wheel_delta(dy), wheel_delta(dx), 0).ok()) else {
        return;
    };
    e.set_location(at);
    e.post(CGEventTapLocation::HID);
}

pub fn scroll_to(at: CGPoint, edge: Edge) {
    let dy = match edge {
        Edge::Top => -100_000.0,
        Edge::Bottom => 100_000.0,
    };
    scroll_at(at, 0.0, dy);
}
