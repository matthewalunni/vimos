//! A field that records a key: click it, then press the key. Only one records at a time.
use crate::keys::key_from_code;
use block2::RcBlock;
use objc2::rc::{Retained, Weak};
use objc2::{DefinedClass, MainThreadMarker, MainThreadOnly, Message, define_class, msg_send};
use objc2_app_kit::{
    NSBezelStyle, NSButton, NSColor, NSControl, NSEvent, NSEventModifierFlags, NSResponder, NSView,
};
use objc2_foundation::{NSObject, NSRect, NSString, NSTimer};
use std::cell::{Cell, RefCell};
use std::ptr::NonNull;
use vimos_core::{
    Binding, Hotkey, Key, display_binding, format_binding, format_hotkey, is_app_shortcut,
};

/// How long scroll `top` waits for its second key.
const SECOND_KEY_SECS: f64 = 0.6;
const ESC: u16 = 53;
const DELETE: u16 = 51;
const FORWARD_DELETE: u16 = 117;

/// What a field records.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum RecorderKind {
    /// A mode hotkey: a key plus at least one of ⌘ ⌃ ⌥. `Delete` turns it off.
    Hotkey,
    /// One plain key.
    Key,
    /// One plain key, or two pressed within `SECOND_KEY_SECS` (scroll `top`).
    TwoKeys,
    /// One letter (a grid cell).
    Letter,
}

pub(super) enum RecorderEvent {
    Started,
    /// A key that can't go here was pressed; still recording.
    Notice(&'static str),
    /// Recording stopped: the new value as written in `config.toml`, or `None` if
    /// cancelled.
    Ended(Option<String>),
}

pub(super) struct Ivars {
    kind: RecorderKind,
    /// What the field shows when not recording.
    value: RefCell<String>,
    recording: Cell<bool>,
    /// The first key of a two-key binding, waiting for the second.
    first: Cell<Option<Key>>,
    timer: RefCell<Option<Retained<NSTimer>>>,
    on_event: Box<dyn Fn(RecorderEvent)>,
}

thread_local! {
    /// The field recording now.
    static ACTIVE: RefCell<Option<Retained<RecorderField>>> = const { RefCell::new(None) };
}

/// Cancels whichever field is recording.
pub(super) fn cancel_active() {
    if let Some(field) = ACTIVE.with(|a| a.borrow_mut().take()) {
        field.finish(None, true);
    }
}

define_class!(
    // SAFETY: NSButton has no subclassing requirements; `RecorderField` doesn't implement
    // Drop.
    #[unsafe(super(NSButton, NSControl, NSView, NSResponder, NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "VimosShortcutRecorder"]
    #[ivars = Ivars]
    pub(super) struct RecorderField;

    impl RecorderField {
        // SAFETY: the signature matches `-[NSResponder acceptsFirstResponder]`.
        #[unsafe(method(acceptsFirstResponder))]
        fn accepts_first_responder(&self) -> bool {
            true
        }

        // SAFETY: the signature matches `-[NSResponder mouseDown:]`.
        #[unsafe(method(mouseDown:))]
        fn mouse_down(&self, _event: &NSEvent) {
            if self.isEnabled() {
                self.start();
            }
        }

        // SAFETY: the signature matches `-[NSResponder resignFirstResponder]`.
        #[unsafe(method(resignFirstResponder))]
        fn resign_first_responder(&self) -> bool {
            // Clicked elsewhere, or focus moved on: that cancels. Focus is already on its
            // way out, so `finish` mustn't move it.
            self.finish(None, true);
            unsafe { msg_send![super(self), resignFirstResponder] }
        }

        // SAFETY: the signature matches `-[NSResponder keyDown:]`.
        #[unsafe(method(keyDown:))]
        fn key_down(&self, event: &NSEvent) {
            if self.ivars().recording.get() {
                self.record(event);
            } else {
                unsafe { msg_send![super(self), keyDown: event] }
            }
        }

        // SAFETY: the signature matches `-[NSView performKeyEquivalent:]`.
        #[unsafe(method(performKeyEquivalent:))]
        fn perform_key_equivalent(&self, event: &NSEvent) -> bool {
            // ⌘ (and some ⌃) combos come here before `keyDown:`; while recording they're
            // the key being recorded, not a menu shortcut (`record` refuses the standard
            // app shortcuts like ⌘W).
            if self.ivars().recording.get() {
                self.record(event);
                true
            } else {
                unsafe { msg_send![super(self), performKeyEquivalent: event] }
            }
        }
    }
);

impl RecorderField {
    pub(super) fn new(
        mtm: MainThreadMarker,
        kind: RecorderKind,
        on_event: impl Fn(RecorderEvent) + 'static,
    ) -> Retained<Self> {
        let this = Self::alloc(mtm).set_ivars(Ivars {
            kind,
            value: RefCell::new(String::new()),
            recording: Cell::new(false),
            first: Cell::new(None),
            timer: RefCell::new(None),
            on_event: Box::new(on_event),
        });
        let field: Retained<Self> = unsafe { msg_send![super(this), initWithFrame: NSRect::ZERO] };
        field.setBezelStyle(NSBezelStyle::Push);
        field
    }

    /// Sets what the field shows when it isn't recording.
    pub(super) fn set_value(&self, value: &str) {
        value.clone_into(&mut self.ivars().value.borrow_mut());
        self.show();
    }

