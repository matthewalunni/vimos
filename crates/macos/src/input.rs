//! Synthesized mouse clicks and scrolls, posted at the HID level like real input.
use crate::coords::wheel_delta;
use core_graphics::event::{
    CGEvent, CGEventFlags, CGEventTapLocation, CGEventType, CGMouseButton, EventField,
    ScrollEventUnit,
};
use core_graphics::event_source::{CGEventSource, CGEventSourceStateID};
use core_graphics::geometry::CGPoint;
use vimos_core::{Arrow, Edge, Rect};

fn source() -> Option<CGEventSource> {
    CGEventSource::new(CGEventSourceStateID::HIDSystemState).ok()
}

pub fn center(r: Rect) -> CGPoint {
    CGPoint::new(r.x + r.w / 2.0, r.y + r.h / 2.0)
}

fn post_mouse(kind: CGEventType, at: CGPoint, button: CGMouseButton) {
    if let Some(e) = source().and_then(|s| CGEvent::new_mouse_event(s, kind, at, button).ok()) {
        e.set_integer_value_field(EventField::EVENT_SOURCE_USER_DATA, MARKER);
        e.post(CGEventTapLocation::HID);
    }
}

pub fn move_to(at: CGPoint) {
    post_mouse(CGEventType::MouseMoved, at, CGMouseButton::Left);
}

pub fn click(at: CGPoint, right: bool) {
    move_to(at);
    let (down, up, button) = if right {
        (
            CGEventType::RightMouseDown,
            CGEventType::RightMouseUp,
            CGMouseButton::Right,
        )
    } else {
        (
            CGEventType::LeftMouseDown,
            CGEventType::LeftMouseUp,
            CGMouseButton::Left,
        )
    };
    post_mouse(down, at, button);
    post_mouse(up, at, button);
}

/// Scrolls the view under `at`. Core convention: `dy > 0` scrolls down, `dx > 0` right.
pub fn scroll_at(at: CGPoint, dx: f64, dy: f64) {
    move_to(at);
    let Some(e) = source().and_then(|s| {
        CGEvent::new_scroll_event(
            s,
            ScrollEventUnit::PIXEL,
            2,
            wheel_delta(dy),
            wheel_delta(dx),
            0,
        )
        .ok()
    }) else {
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

/// Marks key events vimos posts itself ("vmos"), so its own key capture lets them through.
pub const MARKER: i64 = 0x766d6f73;

/// Posts an arrow key press to the frontmost app.
pub fn send_arrow(arrow: Arrow) {
    let code = match arrow {
        Arrow::Up => 126,
        Arrow::Down => 125,
        Arrow::Left => 123,
        Arrow::Right => 124,
    };
    for down in [true, false] {
        if let Some(e) = source().and_then(|s| CGEvent::new_keyboard_event(s, code, down).ok()) {
            e.set_integer_value_field(EventField::EVENT_SOURCE_USER_DATA, MARKER);
            // Shift may still be down from the key that triggered this (G is Shift+g);
            // without clearing it the app sees Shift+arrow and extends the selection.
            e.set_flags(CGEventFlags::CGEventFlagNull);
            e.post(CGEventTapLocation::HID);
        }
    }
}
