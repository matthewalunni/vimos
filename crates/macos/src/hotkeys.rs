//! Global hotkeys through Carbon `RegisterEventHotKey`. Main thread only: Carbon delivers
//! `kEventHotKeyPressed` to the application event target from the main run loop.
//!
//! Ids: 1 = hint, 2 = scroll, 3 = grid, 4 = visual, 5 = points (the order of `Hotkeys::NAMES`).
use crate::keys::code_for_char;
use std::ffi::c_void;
use std::panic::{AssertUnwindSafe, catch_unwind};
use vimos_core::{Hotkey, Hotkeys, format_hotkey};

/// Hotkey ids and keys for every hotkey set in `h`, in the order of `Hotkeys::NAMES`.
pub fn hotkey_list(h: &Hotkeys) -> Vec<(u32, Hotkey)> {
    (1..)
        .zip(Hotkeys::NAMES)
        .filter_map(|(id, name)| h.get(name).map(|k| (id, k)))
        .collect()
}

/// One line per hotkey that failed to register, for the daemon's status file.
pub fn status_lines(results: &[(u32, bool)], keys: &[(u32, Hotkey)]) -> Vec<String> {
    results
        .iter()
        .filter(|&&(_, ok)| !ok)
        .filter_map(|&(id, _)| {
            let (_, key) = keys.iter().find(|&&(k, _)| k == id)?;
            let name = Hotkeys::NAMES.get((id as usize).checked_sub(1)?)?;
            let why = if code_for_char(key.key).is_some() {
                "in use by another app"
            } else {
                "has no key on a US keyboard"
            };
            Some(format!("hotkey {name} {} {why}", format_hotkey(key)))
        })
        .collect()
}

// --- Carbon FFI (HIToolbox, CarbonEvents.h) ---------------------------------------------

type OSStatus = i32;
type EventTargetRef = *mut c_void;
type EventHotKeyRef = *mut c_void;
type EventHandlerRef = *mut c_void;
type EventHandlerCallRef = *mut c_void;
type EventRef = *mut c_void;
type EventHandlerUPP = extern "C" fn(EventHandlerCallRef, EventRef, *mut c_void) -> OSStatus;

#[repr(C)]
#[derive(Clone, Copy)]
struct EventHotKeyID {
    signature: u32,
    id: u32,
}

#[repr(C)]
struct EventTypeSpec {
    event_class: u32,
    event_kind: u32,
}

const fn four_cc(s: &[u8; 4]) -> u32 {
    u32::from_be_bytes(*s)
}

const NO_ERR: OSStatus = 0;
const EVENT_NOT_HANDLED_ERR: OSStatus = -9874;
const K_EVENT_CLASS_KEYBOARD: u32 = four_cc(b"keyb");
const K_EVENT_HOT_KEY_PRESSED: u32 = 5;
const K_EVENT_PARAM_DIRECT_OBJECT: u32 = four_cc(b"----");
const TYPE_EVENT_HOT_KEY_ID: u32 = four_cc(b"hkid");
const SIGNATURE: u32 = four_cc(b"vmos");
const CMD_KEY: u32 = 0x100;
const SHIFT_KEY: u32 = 0x200;
const OPTION_KEY: u32 = 0x800;
const CONTROL_KEY: u32 = 0x1000;

#[link(name = "Carbon", kind = "framework")]
unsafe extern "C" {
    fn GetApplicationEventTarget() -> EventTargetRef;
    fn InstallEventHandler(
        target: EventTargetRef,
        handler: EventHandlerUPP,
        num_types: usize,
        types: *const EventTypeSpec,
        user_data: *mut c_void,
        out_ref: *mut EventHandlerRef,
    ) -> OSStatus;
    fn RemoveEventHandler(handler: EventHandlerRef) -> OSStatus;
    fn RegisterEventHotKey(
        key_code: u32,
        modifiers: u32,
        id: EventHotKeyID,
        target: EventTargetRef,
        options: u32,
        out_ref: *mut EventHotKeyRef,
    ) -> OSStatus;
    fn UnregisterEventHotKey(hot_key: EventHotKeyRef) -> OSStatus;
    fn GetEventParameter(
        event: EventRef,
        name: u32,
        desired_type: u32,
        out_actual_type: *mut u32,
        buffer_size: usize,
        out_actual_size: *mut usize,
        out_data: *mut c_void,
    ) -> OSStatus;
}

type OnFire = Box<dyn Fn(u32)>;

