//! A `CGEventTap` that swallows every key while a mode is active and reports
//! mouse-downs and tap shutdowns. Idle, it passes everything through untouched.
use crate::keys::key_from_code;
use core_foundation::base::TCFType;
use core_foundation::mach_port::CFMachPortRef;
use core_foundation::runloop::{CFRunLoop, kCFRunLoopCommonModes};
use core_graphics::event::{
    CGEventFlags, CGEventTap, CGEventTapLocation, CGEventTapOptions, CGEventTapPlacement,
    CGEventType, CallbackResult, EventField,
};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use vimos_platform::{CaptureEvent, KeyCapture, PlatformError, Result};

type Handler = Box<dyn FnMut(CaptureEvent) + Send>;

const ESC: u16 = 53;

unsafe extern "C" {
    fn CGEventTapEnable(tap: CFMachPortRef, enable: bool);
}

pub struct Capture {
    tap: CGEventTap<'static>,
    active: Arc<AtomicBool>,
    handler: Arc<Mutex<Option<Handler>>>,
}

impl Capture {
    /// Installs the tap on the main run loop, disabled. Fails without Accessibility permission.
    pub fn new() -> Result<Capture> {
        let active = Arc::new(AtomicBool::new(false));
        let handler: Arc<Mutex<Option<Handler>>> = Arc::new(Mutex::new(None));
        let (a, h) = (active.clone(), handler.clone());
        let tap = CGEventTap::new(
            CGEventTapLocation::Session,
            CGEventTapPlacement::HeadInsertEventTap,
            CGEventTapOptions::Default,
            vec![
                CGEventType::KeyDown,
                CGEventType::KeyUp,
                CGEventType::LeftMouseDown,
                CGEventType::RightMouseDown,
                CGEventType::OtherMouseDown,
            ],
            move |_proxy, kind, event| {
                if !matches!(
                    kind,
                    CGEventType::TapDisabledByTimeout | CGEventType::TapDisabledByUserInput
                ) && event.get_integer_value_field(EventField::EVENT_SOURCE_USER_DATA)
                    == crate::input::MARKER
                {
                    // Our own arrows and clicks go to the app and never end a mode.
                    return CallbackResult::Keep;
                }
                if !a.load(Ordering::SeqCst) {
                    return CallbackResult::Keep;
                }
                let send = |e: CaptureEvent| {
                    if let Some(f) = h.lock().unwrap().as_mut() {
                        f(e);
                    }
                };
                match kind {
                    CGEventType::KeyDown => {
                        let code = event.get_integer_value_field(EventField::KEYBOARD_EVENT_KEYCODE)
                            as u16;
                        let flags = event.get_flags();
                        let shift = flags.contains(CGEventFlags::CGEventFlagShift);
                        let mods = flags.intersects(
                            CGEventFlags::CGEventFlagCommand
                                | CGEventFlags::CGEventFlagControl
                                | CGEventFlags::CGEventFlagAlternate,
                        );
                        if mods && code != ESC {
                            // Chords (AeroSpace's alt-;, Cmd shortcuts) pass through untouched.
                            return CallbackResult::Keep;
                        }
                        send(CaptureEvent::Key(key_from_code(code, shift, mods)));
                        CallbackResult::Drop
                    }
                    CGEventType::KeyUp => {
                        let flags = event.get_flags();
                        let chord = flags.intersects(
                            CGEventFlags::CGEventFlagCommand
                                | CGEventFlags::CGEventFlagControl
                                | CGEventFlags::CGEventFlagAlternate,
                        );
                        if chord {
                            CallbackResult::Keep
                        } else {
                            CallbackResult::Drop
                        }
                    }
                    CGEventType::LeftMouseDown
                    | CGEventType::RightMouseDown
                    | CGEventType::OtherMouseDown => {
                        send(CaptureEvent::MouseDown);
                        CallbackResult::Keep
                    }
                    CGEventType::TapDisabledByTimeout | CGEventType::TapDisabledByUserInput => {
                        send(CaptureEvent::TapDisabled);
                        CallbackResult::Keep
                    }
                    _ => CallbackResult::Keep,
                }
            },
        )
        .map_err(|_| PlatformError::NotTrusted)?;
        let source = tap
            .mach_port()
            .create_runloop_source(0)
            .map_err(|_| PlatformError::Other("tap run loop source".into()))?;
        CFRunLoop::get_main().add_source(&source, unsafe { kCFRunLoopCommonModes });
        let capture = Capture {
            tap,
            active,
            handler,
        };
        capture.set_enabled(false);
        Ok(capture)
    }

    fn set_enabled(&self, on: bool) {
        unsafe { CGEventTapEnable(self.tap.mach_port().as_concrete_TypeRef(), on) };
    }
}

impl KeyCapture for Capture {
    fn start(&self, on_event: Handler) -> Result<()> {
        *self.handler.lock().unwrap() = Some(on_event);
        self.active.store(true, Ordering::SeqCst);
        self.set_enabled(true);
        Ok(())
    }

    fn stop(&self) {
        self.active.store(false, Ordering::SeqCst);
        self.set_enabled(false);
        *self.handler.lock().unwrap() = None;
    }
}