    fn emit(&self, event: RecorderEvent) {
        (self.ivars().on_event)(event);
    }

    fn start(&self) {
        let iv = self.ivars();
        if iv.recording.get() {
            return;
        }
        cancel_active();
        ACTIVE.with(|a| *a.borrow_mut() = Some(self.retain()));
        iv.recording.set(true);
        iv.first.set(None);
        if let Some(window) = self.window() {
            window.makeFirstResponder(Some(self));
        }
        self.show();
        self.emit(RecorderEvent::Started);
    }

    /// Stops recording with `value` (`None` cancels). `resigning`: focus is already
    /// moving elsewhere, so leave it be.
    fn finish(&self, value: Option<String>, resigning: bool) {
        let iv = self.ivars();
        if !iv.recording.replace(false) {
            return;
        }
        iv.first.set(None);
        if let Some(t) = iv.timer.borrow_mut().take() {
            t.invalidate();
        }
        ACTIVE.with(|a| {
            let mut a = a.borrow_mut();
            if a.as_deref().is_some_and(|f| std::ptr::eq(f, self)) {
                *a = None;
            }
        });
        self.show();
        if !resigning && let Some(window) = self.window() {
            window.makeFirstResponder(None);
        }
        self.emit(RecorderEvent::Ended(value));
    }

    fn show(&self) {
        let iv = self.ivars();
        let title = if iv.recording.get() {
            match iv.first.get() {
                Some(k) => format!(
                    "{} …",
                    display_binding(&Binding {
                        first: k,
                        second: None
                    })
                ),
                None => "Press keys…".into(),
            }
        } else {
            match iv.value.borrow().as_str() {
                "" => "Off".into(),
                v => v.to_string(),
            }
        };
        self.setTitle(&NSString::from_str(&title));
        let accent = iv.recording.get().then(NSColor::controlAccentColor);
        self.setBezelColor(accent.as_deref());
    }

    fn record(&self, event: &NSEvent) {
        if event.isARepeat() {
            return;
        }
        let code = event.keyCode();
        if code == ESC {
            self.finish(None, false);
            return;
        }
        let flags = event.modifierFlags();
        let has = |f| flags.contains(f);
        let (cmd, ctrl, option, shift) = (
            has(NSEventModifierFlags::Command),
            has(NSEventModifierFlags::Control),
            has(NSEventModifierFlags::Option),
            has(NSEventModifierFlags::Shift),
        );
        let chord = cmd || ctrl || option;
        let kind = self.ivars().kind;
        if kind == RecorderKind::Hotkey {
            if !chord {
                if code == DELETE || code == FORWARD_DELETE {
                    self.finish(Some(String::new()), false);
                } else {
                    self.emit(RecorderEvent::Notice("Add ⌘, ⌃ or ⌥"));
                }
                return;
            }
            match key_from_code(code, false, false) {
                Key::Char { c, .. } if c != ' ' => {
                    let h = Hotkey {
                        key: c,
                        cmd,
                        ctrl,
                        option,
                        shift,
                    };
                    if is_app_shortcut(&h) {
                        // Taken globally, ⌘W would open a mode in every app instead of
                        // closing the window.
                        self.emit(RecorderEvent::Notice("That's an app shortcut — add ⌥ or ⌃"));
                    } else {
                        self.finish(Some(format_hotkey(&h)), false);
                    }
                }
                _ => self.emit(RecorderEvent::Notice("That key can't be a hotkey")),
            }
            return;
        }
        if chord {
            self.emit(RecorderEvent::Notice("Mode keys can't use ⌘, ⌃ or ⌥"));
            return;
        }
        let key = key_from_code(code, shift, false);
        let single = |k| {
            format_binding(&Binding {
                first: k,
                second: None,
            })
        };
        match (kind, key) {
            (_, Key::Other | Key::Esc) => {
                self.emit(RecorderEvent::Notice("That key can't be used"))
            }
            (RecorderKind::Letter, Key::Char { c, .. }) if c.is_ascii_alphabetic() => {
                self.finish(Some(c.to_string()), false);
            }
            (RecorderKind::Letter, _) => self.emit(RecorderEvent::Notice("Grid cells are letters")),
            (RecorderKind::TwoKeys, _) => match self.ivars().first.take() {
                Some(first) => {
                    let b = Binding {
                        first,
                        second: Some(key),
                    };
                    self.finish(Some(format_binding(&b)), false);
                }
                None => {
                    self.ivars().first.set(Some(key));
                    self.show();
                    self.wait_for_second_key(single(key));
                }
            },
            _ => self.finish(Some(single(key)), false),
        }
    }

    /// After `SECOND_KEY_SECS` with no second key, records `single`.
    fn wait_for_second_key(&self, single: String) {
        let weak = Weak::from_retained(&self.retain());
        let block = RcBlock::new(move |_timer: NonNull<NSTimer>| {
            if let Some(field) = weak.load() {
                field.ivars().timer.borrow_mut().take();
                field.finish(Some(single.clone()), false);
            }
        });
        // SAFETY: the block only touches main-thread state from the main run loop, where
        // scheduled timers fire.
        let timer = unsafe {
            NSTimer::scheduledTimerWithTimeInterval_repeats_block(SECOND_KEY_SECS, false, &block)
        };
        if let Some(old) = self.ivars().timer.borrow_mut().replace(timer) {
            old.invalidate();
        }
    }
}