/// Carbon calls this on the main thread for every hotkey press; `user_data` is the
/// registry's `*mut OnFire`, alive until the handler is removed in `Drop`.
extern "C" fn on_hotkey(
    _: EventHandlerCallRef,
    event: EventRef,
    user_data: *mut c_void,
) -> OSStatus {
    let mut id = EventHotKeyID {
        signature: 0,
        id: 0,
    };
    // SAFETY: `id` is a valid out buffer of the size we pass.
    let status = unsafe {
        GetEventParameter(
            event,
            K_EVENT_PARAM_DIRECT_OBJECT,
            TYPE_EVENT_HOT_KEY_ID,
            std::ptr::null_mut(),
            size_of::<EventHotKeyID>(),
            std::ptr::null_mut(),
            (&raw mut id).cast(),
        )
    };
    if status != NO_ERR || id.signature != SIGNATURE {
        return EVENT_NOT_HANDLED_ERR;
    }
    // SAFETY: see the function comment.
    let on_fire = unsafe { &*(user_data as *const OnFire) };
    // A panic must not unwind into Carbon.
    if catch_unwind(AssertUnwindSafe(|| on_fire(id.id))).is_err() {
        eprintln!("vimos: hotkey {} handler panicked", id.id);
    }
    NO_ERR
}

/// Which hotkeys should be registered with the system, apart from Carbon so it can be
/// tested. While suspended (a Settings field is recording) new keys are only remembered.
#[derive(Debug, Default)]
struct Wanted {
    keys: Vec<(u32, Hotkey)>,
    suspended: bool,
}

impl Wanted {
    /// Stores `keys`; the ones to register now, `None` while suspended.
    fn set(&mut self, keys: &[(u32, Hotkey)]) -> Option<Vec<(u32, Hotkey)>> {
        self.keys = keys.to_vec();
        (!self.suspended).then(|| self.keys.clone())
    }

    fn suspend(&mut self) {
        self.suspended = true;
    }

    /// Ends a suspension: the keys to register again.
    fn resume(&mut self) -> Vec<(u32, Hotkey)> {
        self.suspended = false;
        self.keys.clone()
    }
}

/// The daemon's global hotkeys. Create and use on the main thread only.
pub struct HotkeyRegistry {
    handler: EventHandlerRef,
    on_fire: *mut OnFire,
    wanted: Wanted,
    registered: Vec<EventHotKeyRef>,
}

impl HotkeyRegistry {
    /// Installs the one `kEventHotKeyPressed` handler; `on_fire` gets the pressed hotkey's id.
    pub fn new(on_fire: OnFire) -> HotkeyRegistry {
        let on_fire = Box::into_raw(Box::new(on_fire));
        let spec = EventTypeSpec {
            event_class: K_EVENT_CLASS_KEYBOARD,
            event_kind: K_EVENT_HOT_KEY_PRESSED,
        };
        let mut handler = std::ptr::null_mut();
        // SAFETY: `spec` outlives the call; `on_fire` stays valid until `Drop` removes the
        // handler.
        let status = unsafe {
            InstallEventHandler(
                GetApplicationEventTarget(),
                on_hotkey,
                1,
                &spec,
                on_fire.cast(),
                &mut handler,
            )
        };
        if status != NO_ERR {
            eprintln!("vimos: can't install the hotkey handler (OSStatus {status})");
        }
        HotkeyRegistry {
            handler,
            on_fire,
            wanted: Wanted::default(),
            registered: Vec::new(),
        }
    }

    /// Replaces every registered hotkey with `keys`. `false` = the system refused that one.
    /// While suspended they're only remembered (and the result is empty) until `resume`.
    pub fn register(&mut self, keys: &[(u32, Hotkey)]) -> Vec<(u32, bool)> {
        match self.wanted.set(keys) {
            Some(keys) => self.register_all(&keys),
            None => Vec::new(),
        }
    }

    /// Unregisters every hotkey until `resume`; `register` meanwhile only remembers keys.
    pub fn suspend(&mut self) {
        self.wanted.suspend();
        self.unregister_all();
    }

    /// Registers the hotkeys last passed to `register` again.
    pub fn resume(&mut self) -> Vec<(u32, bool)> {
        let keys = self.wanted.resume();
        self.register_all(&keys)
    }

    /// True between `suspend` and `resume`.
    pub fn is_suspended(&self) -> bool {
        self.wanted.suspended
    }

    /// The hotkeys last passed to `register`, registered or not.
    pub fn keys(&self) -> &[(u32, Hotkey)] {
        &self.wanted.keys
    }

    fn unregister_all(&mut self) {
        for r in self.registered.drain(..) {
            // SAFETY: `r` came from a successful `RegisterEventHotKey` and is dropped here.
            unsafe { UnregisterEventHotKey(r) };
        }
    }

    fn register_all(&mut self, keys: &[(u32, Hotkey)]) -> Vec<(u32, bool)> {
        self.unregister_all();
        keys.iter()
            .map(|&(id, h)| (id, self.register_one(id, h)))
            .collect()
    }

    fn register_one(&mut self, id: u32, h: Hotkey) -> bool {
        let Some(code) = code_for_char(h.key) else {
            return false;
        };
        let modifiers = [
            (h.cmd, CMD_KEY),
            (h.shift, SHIFT_KEY),
            (h.option, OPTION_KEY),
            (h.ctrl, CONTROL_KEY),
        ]
        .iter()
        .filter(|(on, _)| *on)
        .fold(0, |m, (_, bit)| m | bit);
        let mut r = std::ptr::null_mut();
        // SAFETY: plain values in, one out pointer.
        let status = unsafe {
            RegisterEventHotKey(
                u32::from(code),
                modifiers,
                EventHotKeyID {
                    signature: SIGNATURE,
                    id,
                },
                GetApplicationEventTarget(),
                0,
                &mut r,
            )
        };
        if status != NO_ERR {
            eprintln!(
                "vimos: hotkey {} refused (OSStatus {status})",
                format_hotkey(&h)
            );
            return false;
        }
        self.registered.push(r);
        true
    }
}

impl Drop for HotkeyRegistry {
    fn drop(&mut self) {
        self.unregister_all();
        // SAFETY: once the handler is removed nothing reads `on_fire`, so it can be freed.
        unsafe {
            if !self.handler.is_null() {
                RemoveEventHandler(self.handler);
            }
            drop(Box::from_raw(self.on_fire));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use vimos_core::parse_hotkey;

    fn h(s: &str) -> Hotkey {
        parse_hotkey(s).unwrap().unwrap()
    }

    #[test]
    fn failed_registration_is_reported_per_hotkey() {
        let h = |s| parse_hotkey(s).unwrap().unwrap();
        let keys = [(1, h("option+;")), (2, h("option+."))];
        assert_eq!(
            status_lines(&[(1, false), (2, true)], &keys),
            vec!["hotkey hint option+; in use by another app"]
        );
    }

    #[test]
    fn unmappable_key_is_reported_as_such() {
        let keys = [(3, h("option+é"))];
        assert_eq!(
            status_lines(&[(3, false)], &keys),
            vec!["hotkey grid option+é has no key on a US keyboard"]
        );
    }

    #[test]
    fn hotkey_list_numbers_hint_scroll_grid_visual_points() {
        let hk = Hotkeys {
            scroll: None,
            ..Hotkeys::default()
        };
        let ids: Vec<u32> = hotkey_list(&hk).iter().map(|&(id, _)| id).collect();
        assert_eq!(ids, vec![1, 3, 4, 5]);
        assert_eq!(hotkey_list(&hk)[0].1, h("option+;"));
    }

    #[test]
    fn keys_set_while_suspended_wait_for_resume() {
        let mut w = Wanted::default();
        let a = [(1, h("option+;"))];
        let b = [(1, h("option+j")), (2, h("option+."))];
        assert_eq!(w.set(&a), Some(a.to_vec()));
        w.suspend();
        // A reload or a save during a recording: remembered, not registered.
        assert_eq!(w.set(&b), None);
        assert_eq!(w.keys, b.to_vec());
        assert_eq!(w.resume(), b.to_vec());
        // Resumed: registers at once again.
        assert_eq!(w.set(&a), Some(a.to_vec()));
    }

    /// Talks to the real window server: run by hand with `--ignored`.
    #[test]
    #[ignore]
    fn registers_and_unregisters_an_unused_combo() {
        let mut reg = HotkeyRegistry::new(Box::new(|_| {}));
        let keys = [(9, h("cmd+ctrl+option+shift+`"))];
        assert_eq!(reg.register(&keys), vec![(9, true)]);
        let mut other = HotkeyRegistry::new(Box::new(|_| {}));
        assert_eq!(other.register(&keys), vec![(9, false)], "already taken");
        reg.suspend();
        assert_eq!(reg.resume(), vec![(9, true)]);
    }
}
